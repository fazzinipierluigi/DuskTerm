//! Tabby's terminal toolbar for connection panes (`sshTab`, `telnetTab` and `serialTab`
//! templates): a status dot, the target and the session buttons.

use crate::icons;
use dt_core::i18n::tr;
use dt_core::profiles::Profile;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    App, Bounds, Div, Hsla, MouseButton, Pixels, Window, canvas, div, font, prelude::*, px, rgb,
    svg,
};
use std::rc::Rc;

/// The bar's height, also the hover zone that reveals it while unpinned.
pub(crate) const BAR_HEIGHT: f32 = 28.0;

/// The kind of connection a pane holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConnKind {
    Ssh,
    Telnet,
    Serial,
}

impl ConnKind {
    /// The `restart-…-session` hotkey that acts on this kind, as Tabby's.
    pub(crate) const fn restart_action(self) -> &'static str {
        match self {
            Self::Ssh => "restart-ssh-session",
            Self::Telnet => "restart-telnet-session",
            Self::Serial => "restart-serial-session",
        }
    }
}

/// Where a pane's session is, as Tabby's `session.open`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ConnState {
    Open,
    Closed,
    Connecting,
}

impl ConnState {
    /// From the pane's end status and its backend count: a backend attached since the last
    /// connect means the session opened.
    pub(crate) const fn of(exit: Option<Option<i32>>, attaches: u64, at_connect: u64) -> Self {
        if exit.is_some() {
            Self::Closed
        } else if attaches > at_connect {
            Self::Open
        } else {
            Self::Connecting
        }
    }
}

/// A button of the bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BarButton {
    Reconnect,
    Disconnect,
    Connect,
    Sftp,
    Ports,
}

impl BarButton {
    fn label(self) -> &'static str {
        match self {
            Self::Reconnect => tr("Reconnect"),
            Self::Disconnect => tr("Disconnect"),
            Self::Connect => tr("Connect"),
            // Tabby does not translate it.
            Self::Sftp => "SFTP",
            Self::Ports => tr("Ports"),
        }
    }

    const fn icon(self) -> &'static str {
        match self {
            Self::Reconnect => icons::HISTORY,
            Self::Disconnect => icons::CLOSE,
            Self::Connect => icons::LINK,
            Self::Sftp => icons::FOLDER_OPEN,
            Self::Ports => icons::NETWORK,
        }
    }
}

/// A connection pane's bar: its kind and target.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Connection {
    pub kind: ConnKind,
    pub label: String,
}

/// Tabby's bar target: `user@host:port` for SSH, `host:port` for Telnet, `port (baud)` for
/// serial, `None` for local shells.
pub(crate) fn bar_label(profile: &Profile) -> Option<String> {
    if let Some(ssh) = &profile.ssh {
        return Some(format!("{}@{}:{}", ssh.user, ssh.host, ssh.port));
    }
    if let Some(telnet) = &profile.telnet {
        return Some(format!("{}:{}", telnet.host, telnet.port));
    }
    profile
        .serial
        .as_ref()
        .map(|serial| format!("{} ({})", serial.port, serial.baud))
}

/// The bar of a profile's panes, `None` for a local shell.
pub(crate) fn connection(profile: &Profile) -> Option<Connection> {
    let kind = if profile.ssh.is_some() {
        ConnKind::Ssh
    } else if profile.telnet.is_some() {
        ConnKind::Telnet
    } else if profile.serial.is_some() {
        ConnKind::Serial
    } else {
        return None;
    };
    Some(Connection {
        kind,
        label: bar_label(profile)?,
    })
}

/// The buttons in Tabby's order: SSH always offers Reconnect, and SFTP and Ports while open;
/// Telnet only Reconnect; serial Disconnect and Reconnect while open, Connect otherwise.
pub(crate) fn bar_buttons(kind: ConnKind, state: ConnState) -> Vec<BarButton> {
    let open = state == ConnState::Open;
    match kind {
        ConnKind::Ssh if open => vec![BarButton::Reconnect, BarButton::Sftp, BarButton::Ports],
        ConnKind::Ssh | ConnKind::Telnet => vec![BarButton::Reconnect],
        ConnKind::Serial if open => vec![BarButton::Disconnect, BarButton::Reconnect],
        ConnKind::Serial => vec![BarButton::Connect],
    }
}

