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
10. **Cross-compiled Windows build:** `build.rs` runs its Windows steps for a Windows *target* on any host (it was gated on the host being Windows), and `embed-resource` is a plain build-dependency, because Cargo matches build-dependency `cfg`s against the host. With `GPUI_SHADER_COMPILER=vkd3d-compiler` the HLSL shaders compile to DXBC (`vs_4_1`/`ps_4_1`) with vkd3d-shader instead of `fxc.exe`, run from the shader directory so `#include` resolves. Without the variable, `fxc.exe` is used as before.
11. **`keytar_entry` on Windows:** the helper patch 6 calls was only defined for macOS; the Windows platform has its own copy now. First compiled for Windows on 2026-11-25; still not run there.
12. **Resource script with an absolute manifest path:** `build.rs` writes a copy of `gpui.rc` to `OUT_DIR` that names the manifest by absolute path (forward slashes) and compiles that copy. llvm-rc, used by cargo-xwin for `x86_64-pc-windows-msvc` from Linux, resolved the relative path from `OUT_DIR` and failed with "file not found : resources/windows/gpui.manifest.xml". rc.exe and windres accept the same script.
13. **`Window::is_minimized`:** `PlatformWindow::is_minimized` (default `false`) with overrides on X11 (`_NET_WM_STATE_HIDDEN`, the `hidden` state GPUI already tracked) and Windows (`IsIconic`). Wayland reports `false`, as xdg-shell does not tell a client it is minimized. The stats bar skips its samples while the window is minimized.
14. **Monochrome fallback before color emoji (Linux):** `CosmicTextSystem::new` builds its `FontSystem` with `DuskFallback`, cosmic-text's platform fallback with its own common list: monochrome sans, mono and symbol families first (with the real family name "Noto Sans Symbols 2", which cosmic-text spells "Noto Sans Symbols2", plus "Adwaita Mono", "Liberation Mono" and "Symbola"), "Noto Color Emoji" last. Text symbols such as U+2714 used to fall through to the color emoji font and lose the text color. Adds the `unicode-script` dependency (already in the tree through cosmic-text) for the trait signature.
15. **Truncation cache:** `TextLayout` keeps the width it truncated to and measures again when it changes. Taffy first measures with no definite width, and the untruncated layout was reused at the final width, so a `text_ellipsis` text was clipped (a tab title "gigi@Phoenix:~/…" showed half a "~") instead of ending in "…".
