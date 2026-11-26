//! The SFTP panel of an SSH tab, laid out as Tabby's: an overlay over the bottom 80% of the
//! tab, with a breadcrumb, actions and the directory listing.

use crate::icons;
use crate::sftp_format;
use dt_core::i18n::{tr, tr_with};
use dt_core::theme::Theme;
use dt_mod_sftp::{RemoteEntry, SftpClient};
use dt_render::FONT_FAMILY;
use gpui::{
    Context, EventEmitter, FocusHandle, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window,
    div, font, prelude::FluentBuilder, px, relative, rgb, svg,
};
use std::sync::{Arc, Mutex};

/// A connected SFTP client, used from background tasks one call at a time.
pub(crate) type SharedClient = Arc<Mutex<SftpClient>>;

/// What the panel asks the workspace to do.
#[derive(Clone, Debug)]
pub(crate) enum SftpEvent {
    Close,
    Download {
        path: String,
        is_dir: bool,
    },
    Delete {
        path: String,
    },
    /// Right click: the entry, or `None` for empty space.
    Menu {
        entry: Option<(String, bool)>,
    },
    CreateDirectory,
    UploadFiles,
    UploadFolder,
    Elevate,
}

enum Row<'a> {
    GoUp,
    Entry(&'a RemoteEntry),
}

pub(crate) struct SftpPanel {
    client: Option<SharedClient>,
    pub(crate) path: String,
    entries: Vec<RemoteEntry>,
    selected: usize,
    status: Option<String>,
    filter: Option<String>,
    editing: Option<String>,
    theme: Theme,
    focus: FocusHandle,
    /// Ignores listings that finish after a newer navigation.
    generation: u64,
    /// SFTP runs as root through `sudo`.
    root: bool,
}

impl EventEmitter<SftpEvent> for SftpPanel {}

