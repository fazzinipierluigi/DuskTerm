//! The verified harness catalog: detection on `PATH`, version parsing, no guessed commands and
//! the exact "connect to `DuskTerm`" commands.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::too_many_lines
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use dt_mod_harness::{
    ALL, Connect, Harness, NOT_AVAILABLE, Offer, OsFamily, catalog, connect, detect, entry,
    find_program, install_offer, launch_args, parse_version, update_offer,
};

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-harness-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn touch(path: &Path, executable: bool) {
    std::fs::write(path, "#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = if executable { 0o755 } else { 0o644 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = executable;
}

#[test]
fn detects_on_path() {
    let first = temp_dir("first");
    let second = temp_dir("second");
    touch(&first.join("claude"), true);
    touch(&second.join("codex"), true);
    // Not harnesses, or not runnable: never reported.
    touch(&first.join("npm"), true);
    touch(&second.join("gemini.txt"), true);
    #[cfg(unix)]
    touch(&second.join("opencode"), false);
    let path = std::env::join_paths([first.as_path(), Path::new(""), second.as_path()]).unwrap();
    let found = detect(&path, None);
    assert_eq!(
        found,
        vec![
            (Harness::ClaudeCode, first.join("claude")),
            (Harness::Codex, second.join("codex")),
        ]
    );

    // Windows: `PATHEXT` names the runnable extensions, matched without case.
    let windows = temp_dir("pathext");
    touch(&windows.join("claude.cmd"), false);
    touch(&windows.join("pi.ps1"), false);
    let found = detect(
        &OsString::from(windows.as_os_str()),
        Some(&OsString::from(".COM;.EXE;.CMD")),
    );
    assert_eq!(
        found,
        vec![(Harness::ClaudeCode, windows.join("claude.cmd"))]
    );

    // An empty PATH finds nothing.
    assert!(detect(&OsString::new(), None).is_empty());
    for dir in [first, second, windows] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn programs_resolve_with_pathext() {
    // What the documented commands start (`npm`, `npx`) and the harness binaries, as Windows
    // finds them: `PATHEXT` in order, its entries trimmed and in any case.
    let dir = temp_dir("program");
    touch(&dir.join("npm.cmd"), false);
    touch(&dir.join("npm.ps1"), false);
    touch(&dir.join("claude.exe"), false);
    touch(&dir.join("tool"), true);
    let path = OsString::from(dir.as_os_str());
    let pathext = OsString::from(".COM; .Exe;.CMD;;BAT");
    let find = |name: &str, ext: Option<&OsString>| {
        find_program(&path, ext.map(OsString::as_os_str), name)
    };
    assert_eq!(find("npm", Some(&pathext)), Some(dir.join("npm.cmd")));
    assert_eq!(find("claude", Some(&pathext)), Some(dir.join("claude.exe")));
    // A name that already ends in one of the extensions is taken as is.
    assert_eq!(find("npm.cmd", Some(&pathext)), Some(dir.join("npm.cmd")));
    assert_eq!(find("npm.ps1", Some(&pathext)), None);
    assert_eq!(find("missing", Some(&pathext)), None);
    // Without `PATHEXT` (Unix) only an executable file of that exact name.
    assert_eq!(find("tool", None), Some(dir.join("tool")));
    #[cfg(unix)]
    assert_eq!(find("npm.cmd", None), None);
    // Detection finds the same file as the launch.
    let found = detect(&path, Some(&pathext));
    assert_eq!(found, vec![(Harness::ClaudeCode, dir.join("claude.exe"))]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn versions_parse() {
    // The forms each harness's docs or source print for `<binary> --version`.
    let recorded = [
        (Harness::ClaudeCode, "2.1.211 (Claude Code)\n", "2.1.211"),
        (Harness::Codex, "codex-cli 0.143.0\n", "0.143.0"),
        (Harness::OpenCode, "2.0.21\n", "2.0.21"),
        (Harness::Gemini, "0.20.0\n", "0.20.0"),
        (Harness::Pi, "1.6.1\n", "1.6.1"),
        (Harness::DeepSeek, "0.2.3-alpha.2\n", "0.2.3-alpha.2"),
    ];
    for (harness, output, want) in recorded {
        assert_eq!(
            parse_version(harness, output).as_deref(),
            Some(want),
            "{harness:?}"
        );
    }
    assert_eq!(
        parse_version(Harness::OpenCode, "v2.0.21").as_deref(),
        Some("2.0.21")
    );
    // Noise before the version, and output with no version at all.
    assert_eq!(
        parse_version(Harness::Codex, "WARN: old config\ncodex-cli 0.9.1").as_deref(),
        Some("0.9.1")
    );
    assert_eq!(parse_version(Harness::Gemini, "command not found"), None);
    assert_eq!(parse_version(Harness::Pi, ""), None);
    assert_eq!(parse_version(Harness::Pi, "1."), None);
}

#[test]
fn catalog_has_no_guesses() {
    let entries = catalog();
    assert_eq!(entries.len(), ALL.len());
    for (entry, harness) in entries.iter().zip(ALL) {
        assert_eq!(entry.harness, harness);
        assert!(
            entry.source_url.starts_with("https://"),
            "{harness:?} has no source"
        );
        assert!(!entry.binary.is_empty());
        for command in entry.install.iter().chain(entry.update) {
            assert!(!command.argv.is_empty(), "{harness:?}");
            assert!(
                command.argv.iter().all(|arg| !arg.is_empty()),
                "{harness:?}"
            );
        }
    }
    // DeepSeek Harness documents no install command, no update command, no terminal profile
    // shipped by default and no MCP command: each is "not available", never a command.
    for os in [OsFamily::Linux, OsFamily::MacOs, OsFamily::Windows] {
        assert_eq!(install_offer(Harness::DeepSeek, os), Offer::NotAvailable);
        assert_eq!(update_offer(Harness::DeepSeek, os), Offer::NotAvailable);
        assert_eq!(Offer::NotAvailable.to_string(), NOT_AVAILABLE);
    }
    assert_eq!(launch_args(Harness::DeepSeek), None);
    assert_eq!(
        connect(Harness::DeepSeek, Path::new("/opt/duskterm")),
        Connect::Unsupported
    );
    // OpenCode documents no Windows install (its package managers are not supported there).
    assert_eq!(
        install_offer(Harness::OpenCode, OsFamily::Windows),
        Offer::NotAvailable
    );
    assert_eq!(entry(Harness::DeepSeek).binary, "dsh");
    assert_eq!(entry(Harness::DeepSeek).version_args, ["--version"]);
}

#[test]
fn install_and_update_commands_are_the_documented_ones() {
    let argv = |offer: Offer| match offer {
        Offer::Commands(commands) => commands
            .iter()
            .map(|command| command.argv.join(" "))
            .collect::<Vec<_>>(),
        Offer::NotAvailable => Vec::new(),
    };
    assert_eq!(
        argv(install_offer(Harness::ClaudeCode, OsFamily::Linux)),
        [
            "sh -c curl -fsSL https://claude.ai/install.sh | bash",
            "npm install -g @anthropic-ai/claude-code@latest",
        ]
    );
    assert_eq!(
        argv(install_offer(Harness::ClaudeCode, OsFamily::MacOs)),
        [
            "sh -c curl -fsSL https://claude.ai/install.sh | bash",
            "brew install --cask claude-code",
            "npm install -g @anthropic-ai/claude-code@latest",
        ]
    );
    assert_eq!(
        argv(install_offer(Harness::ClaudeCode, OsFamily::Windows)),
        [
            "powershell -Command irm https://claude.ai/install.ps1 | iex",
            "winget install Anthropic.ClaudeCode",
            "npm install -g @anthropic-ai/claude-code@latest",
        ]
    );
    assert_eq!(
        argv(update_offer(Harness::ClaudeCode, OsFamily::Linux)),
        [
            "claude update",
            "npm install -g @anthropic-ai/claude-code@latest"
        ]
    );
    assert_eq!(
        argv(update_offer(Harness::ClaudeCode, OsFamily::Windows)),
        [
            "claude update",
            "winget upgrade Anthropic.ClaudeCode",
            "npm install -g @anthropic-ai/claude-code@latest"
        ]
    );
    assert_eq!(
        argv(install_offer(Harness::Codex, OsFamily::Windows)),
        [
            "powershell -ExecutionPolicy ByPass -c irm https://chatgpt.com/codex/install.ps1 | iex",
            "npm install -g @openai/codex",
        ]
    );
    assert_eq!(
        argv(update_offer(Harness::Codex, OsFamily::MacOs)),
        [
            "codex update",
            "sh -c curl -fsSL https://chatgpt.com/codex/install.sh | sh"
        ]
    );
    assert_eq!(
        argv(update_offer(Harness::Codex, OsFamily::Windows)),
        ["codex update"]
    );
    assert_eq!(
        argv(install_offer(Harness::OpenCode, OsFamily::Linux)),
        [
            "sh -c curl -fsSL https://opencode.ai/v2/install | bash",
            "brew install anomalyco/tap/opencode-v2",
            "npm install -g @opencode/cli",
        ]
    );
    assert_eq!(
        argv(update_offer(Harness::OpenCode, OsFamily::Linux)),
        ["opencode upgrade"]
    );
    assert_eq!(
        argv(install_offer(Harness::Gemini, OsFamily::Windows)),
        ["npm install -g @google/gemini-cli"]
    );
    assert_eq!(
        argv(update_offer(Harness::Gemini, OsFamily::Linux)),
        ["npm install -g @google/gemini-cli@latest"]
    );
    assert_eq!(
        argv(install_offer(Harness::Pi, OsFamily::Windows)),
        [
            "powershell -c irm https://pi.dev/install.ps1 | iex",
            "npm install -g --ignore-scripts @earendil-works/pi-coding-agent",
        ]
    );
    assert_eq!(
        argv(update_offer(Harness::Pi, OsFamily::Windows)),
        ["pi update"]
    );
    // DuskTerm never adds elevated rights.
    for entry in catalog() {
        for command in entry.install.iter().chain(entry.update) {
            assert!(
                command
                    .argv
                    .iter()
                    .all(|arg| !arg.split_whitespace().any(|word| word == "sudo")),
                "{:?}",
                command.argv
            );
        }
    }
}

#[test]
fn launch_runs_the_binary() {
    for harness in [
        Harness::ClaudeCode,
        Harness::Codex,
        Harness::OpenCode,
        Harness::Gemini,
        Harness::Pi,
    ] {
        assert_eq!(launch_args(harness), Some(&[][..]), "{harness:?}");
    }
}

#[test]
fn connect_commands_are_exact() {
    let duskterm = Path::new("/opt/dusk term/duskterm");
    let dt = "/opt/dusk term/duskterm";
    assert_eq!(
        connect(Harness::ClaudeCode, duskterm),
        Connect::Command(strings(&[
            "claude", "mcp", "add", "duskterm", "--", dt, "mcp"
        ]))
    );
    assert_eq!(
        connect(Harness::Codex, duskterm),
        Connect::Command(strings(&[
            "codex", "mcp", "add", "duskterm", "--", dt, "mcp"
        ]))
    );
    assert_eq!(
        connect(Harness::Gemini, duskterm),
        Connect::Command(strings(&["gemini", "mcp", "add", "duskterm", dt, "mcp"]))
    );
    assert_eq!(
        connect(Harness::OpenCode, duskterm),
        Connect::Command(strings(&[
            "opencode", "mcp", "add", "duskterm", "--", dt, "mcp"
        ]))
    );
    assert_eq!(
        connect(Harness::Pi, duskterm),
        Connect::Command(strings(&["pi", "mcp", "add", "duskterm", "--", dt, "mcp"]))
    );
}

#[test]
fn ids_round_trip() {
    for harness in ALL {
        assert_eq!(Harness::from_id(harness.id()), Some(harness));
        assert!(!harness.name().is_empty());
    }
    assert_eq!(Harness::from_id("aider"), None);
}
