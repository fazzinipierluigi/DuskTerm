//! Command palette, profile selector and single-line prompts.

use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use dt_ui::fuzzy::fuzzy_rank;
use gpui::{
    Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, font, px, relative,
    rgb,
};

const WIDTH: f32 = 560.0;
const VISIBLE_ROWS: usize = 12;

/// What the overlay is choosing.
#[cfg_attr(
    not(feature = "ssh"),
    allow(dead_code, reason = "used by the ssh feature")
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteKind {
    Commands,
    ModulePick,
    SshTrust,
    Password,
    Rename,
    /// Vault master passphrase to unlock it.
    VaultUnlock,
    /// New vault master passphrase.
    VaultNew,
    VaultSecret,
    VaultErase,
    /// Delete confirmation and context menu of the SFTP panel.
    #[cfg_attr(not(feature = "sftp"), allow(dead_code))]
    SftpChoice,
    /// Name of a new remote directory.
    #[cfg_attr(not(feature = "sftp"), allow(dead_code))]
    SftpNewDirectory,
    #[cfg_attr(not(feature = "sftp"), allow(dead_code))]
    Transfers,
    /// A password to save for an SSH profile, from the profile editor's Set password.
    SavePassword,
    /// The username of an SSH profile set to ask every time.
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    SshUser,
    /// Password for `sudo` in the SFTP panel.
    #[cfg_attr(not(feature = "sftp"), allow(dead_code))]
    SudoPassword,
    /// The AI provider's API key, from the AI settings page.
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    AiKey,
    /// Config sync: the GitHub token, the passphrase, and the snapshot to restore.
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncToken,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncPassphrase,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncRestore,
    /// Running Docker containers to open.
    #[cfg_attr(not(feature = "docker"), allow(dead_code))]
    DockerPick,
    /// AI harnesses: the list, and the actions on one.
    #[cfg_attr(not(feature = "harness"), allow(dead_code))]
    HarnessPick,
    #[cfg_attr(not(feature = "harness"), allow(dead_code))]
    HarnessAction,
    /// AI harnesses: the session events and notices; choosing one does nothing.
    #[cfg_attr(not(feature = "harness"), allow(dead_code))]
    HarnessEvents,
    /// tmux: the sessions to attach, and the name of a new one.
    #[cfg_attr(not(feature = "tmux"), allow(dead_code))]
    TmuxPick,
    #[cfg_attr(not(feature = "tmux"), allow(dead_code))]
    TmuxName,
    /// Workspaces: the name to save under, and the saved ones to open or delete.
    #[cfg_attr(not(feature = "workspaces"), allow(dead_code))]
    WorkspaceName,
    #[cfg_attr(not(feature = "workspaces"), allow(dead_code))]
    WorkspaceOpen,
    #[cfg_attr(not(feature = "workspaces"), allow(dead_code))]
    WorkspaceDelete,
    /// The Tabby import preview: Import, Cancel, and what would change.
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    TabbyImport,
    /// After a Tabby import: move the vault secrets and the keychain passwords.
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    TabbyPasswords,
    /// The master passphrase of Tabby's vault, to read it once.
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    TabbyVaultPassphrase,
    /// Tabby's tab colors, for the tab the menu was opened on.
    TabColor,
    /// The password of a jump host the connection goes through.
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    JumpPassword,
    /// A keyboard-interactive prompt from the server, such as a one-time code: hidden, or
    /// shown while typed when the server allows it.
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    SshPrompt,
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    SshPromptShown,
    /// An MCP client asks to read a pane or run a command: Deny first, then Approve.
    #[cfg_attr(not(feature = "mcp-server"), allow(dead_code))]
    McpApproval,
}

impl PaletteKind {
    /// A question something waits on: covered by another overlay, it comes back when that one
    /// closes, so its queue (approvals, server prompts, connections) never stalls.
    pub(crate) const fn awaits_answer(self) -> bool {
        matches!(
            self,
            Self::McpApproval
                | Self::SshPrompt
                | Self::SshPromptShown
                | Self::SshTrust
                | Self::Password
                | Self::JumpPassword
                | Self::SshUser
                | Self::VaultUnlock
        )
    }

