//! Every metric of the bar, on fixtures taken from a real Linux `/proc` and `/sys`.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use dt_mod_stats::{
    Metric, Needs, RemoteReader, Sources, format_value, parse_sources, rates, value,
};

const STAT: &str = include_str!("fixtures/stat_cores");
const MEMINFO: &str = include_str!("fixtures/meminfo");
const NET_DEV: &str = include_str!("fixtures/net_dev");
const DF: &str = include_str!("fixtures/df");
const LOADAVG: &str = include_str!("fixtures/loadavg");
const UPTIME: &str = include_str!("fixtures/uptime");
const DISKSTATS: &str = include_str!("fixtures/diskstats");
const THERMAL: &str = include_str!("fixtures/thermal");
const BATTERY: &str = include_str!("fixtures/battery");

fn all() -> Sources<'static> {
    Sources {
        stat: Some(STAT),
        meminfo: Some(MEMINFO),
        net_dev: Some(NET_DEV),
        df: Some(DF),
        loadavg: Some(LOADAVG),
        uptime: Some(UPTIME),
        diskstats: Some(DISKSTATS),
        thermal: Some(THERMAL),
        battery: Some(BATTERY),
    }
}

#[test]
fn every_metric_has_value_or_unavailable() {
    let t0 = Instant::now();
    let mut before = parse_sources(&all()).unwrap();
    before.at = t0;
    let mut after = before.clone();
    after.at = t0 + Duration::from_secs(2);
    let stats = rates(&before, &after);
    // The machine's metrics; the pane's process and harness ones are in `tests/process.rs`.
    for metric in Metric::ALL
        .into_iter()
        .filter(|metric| Needs::ALL.contains(metric.needs()))
    {
        let v = value(&stats, metric);
        assert!(v.is_some(), "{metric:?} has no value with every source");
        assert!(v.unwrap().is_finite(), "{metric:?}");
        assert!(!format_value(metric, v.unwrap()).is_empty(), "{metric:?}");
    }
    // Documented "not available": no sensor, no battery, no swap.
    let none = Sources {
        thermal: Some(""),
        battery: None,
        meminfo: Some("MemTotal: 1000 kB\nMemAvailable: 500 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB\n"),
        ..all()
    };
    let snap = parse_sources(&none).unwrap();
    let stats = rates(&snap, &snap);
    assert_eq!(value(&stats, Metric::Temperature), None);
    assert_eq!(value(&stats, Metric::Battery), None);
    assert_eq!(value(&stats, Metric::Swap), None);
    // Disk IO needs two samples from a machine that has the counters.
    let mut plain = parse_sources(&Sources {
        diskstats: None,
        ..all()
    })
    .unwrap();
    plain.at = t0;
    assert_eq!(value(&rates(&plain, &plain), Metric::DiskRead), None);
}

#[test]
fn per_core_and_load_parse() {
    let snap = parse_sources(&all()).unwrap();
    assert_eq!(snap.cores.len(), 8);
    // The first line is the total, as in `parse_proc`.
    assert_eq!(
        snap.cpu_total,
        27_770_127 + 5_686_942 + 9_424_726 + 205_539_475 + 152_946_648 + 1_457_902 + 314_124
    );
    assert_eq!(snap.load, Some([0.70, 1.59, 2.46]));
    assert_eq!(snap.processes, Some(1846));
    assert_eq!(snap.uptime_s, Some(249_874));
    assert_eq!(snap.temperature_c, Some(51.0), "the package sensor wins");
    assert_eq!(snap.battery_percent, Some(87.0));
    // Whole disks only: partitions and zram are left out.
    let (read, written) = snap.disk_io.unwrap();
    assert_eq!(read, 16_443_464_814 * 512);
    assert_eq!(written, 25_687_946_250 * 512);
    assert_eq!(snap.swap, Some((22_488_056, 19_153_240)));
    // Per-core rates: core 0 twice as busy as core 1.
    let t0 = Instant::now();
    let mut a = snap.clone();
    a.at = t0;
    let mut b = snap.clone();
    b.at = t0 + Duration::from_secs(1);
    b.cores[0].0 += 80;
    b.cores[0].1 += 100;
    b.cores[1].0 += 40;
    b.cores[1].1 += 100;
    let stats = rates(&a, &b);
    assert_eq!(&stats.cores.percents()[..2], &[80, 40]);
    assert_eq!(value(&stats, Metric::CpuPerCore), Some(80.0));
    assert_eq!(value(&stats, Metric::Load5), Some(f64::from(1.59f32)));
    assert_eq!(format_value(Metric::Uptime, 249_812.0), "2d 21h");
    assert_eq!(format_value(Metric::Temperature, 51.0), "51°C");
    assert_eq!(format_value(Metric::Load1, 0.7), "0.70");
    assert_eq!(format_value(Metric::NetRx, 1_234_567.0), "1.2 MB/s");
    // Garbage never panics and gives no value.
    let bad = parse_sources(&Sources {
        loadavg: Some("x y z"),
        uptime: Some("-1"),
        diskstats: Some("8 0 sda x"),
        thermal: Some("zone notanumber\n\u{ff}"),
        battery: Some("999999999999999999999"),
        ..all()
    })
    .unwrap();
    assert_eq!(bad.load, None);
    assert_eq!(bad.uptime_s, None);
    assert_eq!(bad.temperature_c, None);
    assert_eq!(bad.battery_percent, None);
}

