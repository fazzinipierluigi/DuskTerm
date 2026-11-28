//! Swap chain recovery of the vendored GPUI `DirectX` renderer (patch 23). The module is
//! free of Windows types, so its tests run here on every platform; GPUI itself is outside the
//! workspace and its tests cannot be built.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[allow(dead_code, unreachable_pub)]
#[path = "../../../vendor/gpui/src/platform/gpu_recovery.rs"]
mod gpu_recovery;
