use anyhow::{Context, Result};
use util::ResultExt;
use crate::platform::gpu_recovery::{AdapterInfo, first_usable_adapter};
use crate::platform::startup_mark;
use windows::Win32::{
    Foundation::{HMODULE, POINT},
    Graphics::{
        Dxgi::DXGI_ADAPTER_FLAG_SOFTWARE,
        Gdi::{HMONITOR, MONITOR_DEFAULTTOPRIMARY, MonitorFromPoint},
        Direct3D::{
            D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
        },
        Direct3D11::{
            D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_DEBUG,
            D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS, D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS,
            D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
        },
        Dxgi::{
            CreateDXGIFactory2, DXGI_CREATE_FACTORY_DEBUG, DXGI_CREATE_FACTORY_FLAGS,
            IDXGIAdapter1, IDXGIFactory6,
        },
    },
};


pub(crate) fn try_to_recover_from_device_lost<T>(
    mut f: impl FnMut() -> Result<T>,
    on_success: impl FnOnce(T),
    on_error: impl FnOnce(),
) {
    let result = (0..5).find_map(|i| {
        if i > 0 {
            // Add a small delay before retrying
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        f().log_err()
    });

    if let Some(result) = result {
        on_success(result);
    } else {
        on_error();
    }
}

#[derive(Clone)]
pub(crate) struct DirectXDevices {
    pub(crate) adapter: IDXGIAdapter1,
    pub(crate) dxgi_factory: IDXGIFactory6,
    pub(crate) device: ID3D11Device,
    pub(crate) device_context: ID3D11DeviceContext,
}

impl DirectXDevices {
    /// DuskTerm patch 25: the device is created once, on the chosen adapter only (see
    /// [`get_adapter`]), and each step sends a startup mark.
    pub(crate) fn new() -> Result<Self> {
        let debug_layer_available = check_debug_layer_available();
        let dxgi_factory =
            get_dxgi_factory(debug_layer_available).context("Creating DXGI factory")?;
        startup_mark("dxgi_factory");
        let (adapter, (device, device_context, feature_level)) =
            get_adapter(&dxgi_factory, debug_layer_available).context("Getting DXGI adapter")?;
        startup_mark("d3d_device");
        match feature_level {
            D3D_FEATURE_LEVEL_11_1 => {
                log::info!("Created device with Direct3D 11.1 feature level.")
            }
            D3D_FEATURE_LEVEL_11_0 => {
                log::info!("Created device with Direct3D 11.0 feature level.")
            }
            D3D_FEATURE_LEVEL_10_1 => {
                log::info!("Created device with Direct3D 10.1 feature level.")
            }
            level => log::info!("Created device with feature level {level:?}."),
        }

        Ok(Self {
            adapter,
            dxgi_factory,
            device,
            device_context,
        })
    }
}

#[inline]
fn check_debug_layer_available() -> bool {
    #[cfg(debug_assertions)]
    {
        use windows::Win32::Graphics::Dxgi::{DXGIGetDebugInterface1, IDXGIInfoQueue};

        unsafe { DXGIGetDebugInterface1::<IDXGIInfoQueue>(0) }
            .log_err()
            .is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

#[inline]
fn get_dxgi_factory(debug_layer_available: bool) -> Result<IDXGIFactory6> {
    let factory_flag = if debug_layer_available {
        DXGI_CREATE_FACTORY_DEBUG
    } else {
        #[cfg(debug_assertions)]
        log::warn!(
            "Failed to get DXGI debug interface. DirectX debugging features will be disabled."
        );
        DXGI_CREATE_FACTORY_FLAGS::default()
    };
    unsafe { Ok(CreateDXGIFactory2(factory_flag)?) }
}

/// DuskTerm patch 23: picks the adapter with [`choose_adapter`] instead of the first one DXGI
/// lists. Since Windows 10 1803 that order follows the per-app GPU preference, so on a hybrid
/// laptop set to "high performance" it is the discrete GPU, which has no outputs: every frame was
/// copied across adapters to the integrated GPU that drives the panel. `DUSKTERM_GPU` (an index
/// or part of a name) still forces one.
///
/// DuskTerm patch 25: the adapters are listed from their descriptions and outputs only, and the
/// device is created on the chosen one ([`first_usable_adapter`]). Patch 23 created a test device
/// on every adapter and then the real one again: on an Optimus laptop that powered up the
/// discrete GPU and loaded its driver at every start, and it also made a device on WARP.
/// Assumption, not yet measured: DXGI answers the descriptions and outputs without loading the
/// adapter's driver. The laptop's `adapters_enumerated` minus `dxgi_factory` startup marks is
/// the proof to come; a large delta there means enumeration still wakes the discrete GPU.
///
/// [`choose_adapter`]: crate::platform::gpu_recovery::choose_adapter
#[inline]
fn get_adapter(
    dxgi_factory: &IDXGIFactory6,
    debug_layer_available: bool,
) -> Result<(IDXGIAdapter1, Device)> {
    let primary = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut adapters = Vec::new();
    let mut infos = Vec::new();
    // EnumAdapters1 ends the list with DXGI_ERROR_NOT_FOUND.
    for index in 0.. {
        let Ok(adapter) = (unsafe { dxgi_factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        let name = String::from_utf16_lossy(&desc.Description)
            .trim_matches(char::from(0))
            .to_string();
        let software = (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0;
        let drives_primary = adapter_drives_monitor(&adapter, primary);
        log::info!(
            "GPU {index}: {name}{}{}",
            if drives_primary { ", primary monitor" } else { "" },
            if software { ", software" } else { "" }
        );
        infos.push(AdapterInfo {
            index,
            name,
            drives_primary,
            software,
        });
        adapters.push(adapter);
    }
    startup_mark("adapters_enumerated");
    let forced = std::env::var("DUSKTERM_GPU").ok();
    let (chosen, device) = first_usable_adapter(&infos, forced.as_deref(), |position| {
        get_device(&adapters[position], debug_layer_available)
            .map_err(|error| {
                log::info!(
                    "GPU {}: {}: no usable Direct3D 11 ({error:#})",
                    infos[position].index,
                    infos[position].name
                );
            })
            .ok()
    })
    .context("No GPU adapter supports Direct3D 11")?;
    log::info!("Using GPU: {}", infos[chosen].name);
    Ok((adapters.swap_remove(chosen), device))
}

/// One of the adapter's outputs is `monitor`.
fn adapter_drives_monitor(adapter: &IDXGIAdapter1, monitor: HMONITOR) -> bool {
    (0..)
        .map_while(|index| unsafe { adapter.EnumOutputs(index) }.ok())
        .any(|output| unsafe { output.GetDesc() }.is_ok_and(|desc| desc.Monitor == monitor))
}
/// A Direct3D 11 device, its immediate context and its feature level.
type Device = (ID3D11Device, ID3D11DeviceContext, D3D_FEATURE_LEVEL);

#[inline]
fn get_device(adapter: &IDXGIAdapter1, debug_layer_available: bool) -> Result<Device> {
    let mut device: Option<ID3D11Device> = None;
    let mut context: Option<ID3D11DeviceContext> = None;
    let mut feature_level = D3D_FEATURE_LEVEL::default();
    let device_flags = if debug_layer_available {
        D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_DEBUG
    } else {
        D3D11_CREATE_DEVICE_BGRA_SUPPORT
    };
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            device_flags,
            // 4x MSAA is required for Direct3D Feature Level 10.1 or better
            Some(&[
                D3D_FEATURE_LEVEL_11_1,
                D3D_FEATURE_LEVEL_11_0,
                D3D_FEATURE_LEVEL_10_1,
            ]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            Some(&mut feature_level),
            Some(&mut context),
        )?;
    }
    let device = device.context("Direct3D returned no device")?;
    let mut data = D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS::default();
    unsafe {
        device
            .CheckFeatureSupport(
                D3D11_FEATURE_D3D10_X_HARDWARE_OPTIONS,
                &mut data as *mut _ as _,
                std::mem::size_of::<D3D11_FEATURE_DATA_D3D10_X_HARDWARE_OPTIONS>() as u32,
            )
            .context("Checking GPU device feature support")?;
    }
    if data
        .ComputeShaders_Plus_RawAndStructuredBuffers_Via_Shader_4_x
        .as_bool()
    {
        let context = context.context("Direct3D returned no device context")?;
        Ok((device, context, feature_level))
    } else {
        Err(anyhow::anyhow!(
            "Required feature StructuredBuffer is not supported by GPU/driver"
        ))
    }
}
