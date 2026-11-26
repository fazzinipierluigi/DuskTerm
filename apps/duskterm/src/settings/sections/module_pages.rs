//! Settings pages of list modules, as Tabby plugins add their own tab: Quick commands and
//! Highlight. Each entry is a row (Enter deletes it after a confirmation) and the last row adds
//! one through a few questions in Tabby's selector.

use crate::selector::{Selector, SelectorEvent};
use crate::settings::{Settings, SettingsEvent};
use crate::settings_model::Section;
use dt_core::i18n::tr;
use dt_core::selector::SelectorOption;
use gpui::{AppContext, Context, Window};

/// One question of the Add chain: free text, fixed choices, or both.
struct Step {
    placeholder: &'static str,
    choices: &'static [(&'static str, &'static str)],
    free: bool,
}

const QUICK_STEPS: [Step; 3] = [
    Step {
        placeholder: "Name",
        choices: &[],
        free: true,
    },
    Step {
        placeholder: "Text to type",
        choices: &[],
        free: true,
    },
    Step {
        placeholder: "After the text",
        choices: &[("type", "Only type it"), ("run", "Type it and press Enter")],
        free: false,
    },
];

/// Tabby's tab colors double as highlight colors; any `#rrggbb` may be typed.
const HIGHLIGHT_STEPS: [Step; 3] = [
    Step {
        placeholder: "Word or pattern",
        choices: &[],
        free: true,
    },
    Step {
        placeholder: "Color",
        choices: &[
            ("#d9534f", "Red"),
            ("#5cb85c", "Green"),
            ("#ffd500", "Yellow"),
            ("#0275d8", "Blue"),
            ("#613d7c", "Purple"),
            ("#f0ad4e", "Orange"),
        ],
        free: true,
    },
    Step {
        placeholder: "Match",
        choices: &[("text", "Plain text"), ("regex", "Regular expression")],
        free: false,
    },
];

/// The module, the array key and the questions of a list page.
const fn page(section: Section) -> Option<(&'static str, &'static str, &'static [Step])> {
    match section {
        Section::QuickCommands => Some(("quick-cmds", "commands", &QUICK_STEPS)),
        Section::Highlight => Some(("highlight", "rules", &HIGHLIGHT_STEPS)),
        _ => None,
    }
}

/// An Add in progress: the answers so far.
pub(in crate::settings) struct AddChain {
    section: Section,
    answers: Vec<String>,
}

impl Settings {
    fn module_entries(&self, section: Section) -> Vec<toml::Table> {
        let Some((module, key, _)) = page(section) else {
            return Vec::new();
        };
        self.config
            .module_settings
            .get(module)
            .and_then(|table| table.get(key))
            .and_then(toml::Value::as_array)
            .map_or_else(Vec::new, |items| {
                items
                    .iter()
                    .filter_map(toml::Value::as_table)
                    .cloned()
                    .collect()
            })
    }

    fn set_module_entries(&mut self, section: Section, entries: Vec<toml::Table>) {
        let Some((module, key, _)) = page(section) else {
            return;
        };
        let items = entries.into_iter().map(toml::Value::Table).collect();
        crate::settings_model::set_module_value(
            &mut self.config,
            module,
            key,
            toml::Value::Array(items),
        );
    }

