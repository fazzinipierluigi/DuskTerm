//! Process metrics of a pane's process tree, from `/proc/<pid>/stat` and `/proc/<pid>/status`
//! fixtures shaped like a real Linux's.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::assert_is_empty)]

use std::time::{Duration, Instant};

use dt_mod_stats::{
    Metric, ProcStat, Snapshot, Stats, format_value, parse_pid_stat, parse_vm_rss_kib, rates,
    tree_sample, value,
};

const BEFORE: &str = include_str!("fixtures/proc_tree/stat_before");
const AFTER: &str = include_str!("fixtures/proc_tree/stat_after");

fn rss(pid: u32) -> Option<u64> {
    let text = match pid {
        100 => include_str!("fixtures/proc_tree/status_100"),
        200 => include_str!("fixtures/proc_tree/status_200"),
        300 => include_str!("fixtures/proc_tree/status_300"),
        _ => include_str!("fixtures/proc_tree/status_kernel"),
    };
    parse_vm_rss_kib(text)
}

fn table(text: &str) -> Vec<ProcStat> {
    text.lines().filter_map(parse_pid_stat).collect()
}

#[test]
fn process_metrics_from_proc_fixture() {
    let before = table(BEFORE);
    assert_eq!(before.len(), 5);
    // A command name with spaces and parentheses does not shift the fields.
    let node = before.iter().find(|p| p.pid == 200).unwrap();
    assert_eq!((node.ppid, node.cpu_ticks), (100, 1200));
    assert_eq!(
        parse_vm_rss_kib(include_str!("fixtures/proc_tree/status_200")),
        Some(240_000)
    );
    assert_eq!(
        parse_vm_rss_kib(include_str!("fixtures/proc_tree/status_kernel")),
        None
    );

    let t0 = Instant::now();
    let t1 = t0 + Duration::from_secs(2);
    let first = tree_sample(100, &before, rss, 100, t0).unwrap();
    // bash, node and rg; not systemd or firefox.
    assert_eq!(first.count, 3);
    assert_eq!(first.cpu_ticks, 1300);
    assert_eq!(first.rss_bytes, 248_000 * 1024);
    let second = tree_sample(100, &table(AFTER), rss, 100, t1).unwrap();
    assert_eq!(second.cpu_ticks, 1550);

    let mut a = Snapshot::empty(t0);
    a.process = Some(first);
    let mut b = Snapshot::empty(t1);
    b.process = Some(second);
    let stats = rates(&a, &b);
    // 250 ticks at 100 per second over 2 s: 1.25 cores busy.
    assert_eq!(stats.process_cpu_percent, Some(125.0));
    assert_eq!(stats.process_ram_bytes, Some(248_000 * 1024));
    assert_eq!(value(&stats, Metric::ProcessCpu), Some(125.0));
    assert_eq!(format_value(Metric::ProcessCpu, 125.0), "125%");
    assert_eq!(
        format_value(Metric::ProcessRam, 248_000.0 * 1024.0),
        "254 MB"
    );
    // No unprivileged per-process network source: "not available".
    assert_eq!(value(&stats, Metric::ProcessNet), None);

    // A root that is gone gives no sample, and no sample gives "not available".
    assert!(tree_sample(999, &before, rss, 100, t0).is_none());
    let empty = rates(&Snapshot::empty(t0), &Snapshot::empty(t1));
    assert_eq!(value(&empty, Metric::ProcessCpu), None);
    assert_eq!(value(&empty, Metric::ProcessRam), None);

    // A process that appeared between the samples (counter lower than before) gives no spike.
    let mut gone = Snapshot::empty(t1);
    gone.process = tree_sample(200, &table(AFTER), rss, 100, t1).map(|mut s| {
        s.cpu_ticks = 10;
        s
    });
    assert_eq!(rates(&a, &gone).process_cpu_percent, Some(0.0));

    // Garbage lines are skipped, never a panic.
    for line in [
        "",
        "12",
        "12 (x",
        "abc (x) S 1",
        "5 (x) S",
        "5 (x) S 1 2 3 4 5 6 7 8 9 10 x 1",
    ] {
        assert!(parse_pid_stat(line).is_none(), "{line}");
    }
}

#[test]
fn harness_metrics_format() {
    let stats = Stats {
        harness_tokens: Some(16_700),
        harness_cost_usd: Some(0.012_34),
        harness_session_s: Some(3_720),
        ..Stats::default()
    };
    assert_eq!(value(&stats, Metric::HarnessTokens), Some(16_700.0));
    assert_eq!(value(&stats, Metric::HarnessSessionTime), Some(3_720.0));
    assert_eq!(format_value(Metric::HarnessTokens, 16_700.0), "16.7k");
    assert_eq!(format_value(Metric::HarnessTokens, 950.0), "950");
    assert_eq!(format_value(Metric::HarnessTokens, 2_300_000.0), "2.3M");
    assert_eq!(format_value(Metric::HarnessCost, 0.012_34), "$0.01");
    assert_eq!(format_value(Metric::HarnessCost, 12.5), "$12.50");
    assert_eq!(format_value(Metric::HarnessSessionTime, 3_720.0), "1h 2m");
    for metric in [
        Metric::HarnessTokens,
        Metric::HarnessCost,
        Metric::HarnessSessionTime,
        Metric::ProcessCpu,
        Metric::ProcessRam,
        Metric::ProcessNet,
    ] {
        assert_eq!(Metric::from_key(metric.key()), Some(metric));
        assert_eq!(value(&Stats::default(), metric), None, "{metric:?}");
        // None of them asks the remote script for anything.
        assert_eq!(dt_mod_stats::Needs::of([metric]).letters(), "");
    }
}
