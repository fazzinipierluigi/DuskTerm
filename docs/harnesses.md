# AI harnesses

The `harness` module (off by default; turn it on under Settings, Plugins) finds AI coding
harnesses on `PATH`, shows their versions, runs their official install and update commands,
launches them in a tab and registers DuskTerm's MCP bridge (`duskterm mcp`) with them. With
their hooks set up it shows their notices, tokens and cost, and it can launch them with
acceleration (see the sections below).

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

## Hooks, usage and notices

"Send events to DuskTerm" on a harness shows the hook configuration to add to the harness's own
settings file, with Copy. DuskTerm never writes it there. Each hook runs
`duskterm harness-event --harness <id>`, which reads the payload (stdin, or the last argument for
Codex) and passes it to the running app over the MCP server's private socket (Linux, macOS) or
its named pipe `\\.\pipe\duskterm-mcp-<USERNAME>` (Windows), then exits; it prints nothing on
stdout. The `mcp-server` module must be on (the card offers to turn it on).

The payload names its pane through `DUSKTERM_PANE`, which DuskTerm exports to its panes'
processes while the `harness` module is on (nothing is exported while it is off). A payload
without a pane (Gemini CLI runs hooks with a cleaned environment) goes to the focused pane.

| Harness | Hook set-up (snippet) | Payloads read | DuskTerm events |
|---|---|---|---|
| Claude Code | `~/.claude/settings.json`: `statusLine` command and `Notification`, `SessionStart`, `SessionEnd` command hooks | status line JSON: `model.display_name`, `cost.total_cost_usd`, `context_window.total_input_tokens`, `context_window.total_output_tokens`; hook input `hook_event_name`, `message`, `title`, `notification_type` | Usage; Notify (+ NeedsInput for `permission_prompt`, `idle_prompt`); SessionStart; SessionEnd |
| Codex | `~/.codex/config.toml`: `notify = ["<duskterm>", "harness-event", "--harness", "codex"]` | one JSON argument: `type` (`agent-turn-complete`), `last-assistant-message` | Notify ("Turn complete" without a message) |
| OpenCode | `~/.config/opencode/plugins/duskterm/index.ts`: a server plugin (`Plugin.define`, `ctx.event.subscribe`) that passes each event to `duskterm harness-event --harness opencode` on stdin with Node's `child_process` | V2 events: `session.usage.updated` (`data.tokens.input`, `data.tokens.output`, `data.cost`), `session.created`, `session.deleted`, `session.idle`, `permission.asked` (`data.message`) | Usage; SessionStart; SessionEnd; Notify ("Session idle"); Notify + NeedsInput |
| Gemini CLI | `~/.gemini/settings.json`: `Notification`, `SessionStart`, `SessionEnd` command hooks | base input `hook_event_name`; `Notification` `message`, `notification_type` (`ToolPermission`) | Notify (+ NeedsInput); SessionStart; SessionEnd |
| pi | unknown: pi's extensions are TypeScript modules inside pi, no command hook with a JSON payload is documented | — | not available |
| DeepSeek Harness | unknown: no hook or notify payload documented | — | not available |

Claude Code's token figures are the tokens in the context window from the latest response (its
docs: "Token counts currently in the context window"), not a running total; the cost is the
session's estimated cost, which its docs say may differ from the bill. Claude Code shows the
status line command's output as its status line, so with DuskTerm's command alone that line is
empty. OpenCode's `session.usage.updated` carries the session's usage. Gemini CLI's
`AfterModel` hook gives only a total per streamed chunk, so Gemini usage is not read.

Payloads are untrusted: larger than 1 MiB is refused, unknown events give nothing, texts lose
control characters and are cut at 200 characters. A notice shows in the pane's corner for 6 s,
and as a desktop notification while the window is not focused. "AI harnesses: Session events"
lists the run's events and notices, newest first (at most 200).

### Terminal notifications

