//! Patch 23 of `vendor/gpui/DUSKTERM-PATCHES.md`: swap chain health for the `DirectX` renderer,
//! kept free of Windows types so its tests run on every platform
//! (`apps/duskterm/tests/gpu_recovery.rs` includes this file).
//!
//! The renderer used to resize its swap chain on every `WM_SIZE` and to tear its back buffer down
//! before `ResizeBuffers`, so a failed call left it without a render target and the next frame
//! panicked on an `unwrap`. [`SwapChainState`] owns the order of those calls instead: a resize only
//! records the size, the frame applies the latest one (at most one `ResizeBuffers` per frame),
//! nothing is drawn without a back buffer, a lost device stops all device calls until it is
//! replaced, and a failure on a working device rebuilds the swap chain on the next frame.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// `DXGI_ERROR_DEVICE_REMOVED`.
pub const DXGI_ERROR_DEVICE_REMOVED: i32 = 0x887A_0005_u32.cast_signed();
/// `DXGI_ERROR_DEVICE_HUNG`.
pub const DXGI_ERROR_DEVICE_HUNG: i32 = 0x887A_0006_u32.cast_signed();
/// `DXGI_ERROR_DEVICE_RESET`.
pub const DXGI_ERROR_DEVICE_RESET: i32 = 0x887A_0007_u32.cast_signed();
/// `DXGI_ERROR_DRIVER_INTERNAL_ERROR`.
pub const DXGI_ERROR_DRIVER_INTERNAL_ERROR: i32 = 0x887A_0020_u32.cast_signed();
/// `DXGI_ERROR_INVALID_CALL`.
pub const DXGI_ERROR_INVALID_CALL: i32 = 0x887A_0001_u32.cast_signed();

/// Whether a DXGI or Direct3D result means the device is gone and must be replaced.
#[must_use]
pub fn is_device_lost(code: i32) -> bool {
    matches!(
        code,
        DXGI_ERROR_DEVICE_REMOVED
            | DXGI_ERROR_DEVICE_HUNG
            | DXGI_ERROR_DEVICE_RESET
            | DXGI_ERROR_DRIVER_INTERNAL_ERROR
    )
}

/// Process-wide counts of GPU device loss and recovery, for benchmark telemetry. They only grow;
/// every platform but Windows leaves them at zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuRecoveryCounters {
    /// Device losses a window's renderer detected (a window counts each loss once).
    pub device_lost: u64,
    /// Renderers that drew again after a loss or a swap chain failure.
    pub recovered: u64,
    /// Recovery attempts that failed; the next frame tries again.
    pub recovery_failed: u64,
    /// Swap chains rebuilt on the same device after a failure that left the device working.
    pub swap_chain_recreated: u64,
    /// `ResizeBuffers` calls.
    pub resize_buffers: u64,
    /// Window sizes replaced by a newer one before they reached the swap chain.
    pub resizes_coalesced: u64,
    /// Frames not drawn because the device was lost.
    pub frames_skipped: u64,
}

#[derive(Clone, Copy)]
enum Counter {
    DeviceLost,
    Recovered,
    RecoveryFailed,
    SwapChainRecreated,
    ResizeBuffers,
    ResizesCoalesced,
    FramesSkipped,
}

static COUNTERS: [AtomicU64; 7] = [const { AtomicU64::new(0) }; 7];

impl GpuRecoveryCounters {
    fn bump(&mut self, counter: Counter) {
        let field = match counter {
            Counter::DeviceLost => &mut self.device_lost,
            Counter::Recovered => &mut self.recovered,
            Counter::RecoveryFailed => &mut self.recovery_failed,
            Counter::SwapChainRecreated => &mut self.swap_chain_recreated,
            Counter::ResizeBuffers => &mut self.resize_buffers,
            Counter::ResizesCoalesced => &mut self.resizes_coalesced,
            Counter::FramesSkipped => &mut self.frames_skipped,
        };
        *field += 1;
    }
}

/// The process-wide counters.
#[must_use]
pub fn gpu_recovery_counters() -> GpuRecoveryCounters {
    let get = |counter: Counter| COUNTERS[counter as usize].load(Ordering::Relaxed);
    GpuRecoveryCounters {
        device_lost: get(Counter::DeviceLost),
        recovered: get(Counter::Recovered),
        recovery_failed: get(Counter::RecoveryFailed),
        swap_chain_recreated: get(Counter::SwapChainRecreated),
        resize_buffers: get(Counter::ResizeBuffers),
        resizes_coalesced: get(Counter::ResizesCoalesced),
        frames_skipped: get(Counter::FramesSkipped),
    }
}

