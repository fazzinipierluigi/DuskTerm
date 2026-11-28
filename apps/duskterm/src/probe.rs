//! Benchmark probes, compiled only with the `bench-probe` feature.
//!
//! `$DT_PROBE_FILE`: `ready`, `input` and `frame` events (JSON lines). Startup phases
//! (`mark`): `$DT_PROBE_MARKS` (text, `name ms` since `main`) and `$DT_PROBE_PHASES` (JSON
//! lines with the wall clock, read by the Windows benchmark kit).

#[cfg(feature = "bench-probe")]
mod enabled {
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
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

    /// Where startup phases go: `$DT_PROBE_MARKS` (text, `name ms` since `main`) and
    /// `$DT_PROBE_PHASES` (JSON lines with the wall clock, see [`phase_line`]). Both files are
    /// opened once, at the first phase (`main`).
    struct Marks {
        start: Instant,
        text: Option<File>,
        phases: Option<File>,
        seen: Vec<&'static str>,
    }

    fn marks() -> Option<&'static Mutex<Marks>> {
        static MARKS: OnceLock<Option<Mutex<Marks>>> = OnceLock::new();
        MARKS
            .get_or_init(|| {
                let open = |name: &str| {
                    let path = std::env::var_os(name)?;
                    OpenOptions::new().create(true).append(true).open(path).ok()
                };
                let (text, phases) = (open("DT_PROBE_MARKS"), open("DT_PROBE_PHASES"));
                (text.is_some() || phases.is_some()).then(|| {
                    Mutex::new(Marks {
                        start: Instant::now(),
                        text,
                        phases,
                        seen: Vec::with_capacity(24),
                    })
                })
            })
            .as_ref()
    }

    /// One `$DT_PROBE_PHASES` line: the phase, microseconds since `main` and the wall clock in
    /// microseconds since the Unix epoch, which the benchmark kit compares with the process
    /// creation time Windows reports, to see the time spent before `main`.
    pub(super) fn phase_line(name: &str, t_us: u128, unix_us: u128) -> String {
        format!("{{\"phase\":\"{name}\",\"t_us\":{t_us},\"unix_us\":{unix_us}}}\n")
    }

    /// Records a named startup phase, once per name. Without a phase file it costs one
    /// initialized `OnceLock` read, so it can sit on the output path.
    pub fn mark(name: &'static str) {
        let Some(marks) = marks() else { return };
        let Ok(mut marks) = marks.lock() else { return };
        if marks.seen.contains(&name) {
            return;
        }
        marks.seen.push(name);
        let elapsed = marks.start.elapsed();
        if let Some(file) = marks.text.as_mut() {
            let _ = writeln!(file, "{name} {:.3}", elapsed.as_secs_f64() * 1000.0);
        }
        if let Some(file) = marks.phases.as_mut() {
            let unix_us = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_micros());
            let _ = file.write_all(phase_line(name, elapsed.as_micros(), unix_us).as_bytes());
        }
    }

    /// 0: no prompt yet, 1: the shell printed one, 2: a frame painted it.
    static PROMPT: AtomicU8 = AtomicU8::new(0);
    static PAINTED: AtomicBool = AtomicBool::new(false);

    /// Whether the output path should still look for the first prompt.
    pub fn wants_prompt() -> bool {
        PROMPT.load(Ordering::Relaxed) == 0 && marks().is_some()
    }

    /// The shell's output left the cursor past the first column: its prompt, as far as a
    /// terminal can tell (`ConPTY`'s setup sequences never move the cursor, and `cmd.exe`'s banner
    /// lines end with a line feed).
    pub fn prompt_output() {
        if PROMPT
            .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            mark("prompt_output");
        }
    }

    /// A pane finished painting. Records `first_paint_end`, and `prompt_painted` after
    /// [`prompt_output`]; returns true once, at the first paint, so the caller can time the
    /// first presented frame.
    pub fn painted() -> bool {
        if marks().is_none() {
            return false;
        }
        mark("first_paint_end");
        if PROMPT
            .compare_exchange(1, 2, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            mark("prompt_painted");
        }
        !PAINTED.swap(true, Ordering::AcqRel)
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
    auto_input_count, input, mark, next_frame, output_seen, paint_end, paint_start, painted,
    prompt_output, wants_prompt, window_size,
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
    pub const fn wants_prompt() -> bool {
        false
    }
    #[inline]
    pub const fn prompt_output() {}
    #[inline]
    pub const fn painted() -> bool {
        false
    }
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
    auto_input_count, input, mark, next_frame, output_seen, paint_end, paint_start, painted,
    prompt_output, wants_prompt, window_size,
};

#[cfg(all(test, feature = "bench-probe"))]
mod tests {
    #[test]
    fn phase_line_is_one_json_object() {
        assert_eq!(
            super::enabled::phase_line("first_frame", 1234, 1_700_000_000_000_001),
            "{\"phase\":\"first_frame\",\"t_us\":1234,\"unix_us\":1700000000000001}\n"
        );
    }
}
