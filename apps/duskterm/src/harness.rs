//! AI harnesses: "AI harnesses: Manage" and the AI harnesses settings page list Claude Code,
//! Codex, `OpenCode`, Gemini CLI, pi and `DeepSeek` Harness with the version each found one
//! reports, and offer for each: Launch (a tab running it in the focused pane's folder), the
//! official Install or Update commands, and Connect to `DuskTerm` (registers `duskterm mcp`).
//!
//! Commands come only from `dt_mod_harness`'s verified catalog. An install, update or connect
//! command runs in a new visible tab, and only after a card showing the exact command line is
//! confirmed; `DuskTerm` adds no elevated rights and never edits a harness's files. Versions
//! are read only when the list or the page opens, off the UI thread, each run killed after a
//! few seconds. The profile selector offers a launch profile per harness found on `PATH`, which
//! only looks at files.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dt_core::i18n::{tr, tr_with};
use dt_core::selector::SelectorOption;
use dt_mod_harness::{ALL, Connect, Harness, Offer, OsFamily};
use gpui::{ClipboardItem, Context, SharedString, Window};

use crate::message_box::{DialogSpec, Tone};
use crate::palette::{PaletteItem, PaletteKind};
use crate::workspace::Workspace;

/// How long `<binary> --version` may take.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// Version output beyond this is not read.
const VERSION_LIMIT: u64 = 4 * 1024;
/// Profile selector ids of the launch profiles.
pub(crate) const SELECTOR: &str = "harness:";
/// The owner of the cards, so turning the module off takes them back.
const OWNER: &str = dt_mod_harness::ID;

/// What is known about one harness on this machine.
#[derive(Clone, Debug)]
pub(crate) struct Found {
    pub(crate) harness: Harness,
    /// The binary on `PATH`, when installed.
    pub(crate) path: Option<PathBuf>,
    /// The version it reported, when it did.
    pub(crate) version: Option<String>,
}

/// Writes a harness event for the real-key flows: rows, cards and what ran.
fn dump(line: &str) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_HARNESS") {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// The harnesses on this machine's `PATH`, with Windows' `PATHEXT`. Starts no process.
fn installed() -> Vec<(Harness, PathBuf)> {
    let Some(path) = std::env::var_os("PATH") else {
        return Vec::new();
    };
    let pathext = cfg!(windows).then(|| std::env::var_os("PATHEXT")).flatten();
    dt_mod_harness::detect(&path, pathext.as_deref())
}

/// A program on `PATH` (with `PATHEXT` on Windows), for the documented commands whose first
/// word is a bare name such as `npm`; the name itself when not found, so the tab shows the
/// error.
fn resolve(program: &str) -> String {
    let Some(path) = std::env::var_os("PATH") else {
        return program.to_owned();
    };
    let extensions: Vec<String> = if cfg!(windows) {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .filter(|ext| !ext.is_empty())
            .map(str::to_owned)
            .collect()
    } else {
        vec![String::new()]
    };
    std::env::split_paths(&path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| {
            extensions
                .iter()
                .map(move |ext| dir.join(format!("{program}{ext}")))
        })
        .find(|candidate| candidate.is_file())
        .and_then(|found| found.to_str().map(str::to_owned))
        .unwrap_or_else(|| program.to_owned())
}

