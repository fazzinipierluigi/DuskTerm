# GUI candidates: maintenance and license

Checked on 2026-11-23 from GitHub and crates.io.

| Candidate | Crate version | Crate license | Last repository push | Latest crate update | Notes |
|---|---|---|---|---|---|
| GPUI | `gpui` 0.2.2 | Apache-2.0 | 2026-11-23 | 2026-10-30 | Lives in the Zed monorepo. The repository has mixed licenses, so only Apache-2.0 crates may be used |
| gpui-component | `gpui-component` 0.11.0 | Apache-2.0 | 2026-11-23 | 2026-11-23 | Repository is now `longbridge/gpui-kit` |
| iced | `iced` 0.14.0 | MIT | 2026-11-19 | 2025-12-07 | Last crates.io release is almost one year old, while the repository remains active |

Both are compatible with distributing DuskTerm under MIT. Any selected dependency tree must still pass `cargo-deny`, because Zed contains GPL and AGPL crates that must never enter DuskTerm.
