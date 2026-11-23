//! Benchmark probes, compiled only with the `bench-probe` feature.

#[cfg(feature = "bench-probe")]
mod enabled {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Mutex, OnceLock};
    use std::time::Instant;

    struct Probe {
        file: Mutex<File>,
        start: Instant,
        next_id: AtomicU64,
        has_output: AtomicBool,
        ready: AtomicBool,
        input_ns: AtomicU64,
        echo_ns: AtomicU64,
        echoed_input_ns: AtomicU64,
        paint_start_ns: AtomicU64,
        upper_input_ns: AtomicU64,
    }

    fn probe() -> Option<&'static Probe> {
        static PROBE: OnceLock<Option<Probe>> = OnceLock::new();
        PROBE
            .get_or_init(|| {
                let path = std::env::var_os("DT_PROBE_FILE")?;
                let file = OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .ok()?;
                Some(Probe {
                    file: Mutex::new(file),
                    start: Instant::now(),
                    next_id: AtomicU64::new(1),
                    has_output: AtomicBool::new(false),
                    ready: AtomicBool::new(false),
                    input_ns: AtomicU64::new(0),
                    echo_ns: AtomicU64::new(0),
                    echoed_input_ns: AtomicU64::new(0),
                    paint_start_ns: AtomicU64::new(0),
                    upper_input_ns: AtomicU64::new(0),
                })
            })
            .as_ref()
    }

    impl Probe {
        fn now(&self) -> u64 {
            u64::try_from(self.start.elapsed().as_nanos()).unwrap_or(u64::MAX)
        }

        fn line(&self, text: &str) {
            if let Ok(mut file) = self.file.lock() {
                let _ = file.write_all(text.as_bytes());
            }
        }
    }

    pub fn input() {
        if let Some(p) = probe() {
            let now = p.now();
            p.input_ns.store(now + 1, Ordering::Release);
            let id = p.next_id.fetch_add(1, Ordering::Relaxed);
            p.line(&format!(
                "{{\"event\":\"input\",\"t_ns\":{now},\"id\":{id}}}\n"
            ));
        }
    }

    pub fn output_seen() {
        if let Some(p) = probe() {
            p.has_output.store(true, Ordering::Release);
            let input = p.input_ns.swap(0, Ordering::AcqRel);
            if input != 0 {
                p.echoed_input_ns.store(input, Ordering::Release);
                p.echo_ns
                    .store(p.now().saturating_sub(input - 1) + 1, Ordering::Release);
            }
        }
    }

    pub fn paint_start() {
        if let Some(p) = probe() {
            p.paint_start_ns.store(p.now(), Ordering::Release);
        }
    }

    /// Records the end of paint. Returns true when the next frame should be timed.
    pub fn paint_end() -> bool {
        let Some(p) = probe() else { return false };
        let now = p.now();
        if p.has_output.load(Ordering::Acquire) && !p.ready.swap(true, Ordering::AcqRel) {
            p.line(&format!(
                "{{\"event\":\"ready\",\"t_ns\":{now},\"pid\":{}}}\n",
                std::process::id()
            ));
        }
        let echo = p.echo_ns.swap(0, Ordering::AcqRel);
        if echo == 0 {
            p.line(&format!("{{\"event\":\"frame\",\"t_ns\":{now}}}\n"));
            return false;
        }
        let work = echo - 1 + now.saturating_sub(p.paint_start_ns.load(Ordering::Acquire));
        p.upper_input_ns
            .store(p.echoed_input_ns.load(Ordering::Acquire), Ordering::Release);
        p.line(&format!(
            "{{\"event\":\"frame\",\"t_ns\":{now},\"work_ns\":{work}}}\n"
        ));
        true
    }

    pub fn next_frame() {
        if let Some(p) = probe() {
            let input = p.upper_input_ns.swap(0, Ordering::AcqRel);
            if input != 0 {
                let now = p.now();
                let upper = now.saturating_sub(input - 1);
                p.line(&format!(
                    "{{\"event\":\"frame\",\"t_ns\":{now},\"upper_ns\":{upper}}}\n"
                ));
            }
        }
    }

    /// Appends a named startup phase to `$DT_PROBE_MARKS`, once per name.
    pub fn mark(name: &'static str) {
        static START: OnceLock<Instant> = OnceLock::new();
        static SEEN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        let start = *START.get_or_init(Instant::now);
        let Some(path) = std::env::var_os("DT_PROBE_MARKS") else {
            return;
        };
        let Ok(mut seen) = SEEN.lock() else { return };
        if seen.contains(&name) {
            return;
        }
        seen.push(name);
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{name} {:.3}", start.elapsed().as_secs_f64() * 1000.0);
        }
    }

    pub fn auto_input_count() -> usize {
        std::env::var("DT_PROBE_AUTO_INPUT")
            .ok()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    }

    pub fn window_size() -> Option<(f32, f32)> {
        let value = std::env::var("DT_PROBE_WINDOW").ok()?;
        let (width, height) = value.split_once('x')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    }
}

#[cfg(feature = "bench-probe")]
pub(crate) use enabled::{
    auto_input_count, input, mark, next_frame, output_seen, paint_end, paint_start, window_size,
};

#[cfg(not(feature = "bench-probe"))]
mod disabled {
    #[inline]
    pub const fn input() {}
    #[inline]
    pub const fn output_seen() {}
    #[inline]
    pub const fn paint_start() {}
    #[inline]
    pub const fn paint_end() -> bool {
        false
    }
    #[inline]
    pub const fn next_frame() {}
    #[inline]
    pub const fn mark(_name: &'static str) {}
    #[inline]
    pub const fn auto_input_count() -> usize {
        0
    }
    #[inline]
    pub const fn window_size() -> Option<(f32, f32)> {
        None
    }
}

#[cfg(not(feature = "bench-probe"))]
pub(crate) use disabled::{
    auto_input_count, input, mark, next_frame, output_seen, paint_end, paint_start, window_size,
};
