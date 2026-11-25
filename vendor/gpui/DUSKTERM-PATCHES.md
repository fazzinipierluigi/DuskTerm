# DuskTerm patches to GPUI 0.2.2

GPUI is Apache-2.0. Reapply these changes when upgrading it.

1. **Zero-copy embedded fonts:** `add_fonts` keeps `Cow::Borrowed` data in the binary.
2. **Public `GlyphId`:** lets DuskTerm paint glyphs from its own shaper, which forms all ligatures.
3. **On-demand Wayland frames:** the frame loop goes idle when nothing changed and restarts on invalidation.
4. **`set_vulkan_driver_files`:** limits the Vulkan loader to the installed GPU's drivers.
5. **Keychain label:** Linux keychain items are labeled `DuskTerm` instead of Zed's `zed-github-account`.
6. **`read_secret_by_attributes`:** reads another program's keychain entry by attributes, reusing the code of `read_credentials`. Linux: any attributes, verified. macOS (generic password) and Windows (generic credential `service/account`): keytar's layout, **not compiled or tested on those systems yet**. The Tabby import uses it instead of calling `oo7` itself, which saved 1.3 MB.

7. **Quiet window teardown:** platform window callbacks in `window.rs` ignore a window that is already gone (`.ok()` instead of `.log_err()`), so closing the app no longer logs `window not found`.
8. **`f32` literals in `taffy.rs`:** `0.0_f32` and `1.0_f32` in `to_grid_repeat`, for the `float_literal_f32_fallback` future-incompatibility warning.
9. **X11 window handle:** `X11Window::window_handle` returns the XCB window id instead of `unimplemented!()`, which panicked. DuskTerm's docking reads it to move, map and unmap its window. `display_handle` is still unimplemented and must not be called.

The `examples` directory was removed from the vendored copy.