    /// The rows of a list page: its entries, then Add.
    pub(in crate::settings) fn module_rows(&self, section: Section) -> Vec<(String, String)> {
        let text = |entry: &toml::Table, key: &str| {
            entry
                .get(key)
                .and_then(toml::Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let mut rows: Vec<(String, String)> = self
            .module_entries(section)
            .iter()
            .map(|entry| match section {
                Section::QuickCommands => (text(entry, "name"), text(entry, "text")),
                _ => (text(entry, "text"), text(entry, "color")),
            })
            .collect();
        let add = if section == Section::QuickCommands {
            "Add a command"
        } else {
            "Add a rule"
        };
        rows.push((tr(add).to_owned(), String::new()));
        rows
    }

    /// Enter on a row: Add starts the questions, an entry asks before it is deleted.
    pub(in crate::settings) fn module_row_activated(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let section = self.current();
        let count = self.module_entries(section).len();
        if self.row >= count {
            self.add_chain = Some(AddChain {
                section,
                answers: Vec::new(),
            });
            return self.next_chain_step(window, cx);
        }
        let index = self.row;
        let options = vec![
            SelectorOption {
                id: String::new(),
                name: tr("Cancel").to_owned(),
                ..SelectorOption::default()
            },
            SelectorOption {
                id: "delete".to_owned(),
                name: tr("Delete").to_owned(),
                weight: 1,
                ..SelectorOption::default()
            },
        ];
        self.open_module_selector("Delete?", options, window, cx, move |this, id, _, cx| {
            if id == "delete" {
                let mut entries = this.module_entries(section);
                if index < entries.len() {
                    entries.remove(index);
                    this.set_module_entries(section, entries);
                    cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                }
            }
        });
    }

    fn next_chain_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(chain) = &self.add_chain else {
            return;
        };
        let Some((_, _, steps)) = page(chain.section) else {
            return;
        };
        let Some(step) = steps.get(chain.answers.len()) else {
            return self.finish_chain(cx);
        };
        let mut options: Vec<SelectorOption> = step
            .choices
            .iter()
            .enumerate()
            .map(|(index, (id, name))| SelectorOption {
                id: (*id).to_owned(),
                name: tr(name).to_owned(),
                description: id.starts_with('#').then(|| (*id).to_owned()),
                weight: i32::try_from(index).unwrap_or_default(),
                ..SelectorOption::default()
            })
            .collect();
        if step.free {
            options.push(SelectorOption {
                id: "free".to_owned(),
                free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                weight: 100,
                ..SelectorOption::default()
            });
        }
        self.open_module_selector(
            step.placeholder,
            options,
            window,
            cx,
            |this, id, query, cx| {
                let answer = if id == "free" { query.trim() } else { id };
                if let Some(chain) = this.add_chain.as_mut() {
                    chain.answers.push(answer.to_owned());
                }
                cx.notify();
            },
        );
    }

    fn finish_chain(&mut self, cx: &mut Context<Self>) {
        let Some(chain) = self.add_chain.take() else {
            return;
        };
        let answer = |index: usize| chain.answers.get(index).cloned().unwrap_or_default();
        if answer(0).is_empty() || answer(1).is_empty() {
            return;
        }
        let mut entry = toml::Table::new();
        if chain.section == Section::QuickCommands {
            entry.insert("name".to_owned(), toml::Value::String(answer(0)));
            entry.insert("text".to_owned(), toml::Value::String(answer(1)));
            entry.insert("run".to_owned(), toml::Value::Boolean(answer(2) == "run"));
        } else {
            entry.insert("text".to_owned(), toml::Value::String(answer(0)));
            entry.insert("color".to_owned(), toml::Value::String(answer(1)));
            entry.insert(
                "regex".to_owned(),
                toml::Value::Boolean(answer(2) == "regex"),
            );
        }
        let mut entries = self.module_entries(chain.section);
        entries.push(entry);
        self.set_module_entries(chain.section, entries);
        cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
    }

    /// Shows Tabby's selector over the page; `chosen` gets the id and the typed text. The Add
    /// chain moves on after each answer and stops on Escape.
    fn open_module_selector(
        &mut self,
        placeholder: &str,
        options: Vec<SelectorOption>,
        window: &mut Window,
        cx: &mut Context<Self>,
        chosen: impl Fn(&mut Self, &str, &str, &mut Context<Self>) + 'static,
    ) {
        let theme = self.theme;
        let selector = cx.new(|cx| Selector::new(placeholder, options, theme, window, cx));
        let subscription = cx.subscribe_in(&selector, window, move |this, _, event, window, cx| {
            this.base_selector = None;
            window.focus(&this.focus);
            match event {
                SelectorEvent::Chosen { id, query } => {
                    chosen(this, id, query, cx);
                    if this.add_chain.is_some() {
                        this.next_chain_step(window, cx);
                    }
                }
                SelectorEvent::Dismissed => this.add_chain = None,
            }
            this.dump(cx);
            cx.notify();
        });
        self.base_selector = Some((selector, subscription));
        cx.notify();
    }
}

/// Plugins, Available: the repository URL and ref fields of the installer.
pub(in crate::settings) struct InstallFields {
    url: gpui::Entity<crate::text_field::TextField>,
    reference: gpui::Entity<crate::text_field::TextField>,
    _events: [gpui::Subscription; 2],
}

impl Settings {
    /// Shows the Plugins page's installer with the URL field focused (the palette entry).
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    pub(crate) fn show_plugin_install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_section(Section::Plugins, cx);
        self.plugins_tab = 0;
        self.ensure_install_fields(window, cx);
        self.install_focused = true;
        if let Some(fields) = &self.plugin_install {
            window.focus(&fields.url.read(cx).focus_handle());
        }
        cx.notify();
    }

    /// The URL field's focus while the installer holds the keyboard.
    pub(in crate::settings) fn install_focus(&self, cx: &gpui::App) -> Option<gpui::FocusHandle> {
        let fields = self.plugin_install.as_ref()?;
        (self.install_focused && self.current() == Section::Plugins && self.plugins_tab == 0)
            .then(|| fields.url.read(cx).focus_handle())
    }

    /// The installer's spinner and last notice, from the workspace.
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    pub(crate) fn set_plugin_status(
        &mut self,
        status: crate::settings::PluginStatus,
        cx: &mut Context<Self>,
    ) {
        if self.plugin_status != status {
            self.plugin_status = status;
            cx.notify();
        }
    }

