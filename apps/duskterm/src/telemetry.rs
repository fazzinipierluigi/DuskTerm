//! Local benchmark telemetry for the Windows benchmark kit, compiled only with the
//! `bench-telemetry` feature.
//!
//! This is not telemetry in the sense the project forbids. It is a separate, opt-in benchmark
//! build: normal and release builds never contain it, and even in that build it does nothing
//! unless `DT_TELEMETRY_FILE` names a file. It writes JSON lines to that local file only and
//! never opens a network connection. Without the feature every function below is an empty
//! `const fn`: no threads, no allocations, no files.
//!
//! Lines, one JSON object each, all with `t_ms` since start:
//! - `start`: version, OS, architecture and the sampling interval.
//! - `gpu`: adapter name, driver and whether it is a software renderer (WARP, llvmpipe).
//! - `sample`: private and working-set bytes, process CPU milliseconds, the paint time of
//!   every pane painted since the previous sample, in microseconds, and GPUI's running counts
//!   of DirectX device losses, recoveries, failed recoveries, swap chains rebuilt,
//!   `ResizeBuffers` calls, window sizes coalesced before reaching the swap chain and frames
//!   skipped while the device was lost (`gpu_*`; zero off Windows).
//! - `ack`: a bench driver command finished (see [`driver_file`]); only its sequence number
//!   is written, never the command text, so paths typed into the shell stay out of the file.
//! - `modules`: the built-in module ids and whether each is on.
//! - `mark`: a phase name sent by the driver, made of `[A-Za-z0-9_-]` only.

#[cfg(feature = "bench-telemetry")]
mod enabled {
    use std::fmt::Write as _;
    use std::fs::{File, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

    struct Telemetry {
        file: Mutex<File>,
        start: Instant,
        paints: Mutex<Vec<u32>>,
    }

    static TELEMETRY: OnceLock<Option<Telemetry>> = OnceLock::new();

    fn get() -> Option<&'static Telemetry> {
        TELEMETRY.get().and_then(Option::as_ref)
    }

    impl Telemetry {
        fn t_ms(&self) -> u128 {
            self.start.elapsed().as_millis()
        }

        fn line(&self, body: &str) {
            if let Ok(mut file) = self.file.lock() {
                let _ = writeln!(file, "{{\"t_ms\":{},{body}}}", self.t_ms());
            }
        }
    }

    /// JSON string literal, quotes included.
    pub(super) fn quote(text: &str) -> String {
        let mut out = String::with_capacity(text.len() + 2);
        out.push('"');
        for c in text.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                c if u32::from(c) < 0x20 => {
                    let _ = write!(out, "\\u{:04x}", u32::from(c));
                }
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }

