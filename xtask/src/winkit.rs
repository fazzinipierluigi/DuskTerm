//! `cargo xtask win-kit`: the Windows benchmark kit, and the check of its result files.
//!
//! The kit is a zip with the instrumented `duskterm.exe` (feature `bench-telemetry`),
//! `run.ps1`, `build.ps1`, the README and `build-info.json`. The executable is either given
//! with `--exe` (built on the laptop with `build.ps1`, or with cargo-xwin) or cross-compiled
//! here for `x86_64-pc-windows-gnu` in the Docker image of `bench/windows/cross`.

use anyhow::{Context, bail};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::write::SimpleFileOptions;

/// Files copied from `bench/windows` into the kit, with their name inside the zip.
pub const KIT_FILES: &[(&str, &str)] = &[
    ("run.ps1", "bench/windows/run.ps1"),
    ("build.ps1", "bench/windows/build.ps1"),
    ("README.md", "bench/windows/README.md"),
];

/// Features of the kit build: the default product plus local telemetry and the bench driver.
pub const KIT_FEATURES: &str = "bench-telemetry";
/// Features of the optional profiling build: hot-path timings and allocations too.
pub const PROFILE_FEATURES: &str = "bench-telemetry,hotpath,hotpath-alloc";

pub const GNU_TARGET: &str = "x86_64-pc-windows-gnu";
pub const GNU_IMAGE: &str = "duskterm-wincross-gnu";

/// What `build-info.json` says about the executable; `run.ps1` copies it into the result.
#[derive(Clone, Debug, Serialize)]
pub struct BuildInfo {
    /// `gnu-cross`, `msvc-laptop` or `msvc-xwin`.
    pub variant: String,
    pub target: String,
    pub profile: String,
    pub features: String,
    pub commit: String,
}

/// Writes the kit zip and returns its entry names. Nothing is left at `out` on failure.
///
/// # Errors
/// Returns an error if a kit file or the executable is missing, or the zip cannot be written.
pub fn build_kit(
    repo: &Path,
    exe: &Path,
    profile_exe: Option<&Path>,
    info: &BuildInfo,
    out: &Path,
) -> anyhow::Result<Vec<String>> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, source) in KIT_FILES {
        let bytes = fs::read(repo.join(source)).with_context(|| format!("reading {source}"))?;
        entries.push(((*name).to_owned(), bytes));
    }
    let exe_bytes = fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    if exe_bytes.get(..2) != Some(b"MZ".as_slice()) {
        bail!("{} is not a Windows executable", exe.display());
    }
    entries.push(("duskterm.exe".to_owned(), exe_bytes));
    if let Some(profile) = profile_exe {
        let bytes = fs::read(profile).with_context(|| format!("reading {}", profile.display()))?;
        entries.push(("duskterm-hotpath.exe".to_owned(), bytes));
    }
    entries.push((
        "build-info.json".to_owned(),
        serde_json::to_vec_pretty(info)?,
    ));

    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let partial = out.with_extension("partial");
    let mut archive = zip::ZipWriter::new(fs::File::create(&partial)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in &entries {
        archive.start_file(name.as_str(), options)?;
        archive.write_all(bytes)?;
    }
    archive.finish()?;
    fs::rename(&partial, out)?;
    Ok(entries.into_iter().map(|(name, _)| name).collect())
}

/// Cross-compiles the kit executable for `x86_64-pc-windows-gnu` in Docker and returns its
/// path under `target/`. The image is built first when missing.
///
/// # Errors
/// Returns an error when Docker or the build fails.
pub fn cross_build_gnu(repo: &Path, features: &str, jobs: u32) -> anyhow::Result<PathBuf> {
    let image = Command::new("docker")
        .args(["image", "inspect", GNU_IMAGE])
        .output()
        .context("running docker")?;
    if !image.status.success() {
        run(Command::new("docker")
            .args(["build", "-t", GNU_IMAGE])
            .arg(repo.join("bench/windows/cross")))?;
    }
    let out = repo.join("target/win-kit");
    fs::create_dir_all(&out)?;
    let script = format!(
        "nice cargo build -p duskterm --release --locked --target {GNU_TARGET} -j {jobs} \
         --features {features} && cp /target/{GNU_TARGET}/release/duskterm.exe /out/duskterm.exe \
         && chown {uid} /out/duskterm.exe",
        uid = current_uid(),
    );
    run(Command::new("docker")
        .args(["run", "--rm", "-v"])
        .arg(format!("{}:/src:ro", repo.display()))
        .arg("-v")
        .arg(format!("{}:/out", out.display()))
        .args([
            "-v",
            "duskterm-wincross-registry:/root/.cargo/registry",
            "-v",
            "duskterm-wincross-target:/target",
            "-e",
            "CARGO_TARGET_DIR=/target",
            GNU_IMAGE,
            "bash",
            "-c",
            &script,
        ]))?;
    Ok(out.join("duskterm.exe"))
}

