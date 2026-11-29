//! Tabby's profile selector in the workspace: opening profiles, recent profiles, quick connect
//! and Manage profiles.

use crate::selector::{Selector, SelectorEvent};
use crate::workspace::Workspace;
use dt_core::profile_selector::{profile_options, quick_connect_ssh, quick_connect_telnet};
use dt_core::profiles::Profile;
use gpui::{AppContext, Context, Entity, Window};

/// What a selector is choosing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SelectorPurpose {
    Profiles,
}

/// Writes the selector's rows to `DUSKTERM_TEST_DUMP` for the real-key flows, as `group|name`.
fn dump(selector: &Selector) {
    let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_DUMP") else {
        return;
    };
    let lines: Vec<String> = selector
        .rows()
        .into_iter()
        .map(|(group, name)| format!("{}|{name}", group.unwrap_or_default()))
        .collect();
    let _ = std::fs::write(path, lines.join("\n"));
}

/// Adds rows to the open `selector` and writes the test dump again.
#[cfg_attr(
    not(any(feature = "tmux", feature = "docker", feature = "harness")),
    allow(dead_code)
)]
pub(crate) fn add_options(
    selector: &Entity<Selector>,
    options: Vec<dt_core::selector::SelectorOption>,
    cx: &mut gpui::App,
) {
    selector.update(cx, |selector, cx| selector.add_options(options, cx));
    dump(selector.read(cx));
}

impl Workspace {
    /// Opens Tabby's profile selector.
    pub(crate) fn open_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let builtin: Vec<Profile> = self.profiles().into_iter().filter(|p| p.builtin).collect();
        let recent = self
            .store
            .as_ref()
            .map_or_else(Vec::new, |store| store.local().recent_profiles.clone());
        let off = crate::modules::off_kinds(|id| self.module_enabled(id));
        let options = profile_options(&self.config, &builtin, &recent, &off);
        self.open_selector(
            SelectorPurpose::Profiles,
            "Select profile or enter an address",
            options,
            window,
            cx,
        );
        #[cfg(feature = "tmux")]
        self.add_tmux_profiles(window, cx);
        #[cfg(feature = "docker")]
        self.add_container_profiles(window, cx);
        #[cfg(feature = "harness")]
        self.add_harness_profiles(window, cx);
    }

    pub(crate) fn open_selector(
        &mut self,
        purpose: SelectorPurpose,
        placeholder: &str,
        options: Vec<dt_core::selector::SelectorOption>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let selector = cx.new(|cx| Selector::new(placeholder, options, theme, window, cx));
        dump(selector.read(cx));
        let events = cx.subscribe_in(&selector, window, move |this, _, event, window, cx| {
            this.on_selector_event(purpose, event, window, cx);
        });
        self.selector = Some((selector, events));
        cx.notify();
    }

    pub(crate) fn selector_view(&self) -> Option<Entity<Selector>> {
        self.selector.as_ref().map(|(selector, _)| selector.clone())
    }

    fn on_selector_event(
        &mut self,
        purpose: SelectorPurpose,
        event: &SelectorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.selector = None;
        if let SelectorEvent::Chosen { id, query } = event {
            match purpose {
                SelectorPurpose::Profiles => self.on_profile_chosen(id, query, window, cx),
            }
        }
        self.after_change(window, cx);
    }

    fn on_profile_chosen(
        &mut self,
        id: &str,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A profile whose module is off: choosing it turns the module on, then opens it.
        if let Some((kind, profile)) = id
            .strip_prefix("module-off:")
            .and_then(|rest| rest.split_once(':'))
        {
            self.enable_module(kind, cx);
            self.remember_recent(profile);
            self.open_profile(profile, window, cx);
            return;
        }
        if let Some(profile) = id
            .strip_prefix("profile:")
            .or_else(|| id.strip_prefix("recent:"))
        {
            self.remember_recent(profile);
            self.open_profile(profile, window, cx);
            return;
        }
        #[cfg(feature = "tmux")]
        if id.starts_with(crate::tmux::SELECTOR) {
            self.attach_tmux(id, window, cx);
            return;
        }
        #[cfg(feature = "docker")]
        if id.starts_with(crate::containers::SELECTOR) {
            self.open_guest(id, window, cx);
            return;
        }
        #[cfg(feature = "harness")]
        if id.starts_with(crate::harness::SELECTOR) {
            self.open_harness_profile(id, window, cx);
            return;
        }
        match id {
            "clear-recent" => {
                if let Some(store) = &mut self.store {
                    store.local_mut().recent_profiles.clear();
                    let _ = store.save();
                }
            }
            "manage-profiles" => self.open_settings_at_profiles(window, cx),
            "quick:ssh" => {
                if let Some(ssh) = quick_connect_ssh(query) {
                    let profile = Profile {
                        id: format!("quick:{query}"),
                        name: query.trim().to_owned(),
                        ssh: Some(ssh),
                        ..Profile::default()
                    };
                    self.open_connection(profile, window, cx);
                }
            }
            "quick:telnet" => {
                if let Some(telnet) = quick_connect_telnet(query) {
                    let profile = Profile {
                        id: format!("quick:{query}"),
                        name: query.trim().to_owned(),
                        telnet: Some(telnet),
                        ..Profile::default()
                    };
                    self.open_connection(profile, window, cx);
                }
            }
            _ => {}
        }
    }

    /// Opens a quick connect profile, which is not saved.
    #[cfg_attr(
        not(any(feature = "ssh", feature = "telnet")),
        allow(clippy::unused_self, clippy::needless_pass_by_value)
    )]
    fn open_connection(&mut self, profile: Profile, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "telnet")]
        if let Some(options) = crate::telnet::options(&profile) {
            self.open_tab(options, window, cx);
            return;
        }
        #[cfg(feature = "ssh")]
        if profile.ssh.is_some() {
            self.begin_ssh(profile, window, cx);
            return;
        }
        let _ = (profile, window, cx);
    }

    /// Puts the profile first in the recent list, without duplicates.
    fn remember_recent(&mut self, id: &str) {
        if let Some(store) = &mut self.store {
            let recent = &mut store.local_mut().recent_profiles;
            recent.retain(|existing| existing != id);
            recent.insert(0, id.to_owned());
            recent.truncate(20);
            let _ = store.save();
        }
    }
}
