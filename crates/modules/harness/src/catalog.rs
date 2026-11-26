//! The harness catalog, verified against each harness's official docs or repository on
//! 2026-11-26. Every command here is copied from those sources; `docs/harnesses.md` lists the
//! page each one comes from. Something the sources do not document has no command: an empty
//! list or `None`, which the app shows as "not available".
//!
//! An install line that the docs give as a shell pipeline (`curl … | bash`, `irm … | iex`) runs
//! through the shell the docs name: `sh -c` on Linux and macOS, `powershell` on Windows, with
//! the documented text unchanged as its one argument.

use crate::{Connect, Harness, InstallCmd, OsFamily};
use std::path::Path;

/// One harness: its binary, how to read its version, install, update and launch it, and the
/// page its facts come from.
#[derive(Debug)]
pub struct Entry {
    pub harness: Harness,
    /// The command its docs run.
    pub binary: &'static str,
    /// Arguments that print the version.
    pub version_args: &'static [&'static str],
    /// Install commands, in the docs' order of preference; empty when none is documented.
    pub install: &'static [InstallCmd],
    /// Update commands; empty when none is documented.
    pub update: &'static [InstallCmd],
    /// Arguments after the binary that start the interactive terminal app, or `None` when the
    /// docs name no terminal app shipped by default.
    pub launch: Option<&'static [&'static str]>,
    /// How its docs add a stdio MCP server, given the server's command.
    pub mcp: McpHook,
    /// The main official page or repository the entry was verified against.
    pub source_url: &'static str,
}

/// The documented way to register a stdio MCP server.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum McpHook {
    /// `<binary> mcp add <name> -- <command> [args...]`.
    AddDashDash,
    /// `<binary> mcp add <name> <command> [args...]` (Gemini CLI: no `--`).
    AddPlain,
    /// No documented command.
    Unknown,
}

const fn cmd(os: OsFamily, argv: &'static [&'static str]) -> InstallCmd {
    InstallCmd { os, argv }
}

const CLAUDE_NPM: &[&str] = &["npm", "install", "-g", "@anthropic-ai/claude-code@latest"];
const CODEX_SCRIPT: &[&str] = &[
    "sh",
    "-c",
    "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
];