/// A failed GPU call: its `HRESULT` and a message for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GpuFailure {
    pub code: i32,
    pub message: String,
}

impl GpuFailure {
    #[must_use]
    pub fn new(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// The device calls a frame is made of. The DirectX renderer implements it; tests use a fake that
/// fails on demand.
pub trait FrameTarget<S: ?Sized> {
    /// `GetDeviceRemovedReason` reports the device gone.
    fn device_removed(&self) -> bool;
    /// Unbinds and releases the back buffer and its views, then flushes the context, so no
    /// reference to the swap chain's buffers is left. Must not fail.
    fn release_back_buffer(&mut self);
    /// `ResizeBuffers` to `size`; the back buffer is already released.
    fn resize_buffers(&mut self, size: (u32, u32)) -> Result<(), GpuFailure>;
    /// Gets the back buffer and creates its view and the size-dependent textures.
    fn create_back_buffer(&mut self, size: (u32, u32)) -> Result<(), GpuFailure>;
    /// Drops the swap chain and creates a new one (and its back buffer) on the current device.
    fn recreate_swap_chain(&mut self, size: (u32, u32)) -> Result<(), GpuFailure>;
    /// Draws the scene into the back buffer.
    fn render(&mut self, scene: &S) -> Result<(), GpuFailure>;
    /// Presents the back buffer.
    fn present(&mut self) -> Result<(), GpuFailure>;
}

/// What a frame did.
#[derive(Debug, PartialEq, Eq)]
pub enum FrameOutcome {
    Presented,
    /// Not drawn: the device is lost and has not been replaced yet.
    Skipped,
    /// A call failed; the state is consistent and the next frame recovers.
    Failed(GpuFailure),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Health {
    /// Swap chain and back buffer usable.
    Ready,
    /// Swap chain usable, back buffer released (a resize is in progress or failed).
    NoBackBuffer,
    /// A call failed on a working device: the next frame rebuilds the swap chain.
    NeedsSwapChain,
    /// The device is gone: no device calls until it is replaced.
    DeviceLost,
}

/// Size and health of one window's swap chain.
#[derive(Debug)]
pub struct SwapChainState {
    size: (u32, u32),
    pending: Option<(u32, u32)>,
    health: Health,
    stats: GpuRecoveryCounters,
}

impl Default for SwapChainState {
    fn default() -> Self {
        Self::new((1, 1))
    }
}

impl SwapChainState {
    /// A swap chain just created at `size`, with its back buffer.
    #[must_use]
    pub fn new(size: (u32, u32)) -> Self {
        Self {
            size,
            pending: None,
            health: Health::Ready,
            stats: GpuRecoveryCounters::default(),
        }
    }

    /// The size the swap chain has.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// The size the next frame will give it.
    #[must_use]
    pub fn target_size(&self) -> (u32, u32) {
        self.pending.unwrap_or(self.size)
    }

    #[must_use]
    pub fn health(&self) -> Health {
        self.health
    }

    /// This swap chain's share of the counters.
    #[must_use]
    pub fn stats(&self) -> GpuRecoveryCounters {
        self.stats
    }

    fn bump(&mut self, counter: Counter) {
        self.stats.bump(counter);
        COUNTERS[counter as usize].fetch_add(1, Ordering::Relaxed);
    }

    /// Records a new window size. No device call: the next frame applies the latest size.
    pub fn request_resize(&mut self, size: (u32, u32)) {
        if self.pending.is_some() {
            self.bump(Counter::ResizesCoalesced);
        }
        self.pending = (size != self.size).then_some(size);
    }

    /// Runs one frame on `target`: applies a pending size, rebuilds what a failure released,
    /// draws and presents.
    pub fn draw_frame<S: ?Sized, T: FrameTarget<S>>(
        &mut self,
        target: &mut T,
        scene: &S,
    ) -> FrameOutcome {
        match self.health {
            Health::DeviceLost if target.device_removed() => {
                // The platform's VSync thread sees the loss too and replaces the device; until
                // then every call on this one fails, or wedges the driver further.
                self.bump(Counter::FramesSkipped);
                return FrameOutcome::Skipped;
            }
            // A lost code on a device that works again, or a failure on a working device.
            Health::DeviceLost | Health::NeedsSwapChain => {
                let size = self.target_size();
                target.release_back_buffer();
                if let Err(failure) = target.recreate_swap_chain(size) {
                    self.bump(Counter::RecoveryFailed);
                    return self.fail(target, failure);
                }
                self.size = size;
                self.pending = None;
                self.health = Health::Ready;
                self.bump(Counter::SwapChainRecreated);
                self.bump(Counter::Recovered);
            }
            Health::Ready | Health::NoBackBuffer => {}
        }
        if let Some(size) = self.pending {
            if self.health == Health::Ready {
                target.release_back_buffer();
                self.health = Health::NoBackBuffer;
            }
            self.bump(Counter::ResizeBuffers);
            if let Err(failure) = target.resize_buffers(size) {
                return self.fail(target, failure);
            }
            self.size = size;
            self.pending = None;
        }
        if self.health == Health::NoBackBuffer {
            if let Err(failure) = target.create_back_buffer(self.size) {
                return self.fail(target, failure);
            }
            self.health = Health::Ready;
        }
        if let Err(failure) = target.render(scene) {
            // A scene the buffers cannot hold fails here too: drop the frame, keep the state.
            if is_device_lost(failure.code) || target.device_removed() {
                return self.fail(target, failure);
            }
            return FrameOutcome::Failed(failure);
        }
        if let Err(failure) = target.present() {
            return self.fail(target, failure);
        }
        FrameOutcome::Presented
    }

    /// Leaves a consistent state after a failed call: the back buffer released, and either the
    /// device marked lost or the swap chain marked for a rebuild on the next frame.
    fn fail<S: ?Sized, T: FrameTarget<S>>(
        &mut self,
        target: &mut T,
        failure: GpuFailure,
    ) -> FrameOutcome {
        target.release_back_buffer();
        if is_device_lost(failure.code) || target.device_removed() {
            if self.health != Health::DeviceLost {
                self.bump(Counter::DeviceLost);
            }
            self.health = Health::DeviceLost;
        } else if self.health != Health::DeviceLost {
            self.health = Health::NeedsSwapChain;
        }
        FrameOutcome::Failed(failure)
    }

    /// The platform replaced the device and the renderer rebuilt its swap chain at `size`.
    pub fn device_recovered(&mut self, size: (u32, u32)) {
        self.size = size;
        self.pending = None;
        self.health = Health::Ready;
        self.bump(Counter::Recovered);
    }

    /// Rebuilding on the platform's new device failed; the next frame tries on that device.
    pub fn recovery_failed(&mut self) {
        self.health = Health::DeviceLost;
        self.bump(Counter::RecoveryFailed);
    }
}

/// An adapter as DXGI lists it (whether it has a usable Direct3D 11 is only known once a device
/// is created on it, see [`first_usable_adapter`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    /// `EnumAdapters1` index.
    pub index: u32,
    pub name: String,
    /// One of its outputs is the primary monitor, where windows open.
    pub drives_primary: bool,
    /// WARP or another software adapter.
    pub software: bool,
}

/// The adapter to render with: the one `forced` names (`DUSKTERM_GPU`: an `EnumAdapters1` index or
/// part of the name, any case), else the hardware adapter that drives the primary monitor, else the
/// first hardware adapter, else the first. On a hybrid laptop the panel hangs off the integrated
/// GPU; rendering on the discrete one copies every frame across adapters at present time.
#[must_use]
pub fn choose_adapter(adapters: &[AdapterInfo], forced: Option<&str>) -> Option<usize> {
    if let Some(forced) = forced.map(str::trim).filter(|forced| !forced.is_empty()) {
        let wanted = forced.to_lowercase();
        let found = match forced.parse::<u32>() {
            Ok(index) => adapters.iter().position(|adapter| adapter.index == index),
            Err(_) => adapters
                .iter()
                .position(|adapter| adapter.name.to_lowercase().contains(&wanted)),
        };
        if found.is_some() {
            return found;
        }
    }
    adapters
        .iter()
        .position(|adapter| adapter.drives_primary && !adapter.software)
        .or_else(|| adapters.iter().position(|adapter| !adapter.software))
        .or_else(|| (!adapters.is_empty()).then_some(0))
}

/// Patch 25: the adapter [`choose_adapter`] picks among those `create` accepts, trying
/// one adapter at a time in that rule's order. `create` gets a position in `adapters` and returns
/// its device, or `None` when the adapter has no usable Direct3D 11. The result is what choosing
/// among the adapters that all passed a device test gives, but only the adapters tried get a
/// device: on a hybrid laptop creating one on the discrete GPU powers it up and loads its driver,
/// hundreds of milliseconds at startup.
pub fn first_usable_adapter<T>(
    adapters: &[AdapterInfo],
    forced: Option<&str>,
    mut create: impl FnMut(usize) -> Option<T>,
) -> Option<(usize, T)> {
    let mut candidates = adapters.to_vec();
    let mut positions: Vec<usize> = (0..adapters.len()).collect();
    while let Some(choice) = choose_adapter(&candidates, forced) {
        let position = positions[choice];
        if let Some(device) = create(position) {
            return Some((position, device));
        }
        candidates.remove(choice);
        positions.remove(choice);
    }
    None
}

/// A GPU call that a fault plan can make fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultOp {
    Present,
    ResizeBuffers,
}

/// Test-only fault injection for the real renderer, from `DUSKTERM_TEST_DX_FAULTS` in builds with
/// GPUI's `dx-fault-injection` feature: comma-separated `op:hresult:nth` rules (`op` is `present`
/// or `resize`, `hresult` hex, `nth` the 1-based call that fails, once). A device-lost code also
/// marks the device removed (see [`simulated_device_removed`]) until the platform replaces it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FaultPlan {
    rules: Vec<(FaultOp, i32, u32)>,
    calls: [u32; 2],
}