fn current_uid() -> String {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map_or_else(|| "0".to_owned(), |uid| uid.trim().to_owned())
}

fn run(command: &mut Command) -> anyhow::Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {command:?}"))?;
    if !status.success() {
        bail!("{command:?} failed with {status}");
    }
    Ok(())
}

/// The short commit of `repo`'s HEAD, with `-dirty` when the tree has changes.
#[must_use]
pub fn commit(repo: &Path) -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let sha = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    let dirty = git(&["status", "--porcelain"]).is_some_and(|out| !out.is_empty());
    if dirty { format!("{sha}-dirty") } else { sha }
}

/// A problem in a result file.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResultError {
    #[error("not JSON: {0}")]
    Json(String),
    #[error("missing or wrong type: {0}")]
    Field(String),
    #[error("unknown schema {0}")]
    Schema(String),
    #[error("personal data at {path}: {what}")]
    Personal { path: String, what: String },
}

const LEVEL_NAMES: &[&str] = &["Low", "Medium", "High", "Extreme"];
const STAT_KEYS: &[&str] = &["min", "median", "p95", "max"];

/// Checks a `duskterm-bench-<machine>-<date>.json` against the `duskterm-bench/1` layout,
/// and that no Windows profile path or UNC host is left in it. `personal` lists further
/// strings that must not appear (the user and host names, when known).
///
/// # Errors
/// Returns the first problem found.
pub fn check_result(text: &str, personal: &[&str]) -> Result<(), ResultError> {
    let root: Value = serde_json::from_str(text).map_err(|e| ResultError::Json(e.to_string()))?;
    let schema = str_at(&root, "schema")?;
    if schema != "duskterm-bench/1" {
        return Err(ResultError::Schema(schema.to_owned()));
    }
    let machine = str_at(&root, "machine")?;
    if machine.is_empty()
        || machine.len() > 32
        || !machine
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ResultError::Field("machine".to_owned()));
    }
    str_at(&root, "date")?;
    for key in ["system", "build", "startup", "machine_load", "logs"] {
        if !root.get(key).is_some_and(Value::is_object) {
            return Err(ResultError::Field(key.to_owned()));
        }
    }
    if !root.get("dry_run").is_some_and(Value::is_boolean) {
        return Err(ResultError::Field("dry_run".to_owned()));
    }
    for key in ["variant", "sha256", "size_bytes"] {
        if root["build"].get(key).is_none() {
            return Err(ResultError::Field(format!("build.{key}")));
        }
    }
    if root["failures"].as_array().is_none() {
        return Err(ResultError::Field("failures".to_owned()));
    }
    check_updater(&root["updater"])?;
    if let Some(conpty) = root.get("conpty") {
        check_conpty(conpty)?;
    }
    check_startup_phases(&root["startup"])?;
    let levels = root["levels"]
        .as_array()
        .ok_or_else(|| ResultError::Field("levels".to_owned()))?;
    for (index, level) in levels.iter().enumerate() {
        let name = str_at(level, "name")?;
        if !LEVEL_NAMES.contains(&name) {
            return Err(ResultError::Field(format!("levels[{index}].name")));
        }
        let measurements = level["measurements"]
            .as_object()
            .ok_or_else(|| ResultError::Field(format!("{name}.measurements")))?;
        for (key, entry) in measurements {
            let n = entry["n"]
                .as_u64()
                .ok_or_else(|| ResultError::Field(format!("{name}.{key}.n")))?;
            if entry["unit"].as_str().is_none() {
                return Err(ResultError::Field(format!("{name}.{key}.unit")));
            }
            if n > 0 {
                for stat in STAT_KEYS {
                    if !entry[*stat].is_number() {
                        return Err(ResultError::Field(format!("{name}.{key}.{stat}")));
                    }
                }
            }
        }
        if !level["memory"].is_object() || !level["modules"].is_array() {
            return Err(ResultError::Field(format!("{name}.memory or modules")));
        }
    }
    find_personal(&root, "$", personal)
}

/// `"updater": {"enabled", "url_set", "checked"}`, all booleans. A check needs the module on
/// and a feed URL, so `checked` without both is refused as a corrupt result.
fn check_updater(updater: &Value) -> Result<(), ResultError> {
    if !updater.is_object() {
        return Err(ResultError::Field("updater".to_owned()));
    }
    let flag = |key: &str| {
        updater[key]
            .as_bool()
            .ok_or_else(|| ResultError::Field(format!("updater.{key}")))
    };
    let (enabled, url_set, checked) = (flag("enabled")?, flag("url_set")?, flag("checked")?);
    if checked && !(enabled && url_set) {
        return Err(ResultError::Field("updater.checked".to_owned()));
    }
    Ok(())
}

