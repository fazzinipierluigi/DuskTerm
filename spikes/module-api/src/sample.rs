//! Sample module with a real thread and buffer, used to prove isolation.

use crate::{Activation, ActiveModule, Module, ModuleContext, ModuleManifest};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;

pub struct Sample {
    manifest: &'static ModuleManifest,
    thread_name: &'static str,
    buffer_size: usize,
    activations: AtomicUsize,
    buffer: Mutex<Weak<Vec<u8>>>,
}

struct ActiveSample {
    stop: Sender<()>,
    worker: JoinHandle<()>,
    buffer: Arc<Vec<u8>>,
}

impl Sample {
    /// Creates a module with a `'static` manifest.
    #[must_use]
    pub fn leak(
        id: &str,
        activation: &'static [Activation],
        depends_on: &'static [&'static str],
        buffer_size: usize,
    ) -> &'static Self {
        let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
        let manifest = Box::leak(Box::new(ModuleManifest {
            id,
            name: id,
            description: "Isolation sample",
            depends_on,
            activation,
            default_enabled: false,
            settings_schema: None,
        }));
        Box::leak(Box::new(Self {
            manifest,
            thread_name: id,
            buffer_size,
            activations: AtomicUsize::new(0),
            buffer: Mutex::new(Weak::new()),
        }))
    }

    #[must_use]
    pub const fn id(&self) -> &'static str {
        self.manifest.id
    }

    #[must_use]
    pub const fn thread_name(&self) -> &'static str {
        self.thread_name
    }

    #[must_use]
    pub fn activations(&self) -> usize {
        self.activations.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn buffer_probe(&self) -> Weak<Vec<u8>> {
        self.buffer.lock().map_or_else(|_| Weak::new(), |buffer| buffer.clone())
    }
}

impl Module for Sample {
    fn manifest(&self) -> &'static ModuleManifest {
        self.manifest
    }

    fn activate(&self, cx: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        self.activations.fetch_add(1, Ordering::SeqCst);
        let buffer = Arc::new(vec![1_u8; self.buffer_size]);
        if let Ok(mut probe) = self.buffer.lock() {
            *probe = Arc::downgrade(&buffer);
        }
        let (stop, stopped) = channel::<()>();
        let (started, ready) = channel::<()>();
        let held = buffer.clone();
        let worker = std::thread::Builder::new()
            .name(self.thread_name.to_owned())
            .spawn(move || {
                let _held = held;
                let _ = started.send(());
                let _ = stopped.recv();
            })
            .map_err(|error| error.to_string())?;
        ready.recv().map_err(|error| error.to_string())?;
        cx.register_command("sample.open");
        Ok(Box::new(ActiveSample { stop, worker, buffer }))
    }
}

impl ActiveModule for ActiveSample {
    fn deactivate(self: Box<Self>, _cx: &mut ModuleContext) {
        let Self { stop, worker, buffer } = *self;
        drop(stop);
        let _ = worker.join();
        drop(buffer);
    }
}

fn scan_threads(name: &str) -> bool {
    std::fs::read_dir("/proc/self/task").is_ok_and(|tasks| {
        tasks.flatten().any(|task| {
            std::fs::read_to_string(task.path().join("comm")).is_ok_and(|comm| comm.trim_end() == name)
        })
    })
}

/// Reports whether this process has a thread with exactly this name.
///
/// Scans several times, because `/proc` listings can skip entries while other threads exit.
#[must_use]
pub fn thread_exists(name: &str) -> bool {
    (0..8).any(|_| scan_threads(name))
}

/// Waits up to one second for a joined thread to leave `/proc`.
#[must_use]
pub fn thread_gone(name: &str) -> bool {
    (0..200).any(|_| {
        let gone = !thread_exists(name);
        if !gone {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        gone
    })
}