/// The buttons the bar shows: [`bar_buttons`] without SFTP when it is not built or its module
/// is off (`sftp`).
pub(crate) fn shown_buttons(kind: ConnKind, state: ConnState, sftp: bool) -> Vec<BarButton> {
    let mut buttons = bar_buttons(kind, state);
    if !(cfg!(feature = "sftp") && sftp) {
        buttons.retain(|button| *button != BarButton::Sftp);
    }
    buttons
}

/// What the workspace does when a session ends.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EndAction {
    Close,
    Reconnect,
    /// A serial port retries later, with backoff.
    #[cfg(feature = "serial")]
    Retry,
    Keep,
}

/// Tabby's "When a session ends": Close closes, Reconnect reconnects, Auto closes after a
/// clean exit only, Keep leaves the tab with its end message. A lost serial port retries with
/// backoff. A session closed by hand stays as it is, as Tabby's `isDisconnectedByHand`.
pub(crate) fn end_action(
    behavior: dt_config::SessionEnd,
    status: Option<Option<i32>>,
    serial: bool,
    by_hand: bool,
) -> EndAction {
    use dt_config::SessionEnd;
    if by_hand {
        return EndAction::Keep;
    }
    #[cfg(feature = "serial")]
    if serial && crate::serial::retries(behavior, status.flatten()) {
        return EndAction::Retry;
    }
    #[cfg(not(feature = "serial"))]
    let _ = serial;
    match behavior {
        SessionEnd::Close => EndAction::Close,
        SessionEnd::Auto if status == Some(Some(0)) => EndAction::Close,
        SessionEnd::Reconnect => EndAction::Reconnect,
        SessionEnd::Auto | SessionEnd::Keep => EndAction::Keep,
    }
}

/// Real-key flows find the bar's buttons through this file, as `Name x y` lines of their
/// centers in window pixels.
fn dump_button(name: &str, bounds: Bounds<Pixels>) {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    let path = PATH.get_or_init(|| crate::test_hooks::var("DUSKTERM_TEST_BAR").map(Into::into));
    let Some(path) = path else {
        return;
    };
    let center = bounds.center();
    let line = format!("{name} {} {}\n", f32::from(center.x), f32::from(center.y));
    let mut lines: Vec<String> = std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|old| old.split(' ').next() != Some(name))
        .map(|old| format!("{old}\n"))
        .collect();
    lines.push(line);
    let _ = std::fs::write(path, lines.concat());
}

/// Receives the bar's clicks.
pub(crate) type BarHandler = Rc<dyn Fn(BarClick, &mut Window, &mut App)>;

/// What a click on the bar asks for: a session button, or the pin.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum BarClick {
    Button(BarButton),
    Pin,
}

fn bar_button(
    name: &'static str,
    icon: Option<&'static str>,
    label: &'static str,
    theme: &Theme,
) -> Div {
    let mut button = div()
        .relative()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .h(px(BAR_HEIGHT - 6.0))
        .min_w_0()
        .rounded(px(3.0))
        .cursor_pointer()
        .text_color(rgb(theme.accent))
        .hover(|style| style.bg(Hsla::from(rgb(theme.foreground)).opacity(0.08)));
    if let Some(icon) = icon {
        button = button.child(
            svg()
                .path(icon)
                .flex_none()
                .size(px(12.0))
                .text_color(rgb(theme.accent)),
        );
    }
    button.child(div().min_w_0().truncate().child(label)).child(
        canvas(
            |_, _, _| (),
            move |bounds, (), _, _| dump_button(name, bounds),
        )
        .absolute()
        .size_full(),
    )
}

/// Tabby's `text-success` and `text-danger` dots, in the UI theme's status colors.
fn status_dot(state: ConnState, theme: &Theme) -> u32 {
    if state == ConnState::Open {
        theme.success
    } else {
        theme.error
    }
}