    /// Typed text is hidden and returned as is.
    const fn is_secret(self) -> bool {
        matches!(
            self,
            Self::Password
                | Self::JumpPassword
                | Self::SshPrompt
                | Self::VaultUnlock
                | Self::VaultNew
                | Self::SudoPassword
                | Self::SavePassword
                | Self::AiKey
                | Self::SyncToken
                | Self::SyncPassphrase
                | Self::TabbyVaultPassphrase
        )
    }

    const fn is_text(self) -> bool {
        self.is_secret()
            || matches!(
                self,
                Self::Rename
                    | Self::SftpNewDirectory
                    | Self::SshUser
                    | Self::WorkspaceName
                    | Self::TmuxName
                    | Self::SshPromptShown
            )
    }
}

/// One selectable row.
#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
}

/// Result of the overlay.
#[derive(Clone, Debug)]
pub enum PaletteEvent {
    Dismissed,
    Chosen(String),
    Text(String),
}

/// A keyboard-driven overlay.
pub struct Palette {
    pub(crate) kind: PaletteKind,
    items: Vec<PaletteItem>,
    titles: Vec<String>,
    query: String,
    matches: Vec<usize>,
    pub(crate) selected: usize,
    focus: FocusHandle,
    theme: Theme,
    /// Password prompts: save the password after a successful login, as Tabby's "Remember".
    pub(crate) remember: bool,
    /// Vault unlock: index of the remember time.
    #[cfg_attr(not(feature = "vault"), allow(dead_code))]
    pub(crate) remember_index: usize,
    /// The server's own prompt text, shown in place of the placeholder.
    pub(crate) prompt: Option<String>,
    /// A warning shown above the rows, wrapped and never part of the list or its filter.
    pub(crate) notice: Option<String>,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(
        kind: PaletteKind,
        items: Vec<PaletteItem>,
        query: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let titles = items.iter().map(|item| item.title.clone()).collect();
        let mut palette = Self {
            kind,
            items,
            titles,
            query,
            matches: Vec::new(),
            selected: 0,
            focus: cx.focus_handle(),
            theme,
            remember: false,
            remember_index: 1,
            prompt: None,
            notice: None,
        };
        palette.refilter();
        palette
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn refilter(&mut self) {
        self.matches = fuzzy_rank(&self.query, &self.titles);
        self.selected = 0;
    }

    fn confirm(&self, cx: &mut Context<Self>) {
        if self.kind.is_text() {
            let text = if self.kind.is_secret() {
                self.query.clone()
            } else {
                self.query.trim().to_owned()
            };
            cx.emit(PaletteEvent::Text(text));
        } else if let Some(item) = self
            .matches
            .get(self.selected)
            .and_then(|i| self.items.get(*i))
        {
            cx.emit(PaletteEvent::Chosen(item.id.clone()));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let keystroke = &event.keystroke;
        let count = self.matches.len();
        match keystroke.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Dismissed),
            // A held key must not confirm a choice that appeared while it was down.
            "enter" if event.is_held => {}
            "enter" => self.confirm(cx),
            "tab" if self.kind == PaletteKind::Password => self.remember = !self.remember,
            #[cfg(feature = "vault")]
            "tab" if self.kind == PaletteKind::VaultUnlock => {
                self.remember_index =
                    (self.remember_index + 1) % crate::vault::REMEMBER_MINUTES.len();
            }
            "up" if count > 0 => self.selected = (self.selected + count - 1) % count,
            "down" if count > 0 => self.selected = (self.selected + 1) % count,
            "backspace" => {
                self.query.pop();
                self.refilter();
            }
            _ => {
                let held = keystroke.modifiers;
                if !held.control
                    && !held.alt
                    && !held.platform
                    && let Some(text) = &keystroke.key_char
                    && !text.chars().any(char::is_control)
                {
                    self.query.push_str(text);
                    self.refilter();
                }
            }
        }
        cx.notify();
    }