/// `"conpty"` (kits from 2026-11-28 on): `used` is `bundled`, `system` or null (no telemetry
/// `start` event, or not Windows), `requested` is `auto` or `system`, the file flags are
/// booleans, the versions strings or null, and `hosts` the console host process names seen. `bundled` without a `conpty.dll` in the kit, or with `system` requested, is refused
/// as a corrupt result.
fn check_conpty(conpty: &Value) -> Result<(), ResultError> {
    let field = |name: &str| ResultError::Field(format!("conpty.{name}"));
    let used = match &conpty["used"] {
        Value::Null => None,
        Value::String(text) if text == "bundled" || text == "system" => Some(text.as_str()),
        _ => return Err(field("used")),
    };
    let requested = conpty["requested"].as_str();
    if !matches!(requested, Some("auto" | "system")) {
        return Err(field("requested"));
    }
    let dll = conpty["dll_present"]
        .as_bool()
        .ok_or_else(|| field("dll_present"))?;
    if !conpty["openconsole_present"].is_boolean() {
        return Err(field("openconsole_present"));
    }
    for key in ["dll_version", "openconsole_version"] {
        if !(conpty[key].is_string() || conpty[key].is_null()) {
            return Err(field(key));
        }
    }
    let hosts_ok = conpty["hosts"]
        .as_array()
        .is_some_and(|hosts| hosts.iter().all(Value::is_string));
    if !hosts_ok {
        return Err(field("hosts"));
    }
    if used == Some("bundled") && (!dll || requested == Some("system")) {
        return Err(field("used"));
    }
    Ok(())
}

/// The per-launch startup phases (kits from 2026-11-28 on; older results have none): `runs` is
/// a list of `{run, kind: cold|warm, ready_ms, launch_ms, phases_ms: {phase: ms}}` and
/// `warm_phases_median_ms` maps each phase to a number. `launch_ms` may be null (no process
/// creation time).
fn check_startup_phases(startup: &Value) -> Result<(), ResultError> {
    let field = |name: String| ResultError::Field(format!("startup.{name}"));
    let numbers = |value: &Value, name: String| match value.as_object() {
        Some(map) if map.values().all(Value::is_number) => Ok(()),
        _ => Err(field(name)),
    };
    if let Some(runs) = startup.get("runs") {
        let runs = runs.as_array().ok_or_else(|| field("runs".to_owned()))?;
        for (index, run) in runs.iter().enumerate() {
            if !matches!(run["kind"].as_str(), Some("cold" | "warm")) {
                return Err(field(format!("runs[{index}].kind")));
            }
            if !run["run"].is_u64() || !run["ready_ms"].is_number() {
                return Err(field(format!("runs[{index}].run or ready_ms")));
            }
            if !(run["launch_ms"].is_number() || run["launch_ms"].is_null()) {
                return Err(field(format!("runs[{index}].launch_ms")));
            }
            numbers(&run["phases_ms"], format!("runs[{index}].phases_ms"))?;
        }
    }
    if let Some(medians) = startup.get("warm_phases_median_ms") {
        numbers(medians, "warm_phases_median_ms".to_owned())?;
    }
    Ok(())
}

fn str_at<'a>(value: &'a Value, key: &str) -> Result<&'a str, ResultError> {
    value[key]
        .as_str()
        .ok_or_else(|| ResultError::Field(key.to_owned()))
}

fn find_personal(value: &Value, path: &str, personal: &[&str]) -> Result<(), ResultError> {
    match value {
        Value::String(text) => {
            let lower = text.to_ascii_lowercase();
            let found = [r"c:\users\", "c:/users/", r"c:\\users\\", "/home/"]
                .into_iter()
                .find(|needle| lower.contains(needle))
                .map(str::to_owned)
                .or_else(|| {
                    personal
                        .iter()
                        .filter(|word| word.len() >= 3)
                        .find(|word| lower.contains(&word.to_ascii_lowercase()))
                        .map(|word| (*word).to_owned())
                });
            match found {
                Some(what) => Err(ResultError::Personal {
                    path: path.to_owned(),
                    what,
                }),
                None => Ok(()),
            }
        }
        Value::Array(items) => items.iter().enumerate().try_for_each(|(index, item)| {
            find_personal(item, &format!("{path}[{index}]"), personal)
        }),
        Value::Object(map) => map
            .iter()
            .try_for_each(|(key, item)| find_personal(item, &format!("{path}.{key}"), personal)),
        _ => Ok(()),
    }
}