/// Runs `<binary> <version_args>`, killed after [`VERSION_TIMEOUT`], and reads its version.
fn read_version(harness: Harness, binary: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut child = std::process::Command::new(binary)
        .args(dt_mod_harness::entry(harness).version_args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    let (send, output) = std::sync::mpsc::channel();
    // The read runs apart, so a binary that hangs is killed at the deadline.
    let reader = std::thread::Builder::new()
        .name("dt-harness-ver".to_owned())
        .spawn(move || {
            let mut out = Vec::new();
            let _ = stdout.take(VERSION_LIMIT).read_to_end(&mut out);
            let _ = send.send(out);
        });
    let out = reader
        .ok()
        .and_then(|_| output.recv_timeout(VERSION_TIMEOUT).ok());
    let Some(out) = out else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let _ = child.wait();
    dt_mod_harness::parse_version(harness, &String::from_utf8_lossy(&out))
}

/// Every harness with its binary and version, the versions read side by side.
async fn survey(cx: &gpui::BackgroundExecutor) -> Vec<Found> {
    let found = installed();
    let jobs: Vec<_> = ALL
        .into_iter()
        .map(|harness| {
            let path = found
                .iter()
                .find(|(known, _)| *known == harness)
                .map(|(_, path)| path.clone());
            cx.spawn(async move {
                let version = path.as_deref().and_then(|path| read_version(harness, path));
                Found {
                    harness,
                    path,
                    version,
                }
            })
        })
        .collect();
    futures::future::join_all(jobs).await
}

/// The survey, for the settings page.
pub(crate) fn survey_task(cx: &gpui::App) -> gpui::Task<Vec<Found>> {
    let executor = cx.background_executor().clone();
    cx.background_executor()
        .spawn(async move { survey(&executor).await })
}

/// "2.1.211 · /usr/bin/claude", "Version unknown · <path>" when it reported none, or "Not
/// installed".
pub(crate) fn state_text(found: &Found) -> String {
    match (&found.path, &found.version) {
        (Some(path), Some(version)) => format!("{version} · {}", path.display()),
        (Some(path), None) => format!("{} · {}", tr("Version unknown"), path.display()),
        (None, _) => tr("Not installed").to_owned(),
    }
}

/// `duskterm` as the harness should start it: this binary.
fn duskterm_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("duskterm"))
}

/// One palette row per action on `found`.
fn action_rows(found: &Found) -> Vec<PaletteItem> {
    let harness = found.harness;
    let id = harness.id();
    let mut rows = Vec::new();
    let installed = found.path.is_some();
    if installed {
        match dt_mod_harness::launch_args(harness) {
            Some(_) => rows.push(PaletteItem {
                id: format!("launch:{id}"),
                title: tr("Launch").to_owned(),
                detail: Some(tr("In the focused tab's folder").to_owned()),
            }),
            None => rows.push(not_available(tr("Launch"))),
        }
    }
    let (verb, offer) = if installed {
        (
            "update",
            dt_mod_harness::update_offer(harness, OsFamily::current()),
        )
    } else {
        (
            "install",
            dt_mod_harness::install_offer(harness, OsFamily::current()),
        )
    };
    let label = if installed {
        tr("Update")
    } else {
        tr("Install")
    };
    match offer {
        Offer::Commands(commands) => {
            for (index, command) in commands.iter().enumerate() {
                rows.push(PaletteItem {
                    id: format!("{verb}:{id}:{index}"),
                    title: format!("{label}: {}", dt_mod_harness::command_line(command.argv)),
                    detail: None,
                });
            }
        }
        Offer::NotAvailable => rows.push(not_available(label)),
    }
    match dt_mod_harness::connect(harness, &duskterm_path()) {
        Connect::Unsupported => rows.push(not_available(tr("Connect to DuskTerm"))),
        Connect::Command(_) | Connect::Snippet { .. } => rows.push(PaletteItem {
            id: format!("connect:{id}"),
            title: tr("Connect to DuskTerm").to_owned(),
            detail: Some(tr("Lets it use DuskTerm's terminal tools over MCP").to_owned()),
        }),
    }
    rows
}

/// A row for something the docs do not document: choosing it does nothing.
fn not_available(label: &str) -> PaletteItem {
    PaletteItem {
        id: String::new(),
        title: format!("{label}: {}", tr(dt_mod_harness::NOT_AVAILABLE)),
        detail: None,
    }
}

/// The documented command `verb:<id>:<index>` names.
fn chosen_command(verb: &str, harness: Harness, index: &str) -> Option<&'static [&'static str]> {
    let index: usize = index.parse().ok()?;
    let offer = match verb {
        "install" => dt_mod_harness::install_offer(harness, OsFamily::current()),
        "update" => dt_mod_harness::update_offer(harness, OsFamily::current()),
        _ => return None,
    };
    match offer {
        Offer::Commands(commands) => commands.get(index).map(|command| command.argv),
        Offer::NotAvailable => None,
    }
}

