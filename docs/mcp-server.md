# MCP server

The `mcp-server` module lets MCP clients such as Claude Desktop, Cursor or Claude Code use
DuskTerm's terminal tools: list panes, read a pane's screen or scrollback, read the last command
output, run a command, open a tab from a profile, send keys. They are the AI module's tools,
with its rules: secrets are redacted, everything is written to `mcp-audit.log` in the data
directory, and the client gets terminal output inside an untrusted-output fence.

Turn it on under Settings, Plugins. Off, it has no thread and no socket.

## Connecting a client

The client starts `duskterm mcp`, which bridges its stdin and stdout to the running app. For
Claude Desktop (`claude_desktop_config.json`):

```json
{
  "mcpServers": {
    "duskterm": { "command": "duskterm", "args": ["mcp"] }
  }
}
```

DuskTerm must be running with the module on.

### AI harnesses

Each harness's own command, from its official docs (see `docs/harnesses.md`). With the
`harness` module on, "Connect to DuskTerm" on a harness shows its command with Copy and "Run in
a new tab", and offers to turn this module on. `<duskterm>` is the path of the DuskTerm binary.

| Harness | Command |
|---|---|
| Claude Code | `claude mcp add duskterm -- <duskterm> mcp` |
| Codex | `codex mcp add duskterm -- <duskterm> mcp` |
| OpenCode | `opencode mcp add duskterm -- <duskterm> mcp` |
| Gemini CLI | `gemini mcp add duskterm <duskterm> mcp` |
| pi | `pi mcp add duskterm -- <duskterm> mcp` |
| DeepSeek Harness | not available (MCP servers are Cordis YAML overlays; no command documented) |

## Safety

- The app listens on a unix socket in `$XDG_RUNTIME_DIR/duskterm/` (directory mode 0700,
  socket 0600): only the same user reaches it, and nothing listens on the network.
- Reading a pane asks once per client and pane, as sharing a pane with the chat.
- Every command asks, with the exact text and the pane, Deny first so a stray Enter refuses.
- A socket left by a crash is replaced at the next start.
