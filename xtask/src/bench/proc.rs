//! Linux process memory sampling through `/proc`.

use std::collections::{HashMap, HashSet};
use std::fs;

/// Helper processes that belong to the session, not to the terminal under test.
const EXCLUDED_CHILDREN: &[&str] = &["sh", "bash", "zsh", "fish", "dash", "sleep", "cat"];

/// Memory of a process tree, in KiB.
#[derive(Clone, Copy, Debug, Default)]
pub struct Memory {
    pub rss_kib: u64,
    /// Resident anonymous memory, the memory budget metric: steady between runs.
    pub rss_anon_kib: u64,
    pub rss_file_kib: u64,
    pub pss_kib: u64,
    /// `Private_Clean + Private_Dirty`. Includes code pages, which move with the page cache.
    pub private_kib: u64,
    /// GPU memory resident for this tree, deduplicated by DRM client.
    pub gpu_kib: u64,
}

fn parent_and_name(pid: u32) -> Option<(u32, String)> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    let name = stat.get(open + 1..close)?.to_owned();
    let parent = stat
        .get(close + 2..)?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some((parent, name))
}

fn field_kib(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|line| line.strip_prefix(key))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|value| value.parse().ok())
        .unwrap_or(0)
}

/// Sums `Private_Clean` and `Private_Dirty` from `smaps_rollup`.
#[must_use]
pub fn parse_private_kib(smaps_rollup: &str) -> u64 {
    field_kib(smaps_rollup, "Private_Clean:") + field_kib(smaps_rollup, "Private_Dirty:")
}

/// Returns whether `pid` exists and is not a zombie.
#[must_use]
pub fn is_alive(pid: u32) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rfind(')')
            .and_then(|close| stat.get(close + 2..))
            .and_then(|rest| rest.split_whitespace().next())
            .is_some_and(|state| state != "Z" && state != "X")
    })
}

/// Parses a DRM fdinfo file into its client id and resident memory in KiB.
#[must_use]
pub fn parse_drm_fdinfo(text: &str) -> Option<(u64, u64)> {
    let mut client = None;
    let mut resident = 0;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key == "drm-client-id" {
            client = value.trim().parse().ok();
        } else if key.starts_with("drm-resident-") {
            let mut parts = value.split_whitespace();
            let amount: u64 = parts.next()?.parse().ok()?;
            resident += match parts.next() {
                Some("KiB") => amount,
                Some("MiB") => amount * 1024,
                Some("GiB") => amount * 1024 * 1024,
                _ => amount / 1024,
            };
        }
    }
    client.map(|id| (id, resident))
}

fn drm_clients(pid: u32, clients: &mut HashMap<u64, u64>) {
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fdinfo")) else {
        return;
    };
    for entry in entries.flatten() {
        if let Some((id, kib)) = fs::read_to_string(entry.path())
            .ok()
            .as_deref()
            .and_then(parse_drm_fdinfo)
        {
            clients.insert(id, kib);
        }
    }
}

/// Returns `root` and its descendants, skipping shell-like helper children.
#[must_use]
pub fn terminal_tree(root: u32) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<(u32, String)>> = HashMap::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse().ok()) else {
                continue;
            };
            if let Some((parent, name)) = parent_and_name(pid) {
                children.entry(parent).or_default().push((pid, name));
            }
        }
    }
    let mut seen = HashSet::from([root]);
    let mut stack = vec![root];
    let mut tree = Vec::new();
    while let Some(pid) = stack.pop() {
        tree.push(pid);
        for (child, name) in children.get(&pid).into_iter().flatten() {
            if !EXCLUDED_CHILDREN.contains(&name.as_str()) && seen.insert(*child) {
                stack.push(*child);
            }
        }
    }
    tree
}

/// Sums `VmRSS` and PSS across the terminal's process tree.
#[must_use]
pub fn tree_memory(root: u32) -> Memory {
    let mut total = Memory::default();
    let mut clients = HashMap::new();
    for pid in terminal_tree(root) {
        if let Ok(status) = fs::read_to_string(format!("/proc/{pid}/status")) {
            total.rss_kib += field_kib(&status, "VmRSS:");
            total.rss_anon_kib += field_kib(&status, "RssAnon:");
            total.rss_file_kib += field_kib(&status, "RssFile:");
        }
        if let Ok(rollup) = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
            total.pss_kib += field_kib(&rollup, "Pss:");
            total.private_kib += parse_private_kib(&rollup);
        }
        drm_clients(pid, &mut clients);
    }
    total.gpu_kib = clients.values().sum();
    total
}