static SIMULATED_REMOVAL: AtomicBool = AtomicBool::new(false);

/// An injected device-lost fault has fired and the platform has not replaced the device yet.
#[must_use]
pub fn simulated_device_removed() -> bool {
    SIMULATED_REMOVAL.load(Ordering::Relaxed)
}

/// The platform created new devices: the simulated removal is over.
pub fn clear_simulated_removal() {
    SIMULATED_REMOVAL.store(false, Ordering::Relaxed);
}

impl FaultPlan {
    /// Parses the rules; `None` when the text has none or one is malformed.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut rules = Vec::new();
        for rule in text
            .split(',')
            .map(str::trim)
            .filter(|rule| !rule.is_empty())
        {
            let mut parts = rule.split(':');
            let op = match parts.next()? {
                "present" => FaultOp::Present,
                "resize" => FaultOp::ResizeBuffers,
                _ => return None,
            };
            let code = parts.next()?;
            let code = u32::from_str_radix(code.trim_start_matches("0x"), 16).ok()?;
            let nth = parts.next()?.parse::<u32>().ok().filter(|nth| *nth > 0)?;
            if parts.next().is_some() {
                return None;
            }
            rules.push((op, code.cast_signed(), nth));
        }
        (!rules.is_empty()).then_some(Self {
            rules,
            calls: [0; 2],
        })
    }

    /// Counts a call of `op` and returns the code it must fail with, if any.
    pub fn check(&mut self, op: FaultOp) -> Option<i32> {
        let calls = &mut self.calls[op as usize];
        *calls += 1;
        let call = *calls;
        let code = self
            .rules
            .iter()
            .find(|(rule_op, _, nth)| *rule_op == op && *nth == call)
            .map(|(_, code, _)| *code)?;
        if is_device_lost(code) {
            SIMULATED_REMOVAL.store(true, Ordering::Relaxed);
        }
        Some(code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake device that follows DXGI's rules: `ResizeBuffers` fails while the back buffer is
    /// held, nothing works once the device is removed, and drawing without a back buffer is the
    /// bug that crashed the app, so it panics here.
    #[derive(Default)]
    struct FakeGpu {
        removed: bool,
        back_buffer: bool,
        swap_size: (u32, u32),
        faults: Vec<(FaultOp, i32)>,
        calls: Vec<&'static str>,
        presented: u32,
    }

    impl FakeGpu {
        fn new(size: (u32, u32)) -> Self {
            Self {
                back_buffer: true,
                swap_size: size,
                ..Self::default()
            }
        }

        fn fail_next(&mut self, op: FaultOp, code: i32) {
            self.faults.push((op, code));
        }

        fn injected(&mut self, op: FaultOp) -> Result<(), GpuFailure> {
            if self.removed {
                return Err(GpuFailure::new(DXGI_ERROR_DEVICE_REMOVED, "removed"));
            }
            if let Some(index) = self.faults.iter().position(|(o, _)| *o == op) {
                let (_, code) = self.faults.remove(index);
                if is_device_lost(code) {
                    self.removed = true;
                }
                return Err(GpuFailure::new(code, "injected"));
            }
            Ok(())
        }

        /// The platform's recovery: a new device, then the renderer rebuilds at `size`.
        fn replace_device(&mut self, state: &mut SwapChainState) {
            self.removed = false;
            let size = state.target_size();
            self.recreate_swap_chain(size).unwrap();
            state.device_recovered(size);
        }
    }

    impl FrameTarget<()> for FakeGpu {
        fn device_removed(&self) -> bool {
            self.removed
        }

        fn release_back_buffer(&mut self) {
            self.calls.push("release");
            self.back_buffer = false;
        }

        fn resize_buffers(&mut self, size: (u32, u32)) -> Result<(), GpuFailure> {
            self.calls.push("resize_buffers");
            if self.back_buffer {
                return Err(GpuFailure::new(DXGI_ERROR_INVALID_CALL, "buffer held"));
            }
            self.injected(FaultOp::ResizeBuffers)?;
            self.swap_size = size;
            Ok(())
        }

        fn create_back_buffer(&mut self, _size: (u32, u32)) -> Result<(), GpuFailure> {
            self.calls.push("create_back_buffer");
            if self.removed {
                return Err(GpuFailure::new(DXGI_ERROR_DEVICE_REMOVED, "removed"));
            }
            self.back_buffer = true;
            Ok(())
        }

        fn recreate_swap_chain(&mut self, size: (u32, u32)) -> Result<(), GpuFailure> {
            self.calls.push("recreate_swap_chain");
            if self.removed {
                return Err(GpuFailure::new(DXGI_ERROR_DEVICE_REMOVED, "removed"));
            }
            self.swap_size = size;
            self.back_buffer = true;
            Ok(())
        }

        fn render(&mut self, (): &()) -> Result<(), GpuFailure> {
            self.calls.push("render");
            assert!(self.back_buffer, "drew without a back buffer");
            if self.removed {
                return Err(GpuFailure::new(DXGI_ERROR_DEVICE_REMOVED, "removed"));
            }
            Ok(())
        }

        fn present(&mut self) -> Result<(), GpuFailure> {
            self.calls.push("present");
            self.injected(FaultOp::Present)?;
            self.presented += 1;
            Ok(())
        }
    }

    fn failed(outcome: &FrameOutcome) -> bool {
        matches!(outcome, FrameOutcome::Failed(_))
    }

    #[test]
    fn device_lost_codes() {
        for code in [
            DXGI_ERROR_DEVICE_REMOVED,
            DXGI_ERROR_DEVICE_HUNG,
            DXGI_ERROR_DEVICE_RESET,
            DXGI_ERROR_DRIVER_INTERNAL_ERROR,
        ] {
            assert!(is_device_lost(code), "{code:#x}");
        }
        assert!(!is_device_lost(DXGI_ERROR_INVALID_CALL));
        assert!(!is_device_lost(0));
    }

    #[test]
    fn a_resize_storm_resizes_the_swap_chain_once_per_frame_to_the_latest_size() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        // The kit's sizes, with 1024x768 for its 1280x800 (the current size needs no resize).
        let sizes = [(900, 600), (1600, 1000), (700, 450), (1024, 768)];
        for index in 0..199 {
            state.request_resize(sizes[index % sizes.len()]);
        }
        assert!(gpu.calls.is_empty(), "a resize must not touch the device");
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
        let resizes = gpu.calls.iter().filter(|c| **c == "resize_buffers").count();
        assert_eq!(resizes, 1);
        assert_eq!(gpu.swap_size, (700, 450), "the last size requested");
        assert_eq!(state.size(), (700, 450));
        assert_eq!(state.stats().resize_buffers, 1);
        assert_eq!(state.stats().resizes_coalesced, 198);
        assert_eq!(
            gpu.calls[0], "release",
            "the back buffer goes before ResizeBuffers"
        );
    }

    #[test]
    fn going_back_to_the_current_size_needs_no_resize() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        state.request_resize((900, 600));
        state.request_resize((1280, 800));
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
        assert!(!gpu.calls.contains(&"resize_buffers"));
    }

    #[test]
    fn present_device_removed_skips_frames_until_the_device_is_replaced() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        gpu.fail_next(FaultOp::Present, DXGI_ERROR_DEVICE_REMOVED);
        assert!(failed(&state.draw_frame(&mut gpu, &())));
        assert_eq!(state.health(), Health::DeviceLost);
        gpu.calls.clear();
        state.request_resize((900, 600));
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Skipped);
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Skipped);
        assert!(
            gpu.calls.is_empty(),
            "no device call while lost: {:?}",
            gpu.calls
        );
        assert_eq!(state.stats().frames_skipped, 2);

        gpu.replace_device(&mut state);
        assert_eq!(gpu.swap_size, (900, 600), "rebuilt at the latest size");
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
        assert_eq!(gpu.presented, 1);
        let counts = state.stats();
        assert_eq!((counts.device_lost, counts.recovered), (1, 1));
    }

    #[test]
    fn resize_buffers_driver_internal_error_does_not_panic_and_recovers() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        gpu.fail_next(FaultOp::ResizeBuffers, DXGI_ERROR_DRIVER_INTERNAL_ERROR);
        state.request_resize((900, 600));
        assert!(failed(&state.draw_frame(&mut gpu, &())));
        assert_eq!(state.health(), Health::DeviceLost);
        // The storm goes on while the device is lost: still no device call, no panic.
        for size in [(1600, 1000), (700, 450)] {
            state.request_resize(size);
            assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Skipped);
        }
        gpu.replace_device(&mut state);
        assert_eq!(gpu.swap_size, (700, 450));
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
        assert_eq!(state.size(), (700, 450));
    }

    #[test]
    fn a_failure_on_a_working_device_rebuilds_the_swap_chain_on_the_next_frame() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        gpu.fail_next(FaultOp::ResizeBuffers, DXGI_ERROR_INVALID_CALL);
        state.request_resize((900, 600));
        assert!(failed(&state.draw_frame(&mut gpu, &())));
        assert_eq!(state.health(), Health::NeedsSwapChain);
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
        assert_eq!(gpu.swap_size, (900, 600));
        let counts = state.stats();
        assert_eq!(
            (
                counts.swap_chain_recreated,
                counts.recovered,
                counts.device_lost
            ),
            (1, 1, 0)
        );
    }

    #[test]
    fn a_lost_code_on_a_live_device_recovers_without_the_platform() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        gpu.fail_next(FaultOp::Present, DXGI_ERROR_DEVICE_RESET);
        assert!(failed(&state.draw_frame(&mut gpu, &())));
        assert_eq!(state.health(), Health::DeviceLost);
        // The driver came back by itself: GetDeviceRemovedReason is fine again.
        gpu.removed = false;
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
        assert!(gpu.calls.contains(&"recreate_swap_chain"));
        assert_eq!(state.health(), Health::Ready);
    }

    #[test]
    fn a_failed_rebuild_on_the_new_device_is_retried() {
        let mut gpu = FakeGpu::new((1280, 800));
        let mut state = SwapChainState::new((1280, 800));
        gpu.fail_next(FaultOp::Present, DXGI_ERROR_DEVICE_REMOVED);
        assert!(failed(&state.draw_frame(&mut gpu, &())));
        // The platform replaced the device but the renderer could not rebuild on it.
        gpu.removed = false;
        gpu.back_buffer = false;
        state.recovery_failed();
        assert_eq!(state.stats().recovery_failed, 1);
        assert_eq!(state.draw_frame(&mut gpu, &()), FrameOutcome::Presented);
    }

    #[test]
    fn counters_are_also_process_wide() {
        let before = gpu_recovery_counters().resize_buffers;
        let mut gpu = FakeGpu::new((10, 10));
        let mut state = SwapChainState::new((10, 10));
        state.request_resize((20, 20));
        state.draw_frame(&mut gpu, &());
        assert!(gpu_recovery_counters().resize_buffers > before);
    }

    fn adapter(index: u32, name: &str, drives_primary: bool, software: bool) -> AdapterInfo {
        AdapterInfo {
            index,
            name: name.to_owned(),
            drives_primary,
            software,
        }
    }

    /// The owner's laptop with a "high performance" preference: DXGI lists the GTX 1050 first,
    /// but the panel is on the UHD 630.
    fn optimus() -> Vec<AdapterInfo> {
        vec![
            adapter(0, "NVIDIA GeForce GTX 1050", false, false),
            adapter(1, "Intel(R) UHD Graphics 630", true, false),
            adapter(2, "Microsoft Basic Render Driver", false, true),
        ]
    }

    #[test]
    fn the_adapter_driving_the_primary_monitor_wins() {
        assert_eq!(choose_adapter(&optimus(), None), Some(1));
    }

    #[test]
    fn a_forced_adapter_wins_by_index_or_name() {
        assert_eq!(choose_adapter(&optimus(), Some("0")), Some(0));
        assert_eq!(choose_adapter(&optimus(), Some("gtx")), Some(0));
        assert_eq!(choose_adapter(&optimus(), Some("basic render")), Some(2));
        // A name that matches nothing falls back to the monitor rule.
        assert_eq!(choose_adapter(&optimus(), Some("radeon")), Some(1));
        assert_eq!(choose_adapter(&optimus(), Some(" ")), Some(1));
    }

    #[test]
    fn without_a_primary_output_hardware_comes_first() {
        let adapters = [
            adapter(0, "Microsoft Basic Render Driver", false, true),
            adapter(3, "Remote GPU", false, false),
        ];
        assert_eq!(choose_adapter(&adapters, None), Some(1));
        assert_eq!(choose_adapter(&adapters[..1], None), Some(0));
        assert_eq!(choose_adapter(&[], None), None);
    }

    /// Only the chosen adapter gets a device: on the Optimus laptop the GTX 1050 (which a
    /// device would wake) and WARP are never tried.
    #[test]
    fn a_device_is_created_on_the_chosen_adapter_only() {
        let mut tried = Vec::new();
        let chosen = first_usable_adapter(&optimus(), None, |position| {
            tried.push(position);
            Some(position * 10)
        });
        assert_eq!(chosen, Some((1, 10)));
        assert_eq!(tried, [1]);
    }

    /// An adapter without a usable Direct3D 11 device is dropped and the rule runs again on the
    /// rest, which picks what the old "test every adapter first" loop picked.
    #[test]
    fn a_failing_adapter_falls_back_by_the_same_rule() {
        let mut tried = Vec::new();
        let chosen = first_usable_adapter(&optimus(), None, |position| {
            tried.push(position);
            (position != 1).then_some(())
        });
        assert_eq!(chosen, Some((0, ())));
        assert_eq!(tried, [1, 0]);

        // A forced adapter that fails falls back to the monitor rule.
        let mut tried = Vec::new();
        let chosen = first_usable_adapter(&optimus(), Some("gtx"), |position| {
            tried.push(position);
            (position != 0).then_some(())
        });
        assert_eq!(chosen, Some((1, ())));
        assert_eq!(tried, [0, 1]);

        // Nothing usable.
        let mut tried = Vec::new();
        let chosen: Option<(usize, ())> = first_usable_adapter(&optimus(), None, |position| {
            tried.push(position);
            None
        });
        assert_eq!(chosen, None);
        assert_eq!(tried, [1, 0, 2]);
        assert_eq!(first_usable_adapter(&[], None, |_| Some(())), None);
    }

    #[test]
    fn fault_plan_fires_on_the_nth_call_once() {
        let mut plan = FaultPlan::parse("present:887A0005:3, resize:0x887A0020:1").unwrap();
        assert_eq!(
            plan.check(FaultOp::ResizeBuffers),
            Some(DXGI_ERROR_DRIVER_INTERNAL_ERROR)
        );
        assert_eq!(plan.check(FaultOp::ResizeBuffers), None);
        assert_eq!(plan.check(FaultOp::Present), None);
        assert_eq!(plan.check(FaultOp::Present), None);
        assert_eq!(
            plan.check(FaultOp::Present),
            Some(DXGI_ERROR_DEVICE_REMOVED)
        );
        assert_eq!(plan.check(FaultOp::Present), None);
        assert!(simulated_device_removed());
        clear_simulated_removal();
        assert!(!simulated_device_removed());
    }

    #[test]
    fn fault_plan_rejects_bad_rules() {
        for text in [
            "",
            "draw:887A0005:1",
            "present:zz:1",
            "present:887A0005",
            "present:1:0",
        ] {
            assert_eq!(FaultPlan::parse(text), None, "{text}");
        }
    }
}
