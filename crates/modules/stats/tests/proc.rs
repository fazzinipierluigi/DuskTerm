//! Sampling tests on fixtures taken from a real Linux `/proc`.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use dt_mod_stats::{RemoteReader, Snapshot, StatsError, parse_proc, rates};

const STAT: &str = include_str!("fixtures/stat");
const MEMINFO: &str = include_str!("fixtures/meminfo");
const NET_DEV: &str = include_str!("fixtures/net_dev");
const DF: &str = include_str!("fixtures/df");

fn snapshot(at: Instant) -> Snapshot {
    Snapshot {
        cpu_busy: 1_000,
        cpu_total: 10_000,
        mem_total_kib: 1_000,
        mem_available_kib: 250,
        disk_total_kib: 2_000,
        disk_free_kib: 500,
        net_rx: 10_000,
        net_tx: 20_000,
        at,
    }
}

#[test]
fn proc_fixture_parses() {
    let snap = parse_proc(STAT, MEMINFO, NET_DEV, DF).unwrap();
    assert_eq!(snap.mem_total_kib, 32_391_136);
    assert_eq!(snap.mem_available_kib, 27_500_144);
    // Every interface but `lo`.
    assert_eq!(snap.net_rx, 15_411_557_363);
    assert_eq!(snap.net_tx, 9_458_601_494);
    assert_eq!(snap.cpu_total, 397_567_532);
    assert_eq!(snap.cpu_busy, 44_051_770);
    assert_eq!(snap.disk_total_kib, 1_960_648_156);
    assert_eq!(snap.disk_free_kib, 951_373_608);
}

#[test]
fn rates_from_two_snapshots() {
    let t0 = Instant::now();
    let before = snapshot(t0);
    let mut after = snapshot(t0 + Duration::from_secs(2));
    after.cpu_busy += 50;
    after.cpu_total += 100;
    after.net_rx += 2_000;
    after.net_tx += 500;
    let stats = rates(&before, &after);
    assert!((stats.cpu_percent - 50.0).abs() < f32::EPSILON);
    assert_eq!(stats.rx_per_s, 1_000);
    assert_eq!(stats.tx_per_s, 250);
    assert!((stats.mem_used_percent - 75.0).abs() < f32::EPSILON);
    assert!((stats.disk_used_percent - 75.0).abs() < f32::EPSILON);
}

#[test]
fn counter_wrap_is_zero() {
    let t0 = Instant::now();
    let before = snapshot(t0);
    let mut after = snapshot(t0 + Duration::from_secs(2));
    after.cpu_busy = 10;
    after.cpu_total = 20;
    after.net_rx = 5;
    after.net_tx = 0;
    let stats = rates(&before, &after);
    assert!(stats.cpu_percent.abs() < f32::EPSILON);
    assert_eq!(stats.rx_per_s, 0);
    assert_eq!(stats.tx_per_s, 0);
    // The same instant twice gives no rate either.
    let same = rates(&before, &before);
    assert_eq!(same.rx_per_s, 0);
    assert!(same.cpu_percent.abs() < f32::EPSILON);
}

fn sample_text() -> String {
    format!(
        "@@dt-stats@@ begin\n{STAT}@@dt-stats@@ meminfo\n{MEMINFO}@@dt-stats@@ net\n{NET_DEV}@@dt-stats@@ df\n{DF}@@dt-stats@@ end\n"
    )
}

#[test]
fn remote_reader_splits_on_markers() {
    let stream = format!("@@dt-stats@@ os Linux\n{}{}", sample_text(), sample_text());
    let bytes = stream.as_bytes();
    let mut reader = RemoteReader::new();
    let mut out = Vec::new();
    let mut pos = 0;
    let mut chunk = 1;
    while pos < bytes.len() {
        let end = (pos + chunk).min(bytes.len());
        out.extend(reader.feed(&bytes[pos..end]));
        pos = end;
        chunk = chunk * 3 % 97 + 1;
    }
    assert_eq!(out.len(), 2, "{out:?}");
    for item in out {
        let snap = item.unwrap();
        assert_eq!(snap.mem_total_kib, 32_391_136);
        assert_eq!(snap.net_rx, 15_411_557_363);
    }
}

#[test]
fn non_linux_remote_is_not_available() {
    let mut reader = RemoteReader::new();
    let out = reader.feed(b"@@dt-stats@@ os Darwin\n");
    assert_eq!(out.len(), 1);
    assert!(matches!(out[0], Err(StatsError::NotLinux)));
    // Anything after that is ignored: one error, no error loop.
    assert!(reader.feed(sample_text().as_bytes()).is_empty());
}

