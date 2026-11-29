//! Profiles & connections, as Tabby's `profilesSettingsTab`: the Profiles and Advanced tabs, the
//! default profile, the filter, the New menu, the group tree, and the editors and message boxes.

use super::super::{Settings, SettingsEvent};
use crate::group_editor::{GroupEditor, GroupEditorEvent};
use crate::icons;
use crate::message_box::{MessageBox, MessageBoxEvent};
use crate::profile_editor::{EditorPick, ProfileEditor, ProfileEditorEvent};
use crate::profiles_page::{BUILT_IN, TreeRow, delete_group, parent_choices, tree_rows};
use crate::selector::{Selector, SelectorEvent};
use crate::settings_model::PROFILES_ADVANCED;
use crate::settings_ui::{MenuEntry, any, nav_tab, nav_tabs, select_button, select_menu};
use dt_config::{ProfileConfig, ProfileGroup};
use dt_core::i18n::{tr, tr_with};
use dt_core::profile_form::{self, FieldId, ProfileForm, ProfileKind};
use dt_core::profile_selector::{
    TypeColor, base_profile_options, describe, type_color, type_label,
};
use dt_core::profiles::Profile;
use gpui::{
    AnyElement, AppContext, Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement,
    SharedString, StatefulInteractiveElement, Styled, Window, deferred, div,
    prelude::FluentBuilder, px, rgb, svg,
};

/// One keyboard row of the Profiles tab.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::settings) enum PageRow {
    Tabs,
    DefaultProfile,
    New,
    Tree(TreeRow),
}

/// The open dropdown of the Profiles tab.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::settings) enum PageMenu {
    DefaultProfile,
    New,
    /// The ⋮ menu of a profile: Duplicate, Hide or Show, Delete.
    Profile(String),
    /// Edit and Delete of a user group (Tabby's pencil and trash).
    Group(String),
}

/// What a message box answers.
#[derive(Clone, Debug)]
pub(in crate::settings) enum PendingAsk {
    Profile(String),
    Group(String),
    GroupProfiles(String),
    /// A custom UI theme of the theme editor.
    Theme(String),
}

impl Settings {
    fn is_hidden(&self, id: &str) -> bool {
        self.config
            .profile_blacklist
            .iter()
            .any(|hidden| hidden == id)
    }

