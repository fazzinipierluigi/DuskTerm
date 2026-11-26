# AI harnesses

The `harness` module (off by default; turn it on under Settings, Plugins) finds AI coding
harnesses on `PATH`, shows their versions, runs their official install and update commands,
launches them in a tab and registers DuskTerm's MCP bridge (`duskterm mcp`) with them.

- "AI harnesses: Manage" (command palette) and the "AI harnesses" settings page list every
  harness with the version it reports, or "Not installed". Versions are read only when the list
  or the page opens, off the UI thread, each `<binary> --version` killed after 5 s.
- Enter on a harness lists its actions: Launch, Install or Update (one row per documented
  command for this system), Connect to DuskTerm. Something the official sources do not document
  is a row "…: not available" and does nothing.
- Install, Update and Connect show a card with the exact command line, Cancel highlighted
  first. Only "Run" starts it, in a new visible tab, with no shell added by DuskTerm beyond the
  one the docs name, and never with elevated rights added by DuskTerm.
- Connect also offers "Copy". When the `mcp-server` module is off the card says so and offers
  to turn it on (ticked). DuskTerm never edits a harness's own files.
- The profile selector lists a launch profile per harness found on `PATH` (group "AI
  harnesses"); finding them looks at files only. Launch runs the binary in the focused tab's
  folder.

## Verified catalog

Read on 2026-11-26 from the official docs or repository of each harness. The tests in
`crates/modules/harness/tests/catalog.rs` pin these values. `unknown` means the sources do not
document it, and DuskTerm shows "not available" for it.

| Harness | Binary | Version | Install | Update | Launch | MCP (connect) |
|---|---|---|---|---|---|---|
| Claude Code | `claude` | `claude --version` → `2.1.211 (Claude Code)` | Linux, macOS: `curl -fsSL https://claude.ai/install.sh \| bash`; macOS: `brew install --cask claude-code`; Windows: `irm https://claude.ai/install.ps1 \| iex` (PowerShell), `winget install Anthropic.ClaudeCode`; any: `npm install -g @anthropic-ai/claude-code@latest` | `claude update`; macOS: `brew upgrade claude-code`; Windows: `winget upgrade Anthropic.ClaudeCode`; npm: `npm install -g @anthropic-ai/claude-code@latest` | `claude` | `claude mcp add duskterm -- <duskterm> mcp` |
| Codex | `codex` | `codex --version` (clap `version`) → `codex-cli 0.143.0` | Linux, macOS: `curl -fsSL https://chatgpt.com/codex/install.sh \| sh`; macOS: `brew install --cask codex`; Windows: `powershell -ExecutionPolicy ByPass -c "irm https://chatgpt.com/codex/install.ps1 \| iex"`; any: `npm install -g @openai/codex` | `codex update`; Linux, macOS: the install script again ("Update Codex") | `codex` | `codex mcp add duskterm -- <duskterm> mcp` |
| OpenCode (V2) | `opencode` | `opencode --version` (output format not documented) | Linux, macOS: `curl -fsSL https://opencode.ai/v2/install \| bash`, `brew install anomalyco/tap/opencode-v2`, `npm install -g @opencode/cli`; Windows: unknown ("Windows package managers are not supported", standalone download only) | `opencode upgrade` | `opencode` | `opencode mcp add duskterm -- <duskterm> mcp` |
| Gemini CLI | `gemini` | `gemini --version` → the bare version | any: `npm install -g @google/gemini-cli`; Linux, macOS: `brew install gemini-cli` | `npm install -g @google/gemini-cli@latest` | `gemini` | `gemini mcp add duskterm <duskterm> mcp` (no `--`) |
| pi coding agent | `pi` | `pi --version` → the bare version | Linux, macOS: `curl -fsSL https://pi.dev/install.sh \| sh`; Windows: `powershell -c "irm https://pi.dev/install.ps1 \| iex"`; any: `npm install -g --ignore-scripts @earendil-works/pi-coding-agent` | `pi update` | `pi` | `pi mcp add duskterm -- <duskterm> mcp` |
| DeepSeek Harness | `dsh` | `dsh --version` (commander) → the bare version | unknown (the README runs `npx @deepseek-ai/dsh web`, the Web UI, without installing) | unknown | unknown (no terminal profile ships by default; `dsh tui` needs a `tui` profile created first) | unknown (MCP servers are Cordis YAML overlays, no command) |

`<duskterm>` is the running DuskTerm binary (`std::env::current_exe`). Each connect command
uses the harness's default scope: Claude Code's `local` scope and Gemini CLI's `project` scope
(both tied to the folder the tab runs in), Codex's `~/.codex/config.toml`, OpenCode's project
config and pi's user-level `~/.pi/agent/mcp.json`. The tab runs in the focused tab's folder.

An install line the docs give as a shell pipeline runs through the shell they name: `sh -c
'<line>'` on Linux and macOS, `powershell -Command '<line>'` for Claude Code's PowerShell line,
and Codex's and pi's own `powershell … -c "<line>"`. Bare commands (`npm`, `brew`, `winget`,
the harness's own `update`) run directly; on Windows their `PATHEXT` file (`npm.cmd`) is found
on `PATH`.

### Sources

- Claude Code: https://code.claude.com/docs/en/setup (install per OS, `claude --version` output,
  `claude update`, Homebrew, WinGet, npm), https://code.claude.com/docs/en/mcp (`claude mcp add
  [options] <name> -- <command> [args...]`).
- Codex: https://github.com/openai/codex (README: install script, PowerShell, npm, Homebrew),
  https://learn.chatgpt.com/docs/cli ("Update Codex"), https://learn.chatgpt.com/docs/extend/mcp?surface=cli
  (`codex mcp add <server-name> -- <stdio server-command>`),
  https://learn.chatgpt.com/codex/developer-commands?surface=cli (`codex update`),
  https://github.com/openai/codex/blob/main/codex-rs/cli/src/main.rs (`#[clap(version)]`, crate
  `codex-cli`).
- OpenCode: https://opencode.ai/docs/ (install), https://opencode.ai/docs/mcp-servers/
  (`opencode mcp add <name> -- <command>`), https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/content/cli/commands.mdx
  (`opencode upgrade`), https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/content/troubleshooting.mdx
  (`opencode --version`), https://github.com/anomalyco/opencode (README).
- Gemini CLI: https://github.com/google-gemini/gemini-cli (README: npm, Homebrew),
  https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/mcp-server.md (`gemini mcp
  add [options] <name> <commandOrUrl> [args...]`),
  https://github.com/google-gemini/gemini-cli/blob/main/docs/resources/faq.md (`gemini
  --version`, update with `npm install -g @google/gemini-cli@latest`).
- pi: https://github.com/earendil-works/pi (the former `badlogic/pi-mono`),
  https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/quickstart.md
  (install, `pi --version`), https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/cli.md
  (`pi update`, `-v, --version`), https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/mcp.md
  (`pi mcp add <name> -- <command>`).
- DeepSeek Harness: https://github.com/deepseek-ai/deepseek-harness (README),
  https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/cli/README.md (entry modes,
  `dsh --version`), https://github.com/deepseek-ai/deepseek-harness/blob/master/apps/cli/src/args.ts
  (`-V, --version`), https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/mcp-memory.md
  (MCP through Cordis overlays).

Aider is not in the list (owner, 2026-11-26).