/// The settings page's rows, for the real-key flows.
pub(crate) fn dump_page(found: &[Found]) {
    for found in found {
        dump(&format!(
            "page {}|{}",
            found.harness.id(),
            state_text(found)
        ));
    }
}

fn dump_rows(prefix: &str, rows: &[PaletteItem]) {
    for row in rows {
        dump(&format!(
            "{prefix} {}|{}|{}",
            row.id,
            row.title,
            row.detail.as_deref().unwrap_or("")
        ));
    }
}

impl Workspace {
    /// "AI harnesses: Manage": reads every harness's state off the UI thread, then lists them.
    #[allow(clippy::unused_self, reason = "a workspace command like the others")]
    pub(crate) fn manage_harnesses(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let survey = survey_task(cx);
        cx.spawn_in(window, async move |this, cx| {
            let found = survey.await;
            let _ = this.update_in(cx, |this, window, cx| {
                let items: Vec<PaletteItem> = found
                    .iter()
                    .map(|found| PaletteItem {
                        id: found.harness.id().to_owned(),
                        title: found.harness.name().to_owned(),
                        detail: Some(state_text(found)),
                    })
                    .collect();
                dump_rows("harness", &items);
                this.harnesses = found;
                this.open_overlay(PaletteKind::HarnessPick, items, String::new(), window, cx);
            });
        })
        .detach();
    }

    /// The settings page's survey, kept for the action list it opens.
    pub(crate) fn remember_harnesses(&mut self, found: Vec<Found>) {
        self.harnesses = found;
    }

    /// The actions on one harness, from the list or the settings page.
    pub(crate) fn harness_actions(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(harness) = Harness::from_id(id) else {
            return;
        };
        let found = self
            .harnesses
            .iter()
            .find(|found| found.harness == harness)
            .cloned()
            .unwrap_or_else(|| Found {
                harness,
                path: installed()
                    .into_iter()
                    .find(|(known, _)| *known == harness)
                    .map(|(_, path)| path),
                version: None,
            });
        let rows = action_rows(&found);
        dump_rows("action", &rows);
        self.open_overlay(PaletteKind::HarnessAction, rows, String::new(), window, cx);
    }