#[test]
fn needs_follow_the_metrics_shown() {
    let needs = Needs::of([Metric::Cpu, Metric::Load1]);
    assert!(needs.contains(Metric::Cpu.needs()));
    assert!(!needs.contains(Metric::DiskRead.needs()));
    assert!(!needs.contains(Metric::Temperature.needs()));
    // The remote script is told only what to read.
    let letters = needs.letters();
    assert!(letters.contains('c') && letters.contains('l'), "{letters}");
    assert!(
        !letters.contains('i') && !letters.contains('t'),
        "{letters}"
    );
    assert!(
        dt_mod_stats::remote_command_with(2, needs).ends_with(&format!(" dt-stats 2 {letters}"))
    );
}

#[test]
fn remote_sample_with_extra_sections() {
    let body = format!(
        "@@dt-stats@@ os Linux\n@@dt-stats@@ begin\n{STAT}@@dt-stats@@ loadavg\n{LOADAVG}@@dt-stats@@ uptime\n{UPTIME}@@dt-stats@@ diskstats\n{DISKSTATS}@@dt-stats@@ thermal\n{THERMAL}@@dt-stats@@ battery\n{BATTERY}@@dt-stats@@ end\n"
    );
    let out = RemoteReader::new().feed(body.as_bytes());
    assert_eq!(out.len(), 1, "{out:?}");
    let snap = out.into_iter().next().unwrap().unwrap();
    assert_eq!(snap.cores.len(), 8);
    assert_eq!(snap.load, Some([0.70, 1.59, 2.46]));
    assert_eq!(snap.temperature_c, Some(51.0));
    assert!(snap.disk_io.is_some());
    // Sections that were not asked for are absent, not errors.
    assert_eq!(snap.mem_total_kib, 0);
    assert_eq!(snap.swap, None);
}

#[cfg(target_os = "linux")]
#[test]
fn remote_script_reads_only_what_is_asked() {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let first_sample = |wish: &str| -> String {
        let mut child = Command::new("sh")
            .args(["-c", dt_mod_stats::REMOTE_SCRIPT, "dt-stats", "1", wish])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut text = Vec::new();
        let mut chunk = [0u8; 4096];
        while !String::from_utf8_lossy(&text).contains("@@dt-stats@@ end") {
            let n = stdout.read(&mut chunk).unwrap();
            assert!(n > 0, "script ended early");
            text.extend_from_slice(&chunk[..n]);
        }
        child.kill().unwrap();
        child.wait().unwrap();
        String::from_utf8_lossy(&text).into_owned()
    };
    let text = first_sample("klui");
    assert!(text.contains("@@dt-stats@@ loadavg"), "{text}");
    assert!(text.contains("cpu0"), "{text}");
    assert!(!text.contains("@@dt-stats@@ meminfo"), "{text}");
    assert!(!text.contains("@@dt-stats@@ thermal"), "{text}");
    let snap = RemoteReader::new()
        .feed(text.as_bytes())
        .pop()
        .unwrap()
        .unwrap();
    assert!(snap.load.is_some() && snap.uptime_s.is_some());
    // A bad wish list falls back to the four first metrics and is never run.
    let text = first_sample("x;id");
    assert!(text.contains("@@dt-stats@@ meminfo"), "{text}");
    assert!(!text.contains("uid="), "{text}");
}

#[cfg(target_os = "linux")]
#[test]
fn local_sample_reads_only_what_is_asked() {
    let snap = dt_mod_stats::local_sample(Needs::of([Metric::Load1, Metric::Uptime])).unwrap();
    assert!(snap.load.is_some());
    assert!(snap.uptime_s.is_some());
    assert_eq!(snap.mem_total_kib, 0, "memory was not read");
    assert_eq!(snap.cores, Vec::new());
    let every = dt_mod_stats::local_sample(Needs::ALL).unwrap();
    assert!(every.mem_total_kib > 0 && every.cpu_total > 0 && !every.cores.is_empty());
}

#[test]
fn busiest_core_counts_past_the_drawn_ones() {
    let t0 = Instant::now();
    let mut a = dt_mod_stats::Snapshot::empty(t0);
    a.cores = vec![(0, 0); 70];
    let mut b = dt_mod_stats::Snapshot::empty(t0 + Duration::from_secs(1));
    b.cores = vec![(10, 100); 70];
    b.cores[69] = (90, 100);
    let stats = rates(&a, &b);
    assert_eq!(stats.cores.percents().len(), dt_mod_stats::MAX_CORES);
    assert_eq!(value(&stats, Metric::CpuPerCore), Some(90.0));
}