    fn find_profile(&self, id: &str) -> Option<ProfileConfig> {
        self.config
            .profiles
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .or_else(|| {
                self.builtin
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| ProfileConfig {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        command: p.command.clone(),
                        ..ProfileConfig::default()
                    })
            })
    }

    fn group_name(&self, id: &str) -> String {
        self.config
            .groups
            .iter()
            .find(|g| g.id == id)
            .map_or_else(|| id.to_owned(), |g| g.name.clone())
    }

    /// The rows the keyboard moves through on Profiles & connections.
    pub(in crate::settings) fn page_rows(&self, cx: &gpui::App) -> Vec<PageRow> {
        if self.profiles_tab == 1 {
            return std::iter::once(PageRow::Tabs).collect();
        }
        let filter = self.filter.read(cx).text().to_owned();
        let mut rows = vec![PageRow::Tabs, PageRow::DefaultProfile, PageRow::New];
        rows.extend(
            tree_rows(&self.config, &self.builtin, &self.collapsed, &filter)
                .into_iter()
                .map(PageRow::Tree),
        );
        rows
    }

    /// The dump label of a row, for the real-key flows.
    pub(in crate::settings) fn page_row_label(&self, row: &PageRow) -> String {
        match row {
            PageRow::Tabs => "tabs".to_owned(),
            PageRow::DefaultProfile => "Default profile for new tabs".to_owned(),
            PageRow::New => "New".to_owned(),
            PageRow::Tree(TreeRow::Group { name, .. }) => format!("group:{name}"),
            PageRow::Tree(TreeRow::Profile { id, .. }) => format!(
                "profile:{}",
                self.find_profile(id).map_or_else(String::new, |p| p.name)
            ),
        }
    }

    // --- actions ---------------------------------------------------------------------------

    pub(in crate::settings) fn open_editor(
        &mut self,
        mut form: ProfileForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The editor shows group names; the config keeps group ids.
        let group = form.value(FieldId::Group).to_owned();
        if !group.is_empty() {
            form.set(FieldId::Group, &self.group_name(&group));
        }
        let (config, theme) = (self.config.clone(), self.theme);
        let editor = cx.new(|cx| ProfileEditor::new(form, config, theme, window, cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            match event {
                ProfileEditorEvent::Focused => {
                    this.dump(cx);
                    return;
                }
                ProfileEditorEvent::SetPassword(target) => {
                    cx.emit(SettingsEvent::SetSshPassword(target.clone()));
                    return;
                }
                ProfileEditorEvent::ForgetPassword(target) => {
                    cx.emit(SettingsEvent::ForgetSshPassword(target.clone()));
                    return;
                }
                ProfileEditorEvent::Pick(pick) => {
                    this.open_editor_pick(*pick, window, cx);
                    return;
                }
                _ => {}
            }
            if let ProfileEditorEvent::Saved(profile) = event {
                let mut profile = (**profile).clone();
                if let Some(name) = profile.group.clone().filter(|name| !name.is_empty()) {
                    let existing = this.config.groups.iter().find(|g| g.name == name);
                    let id = if let Some(group) = existing {
                        group.id.clone()
                    } else {
                        // A name typed in the Group dropdown creates the group, as Tabby.
                        let id = new_group_id(&this.config, &name);
                        this.config.groups.push(dt_config::ProfileGroup {
                            id: id.clone(),
                            name,
                            ..dt_config::ProfileGroup::default()
                        });
                        id
                    };
                    profile.group = Some(id);
                }
                profile_form::save(&mut this.config, profile);
                cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
            }
            this.editor = None;
            window.focus(&this.focus);
            this.dump(cx);
            cx.notify();
        });
        self.editor = Some((editor, subscription));
        cx.notify();
    }

    /// The editor's Group or Icon dropdown, shown over the editor with Tabby's search.
    fn open_editor_pick(&mut self, pick: EditorPick, window: &mut Window, cx: &mut Context<Self>) {
        let Some((editor, _)) = &self.editor else {
            return;
        };
        let editor = editor.clone();
        let options = editor.read(cx).pick_options(pick);
        let placeholder = match pick {
            EditorPick::Group => "Search groups",
            EditorPick::Icon => "Search icons",
            EditorPick::Connection => "Connection",
            EditorPick::JumpHost => "Jump host",
        };
        let theme = self.theme;
        let selector = cx.new(|cx| Selector::new(placeholder, options, theme, window, cx));
        let subscription = cx.subscribe_in(&selector, window, move |this, _, event, window, cx| {
            this.base_selector = None;
            editor.update(cx, |editor, cx| match event {
                SelectorEvent::Chosen { id, query } => {
                    editor.apply_pick(pick, id, query, window, cx);
                }
                SelectorEvent::Dismissed => editor.refocus(window),
            });
            cx.notify();
        });
        self.base_selector = Some((selector, subscription));
        cx.notify();
    }

    /// Tabby's New profile: choose a template or an existing profile as the base.
    fn new_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let builtin: Vec<Profile> = self
            .builtin
            .iter()
            .map(|p| Profile {
                id: p.id.clone(),
                name: p.name.clone(),
                command: p.command.clone(),
                builtin: true,
                ..Profile::default()
            })
            .collect();
        let off = crate::modules::off_kinds(|id| crate::modules::enabled_in(&self.config, id));
        let options = base_profile_options(&self.config, &builtin, &off);
        let theme = self.theme;
        let selector = cx.new(|cx| {
            Selector::new(
                "Select a base profile to use as a template",
                options,
                theme,
                window,
                cx,
            )
        });
        let subscription = cx.subscribe_in(&selector, window, |this, _, event, window, cx| {
            this.base_selector = None;
            window.focus(&this.focus);
            if let SelectorEvent::Chosen { id, .. } = event {
                let form = match id.as_str() {
                    "template:ssh" => Some(ProfileForm::new(ProfileKind::Ssh)),
                    "template:telnet" => Some(ProfileForm::new(ProfileKind::Telnet)),
                    "template:serial" => Some(ProfileForm::new(ProfileKind::Serial)),
                    other => other
                        .strip_prefix("profile:")
                        .and_then(|id| this.copy_form(id)),
                };
                if let Some(form) = form {
                    this.open_editor(form, window, cx);
                }
            }
            cx.notify();
        });
        self.base_selector = Some((selector, subscription));
        cx.notify();
    }

    /// The editor form for a copy: `{name} copy` for custom profiles, the name for built-in ones.
    fn copy_form(&self, id: &str) -> Option<ProfileForm> {
        let profile = self.find_profile(id)?;
        let custom = self.config.profiles.iter().any(|p| p.id == id);
        let name = if custom {
            format!("{} copy", profile.name)
        } else {
            profile.name.clone()
        };
        Some(ProfileForm::copy_of(&profile, &name))
    }

    fn edit_profile(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(profile) = self.config.profiles.iter().find(|p| p.id == id) {
            let form = ProfileForm::edit(profile);
            self.open_editor(form, window, cx);
        }
    }

    fn set_hidden(&mut self, id: &str, hidden: bool, cx: &mut Context<Self>) {
        self.config.profile_blacklist.retain(|entry| entry != id);
        if hidden {
            self.config.profile_blacklist.push(id.to_owned());
        }
        cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        cx.notify();
    }

    fn toggle_group(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.collapsed.iter().any(|k| k == key) {
            self.collapsed.retain(|k| k != key);
        } else {
            self.collapsed.push(key.to_owned());
        }
        cx.emit(SettingsEvent::Collapsed(self.collapsed.clone()));
        cx.notify();
    }

    fn open_group_editor(
        &mut self,
        group: ProfileGroup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parents = parent_choices(&self.config, &group.id);
        let theme = self.theme;
        let editor = cx.new(|cx| GroupEditor::new(group, parents, theme, window, cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if let GroupEditorEvent::Saved(group) = event {
                let mut group = group.clone();
                if group.id.is_empty() {
                    group.id = new_group_id(&this.config, &group.name);
                }
                if let Some(slot) = this.config.groups.iter_mut().find(|g| g.id == group.id) {
                    *slot = group;
                } else {
                    this.config.groups.push(group);
                }
                cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
            }
            this.group_editor = None;
            window.focus(&this.focus);
            this.dump(cx);
            cx.notify();
        });
        self.group_editor = Some((editor, subscription));
        cx.notify();
    }

    pub(in crate::settings) fn ask(
        &mut self,
        pending: PendingAsk,
        message: String,
        buttons: &[&str],
        default: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let cancel = default;
        let message_box =
            cx.new(|cx| MessageBox::new(message, buttons, default, cancel, theme, window, cx));
        let subscription =
            cx.subscribe_in(&message_box, window, move |this, _, event, window, cx| {
                this.message = None;
                window.focus(&this.focus);
                let MessageBoxEvent(choice) = *event;
                this.answer(pending.clone(), choice, window, cx);
                this.dump(cx);
                cx.notify();
            });
        self.message = Some((message_box, subscription));
        cx.notify();
    }

    fn answer(
        &mut self,
        pending: PendingAsk,
        choice: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match pending {
            // Buttons: Delete, Keep.
            PendingAsk::Profile(id) if choice == 0 => {
                if profile_form::delete(&mut self.config, &id) {
                    cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
                }
            }
            PendingAsk::Group(id) if choice == 0 => {
                let has_profiles = self
                    .config
                    .profiles
                    .iter()
                    .any(|p| p.group.as_deref() == Some(id.as_str()));
                if has_profiles {
                    self.ask(
                        PendingAsk::GroupProfiles(id),
                        "Delete the group's profiles?".to_owned(),
                        &["Move to \"Ungrouped\"", "Delete"],
                        0,
                        window,
                        cx,
                    );
                } else {
                    delete_group(&mut self.config, &id, false);
                    cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
                }
            }
            // Buttons: Move to "Ungrouped", Delete.
            PendingAsk::GroupProfiles(id) => {
                delete_group(&mut self.config, &id, choice == 1);
                cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
            }
            // Buttons: Delete, Keep.
            PendingAsk::Theme(name) => self.answer_theme_delete(&name, choice == 0, window, cx),
            _ => {}
        }
    }

    pub(in crate::settings) fn delete_profile(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self.config.profiles.iter().find(|p| p.id == id) else {
            return;
        };
        let message = tr_with("Delete \"{name}\"?", &[("name", &profile.name)]);
        self.ask(
            PendingAsk::Profile(id.to_owned()),
            message,
            &["Delete", "Keep"],
            1,
            window,
            cx,
        );
    }

    fn delete_group_asked(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let message = tr_with("Delete \"{name}\"?", &[("name", &self.group_name(key))]);
        self.ask(
            PendingAsk::Group(key.to_owned()),
            message,
            &["Delete", "Keep"],
            1,
            window,
            cx,
        );
    }

    /// Choices of the default profile dropdown: (group label, profile id or none, name).
    fn default_profile_choices(&self) -> Vec<(Option<&'static str>, String, String)> {
        let mut choices = Vec::new();
        for profile in &self.config.profiles {
            choices.push((
                Some("Custom Profiles"),
                profile.id.clone(),
                profile.name.clone(),
            ));
        }
        for profile in &self.builtin {
            choices.push((
                Some("Built-in Profiles"),
                profile.id.clone(),
                profile.name.clone(),
            ));
        }
        choices
    }

    fn page_menu_len(&self) -> usize {
        match &self.page_menu {
            Some(PageMenu::DefaultProfile) => self.default_profile_choices().len(),
            Some(PageMenu::New | PageMenu::Group(_)) => 2,
            Some(PageMenu::Profile(id)) => {
                if self.config.profiles.iter().any(|p| &p.id == id) {
                    3
                } else {
                    2
                }
            }
            None => 0,
        }
    }

    /// Picks entry `index` of the open page menu.
    fn pick_page_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.page_menu.take() else {
            return;
        };
        match menu {
            PageMenu::DefaultProfile => {
                if let Some((_, id, _)) = self.default_profile_choices().get(index) {
                    self.config.terminal.default_profile = Some(id.clone());
                    cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
                }
            }
            PageMenu::New if index == 0 => self.new_profile(window, cx),
            PageMenu::New => self.open_group_editor(
                ProfileGroup {
                    icon: Some("far fa-folder".to_owned()),
                    ..ProfileGroup::default()
                },
                window,
                cx,
            ),
            PageMenu::Profile(id) => match index {
                0 => {
                    if let Some(form) = self.copy_form(&id) {
                        self.open_editor(form, window, cx);
                    }
                }
                1 => {
                    let hidden = self.is_hidden(&id);
                    self.set_hidden(&id, !hidden, cx);
                }
                _ => self.delete_profile(&id, window, cx),
            },
            PageMenu::Group(key) => {
                if index == 0 {
                    if let Some(group) = self.config.groups.iter().find(|g| g.id == key).cloned() {
                        self.open_group_editor(group, window, cx);
                    }
                } else {
                    self.delete_group_asked(&key, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Keys on Profiles & connections. Returns false for keys the page does not use.
    pub(in crate::settings) fn on_profiles_key(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page_menu.is_some() {
            let count = self.page_menu_len();
            match key {
                "up" if count > 0 => self.menu_index = (self.menu_index + count - 1) % count,
                "down" if count > 0 => self.menu_index = (self.menu_index + 1) % count,
                "enter" | "space" => self.pick_page_menu(self.menu_index, window, cx),
                "escape" | "left" => self.page_menu = None,
                _ => {}
            }
            return true;
        }
        if self.profiles_tab == 1 {
            if self.row == 0 && matches!(key, "enter" | "space" | "left" | "right") {
                self.profiles_tab = 0;
                return true;
            }
            return false;
        }
        let rows = self.page_rows(cx);
        let Some(row) = rows.get(self.row).cloned() else {
            return false;
        };
        match (row, key) {
            (PageRow::Tabs, "enter" | "space" | "left" | "right") => self.profiles_tab = 1,
            (PageRow::DefaultProfile, "enter" | "space") => {
                self.menu_index = self
                    .config
                    .terminal
                    .default_profile
                    .as_ref()
                    .and_then(|id| {
                        self.default_profile_choices()
                            .iter()
                            .position(|c| &c.1 == id)
                    })
                    .unwrap_or(0);
                self.page_menu = Some(PageMenu::DefaultProfile);
            }
            (PageRow::New, "enter" | "space") => {
                self.menu_index = 0;
                self.page_menu = Some(PageMenu::New);
            }
            (PageRow::Tree(TreeRow::Group { key, .. }), "enter" | "space") => {
                self.toggle_group(&key, cx);
            }
            (
                PageRow::Tree(TreeRow::Group {
                    key,
                    editable: true,
                    ..
                }),
                "right",
            ) => {
                self.menu_index = 0;
                self.page_menu = Some(PageMenu::Group(key));
            }
            (
                PageRow::Tree(TreeRow::Group {
                    key,
                    editable: true,
                    ..
                }),
                "delete",
            ) => {
                self.delete_group_asked(&key, window, cx);
            }
            (
                PageRow::Tree(TreeRow::Profile {
                    id, builtin: false, ..
                }),
                "enter" | "space",
            ) => {
                self.edit_profile(&id, window, cx);
            }
            (PageRow::Tree(TreeRow::Profile { id, .. }), "right") => {
                self.menu_index = 0;
                self.page_menu = Some(PageMenu::Profile(id));
            }
            (
                PageRow::Tree(TreeRow::Profile {
                    id, builtin: false, ..
                }),
                "delete",
            ) => {
                self.delete_profile(&id, window, cx);
            }
            _ => return false,
        }
        true
    }

    // --- rendering -----------------------------------------------------------------------

    fn menu(&self, entries: Vec<MenuEntry>, cx: &mut Context<Self>) -> AnyElement {
        let menu = select_menu(entries, self.theme, |index, row| {
            row.on_click(cx.listener(move |this, _, window, cx| {
                this.pick_page_menu(index, window, cx);
            }))
        });
        deferred(
            div()
                .absolute()
                .top(px(34.0))
                .right_0()
                .occlude()
                .child(menu),
        )
        .with_priority(1)
        .into_any_element()
    }

    fn menu_entries(&self, labels: &[String]) -> Vec<MenuEntry> {
        labels
            .iter()
            .enumerate()
            .map(|(index, label)| MenuEntry::Choice {
                label: SharedString::from(tr(label).to_owned()),
                selected: false,
                highlighted: index == self.menu_index,
            })
            .collect()
    }

    fn badge(&self, profile: &ProfileConfig) -> Option<Div> {
        let label = type_label(profile);
        if label.is_empty() {
            return None;
        }
        let theme = self.theme;
        let color = match type_color(profile) {
            TypeColor::Secondary => theme.muted,
            TypeColor::Info => theme.info,
            TypeColor::Success => theme.success,
            TypeColor::Warning => theme.warning,
        };
        Some(
            div()
                .ml_1()
                .flex_none()
                .whitespace_nowrap()
                .px(px(6.0))
                .rounded(px(4.0))
                .bg(rgb(color))
                .text_color(rgb(theme.background))
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::BOLD)
                .child(label),
        )
    }

    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render_tree_row(
        &self,
        index: usize,
        row: &TreeRow,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.theme;
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.5);
        let reveal = |button: gpui::Stateful<Div>| {
            button
                .opacity(if selected { 1.0 } else { 0.0 })
                .group_hover("tree-row", |button| button.opacity(1.0))
        };
        let icon_button = |id: (&'static str, usize), icon: &'static str| {
            div()
                .id(id)
                .flex_none()
                .p(px(4.0))
                .rounded(px(3.0))
                .cursor_pointer()
                .hover(|b| b.bg(Hsla::from(rgb(theme.foreground)).opacity(0.1)))
                .child(
                    svg()
                        .path(icon)
                        .size(px(14.0))
                        .text_color(rgb(theme.foreground)),
                )
        };
        let base = |depth: usize| {
            div()
                .id(("tree-row", index))
                .group("tree-row")
                .relative()
                .flex()
                .items_center()
                .p_1()
                .pl(px(4.0
                    + 24.0
                        * f32::from(u16::try_from(depth).unwrap_or(u16::MAX))))
                .rounded(px(4.0))
                .cursor_pointer()
                .when(selected, |row| {
                    row.bg(Hsla::from(rgb(theme.foreground)).opacity(0.08))
                })
                .hover(|row| row.bg(Hsla::from(rgb(theme.foreground)).opacity(0.06)))
        };
        match row {
            TreeRow::Group {
                key,
                name,
                depth,
                collapsed,
                editable,
            } => {
                let (toggle_key, edit_key, delete_key) = (key.clone(), key.clone(), key.clone());
                let menu_open = self.page_menu == Some(PageMenu::Group(key.clone()));
                base(*depth)
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(&toggle_key, cx)))
                    .child(
                        svg()
                            .path(if *collapsed {
                                icons::FOLDER
                            } else {
                                icons::FOLDER_OPEN
                            })
                            .flex_none()
                            .size(px(16.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .child(
                        div()
                            .ml_3()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(name.clone()),
                    )
                    .when(*editable, |row| {
                        row.child(
                            reveal(icon_button(("group-edit", index), icons::PENCIL)).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(group) = this
                                        .config
                                        .groups
                                        .iter()
                                        .find(|g| g.id == edit_key)
                                        .cloned()
                                    {
                                        this.open_group_editor(group, window, cx);
                                    }
                                }),
                            ),
                        )
                        .child(
                            reveal(icon_button(("group-delete", index), icons::DELETE))
                                .ml_2()
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.delete_group_asked(&delete_key, window, cx);
                                })),
                        )
                    })
                    .when(menu_open, |row| {
                        row.child(self.menu(
                            self.menu_entries(&["Edit".to_owned(), "Delete".to_owned()]),
                            cx,
                        ))
                    })
                    .into_any_element()
            }
            TreeRow::Profile { id, depth, builtin } => {
                let Some(profile) = self.find_profile(id) else {
                    return div().into_any_element();
                };
                let hidden = self.is_hidden(id);
                let (edit_id, run_id, menu_id) = (id.clone(), id.clone(), id.clone());
                let custom = !builtin;
                let menu_open = self.page_menu == Some(PageMenu::Profile(id.clone()));
                let mut labels = vec![
                    "Duplicate".to_owned(),
                    if hidden { "Show" } else { "Hide" }.to_owned(),
                ];
                if custom {
                    labels.push("Delete".to_owned());
                }
                let icon_color = profile
                    .color
                    .as_deref()
                    .and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok())
                    .unwrap_or(theme.foreground);
                base(*depth)
                    .when(custom, |row| {
                        row.on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_profile(&edit_id, window, cx);
                        }))
                    })
                    .child(
                        svg()
                            .path(icons::for_font_awesome(profile.icon.as_deref()))
                            .ml_1()
                            .flex_none()
                            .size(px(14.0))
                            .text_color(rgb(icon_color)),
                    )
                    // Name and description share the row and end in an ellipsis when narrow.
                    .child(
                        div()
                            .ml_3()
                            .flex_shrink()
                            .min_w_0()
                            .truncate()
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .ml_2()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(muted)
                            .child(describe(&profile)),
                    )
                    .child(
                        reveal(icon_button(("profile-run", index), icons::RUN))
                            .ml_1()
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(SettingsEvent::RunProfile(run_id.clone()));
                            })),
                    )
                    .child(
                        reveal(icon_button(("profile-menu", index), icons::DOTS))
                            .ml_1()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.menu_index = 0;
                                this.page_menu = Some(PageMenu::Profile(menu_id.clone()));
                                cx.notify();
                            })),
                    )
                    .children(self.badge(&profile))
                    .when(hidden, |row| {
                        row.child(
                            svg()
                                .path(icons::EYE_OFF)
                                .flex_none()
                                .ml_1()
                                .size(px(14.0))
                                .text_color(rgb(theme.error)),
                        )
                    })
                    .when(menu_open, |row| {
                        row.child(self.menu(self.menu_entries(&labels), cx))
                    })
                    .into_any_element()
            }
        }
    }

    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(in crate::settings) fn render_profiles(&self, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let tabs = nav_tabs(vec![
            nav_tab("profiles-tab", "Profiles", self.profiles_tab == 0, theme)
                .when(self.row == 0, |tab| {
                    tab.bg(Hsla::from(rgb(theme.foreground)).opacity(0.05))
                })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.profiles_tab = 0;
                    cx.notify();
                })),
            nav_tab("advanced-tab", "Advanced", self.profiles_tab == 1, theme).on_click(
                cx.listener(|this, _, _, cx| {
                    this.profiles_tab = 1;
                    this.row = 0;
                    cx.notify();
                }),
            ),
        ]);
        if self.profiles_tab == 1 {
            return div()
                .flex()
                .flex_col()
                .child(tabs)
                .child(self.render_fields(PROFILES_ADVANCED, cx));
        }
        let rows = self.page_rows(cx);
        let selected_row = rows.get(self.row).cloned();
        // Default profile for new tabs.
        let default_label = self
            .config
            .terminal
            .default_profile
            .as_ref()
            .and_then(|id| self.find_profile(id))
            .map_or_else(|| "—".to_owned(), |p| p.name);
        let default_menu = (self.page_menu == Some(PageMenu::DefaultProfile)).then(|| {
            let mut entries = Vec::new();
            let mut last = None;
            for (index, (group, _, name)) in self.default_profile_choices().into_iter().enumerate()
            {
                if last != group {
                    last = group;
                    entries.push(MenuEntry::Group(SharedString::from(
                        group.unwrap_or_default(),
                    )));
                }
                entries.push(MenuEntry::Choice {
                    label: name.into(),
                    selected: false,
                    highlighted: index == self.menu_index,
                });
            }
            self.menu(entries, cx)
        });
        let default_line = crate::settings_ui::form_line(
            tr("Default profile for new tabs"),
            None,
            div()
                .relative()
                .child(
                    select_button("default-profile", default_label, true, theme).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.row = 1;
                            this.menu_index = 0;
                            this.page_menu = if this.page_menu == Some(PageMenu::DefaultProfile) {
                                None
                            } else {
                                Some(PageMenu::DefaultProfile)
                            };
                            cx.notify();
                        }),
                    ),
                )
                .children(default_menu),
            selected_row == Some(PageRow::DefaultProfile),
            theme,
        );
        // Filter and New.
        let new_menu = (self.page_menu == Some(PageMenu::New)).then(|| {
            self.menu(
                self.menu_entries(&["New profile".to_owned(), "New profile group".to_owned()]),
                cx,
            )
        });
        let new_selected = selected_row == Some(PageRow::New);
        let new_button = div()
            .relative()
            .flex_none()
            .ml_3()
            .child(
                div()
                    .id("profiles-new")
                    .flex()
                    .items_center()
                    .gap_1()
                    .h(px(32.0))
                    .px_3()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .bg(rgb(theme.primary))
                    .text_color(rgb(theme.background))
                    .when(new_selected, |b| {
                        b.border_2().border_color(rgb(theme.foreground))
                    })
                    .child(
                        svg()
                            .path(icons::PLUS)
                            .size(px(14.0))
                            .text_color(rgb(theme.background)),
                    )
                    .child(tr("New"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.row = 2;
                        this.menu_index = 0;
                        this.page_menu = if this.page_menu == Some(PageMenu::New) {
                            None
                        } else {
                            Some(PageMenu::New)
                        };
                        cx.notify();
                    })),
            )
            .children(new_menu);
        let filter = div()
            .flex()
            .items_center()
            .mb_3()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .items_center()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .w(px(36.0))
                            .h(px(30.0))
                            .rounded_l(px(4.0))
                            .bg(rgb(theme.chrome))
                            .child(
                                svg()
                                    .path(icons::SEARCH)
                                    .size(px(14.0))
                                    .text_color(rgb(theme.foreground)),
                            ),
                    )
                    .child(div().flex_1().child(self.filter.clone())),
            )
            .child(new_button);
        // The tree.
        let mut tree = div()
            .flex()
            .flex_col()
            .my_3()
            .p_2()
            .overflow_hidden()
            .rounded(px(4.0))
            .border_1()
            .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1));
        for (index, row) in rows.iter().enumerate() {
            if let PageRow::Tree(tree_row) = row {
                tree = tree.child(self.render_tree_row(index, tree_row, index == self.row, cx));
            }
        }
        div()
            .flex()
            .flex_col()
            .child(tabs)
            .child(default_line)
            .child(filter)
            .child(tree)
            .when(false, |page| page.child(any(div())))
    }

    /// Tabby's message box, group editor and base selector, over the page.
    pub(in crate::settings) fn profile_overlays(&self) -> Vec<AnyElement> {
        let mut overlays = Vec::new();
        if let Some((selector, _)) = &self.base_selector {
            overlays.push(selector.clone().into_any_element());
        }
        if let Some((editor, _)) = &self.group_editor {
            overlays.push(editor.clone().into_any_element());
        }
        if let Some((message, _)) = &self.message {
            overlays.push(message.clone().into_any_element());
        }
        overlays
    }
}

fn new_group_id(config: &dt_config::Config, name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let base = format!("group:{}", slug.trim_matches('-'));
    let taken = |id: &str| config.groups.iter().any(|g| g.id == id) || id == BUILT_IN;
    if !taken(&base) {
        return base;
    }
    (2..=config.groups.len() + 2)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .unwrap_or(base)
}