    /// An action chosen in the list: `launch:`, `install:`, `update:` or `connect:`.
    pub(crate) fn on_harness_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut parts = id.split(':');
        let (Some(verb), Some(harness)) = (parts.next(), parts.next().and_then(Harness::from_id))
        else {
            return;
        };
        match verb {
            "launch" => self.launch_harness(harness, window, cx),
            "install" | "update" => {
                let Some(argv) = parts
                    .next()
                    .and_then(|index| chosen_command(verb, harness, index))
                else {
                    return;
                };
                self.confirm_harness_command(verb == "install", harness, argv, window, cx);
            }
            "connect" => self.confirm_connect(harness, window, cx),
            _ => {}
        }
    }

    /// A tab running `harness` in the focused pane's folder.
    pub(crate) fn launch_harness(
        &mut self,
        harness: Harness,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(args) = dt_mod_harness::launch_args(harness) else {
            return;
        };
        let Some((_, path)) = installed().into_iter().find(|(known, _)| *known == harness) else {
            self.harness_notice(
                &tr_with("{name} is not installed", &[("name", harness.name())]),
                window,
                cx,
            );
            return;
        };
        let program = path.to_string_lossy().into_owned();
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let cwd = self.active_cwd(cx);
        dump(&format!(
            "launch {program} cwd={}",
            cwd.as_ref()
                .map_or_else(String::new, |dir| dir.display().to_string())
        ));
        self.run_in_tab(harness.name().to_owned(), program, args, cwd, window, cx);
    }

    /// A new tab running `argv`, no shell between, in `cwd`.
    fn run_in_tab(
        &mut self,
        title: String,
        program: String,
        args: Vec<String>,
        cwd: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = crate::pane::PaneOptions {
            command: Some(dt_pty::CommandSpec::new(program, args)),
            cwd,
            title: Some(title),
            ..crate::pane::PaneOptions::default()
        };
        self.open_tab(options, window, cx);
    }

    /// The card with the exact install or update command; Cancel is highlighted first.
    fn confirm_harness_command(
        &mut self,
        install: bool,
        harness: Harness,
        argv: &'static [&'static str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = dt_mod_harness::command_line(argv);
        let message = if install {
            tr_with("Install {name}?", &[("name", harness.name())])
        } else {
            tr_with("Update {name}?", &[("name", harness.name())])
        };
        dump(&format!("card {message} {line}"));
        let lines = vec![
            (
                SharedString::from(tr("This command runs in a new tab:").to_owned()),
                Tone::Heading,
            ),
            (SharedString::from(line.clone()), Tone::Plain),
        ];
        self.show_dialog(
            DialogSpec {
                message,
                buttons: &["Run", "Cancel"],
                default: 1,
                lines,
                checks: Vec::new(),
                owner: Some(OWNER),
            },
            Box::new(move |this, choice, _, window, cx| {
                if choice != 0 {
                    dump("cancelled");
                    return;
                }
                dump(&format!("run {line}"));
                let title = if install {
                    tr_with("Install {name}", &[("name", harness.name())])
                } else {
                    tr_with("Update {name}", &[("name", harness.name())])
                };
                let program = resolve(argv[0]);
                let rest = argv[1..].iter().map(|arg| (*arg).to_owned()).collect();
                let cwd = this.active_cwd(cx);
                this.run_in_tab(title, program, rest, cwd, window, cx);
            }),
            window,
            cx,
        );
    }

    /// "Connect to DuskTerm": the command or snippet with Run in a new tab and Copy; it warns
    /// when the MCP server module is off and offers to turn it on.
    fn confirm_connect(&mut self, harness: Harness, window: &mut Window, cx: &mut Context<Self>) {
        let connect = dt_mod_harness::connect(harness, &duskterm_path());
        let (text, argv) = match &connect {
            Connect::Command(argv) => (dt_mod_harness::command_line(argv), Some(argv.clone())),
            Connect::Snippet { file_hint, text } => (format!("{file_hint}\n{text}"), None),
            Connect::Unsupported => return,
        };
        let server_on = self.server_module_on();
        let mut lines: Vec<(SharedString, Tone)> = text
            .lines()
            .map(|line| (SharedString::from(line.to_owned()), Tone::Plain))
            .collect();
        let mut checks = Vec::new();
        if !server_on {
            lines.push((
                SharedString::from(
                    tr("The MCP server module is off: the harness reaches DuskTerm only while it is on.")
                        .to_owned(),
                ),
                Tone::Removed,
            ));
            checks.push((
                SharedString::from(tr("Turn on the MCP server module").to_owned()),
                true,
            ));
        }
        let message = tr_with("Connect {name} to DuskTerm?", &[("name", harness.name())]);
        dump(&format!("card {message} {text} server={server_on}"));
        let buttons: &'static [&'static str] = if argv.is_some() {
            &["Run in a new tab", "Copy", "Cancel"]
        } else {
            &["Copy", "Cancel"]
        };
        self.show_dialog(
            DialogSpec {
                message,
                buttons,
                default: buttons.len() - 1,
                lines,
                checks,
                owner: Some(OWNER),
            },
            Box::new(move |this, choice, checked, window, cx| {
                if checked.first().copied().unwrap_or(false) {
                    this.turn_on_server_module(cx);
                }
                let copy_index = usize::from(argv.is_some());
                if choice == copy_index {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    dump(&format!("copied {text}"));
                    this.harness_notice(tr("Copied"), window, cx);
                    return;
                }
                let Some(argv) = argv.filter(|_| choice == 0) else {
                    dump("cancelled");
                    return;
                };
                dump(&format!("run {text}"));
                let program = installed()
                    .into_iter()
                    .find(|(known, _)| *known == harness)
                    .map_or_else(
                        || resolve(&argv[0]),
                        |(_, path)| path.to_string_lossy().into_owned(),
                    );
                let cwd = this.active_cwd(cx);
                let title = tr_with("Connect {name}", &[("name", harness.name())]);
                this.run_in_tab(title, program, argv[1..].to_vec(), cwd, window, cx);
            }),
            window,
            cx,
        );
    }

    #[cfg_attr(not(feature = "mcp-server"), allow(clippy::unused_self))]
    fn server_module_on(&self) -> bool {
        #[cfg(feature = "mcp-server")]
        return self.module_enabled(dt_mod_mcp_server::ID);
        #[cfg(not(feature = "mcp-server"))]
        false
    }

    #[cfg_attr(not(feature = "mcp-server"), allow(clippy::unused_self))]
    fn turn_on_server_module(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "mcp-server")]
        if !self.server_module_on() {
            let mut config = self.config.clone();
            config
                .modules
                .insert(dt_mod_mcp_server::ID.to_owned(), true);
            self.commit_config(config, cx);
            dump("mcp-server on");
        }
        #[cfg(not(feature = "mcp-server"))]
        let _ = cx;
    }

    fn harness_notice(&mut self, message: &str, window: &mut Window, cx: &mut Context<Self>) {
        dump(&format!("notice {message}"));
        let items = vec![PaletteItem {
            id: String::new(),
            title: message.to_owned(),
            detail: None,
        }];
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
    }

    /// Adds a launch profile per harness on `PATH` to the open profile selector. Nothing runs
    /// while the module is off, and finding them starts no process.
    pub(crate) fn add_harness_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.module_enabled(dt_mod_harness::ID) {
            return;
        }
        let Some(selector) = self.selector_view().map(|selector| selector.downgrade()) else {
            return;
        };
        let found = cx.background_executor().spawn(async move { installed() });
        cx.spawn_in(window, async move |this, cx| {
            let options: Vec<SelectorOption> = found
                .await
                .into_iter()
                .filter(|(harness, _)| dt_mod_harness::launch_args(*harness).is_some())
                .map(|(harness, _)| SelectorOption {
                    id: format!("{SELECTOR}{}", harness.id()),
                    name: harness.name().to_owned(),
                    group: Some(tr("AI harnesses").to_owned()),
                    icon: Some("fas fa-robot".to_owned()),
                    weight: 3,
                    ..SelectorOption::default()
                })
                .collect();
            if options.is_empty() {
                return;
            }
            let _ = this.update_in(cx, |this, _, cx| {
                let current = this.selector_view();
                if let (Some(open), Some(asked)) = (current, selector.upgrade())
                    && open == asked
                {
                    crate::profile_launcher::add_options(&open, options, cx);
                }
            });
        })
        .detach();
    }

    /// A launch profile chosen in the profile selector.
    pub(crate) fn open_harness_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(harness) = id.strip_prefix(SELECTOR).and_then(Harness::from_id) {
            self.launch_harness(harness, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn rows_offer_install_when_missing_and_update_when_found() {
        let missing = Found {
            harness: Harness::Gemini,
            path: None,
            version: None,
        };
        let rows = action_rows(&missing);
        assert_eq!(rows[0].id, "install:gemini:0");
        assert_eq!(rows[0].title, "Install: npm install -g @google/gemini-cli");
        assert_eq!(rows.last().unwrap().id, "connect:gemini");
        assert_eq!(state_text(&missing), "Not installed");

        let found = Found {
            harness: Harness::Pi,
            path: Some(PathBuf::from("/usr/bin/pi")),
            version: Some("1.6.1".to_owned()),
        };
        let rows = action_rows(&found);
        assert_eq!(rows[0].id, "launch:pi");
        assert_eq!(rows[1].id, "update:pi:0");
        assert_eq!(rows[1].title, "Update: pi update");
        assert_eq!(state_text(&found), "1.6.1 · /usr/bin/pi");
        assert_eq!(
            chosen_command("update", Harness::Pi, "0"),
            Some(&["pi", "update"][..])
        );
        assert_eq!(chosen_command("update", Harness::Pi, "9"), None);
    }

    #[test]
    fn deepseek_rows_are_not_available() {
        let found = Found {
            harness: Harness::DeepSeek,
            path: Some(PathBuf::from("/usr/bin/dsh")),
            version: None,
        };
        let titles: Vec<String> = action_rows(&found)
            .into_iter()
            .map(|row| row.title)
            .collect();
        assert_eq!(
            titles,
            [
                "Launch: not available",
                "Update: not available",
                "Connect to DuskTerm: not available"
            ]
        );
        assert!(action_rows(&found).iter().all(|row| row.id.is_empty()));
    }
}