#[test]
fn shell_noise_before_os_marker_is_skipped() {
    let stream = format!(
        "Welcome to Darwin\nLinux\nFreeBSD\r\n@@dt-stats@@ os Linux\r\n{}",
        sample_text()
    );
    let out = RemoteReader::new().feed(stream.as_bytes());
    assert_eq!(out.len(), 1, "{out:?}");
    assert!(out[0].is_ok());
}

#[test]
fn remote_reader_caps_its_buffer() {
    let mut reader = RemoteReader::new();
    assert!(
        reader
            .feed(b"@@dt-stats@@ os Linux\n@@dt-stats@@ begin\n")
            .is_empty()
    );
    let junk = vec![b'x'; 70 * 1024];
    let out = reader.feed(&junk);
    assert_eq!(out.len(), 1);
    assert!(matches!(out[0], Err(StatsError::TooLarge)));
    // The reader recovers on the next whole sample.
    let out = reader.feed(format!("\n{}", sample_text()).as_bytes());
    assert_eq!(out.len(), 1);
    assert!(out[0].is_ok());
}

#[test]
fn garbage_never_panics() {
    let mut reader = RemoteReader::new();
    let mut out =
        reader.feed(b"@@dt-stats@@ os Linux\n@@dt-stats@@ begin\ncpu x y\n@@dt-stats@@ end\n");
    out.extend(reader.feed(b"@@dt-stats@@ begin\n\xff\xfe\n@@dt-stats@@ end\n"));
    out.extend(reader.feed(
        b"@@dt-stats@@ begin\ncpu 1 2 3 4\n@@dt-stats@@ meminfo\nMemTotal: 99999999999999999999999 kB\n@@dt-stats@@ net\n@@dt-stats@@ df\n@@dt-stats@@ end\n",
    ));
    assert_eq!(out.len(), 3);
    assert!(out.iter().all(Result::is_err));
    assert!(parse_proc("", "", "", "").is_err());
    assert!(parse_proc(STAT, MEMINFO, "a:b:c\n\n:", "x\n1 2").is_err());
}

#[test]
fn truncated_sample_restarts_at_next_begin() {
    let stream = format!(
        "@@dt-stats@@ os Linux\n@@dt-stats@@ begin\ncpu 1 2\n{}",
        sample_text()
    );
    let out = RemoteReader::new().feed(stream.as_bytes());
    assert_eq!(out.len(), 1);
    assert!(out[0].is_ok());
}

#[cfg(target_os = "linux")]
#[test]
fn local_snapshot_works_here() {
    let snap = dt_mod_stats::local_snapshot().unwrap();
    assert!(snap.cpu_total > 0);
    assert!(snap.mem_total_kib > 0);
    assert!(snap.disk_total_kib > 0);
    assert!(snap.cpu_busy <= snap.cpu_total);
    assert!(snap.mem_available_kib <= snap.mem_total_kib);
}

#[test]
fn remote_script_is_posix_and_marked() {
    let script = dt_mod_stats::REMOTE_SCRIPT;
    assert!(script.contains("uname -s"));
    assert!(script.contains("@@dt-stats@@ os %s"));
    assert!(script.contains("@@dt-stats@@ begin"));
    assert!(script.contains("@@dt-stats@@ end"));
    assert!(script.contains("df -kP /"));
    assert!(!script.contains("[["), "bashism");
}

#[cfg(target_os = "linux")]
#[test]
fn remote_script_runs_under_sh() {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut child = Command::new("sh")
        .args(["-c", dt_mod_stats::REMOTE_SCRIPT, "dt-stats", "1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut reader = RemoteReader::new();
    let mut samples = Vec::new();
    let mut chunk = [0u8; 4096];
    while samples.len() < 2 {
        let n = stdout.read(&mut chunk).unwrap();
        assert!(n > 0, "script ended early");
        samples.extend(reader.feed(&chunk[..n]));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    let a = samples.remove(0).unwrap();
    let b = samples.remove(0).unwrap();
    assert!(a.mem_total_kib > 0 && a.disk_total_kib > 0);
    assert!(b.cpu_total >= a.cpu_total);
    let stats = rates(&a, &b);
    assert!((0.0..=100.0).contains(&stats.cpu_percent));
}
