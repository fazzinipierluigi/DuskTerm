# ADR 0002: Terminal core and rendering

Status: **Proposed.** The custom grid and JetBrains Mono choices were made by the owner. Date: 2026-11-23.

## Context

The per-tab budget is 6 MB with a full 10,000 × 200 scrollback, about 3.15 bytes per cell. Stock
`alacritty_terminal` 0.26 uses a 24-byte cell.

## Measurements

Live heap for a full history, `measured`:

| Fixture | Custom grid | `alacritty_terminal` |
|---|---:|---:|
| Repetitive logs | 0.31 MiB | 48.50 MiB |
| Varied styled ASCII (budget fixture) | **2.77 MiB** | 48.50 MiB |
| Mixed Unicode | 3.04 MiB | 59.05 MiB |

Embedded JetBrains Mono Nerd Font Mono v3.5.1, four styles, `measured`:

| Strategy | Binary | Private RSS added | First glyph |
|---|---:|---:|---:|
| Raw | 11.94 MB | 0.11 MiB | 0.08 ms |
| `zstd -19` | 6.94 MB | 22.23 MiB | 60.05 ms when loading all styles |

Nerd icons occupy one cell. Emoji fallback works. `swash` shapes all tested ligatures, while
`cosmic-text` buffers lose `->` and `!=` at word breaks. CJK fallback is `unverified`.

## Decision

- Use `vte` for parsing and our own grid in `dt-term`.
- Store scrollback as LZ4-compressed blocks of UTF-8 text and style runs, in RAM only.
- Embed the four font styles **uncompressed**, so unused pages stay out of RAM.
- Shape whole terminal runs and do not rely on `cosmic-text` word buffers for ligatures.
- Coalesce PTY wakeups per painted frame.
- Take rendering and performance ideas from kitty, but never copy or translate its GPL code.

## Consequences

- Scrollback fits the budget on the tested fixtures, with heap measured rather than RSS.
- Grid semantics, reflow, selection, search and VT compatibility become our test burden.
- `vttest` and `esctest` have not run against the spike.
- **History is capped in rows.** Narrowing a full history evicts the oldest rows, and widening cannot
  restore them. With room in history, resize keeps every line. The owner must confirm this behavior.
- **The spike's reflow is not product-ready.** A review measured 86-113 ms and a transient 156 MiB of heap
  to resize a full 10k × 200 history. Phase 1 needs streaming or lazy reflow, with peak memory measured.
- **The spike does not preserve the cursor through reflow.** Phase 1 must track it.
- The fonts use about 10.3 MB of the 30 MB binary budget and must ship with `OFL.txt`.

Data: `results/scrollback.json`, `results/font.json`.