    fn placeholder(&self) -> &'static str {
        match self.kind {
            PaletteKind::Commands => "Type a command",
            PaletteKind::ModulePick => "Choose an item",
            PaletteKind::SshTrust => "Check the server key",
            PaletteKind::Password => "Password",
            PaletteKind::JumpPassword => "Password of the jump host",
            PaletteKind::SshPrompt | PaletteKind::SshPromptShown => "Answer the server",
            PaletteKind::McpApproval => "An MCP client asks",
            PaletteKind::Rename => "Tab name, empty to reset",
            PaletteKind::VaultUnlock => "Vault is locked. Master passphrase",
            PaletteKind::VaultNew => {
                "Master passphrase. You can change it later, but it's unrecoverable if forgotten"
            }
            PaletteKind::VaultSecret => "Vault secret",
            PaletteKind::VaultErase => "Delete vault contents?",
            PaletteKind::SftpChoice => "SFTP",
            PaletteKind::SftpNewDirectory => "Directory name",
            PaletteKind::Transfers => "Transfers",
            PaletteKind::SudoPassword => "Password for sudo",
            PaletteKind::SavePassword => "Password to save in the keychain",
            PaletteKind::AiKey => "API key",
            PaletteKind::SyncToken => "GitHub token with the gist scope",
            PaletteKind::SyncPassphrase => "Sync passphrase, the same on every device",
            PaletteKind::SyncRestore => "Restore a snapshot",
            PaletteKind::DockerPick => "Choose a container",
            PaletteKind::HarnessPick => "Choose an AI harness",
            PaletteKind::HarnessAction => "Choose an action",
            PaletteKind::HarnessEvents => "AI harness events",
            PaletteKind::WorkspaceName => "Workspace name",
            PaletteKind::TmuxPick => "Choose a tmux session",
            PaletteKind::TmuxName => "Session name, empty for a number",
            PaletteKind::WorkspaceOpen => "Open a workspace",
            PaletteKind::WorkspaceDelete => "Delete a workspace",
            PaletteKind::TabbyImport => "Import from Tabby",
            PaletteKind::TabbyPasswords => "Passwords from Tabby",
            PaletteKind::TabbyVaultPassphrase => "Tabby's vault. Master passphrase",
            PaletteKind::TabColor => "Change tab color",
            PaletteKind::SshUser => "Username",
        }
    }
}

impl Render for Palette {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        // Never taller than the window below its top margin, nor than 420 px.
        let max_height = (f32::from(window.viewport_size().height) - 56.0).clamp(80.0, 420.0);
        let first = self.selected.saturating_sub(VISIBLE_ROWS - 1);
        let mut list = div().flex().flex_col().min_h_0().overflow_hidden();
        for (row, &index) in self
            .matches
            .iter()
            .enumerate()
            .skip(first)
            .take(VISIBLE_ROWS)
        {
            let Some(item) = self.items.get(index) else {
                continue;
            };
            let chosen = item.id.clone();
            let mut entry = div()
                .id(("palette-row", row))
                .flex()
                .justify_between()
                .gap_4()
                .px_3()
                .py_1()
                .cursor_pointer()
                .text_color(rgb(theme.foreground))
                // One line each: the title ends in an ellipsis before the shortcut does.
                // The title keeps at least 40% of the row, so a long detail (an SSH
                // fingerprint) truncates instead of squeezing the label to nothing.
                .child(
                    div()
                        .flex_1()
                        .min_w(relative(0.4))
                        .truncate()
                        .child(item.title.clone()),
                )
                .children(item.detail.clone().map(|detail| {
                    div()
                        .flex_shrink()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme.muted))
                        .child(detail)
                }))
                .on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(PaletteEvent::Chosen(chosen.clone()))),
                );
            if row == self.selected {
                entry = entry
                    .bg(rgb(theme.selected_bg))
                    .text_color(rgb(theme.selected_fg));
            }
            list = list.child(entry);
        }
        let shown = if self.query.is_empty() {
            self.prompt
                .clone()
                .unwrap_or_else(|| tr(self.placeholder()).to_owned())
        } else if self.kind.is_secret() {
            "•".repeat(self.query.chars().count())
        } else {
            format!("{}▏", self.query)
        };
        let input_color = if self.query.is_empty() {
            theme.muted
        } else {
            theme.foreground
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(48.0))
            .px_2()
            .pb_2()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismissed)),
            )
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(WIDTH))
                    .max_w_full()
                    .h_auto()
                    .max_h(px(max_height))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .bg(rgb(theme.panel))
                    .border_1()
                    .border_color(rgb(theme.accent))
                    .rounded_md()
                    .font(font(FONT_FAMILY))
                    .text_size(px(14.0))
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .text_color(rgb(input_color))
                            .child(shown),
                    )
                    .children(self.notice.clone().map(|notice| {
                        div()
                            .px_3()
                            .pb_2()
                            .whitespace_normal()
                            .text_color(rgb(theme.foreground))
                            .child(notice)
                    }))
                    .children(
                        matches!(self.kind, PaletteKind::Password | PaletteKind::VaultUnlock)
                            .then(|| self.render_remember(cx)),
                    )
                    .child(list)
                    .children(crate::layout_probe::probe("palette", 12.0)),
            )
    }
}