    /// Opens `$DT_TELEMETRY_FILE` and starts the sampler thread. Does nothing without it.
    pub fn start() {
        let telemetry = TELEMETRY.get_or_init(|| {
            let path = std::env::var_os("DT_TELEMETRY_FILE")?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .ok()?;
            Some(Telemetry {
                file: Mutex::new(file),
                start: Instant::now(),
                paints: Mutex::new(Vec::with_capacity(256)),
            })
        });
        let Some(telemetry) = telemetry.as_ref() else {
            return;
        };
        let interval = std::env::var("DT_TELEMETRY_INTERVAL_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(500)
            .max(50);
        telemetry.line(&format!(
            "\"event\":\"start\",\"version\":{},\"os\":{},\"arch\":{},\"interval_ms\":{interval}",
            quote(env!("CARGO_PKG_VERSION")),
            quote(std::env::consts::OS),
            quote(std::env::consts::ARCH),
        ));
        let spawned = std::thread::Builder::new()
            .name("bench-telemetry".to_owned())
            .spawn(move || sample_loop(telemetry, Duration::from_millis(interval)));
        if let Err(error) = spawned {
            tracing::warn!(%error, "bench telemetry sampler did not start");
        }
    }

    fn sample_loop(telemetry: &'static Telemetry, interval: Duration) {
        let pid = Pid::from_u32(std::process::id());
        let mut system = System::new();
        let kind = ProcessRefreshKind::nothing().with_memory().with_cpu();
        let mut paints = Vec::with_capacity(256);
        loop {
            std::thread::sleep(interval);
            system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), false, kind);
            let Some(process) = system.process(pid) else {
                continue;
            };
            let working_set = process.memory();
            let private = private_bytes(process.virtual_memory());
            let cpu_ms = process.accumulated_cpu_time();
            if let Ok(mut shared) = telemetry.paints.lock() {
                std::mem::swap(&mut *shared, &mut paints);
            }
            let mut list = String::with_capacity(paints.len() * 5);
            for (index, us) in paints.iter().enumerate() {
                if index > 0 {
                    list.push(',');
                }
                let _ = write!(list, "{us}");
            }
            paints.clear();
            telemetry.line(&format!(
                "\"event\":\"sample\",\"private_bytes\":{private},\"working_set_bytes\":{working_set},\"cpu_ms\":{cpu_ms},\"paint_us\":[{list}],{}",
                gpu_counters(gpui::gpu_recovery_counters())
            ));
        }
    }

    /// GPUI's device loss and swap chain counts, as `sample` fields (all zero off Windows).
    pub(super) fn gpu_counters(counters: gpui::GpuRecoveryCounters) -> String {
        let gpui::GpuRecoveryCounters {
            device_lost,
            recovered,
            recovery_failed,
            swap_chain_recreated,
            resize_buffers,
            resizes_coalesced,
            frames_skipped,
        } = counters;
        format!(
            "\"gpu_device_lost\":{device_lost},\"gpu_recovered\":{recovered},\"gpu_recovery_failed\":{recovery_failed},\"gpu_swap_chain_recreated\":{swap_chain_recreated},\"gpu_resize_buffers\":{resize_buffers},\"gpu_resizes_coalesced\":{resizes_coalesced},\"gpu_frames_skipped\":{frames_skipped}"
        )
    }

    /// Private memory: `PrivateUsage` on Windows (sysinfo's virtual memory there), the
    /// `Anonymous` line of `smaps_rollup` on Linux, as the project's memory budget.
    fn private_bytes(virtual_memory: u64) -> u64 {
        if cfg!(target_os = "linux") {
            std::fs::read_to_string("/proc/self/smaps_rollup")
                .ok()
                .and_then(|text| {
                    text.lines()
                        .find_map(|line| line.strip_prefix("Anonymous:"))
                        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse().ok())
                })
                .map_or(0, |kib: u64| kib * 1024)
        } else {
            virtual_memory
        }
    }

    thread_local! {
        static PAINT_START: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }

    pub fn paint_start() {
        if get().is_some() {
            PAINT_START.set(Some(Instant::now()));
        }
    }

    pub fn paint_end() {
        let Some(telemetry) = get() else { return };
        if let Some(start) = PAINT_START.take() {
            let us = u32::try_from(start.elapsed().as_micros()).unwrap_or(u32::MAX);
            if let Ok(mut paints) = telemetry.paints.lock() {
                paints.push(us);
            }
        }
    }

    pub fn gpu(specs: Option<gpui::GpuSpecs>) {
        let Some(telemetry) = get() else { return };
        let body = specs.map_or_else(
            || "\"event\":\"gpu\",\"device\":null".to_owned(),
            |specs| {
                format!(
                    "\"event\":\"gpu\",\"device\":{},\"driver\":{},\"driver_info\":{},\"software\":{}",
                    quote(&specs.device_name),
                    quote(&specs.driver_name),
                    quote(&specs.driver_info),
                    specs.is_software_emulated
                )
            },
        );
        telemetry.line(&body);
    }

    pub fn ack(sequence: u64, ok: bool) {
        if let Some(telemetry) = get() {
            telemetry.line(&format!("\"event\":\"ack\",\"n\":{sequence},\"ok\":{ok}"));
        }
    }

    pub fn mark(name: &str) {
        let Some(telemetry) = get() else { return };
        let name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            .take(64)
            .collect();
        telemetry.line(&format!("\"event\":\"mark\",\"name\":{}", quote(&name)));
    }

    pub fn modules(rows: &[(String, bool)]) {
        let Some(telemetry) = get() else { return };
        let list: Vec<String> = rows
            .iter()
            .map(|(id, on)| format!("{{\"id\":{},\"on\":{on}}}", quote(id)))
            .collect();
        telemetry.line(&format!(
            "\"event\":\"modules\",\"modules\":[{}]",
            list.join(",")
        ));
    }

    /// The command file the bench driver follows, from `$DT_BENCH_DRIVER`. Telemetry must be on.
    pub fn driver_file() -> Option<PathBuf> {
        get()?;
        std::env::var_os("DT_BENCH_DRIVER").map(PathBuf::from)
    }
}

#[cfg(feature = "bench-telemetry")]
pub(crate) use enabled::{ack, driver_file, gpu, mark, modules, paint_end, paint_start, start};

#[cfg(not(feature = "bench-telemetry"))]
mod disabled {
    #[inline]
    pub const fn start() {}
    #[inline]
    pub const fn paint_start() {}
    #[inline]
    pub const fn paint_end() {}
}

#[cfg(not(feature = "bench-telemetry"))]
pub(crate) use disabled::{paint_end, paint_start, start};

#[cfg(all(test, feature = "bench-telemetry"))]
mod tests {
    #[test]
    fn quote_escapes_json() {
        assert_eq!(super::enabled::quote("a\"b\\c\n"), "\"a\\\"b\\\\c\\u000a\"");
    }

    #[test]
    fn gpu_counters_are_json_fields() {
        let counters = gpui::GpuRecoveryCounters {
            device_lost: 1,
            recovered: 2,
            recovery_failed: 3,
            swap_chain_recreated: 4,
            resize_buffers: 5,
            resizes_coalesced: 6,
            frames_skipped: 7,
        };
        assert_eq!(
            super::enabled::gpu_counters(counters),
            "\"gpu_device_lost\":1,\"gpu_recovered\":2,\"gpu_recovery_failed\":3,\
             \"gpu_swap_chain_recreated\":4,\"gpu_resize_buffers\":5,\
             \"gpu_resizes_coalesced\":6,\"gpu_frames_skipped\":7"
        );
    }
}