    /// Makes the URL and ref fields the first time the Available tab shows. Tab moves between
    /// them, Enter in either starts the install.
    pub(in crate::settings) fn ensure_install_fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::text_field::{TextField, TextFieldEvent};
        if self.plugin_install.is_some() {
            return;
        }
        let theme = self.theme;
        let url = cx.new(|cx| TextField::new("", tr("Repository URL"), theme, cx));
        let reference =
            cx.new(|cx| TextField::new("", tr("Branch, tag or commit (optional)"), theme, cx));
        let other = reference.clone();
        let url_events = cx.subscribe_in(
            &url,
            window,
            move |this, _, event, window, cx| match event {
                TextFieldEvent::Submit => this.submit_plugin_install(cx),
                TextFieldEvent::Next { .. } => window.focus(&other.read(cx).focus_handle()),
                TextFieldEvent::Cancel => this.leave_install_fields(window),
                TextFieldEvent::Changed => {}
            },
        );
        let other = url.clone();
        let reference_events = cx.subscribe_in(
            &reference,
            window,
            move |this, _, event, window, cx| match event {
                TextFieldEvent::Submit => this.submit_plugin_install(cx),
                TextFieldEvent::Next { .. } => window.focus(&other.read(cx).focus_handle()),
                TextFieldEvent::Cancel => this.leave_install_fields(window),
                TextFieldEvent::Changed => {}
            },
        );
        self.plugin_install = Some(InstallFields {
            url,
            reference,
            _events: [url_events, reference_events],
        });
    }

    /// Escape in a field: the page gets the keyboard back.
    fn leave_install_fields(&mut self, window: &mut Window) {
        self.install_focused = false;
        window.focus(&self.focus);
    }

    /// "Get": asks the workspace to fetch the plugin, unless a fetch is already running.
    pub(in crate::settings) fn submit_plugin_install(&mut self, cx: &mut Context<Self>) {
        let Some(fields) = &self.plugin_install else {
            return;
        };
        let url = fields.url.read(cx).text().trim().to_owned();
        let reference = fields.reference.read(cx).text().trim().to_owned();
        if url.is_empty() || self.plugin_status.busy.is_some() {
            return;
        }
        cx.emit(SettingsEvent::InstallPlugin { url, reference });
    }

    /// The installer: URL and ref fields with "Get", then the fetch in progress with its spinner
    /// and Cancel, or the last result.
    pub(in crate::settings) fn render_plugin_install(&self, cx: &mut Context<Self>) -> gpui::Div {
        use gpui::{
            Animation, AnimationExt as _, Hsla, InteractiveElement as _, ParentElement as _,
            StatefulInteractiveElement as _, Styled as _, Transformation, div, percentage,
            prelude::FluentBuilder as _, px, rgb,
        };
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.55);
        let button = |id: &'static str, label: &str| {
            div()
                .id(id)
                .flex_none()
                .px_3()
                .py(px(5.0))
                .rounded(px(4.0))
                .cursor_pointer()
                .bg(Hsla::from(rgb(theme.foreground)).opacity(0.08))
                .hover(|button| button.bg(Hsla::from(rgb(theme.foreground)).opacity(0.14)))
                .child(tr(label).to_owned())
        };
        let mut page = div()
            .flex()
            .flex_col()
            .gap_2()
            .mt_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(tr("Install from a git repository").to_owned()),
            )
            .child(div().text_size(px(12.0)).text_color(muted).child(tr(
                "Only the manifest and the component are downloaded; nothing from the repository is built or run.",
            )));
        let Some(fields) = &self.plugin_install else {
            return page;
        };
        let busy = self.plugin_status.busy.clone();
        page = page.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().child(fields.url.clone()))
                .child(div().w(px(220.0)).child(fields.reference.clone()))
                .when(busy.is_none(), |line| {
                    line.child(
                        button("plugin-get", "Get")
                            .bg(rgb(theme.accent))
                            .text_color(rgb(theme.background))
                            .on_click(cx.listener(|this, _, _, cx| this.submit_plugin_install(cx))),
                    )
                }),
        );
        if let Some(label) = busy {
            page = page.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        gpui::svg()
                            .path(crate::icons::LOADER)
                            .size(px(14.0))
                            .text_color(rgb(theme.accent))
                            .with_animation(
                                "plugin-spinner",
                                Animation::new(std::time::Duration::from_secs(1)).repeat(),
                                |icon, delta| {
                                    icon.with_transformation(Transformation::rotate(percentage(
                                        delta,
                                    )))
                                },
                            ),
                    )
                    .child(div().flex_1().min_w_0().child(label))
                    .child(button("plugin-cancel", "Cancel").on_click(
                        cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::CancelPluginJob)),
                    )),
            );
        } else if let Some(notice) = self.plugin_status.notice.clone() {
            let color = if self.plugin_status.error {
                rgb(theme.ansi[1]).into()
            } else {
                muted
            };
            page = page.child(div().text_color(color).child(notice));
        }
        page
    }
}