impl Palette {
    fn render_remember(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let text = if self.kind == PaletteKind::VaultUnlock {
            self.unlock_note()
        } else {
            let mark = if self.remember { "[x]" } else { "[ ]" };
            format!("{mark} Remember (Tab)")
        };
        div()
            .id("palette-remember")
            .px_3()
            .pb_2()
            .cursor_pointer()
            .text_color(rgb(self.theme.muted))
            .child(text)
            .on_click(cx.listener(|this, _, _, cx| {
                this.remember = !this.remember;
                #[cfg(feature = "vault")]
                {
                    this.remember_index =
                        (this.remember_index + 1) % crate::vault::REMEMBER_MINUTES.len();
                }
                cx.notify();
            }))
    }

    #[cfg_attr(not(feature = "vault"), allow(clippy::unused_self))]
    fn unlock_note(&self) -> String {
        #[cfg(feature = "vault")]
        let remember = crate::vault::remember_label(self.remember_index);
        #[cfg(not(feature = "vault"))]
        let remember = String::new();
        format!(
            "{remember} (Tab). The master passphrase is kept in memory only. \
             Closing DuskTerm requires unlocking the vault again."
        )
    }
}

/// Puts `next` on screen. The overlay it replaces is kept in `covered` when `waits` says it
/// awaits an answer, and dropped otherwise.
pub(crate) fn cover<T>(
    current: &mut Option<T>,
    next: T,
    covered: &mut Vec<T>,
    waits: impl FnOnce(&T) -> bool,
) {
    if let Some(old) = current.replace(next)
        && waits(&old)
    {
        covered.push(old);
    }
}

/// Brings back the last covered overlay once nothing is on screen. Returns whether one came back.
pub(crate) fn uncover<T>(current: &mut Option<T>, covered: &mut Vec<T>) -> bool {
    if current.is_some() {
        return false;
    }
    *current = covered.pop();
    current.is_some()
}

#[cfg(test)]
mod tests {
    use super::{PaletteKind, cover, uncover};

    #[test]
    fn a_covered_question_comes_back_when_the_cover_closes() {
        let (mut current, mut covered) = (None, Vec::new());
        cover(&mut current, PaletteKind::McpApproval, &mut covered, |_| {
            false
        });
        // The command palette opens over the approval, then a notice over the palette.
        cover(&mut current, PaletteKind::Commands, &mut covered, |kind| {
            kind.awaits_answer()
        });
        cover(
            &mut current,
            PaletteKind::ModulePick,
            &mut covered,
            |kind| kind.awaits_answer(),
        );
        assert_eq!(covered, [PaletteKind::McpApproval]);
        current = None;
        assert!(uncover(&mut current, &mut covered));
        assert_eq!(current, Some(PaletteKind::McpApproval));
        assert!(!uncover(&mut current, &mut covered));
        current = None;
        assert!(!uncover(&mut current, &mut covered));
    }

    #[test]
    fn queued_questions_await_answers() {
        for kind in [
            PaletteKind::McpApproval,
            PaletteKind::SshPrompt,
            PaletteKind::SshPromptShown,
            PaletteKind::SshTrust,
            PaletteKind::Password,
            PaletteKind::JumpPassword,
            PaletteKind::VaultUnlock,
        ] {
            assert!(kind.awaits_answer(), "{kind:?}");
        }
        assert!(!PaletteKind::Commands.awaits_answer());
        assert!(!PaletteKind::ModulePick.awaits_answer());
    }
}