/// The bar: status dot, target, buttons and the pin, as Tabby's terminal toolbar.
pub(crate) fn render(
    connection: &Connection,
    state: ConnState,
    pinned: bool,
    sftp: bool,
    theme: &Theme,
    on_click: BarHandler,
) -> Div {
    let dot = status_dot(state, theme);
    // On a narrow pane the buttons keep their icons and their labels end in an ellipsis.
    let mut buttons = div().flex().items_center().gap_1().min_w_0();
    for button in shown_buttons(connection.kind, state, sftp) {
        let click = on_click.clone();
        let name = match button {
            BarButton::Reconnect => "Reconnect",
            BarButton::Disconnect => "Disconnect",
            BarButton::Connect => "Connect",
            BarButton::Sftp => "Sftp",
            BarButton::Ports => "Ports",
        };
        buttons = buttons.child(
            bar_button(name, Some(button.icon()), button.label(), theme).on_mouse_down(
                MouseButton::Left,
                move |_, window, cx| {
                    cx.stop_propagation();
                    click(BarClick::Button(button), window, cx);
                },
            ),
        );
    }
    let pin_label = if pinned { tr("Unpin") } else { tr("Pin") };
    let click = on_click;
    buttons = buttons.child(bar_button("Pin", None, pin_label, theme).on_mouse_down(
        MouseButton::Left,
        move |_, window, cx| {
            cx.stop_propagation();
            click(BarClick::Pin, window, cx);
        },
    ));
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .w_full()
        .h(px(BAR_HEIGHT))
        .px_2()
        .bg(rgb(theme.panel))
        .text_color(rgb(theme.foreground))
        .font(font(FONT_FAMILY))
        .text_size(px(12.0))
        // Clicks on the bar never reach the terminal below.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(div().flex_none().size(px(8.0)).rounded_full().bg(rgb(dot)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(gpui::FontWeight::BOLD)
                .child(connection.label.clone()),
        )
        .child(buttons)
        .children(crate::layout_probe::probe("connection-bar", 8.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sftp_button_needs_the_sftp_module() {
        use BarButton::{Ports, Reconnect, Sftp};
        assert_eq!(
            shown_buttons(ConnKind::Ssh, ConnState::Open, false),
            [Reconnect, Ports]
        );
        let on = shown_buttons(ConnKind::Ssh, ConnState::Open, true);
        assert_eq!(on.contains(&Sftp), cfg!(feature = "sftp"));
    }

    #[test]
    fn status_dot_follows_the_ui_theme() {
        let Some(scheme) = dt_core::schemes::find_scheme("Dusk") else {
            panic!("the Dusk scheme is built in");
        };
        let dark = dt_core::theme::ui_theme("Dusk Raccoon", &[], scheme, true);
        let light = dt_core::theme::ui_theme("Light Raccoon", &[], scheme, true);
        assert_eq!(status_dot(ConnState::Open, &dark), 0x6E_E7_B7);
        assert_eq!(status_dot(ConnState::Closed, &dark), 0xF8_71_71);
        assert_eq!(status_dot(ConnState::Open, &light), 0x11_7B_38);
        assert_eq!(status_dot(ConnState::Connecting, &light), 0xDC_26_26);
    }
    use dt_config::{SerialProfile, SessionEnd, SshProfile, TelnetProfile};
    use dt_core::profiles::Profile;

    fn profile() -> Profile {
        Profile {
            id: "p".to_owned(),
            name: "p".to_owned(),
            command: String::new(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            color: None,
            icon: None,
            group: None,
            ssh: None,
            telnet: None,
            serial: None,
            builtin: false,
            disable_dynamic_title: false,
            behavior_on_session_end: SessionEnd::Auto,
            clear_on_connect: false,
        }
    }

    fn ssh() -> Profile {
        Profile {
            ssh: Some(SshProfile {
                host: "lab.example".to_owned(),
                port: 2222,
                user: "dusk".to_owned(),
                ..SshProfile::default()
            }),
            ..profile()
        }
    }

    fn telnet() -> Profile {
        Profile {
            telnet: Some(TelnetProfile {
                host: "router".to_owned(),
                port: 23,
                login_scripts: Vec::new(),
            }),
            ..profile()
        }
    }

    fn serial() -> Profile {
        Profile {
            serial: Some(SerialProfile {
                port: "/dev/ttyUSB0".to_owned(),
                baud: 115_200,
                ..SerialProfile::default()
            }),
            ..profile()
        }
    }

    #[test]
    fn bar_follows_tabby() {
        use BarButton::{Connect, Disconnect, Ports, Reconnect, Sftp};
        assert_eq!(
            bar_buttons(ConnKind::Ssh, ConnState::Open),
            [Reconnect, Sftp, Ports]
        );
        assert_eq!(bar_buttons(ConnKind::Ssh, ConnState::Closed), [Reconnect]);
        assert_eq!(bar_buttons(ConnKind::Telnet, ConnState::Open), [Reconnect]);
        assert_eq!(
            bar_buttons(ConnKind::Telnet, ConnState::Closed),
            [Reconnect]
        );
        assert_eq!(
            bar_buttons(ConnKind::Serial, ConnState::Open),
            [Disconnect, Reconnect]
        );
        assert_eq!(bar_buttons(ConnKind::Serial, ConnState::Closed), [Connect]);
        assert_eq!(
            bar_buttons(ConnKind::Serial, ConnState::Connecting),
            [Connect]
        );
        // A local shell has no bar.
        assert!(connection(&profile()).is_none());
        assert_eq!(connection(&ssh()).map(|c| c.kind), Some(ConnKind::Ssh));
        assert_eq!(
            connection(&telnet()).map(|c| c.kind),
            Some(ConnKind::Telnet)
        );
        assert_eq!(
            connection(&serial()).map(|c| c.kind),
            Some(ConnKind::Serial)
        );
    }

    #[test]
    fn labels_follow_tabby() {
        assert_eq!(bar_label(&ssh()).as_deref(), Some("dusk@lab.example:2222"));
        assert_eq!(bar_label(&telnet()).as_deref(), Some("router:23"));
        assert_eq!(
            bar_label(&serial()).as_deref(),
            Some("/dev/ttyUSB0 (115200)")
        );
        assert_eq!(bar_label(&profile()), None);
    }

    #[test]
    fn state_follows_the_session() {
        assert_eq!(ConnState::of(None, 0, 0), ConnState::Connecting);
        assert_eq!(ConnState::of(None, 1, 0), ConnState::Open);
        assert_eq!(ConnState::of(Some(None), 1, 0), ConnState::Closed);
        assert_eq!(ConnState::of(Some(Some(0)), 0, 0), ConnState::Closed);
    }

    #[test]
    fn disconnect_by_hand_does_not_auto_reconnect() {
        let closed = Some(None);
        // The session end setting applies to a session that ended on its own...
        assert_eq!(
            end_action(SessionEnd::Reconnect, closed, false, false),
            EndAction::Reconnect
        );
        // ...never to one closed by hand, as Tabby's `isDisconnectedByHand`: it stays closed.
        assert_eq!(
            end_action(SessionEnd::Reconnect, closed, false, true),
            EndAction::Keep
        );
        assert_eq!(
            end_action(SessionEnd::Reconnect, closed, true, true),
            EndAction::Keep
        );
        assert_eq!(
            end_action(SessionEnd::Close, closed, false, true),
            EndAction::Keep
        );
        // The other settings keep their meaning.
        assert_eq!(
            end_action(SessionEnd::Close, closed, false, false),
            EndAction::Close
        );
        assert_eq!(
            end_action(SessionEnd::Auto, Some(Some(0)), false, false),
            EndAction::Close
        );
        assert_eq!(
            end_action(SessionEnd::Auto, closed, false, false),
            EndAction::Keep
        );
        assert_eq!(
            end_action(SessionEnd::Keep, closed, false, false),
            EndAction::Keep
        );
    }

    #[cfg(feature = "serial")]
    #[test]
    fn a_lost_serial_port_retries() {
        assert_eq!(
            end_action(SessionEnd::Auto, Some(None), true, false),
            EndAction::Retry
        );
        assert_eq!(
            end_action(SessionEnd::Auto, Some(Some(0)), true, false),
            EndAction::Close
        );
    }
}
