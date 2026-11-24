# Autonomous decisions

Choices made without the owner during overnight work, for review. Newest phases are appended.

Format: decision, reason, alternative, cost to reverse.

## Boundaries kept

- No GitHub repository, remote, push, tag, release or site deployment.
- No use of the owner's credentials, real Tabby configuration, vault, Gist or AI keys.
- No system package changes. Tools stay in `.tools/` or containers.
- No code copied from kitty or iTerm2.

## Performance pass (Phase 1)

| Decision | Reason | Alternative | Cost to reverse |
|---|---|---|---|
| Vendor GPUI 0.2.2 in `vendor/gpui` with four documented patches | Startup, idle wakeups, font memory and ligatures could not be fixed through its public API | Wait for upstream | Medium: patches must be reapplied on upgrade |
| Load only Vulkan drivers matching the installed GPU, unless the user set `VK_DRIVER_FILES` | Unused drivers cost about 130 ms at startup | Accept the slower start | Low |
| Use `unsafe` once, inside vendored GPUI, to set that variable before threads start | The loader reads only the environment. DuskTerm crates keep `forbid(unsafe_code)` | Re-exec the process | Low |
| Shape grid text with `swash` and paint glyphs directly | GPUI's shaping breaks `->` and `!=` | Accept missing ligatures | Low |