static CATALOG: [Entry; 6] = [
    Entry {
        harness: Harness::ClaudeCode,
        binary: "claude",
        version_args: &["--version"],
        install: &[
            cmd(
                OsFamily::Unix,
                &["sh", "-c", "curl -fsSL https://claude.ai/install.sh | bash"],
            ),
            cmd(
                OsFamily::MacOs,
                &["brew", "install", "--cask", "claude-code"],
            ),
            cmd(
                OsFamily::Windows,
                &[
                    "powershell",
                    "-Command",
                    "irm https://claude.ai/install.ps1 | iex",
                ],
            ),
            cmd(
                OsFamily::Windows,
                &["winget", "install", "Anthropic.ClaudeCode"],
            ),
            cmd(OsFamily::Any, CLAUDE_NPM),
        ],
        update: &[
            cmd(OsFamily::Any, &["claude", "update"]),
            cmd(OsFamily::MacOs, &["brew", "upgrade", "claude-code"]),
            cmd(
                OsFamily::Windows,
                &["winget", "upgrade", "Anthropic.ClaudeCode"],
            ),
            cmd(OsFamily::Any, CLAUDE_NPM),
        ],
        launch: Some(&[]),
        mcp: McpHook::AddDashDash,
        source_url: "https://code.claude.com/docs/en/setup",
    },
    Entry {
        harness: Harness::Codex,
        binary: "codex",
        version_args: &["--version"],
        install: &[
            cmd(OsFamily::Unix, CODEX_SCRIPT),
            cmd(OsFamily::MacOs, &["brew", "install", "--cask", "codex"]),
            cmd(
                OsFamily::Windows,
                &[
                    "powershell",
                    "-ExecutionPolicy",
                    "ByPass",
                    "-c",
                    "irm https://chatgpt.com/codex/install.ps1 | iex",
                ],
            ),
            cmd(OsFamily::Any, &["npm", "install", "-g", "@openai/codex"]),
        ],
        update: &[
            cmd(OsFamily::Any, &["codex", "update"]),
            cmd(OsFamily::Unix, CODEX_SCRIPT),
        ],
        launch: Some(&[]),
        mcp: McpHook::AddDashDash,
        source_url: "https://github.com/openai/codex",
    },
    Entry {
        harness: Harness::OpenCode,
        binary: "opencode",
        version_args: &["--version"],
        install: &[
            cmd(
                OsFamily::Unix,
                &[
                    "sh",
                    "-c",
                    "curl -fsSL https://opencode.ai/v2/install | bash",
                ],
            ),
            cmd(
                OsFamily::Unix,
                &["brew", "install", "anomalyco/tap/opencode-v2"],
            ),
            cmd(OsFamily::Unix, &["npm", "install", "-g", "@opencode/cli"]),
        ],
        update: &[cmd(OsFamily::Any, &["opencode", "upgrade"])],
        launch: Some(&[]),
        mcp: McpHook::AddDashDash,
        source_url: "https://opencode.ai/docs/",
    },
    Entry {
        harness: Harness::Gemini,
        binary: "gemini",
        version_args: &["--version"],
        install: &[
            cmd(
                OsFamily::Any,
                &["npm", "install", "-g", "@google/gemini-cli"],
            ),
            cmd(OsFamily::Unix, &["brew", "install", "gemini-cli"]),
        ],
        update: &[cmd(
            OsFamily::Any,
            &["npm", "install", "-g", "@google/gemini-cli@latest"],
        )],
        launch: Some(&[]),
        mcp: McpHook::AddPlain,
        source_url: "https://github.com/google-gemini/gemini-cli",
    },
    Entry {
        harness: Harness::Pi,
        binary: "pi",
        version_args: &["--version"],
        install: &[
            cmd(
                OsFamily::Unix,
                &["sh", "-c", "curl -fsSL https://pi.dev/install.sh | sh"],
            ),
            cmd(
                OsFamily::Windows,
                &["powershell", "-c", "irm https://pi.dev/install.ps1 | iex"],
            ),
            cmd(
                OsFamily::Any,
                &[
                    "npm",
                    "install",
                    "-g",
                    "--ignore-scripts",
                    "@earendil-works/pi-coding-agent",
                ],
            ),
        ],
        update: &[cmd(OsFamily::Any, &["pi", "update"])],
        launch: Some(&[]),
        mcp: McpHook::AddDashDash,
        source_url: "https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/quickstart.md",
    },
    // Developer preview: the README runs `npx @deepseek-ai/dsh web` (the Web UI) and documents
    // no install, no update, no terminal profile shipped by default (`tui` must be created) and
    // MCP servers only as Cordis YAML overlays.
    Entry {
        harness: Harness::DeepSeek,
        binary: "dsh",
        version_args: &["--version"],
        install: &[],
        update: &[],
        launch: None,
        mcp: McpHook::Unknown,
        source_url: "https://github.com/deepseek-ai/deepseek-harness",
    },
];

/// Every harness, in [`crate::ALL`] order.
#[must_use]
pub fn catalog() -> &'static [Entry] {
    &CATALOG
}

/// The entry of `harness`.
#[must_use]
pub fn entry(harness: Harness) -> &'static Entry {
    // `CATALOG` follows `ALL`, which the tests pin.
    &CATALOG[harness as usize]
}

/// The command that registers `duskterm mcp` as the stdio MCP server `duskterm` of `harness`.
#[must_use]
pub fn connect(harness: Harness, duskterm: &Path) -> Connect {
    let entry = entry(harness);
    let duskterm = duskterm.to_string_lossy().into_owned();
    let mut argv = vec![
        entry.binary.to_owned(),
        "mcp".to_owned(),
        "add".to_owned(),
        "duskterm".to_owned(),
    ];
    match entry.mcp {
        McpHook::AddDashDash => argv.push("--".to_owned()),
        McpHook::AddPlain => {}
        McpHook::Unknown => return Connect::Unsupported,
    }
    argv.push(duskterm);
    argv.push("mcp".to_owned());
    Connect::Command(argv)
}