impl SftpPanel {
    pub(crate) fn new(path: String, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            client: None,
            path,
            entries: Vec::new(),
            selected: 0,
            status: Some(tr("Connecting").to_owned()),
            filter: None,
            editing: None,
            theme,
            focus: cx.focus_handle(),
            generation: 0,
            root: false,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn client(&self) -> Option<SharedClient> {
        self.client.clone()
    }

    /// The connection is ready, or failed with a message.
    pub(crate) fn connected(
        &mut self,
        client: Result<SharedClient, String>,
        cx: &mut Context<Self>,
    ) {
        match client {
            Ok(client) => {
                self.client = Some(client);
                let path = self.path.clone();
                self.navigate(path, cx);
            }
            Err(error) => {
                self.status = Some(format!("SFTP: {error}"));
                cx.notify();
            }
        }
    }

    /// Lists `path` off the UI thread.
    pub(crate) fn navigate(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        self.generation += 1;
        let generation = self.generation;
        self.status = Some(tr("Loading").to_owned());
        self.editing = None;
        cx.notify();
        let listed = path.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    client
                        .lock()
                        .map_err(|_| tr("The SFTP client failed").to_owned())?
                        .list(&listed)
                        .map_err(|error| crate::sftp::error_text(&error))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation {
                    return;
                }
                match result {
                    Ok(mut entries) => {
                        sftp_format::sort(&mut entries);
                        this.entries = entries;
                        this.path = path;
                        this.selected = 0;
                        this.status = None;
                    }
                    Err(error) => this.status = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// SFTP now runs as root.
    pub(crate) fn elevated(&mut self, client: SharedClient, cx: &mut Context<Self>) {
        self.client = Some(client);
        self.root = true;
        self.refresh(cx);
    }

    pub(crate) const fn is_root(&self) -> bool {
        self.root
    }

    pub(crate) fn show_error(&mut self, error: &str, cx: &mut Context<Self>) {
        self.status = Some(format!("SFTP: {error}"));
        cx.notify();
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        self.navigate(path, cx);
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let filter = self.filter.as_deref().map(str::to_lowercase);
        let mut rows = Vec::new();
        if self.path != "/" && filter.as_deref().is_none_or(str::is_empty) {
            rows.push(Row::GoUp);
        }
        rows.extend(
            self.entries
                .iter()
                .filter(|entry| {
                    filter
                        .as_deref()
                        .is_none_or(|filter| entry.name.to_lowercase().contains(filter))
                })
                .map(Row::Entry),
        );
        rows
    }

    /// The selected entry's full path and whether it is a directory.
    pub(crate) fn selected_entry(&self) -> Option<(String, bool)> {
        match self.rows().get(self.selected)? {
            Row::GoUp => None,
            Row::Entry(entry) => Some((sftp_format::join(&self.path, &entry.name), entry.is_dir)),
        }
    }

    fn open_row(&mut self, index: usize, cx: &mut Context<Self>) {
        let target = match self.rows().get(index) {
            Some(Row::GoUp) => Some((sftp_format::parent(&self.path), true)),
            Some(Row::Entry(entry)) => {
                Some((sftp_format::join(&self.path, &entry.name), entry.is_dir))
            }
            None => None,
        };
        let Some((path, is_dir)) = target else {
            return;
        };
        if is_dir {
            self.navigate(path, cx);
        } else {
            // Tabby resolves links: a link to a directory opens it, otherwise it downloads.
            let is_link =
                matches!(self.rows().get(index), Some(Row::Entry(entry)) if entry.is_symlink);
            if is_link {
                self.open_link(path, cx);
            } else {
                cx.emit(SftpEvent::Download {
                    path,
                    is_dir: false,
                });
            }
        }
    }

    fn open_link(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let checked = path.clone();
        cx.spawn(async move |this, cx| {
            let is_dir = cx
                .background_executor()
                .spawn(async move {
                    client
                        .lock()
                        .ok()
                        .and_then(|client| client.is_dir(&checked).ok())
                        .unwrap_or(false)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if is_dir {
                    this.navigate(path, cx);
                } else {
                    cx.emit(SftpEvent::Download {
                        path,
                        is_dir: false,
                    });
                }
            });
        })
        .detach();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let typed = keystroke
            .key_char
            .clone()
            .filter(|text| !text.chars().any(char::is_control))
            .filter(|_| !keystroke.modifiers.control && !keystroke.modifiers.alt);
        if let Some(text) = &mut self.editing {
            match keystroke.key.as_str() {
                "escape" => self.editing = None,
                "enter" => {
                    let path = text.trim().to_owned();
                    if path.starts_with('/') {
                        self.navigate(path, cx);
                    }
                }
                "backspace" => {
                    text.pop();
                }
                _ => {
                    if let Some(typed) = typed {
                        text.push_str(&typed);
                    }
                }
            }
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let count = self.rows().len();
        match keystroke.key.as_str() {
            "escape" if self.filter.is_some() => self.filter = None,
            "escape" => cx.emit(SftpEvent::Close),
            "up" if count > 0 => self.selected = (self.selected + count - 1) % count,
            "down" if count > 0 => self.selected = (self.selected + 1) % count,
            "enter" if !event.is_held => self.open_row(self.selected, cx),
            "delete" => {
                if let Some((path, _)) = self.selected_entry() {
                    cx.emit(SftpEvent::Delete { path });
                }
            }
            "backspace" if self.filter.is_some() => {
                if let Some(filter) = &mut self.filter {
                    filter.pop();
                }
                self.selected = 0;
            }
            _ => match (&mut self.filter, typed) {
                (Some(filter), Some(typed)) => {
                    filter.push_str(&typed);
                    self.selected = 0;
                }
                _ => return,
            },
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        action: fn(&mut Self, &mut Context<Self>),
    ) -> impl IntoElement + use<> {
        div()
            .id(id)
            .px_2()
            .py_1()
            .rounded(px(4.0))
            .cursor_pointer()
            .text_color(rgb(self.theme.foreground))
            .hover(|style| style.bg(crate::chrome::hover_overlay()))
            .child(tr(label))
            .on_click(cx.listener(move |this, _, _, cx| {
                action(this, cx);
                cx.notify();
            }))
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = self.theme;
        let mut crumbs = div()
            .id("sftp-breadcrumb")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .on_click(cx.listener(|this, event: &gpui::ClickEvent, _, cx| {
                // A double click edits the path, as Tabby.
                if event.click_count() >= 2 {
                    this.editing = Some(this.path.clone());
                    cx.notify();
                }
            }))
            .child(
                div()
                    .id("sftp-crumb-root")
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .child(if self.root { "SFTP (root)" } else { "SFTP" })
                    .on_click(cx.listener(|this, _, _, cx| this.navigate("/".to_owned(), cx))),
            );
        for (index, (label, path)) in sftp_format::breadcrumb(&self.path).into_iter().enumerate() {
            crumbs = crumbs
                .child(div().text_color(rgb(theme.muted)).child("/"))
                .child(
                    div()
                        .id(("sftp-crumb", index))
                        .cursor_pointer()
                        .child(label)
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.navigate(path.clone(), cx)),
                        ),
                );
        }
        let location = match &self.editing {
            Some(text) => div()
                .flex_1()
                .px_2()
                .bg(rgb(theme.background))
                .border_1()
                .border_color(rgb(theme.accent))
                .child(format!("{text}▏"))
                .into_any_element(),
            None => div().flex_1().child(crumbs).into_any_element(),
        };
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(theme.chrome))
            .child(location)
            .child(self.button("sftp-refresh", "Refresh", cx, Self::refresh))
            .when(self.filter.is_none(), |row| {
                row.child(self.button("sftp-filter", "Filter", cx, |this, _| {
                    this.filter = Some(String::new());
                }))
            })
            .child(self.button("sftp-mkdir", "Create directory", cx, |_, cx| {
                cx.emit(SftpEvent::CreateDirectory);
            }))
            .child(self.button("sftp-upload", "Upload files", cx, |_, cx| {
                cx.emit(SftpEvent::UploadFiles);
            }))
            .child(
                self.button("sftp-upload-folder", "Upload folder", cx, |_, cx| {
                    cx.emit(SftpEvent::UploadFolder);
                }),
            )
            .when(!self.root, |row| {
                row.child(self.button("sftp-sudo", "Sudo", cx, |_, cx| {
                    cx.emit(SftpEvent::Elevate);
                }))
            })
            .child(
                div()
                    .id("sftp-close")
                    .px_2()
                    .cursor_pointer()
                    .child(
                        svg()
                            .path(icons::CLOSE)
                            .size(px(10.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(SftpEvent::Close))),
            )
    }

    fn render_row(
        &self,
        index: usize,
        row: &Row<'_>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = self.theme;
        let (icon, name, details) = match row {
            Row::GoUp => (icons::LEVEL_UP, tr("Go up").to_owned(), None),
            Row::Entry(entry) => {
                let icon = if entry.is_dir {
                    icons::FOLDER
                } else if entry.is_symlink {
                    icons::LINK
                } else {
                    icons::FILE
                };
                let size = (!entry.is_dir).then(|| sftp_format::size(entry.size));
                (
                    icon,
                    entry.name.clone(),
                    Some((
                        size,
                        sftp_format::date(entry.modified),
                        sftp_format::mode(entry),
                    )),
                )
            }
        };
        let menu_entry = match row {
            Row::GoUp => None,
            Row::Entry(entry) => Some((sftp_format::join(&self.path, &entry.name), entry.is_dir)),
        };
        let detail = |text: String, width: f32| {
            div()
                .flex_none()
                .w(px(width))
                .text_size(px(12.0))
                .text_color(rgb(theme.muted))
                .child(text)
        };
        let mut item = div()
            .id(("sftp-row", index))
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .px_3()
            .py(px(3.0))
            .cursor_pointer()
            .hover(|style| style.bg(crate::chrome::hover_overlay()))
            .child(
                svg()
                    .path(icon)
                    .flex_none()
                    .size(px(14.0))
                    .text_color(rgb(theme.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(name),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = index;
                this.open_row(index, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.selected = index;
                    cx.emit(SftpEvent::Menu {
                        entry: menu_entry.clone(),
                    });
                }),
            );
        if let Some((size, date, mode)) = details {
            item = item
                .child(detail(size.unwrap_or_default(), 100.0))
                .child(detail(date, 150.0))
                .child(detail(mode, 110.0));
        }
        if index == self.selected {
            item = item
                .bg(rgb(theme.selection_bg))
                .text_color(rgb(theme.selection_fg));
        }
        item
    }
}

impl Render for SftpPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let header = self.render_header(cx);
        let rows = self.rows();
        let mut list = div()
            .id("sftp-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, _, _, cx| cx.emit(SftpEvent::Menu { entry: None })),
            );
        if let Some(filter) = &self.filter {
            list = list.child(
                div()
                    .px_3()
                    .py_1()
                    .text_color(rgb(theme.muted))
                    .child(SharedString::from(format!("Filter: {filter}▏"))),
            );
        }
        if let Some(status) = &self.status {
            list = list.child(
                div()
                    .px_3()
                    .py_2()
                    .text_color(rgb(theme.muted))
                    .child(status.clone()),
            );
        } else if rows.is_empty() {
            let text = match &self.filter {
                Some(filter) if !filter.is_empty() => tr_with(
                    "No files match the filter \"{filter}\"",
                    &[("filter", filter)],
                ),
                _ => String::new(),
            };
            list = list.child(div().px_3().py_2().text_color(rgb(theme.muted)).child(text));
        }
        if self.status.is_none() {
            let rendered: Vec<_> = rows
                .iter()
                .enumerate()
                .map(|(index, row)| self.render_row(index, row, cx))
                .collect();
            list = list.children(rendered);
        }
        div()
            .id("sftp-panel")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .absolute()
            .left_0()
            .bottom_0()
            .w_full()
            .h(relative(0.8))
            .flex()
            .flex_col()
            .bg(rgb(theme.panel))
            .border_t_1()
            .border_color(rgb(theme.chrome))
            .font(font(FONT_FAMILY))
            .text_size(px(13.0))
            .text_color(rgb(theme.foreground))
            .child(header)
            .child(list)
    }
}

/// Opens SFTP on `session`'s connection, off the UI thread.
pub(crate) fn connect(session: &Arc<dt_mod_ssh::SshSession>) -> Result<SharedClient, String> {
    let stream = session
        .open_subsystem("sftp")
        .map_err(|error| crate::ssh::error_text(&error))?;
    SftpClient::over(stream)
        .map(|client| Arc::new(Mutex::new(client)))
        .map_err(|error| crate::sftp::error_text(&error))
}
