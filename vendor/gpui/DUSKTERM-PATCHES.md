# DuskTerm patches to GPUI 0.2.2

GPUI is Apache-2.0. Reapply these changes when upgrading it.

1. **Zero-copy embedded fonts:** `add_fonts` keeps `Cow::Borrowed` data in the binary.
2. **Public `GlyphId`:** lets DuskTerm paint glyphs from its own shaper, which forms all ligatures.
3. **On-demand Wayland frames:** the frame loop goes idle when nothing changed and restarts on invalidation.
4. **`set_vulkan_driver_files`:** limits the Vulkan loader to the installed GPU's drivers.
5. **Keychain label:** Linux keychain items are labeled `DuskTerm` instead of Zed's `zed-github-account`.
6. **`read_secret_by_attributes`:** reads another program's keychain entry by attributes (Linux only), reusing the D-Bus code of `read_credentials`. The Tabby import uses it instead of calling `oo7` itself, which saved 1.3 MB.

The `examples` directory was removed from the vendored copy.