Independently of hooks, OSC 9 (`ESC ] 9 ; <text> BEL`, iTerm2's form) and OSC 777
(`ESC ] 777 ; notify ; <title> ; <body> ST`, urxvt's form) from any program show the same pane
notice and desktop notification; Codex's `tui.notification_method = "osc9"` uses the first.
ConEmu's numeric OSC 9 commands (`9;4` progress and the others) are not notifications.

## Stats bar items

With the `stats` module on, the bar editor offers: "Harness tokens" (input plus output of the
focused pane's harness session), "Harness cost" (USD as the harness reports it), "Harness session
time" (since its session started, stopped at its end), "Process CPU" (the focused pane's
process tree, in percent of one core), "Process memory" (resident memory of that tree) and
"Process network". Harness items without data show "Not available". Process items read
`/proc/<pid>/stat` and `/proc/<pid>/status` on Linux and `GetProcessTimes` and
`K32GetProcessMemoryInfo` over a Toolhelp32 snapshot on Windows, only while one is shown; an SSH
pane has no local process, so they show "Not available" there. Neither Linux nor Windows has an
unprivileged per-process network counter (Linux needs eBPF or `CAP_NET_ADMIN` netlink accounting,
Windows ETW or `GetPerTcpConnectionEStats` as administrator), so "Process network" is always "Not
available".

## Acceleration

Opt in per launch profile: Enter on a harness, then "Acceleration". Every setting is off by
default; the profile selector shows "Acceleration: …" on a profile that has one on. The first
launch after a change shows a card with exactly what it adds (wrapper command, variables,
notes), Cancel highlighted; Run saves the confirmation in
`[module_settings.harness.accel.<id>]`.

| Setting | Linux | Windows |
|---|---|---|
| CPU priority: Above normal / High | `nice -n -2` / `nice -n -5` before the harness. A negative niceness needs `CAP_SYS_NICE`: without it `nice` prints its refusal and the harness runs at normal priority. DuskTerm never adds `sudo` | `SetPriorityClass` `ABOVE_NORMAL_PRIORITY_CLASS` / `HIGH_PRIORITY_CLASS` while the harness is still suspended |
| IO priority | `ionice -c2 -n0` (best effort, highest level, allowed unprivileged) | not available (needs administrator rights) |
| Memory limit (2048, 4096 or 8192 MiB) | `systemd-run --user --scope -p MemoryMax=<n>M --quiet` first, only with `systemd-run` on `PATH` and a user session bus; otherwise a note says it is not available | a Job Object with `JOB_OBJECT_LIMIT_JOB_MEMORY`: the harness starts suspended (`CREATE_SUSPENDED`), is assigned to the job and only then resumed, so the limit holds from its first instruction and every child it starts is in the job |
| Cache folders | `NODE_COMPILE_CACHE`, `npm_config_cache`, `PIP_CACHE_DIR` under `~/.cache/duskterm/harness/`, and `TMPDIR` under `$XDG_RUNTIME_DIR/duskterm-harness-tmp` (RAM-backed, mode 0700) when it exists | the same three under `%LOCALAPPDATA%\duskterm\cache\harness\`; no RAM-backed folder, so `TEMP` stays |

macOS uses `nice` as Linux; it has no `ionice` or `systemd-run`, so those are notes. DuskTerm's
own fast rendering is the rest of "acceleration" and is measured in the phase's optimization
round.

### Sources for hooks, payloads and acceleration (read 2026-11-26)

- Claude Code hooks: https://code.claude.com/docs/en/hooks (common input fields, "SessionStart
  input", "Notification input", "SessionEnd input", the `hooks` settings format, hooks inherit
  the parent environment).
- Claude Code status line: https://code.claude.com/docs/en/statusline (`statusLine` setting,
  "Available data", "Full JSON schema", "Context window fields").
- Codex `notify`: https://learn.chatgpt.com/docs/config-file/config-advanced (`notify = [...]`,
  "The script receives a single JSON argument", fields `type`, `thread-id`, `turn-id`, `cwd`,
  `input-messages`, `last-assistant-message`; `tui.notification_method` `osc9`).
- OpenCode plugins: https://opencode.ai/docs/plugins/ (plugin folders),
  https://opencode.ai/docs/build/plugins/server/ (`Plugin.define`, `setup(ctx)`,
  `ctx.event.subscribe`), https://opencode.ai/docs/openapi.json (`V2Event` schemas
  `session.usage.updated`, `session.idle`, `session.created`, `permission.asked`,
  `TokenUsage.Info`).
- Gemini CLI hooks: https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/index.md
  (settings format, matchers, cleaned environment),
  https://github.com/google-gemini/gemini-cli/blob/main/docs/hooks/reference.md (base input,
  `SessionStart`, `SessionEnd`, `Notification`, `AfterModel` `usageMetadata`).
- pi: https://github.com/earendil-works/pi/tree/main/packages/coding-agent/docs (extensions,
  JSON and RPC modes; no command hook).
- Process limits: `nice(1)`, `ionice(1)`, `systemd-run(1)` (`--user`, `--scope`, `-p`),
  `systemd.resource-control(5)` (`MemoryMax=`); Microsoft Learn `SetPriorityClass`,
  `SetInformationJobObject` with `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`,
  `AssignProcessToJobObject`; Node's `NODE_COMPILE_CACHE`, npm's `cache` config
  (`npm_config_cache`), pip's `PIP_CACHE_DIR`.

Aider is not in the list (owner, 2026-11-26).
