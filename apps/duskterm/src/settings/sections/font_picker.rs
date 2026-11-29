//! The Appearance font picker: one searchable list of the included font, Nerd Fonts and installed
//! families. A Nerd Font is downloaded only when the user chooses it.

use super::super::{Settings, SettingsEvent};
use crate::fonts::{self, Choice};
use crate::selector::{Selector, SelectorEvent};
use crate::settings_model::Picker;
use dt_core::i18n::tr;
use dt_core::selector::SelectorOption;
use gpui::{AppContext, Context, Window};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

impl Settings {
    /// Opens a picker row's list. The font list needs the Nerd Fonts catalog, read off the UI
    /// thread.
    #[allow(clippy::too_many_lines, reason = "one flat table of pickers")]
    pub(in crate::settings) fn open_picker(
        &mut self,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let system = cx.text_system().all_font_names();
        match picker {
            #[cfg(feature = "ai")]
            Picker::AiBaseUrl | Picker::AiModel => {
                let options = ai_options(picker, &self.config);
                let title = if picker == Picker::AiModel {
                    "Model"
                } else {
                    "Base URL"
                };
                self.show_picker(title, options, picker, window, cx);
            }
            #[cfg(feature = "ai")]
            Picker::AiKey => cx.emit(SettingsEvent::SetAiKey),
            #[cfg(not(feature = "ai"))]
            Picker::AiBaseUrl | Picker::AiModel | Picker::AiKey => {}
            #[cfg(feature = "sync")]
            Picker::SyncGist => {
                let options = vec![
                    SelectorOption {
                        id: String::new(),
                        name: tr("New private Gist").to_owned(),
                        ..SelectorOption::default()
                    },
                    SelectorOption {
                        id: "free".to_owned(),
                        free_input_pattern: Some(tr("Use the Gist \"%s\"").to_owned()),
                        weight: 10,
                        ..SelectorOption::default()
                    },
                ];
                self.show_picker("Gist", options, picker, window, cx);
            }
            #[cfg(feature = "sync")]
            Picker::SyncToken => cx.emit(SettingsEvent::SetSyncToken),
            #[cfg(feature = "sync")]
            Picker::SyncPassphrase => cx.emit(SettingsEvent::SetSyncPassphrase),
            #[cfg(feature = "sync")]
            Picker::SyncNow => cx.emit(SettingsEvent::SyncNow),
            #[cfg(feature = "sync")]
            Picker::SyncRestore => cx.emit(SettingsEvent::SyncRestore),
            #[cfg(not(feature = "sync"))]
            Picker::SyncGist
            | Picker::SyncToken
            | Picker::SyncPassphrase
            | Picker::SyncNow
            | Picker::SyncRestore => {}
            Picker::TabbyImport => cx.emit(SettingsEvent::ImportTabby),
            Picker::WordSeparators => {
                let options = vec![
                    SelectorOption {
                        id: " ()[]{}'\"".to_owned(),
                        name: tr("Tabby's default").to_owned(),
                        description: Some(" ()[]{}'\"".to_owned()),
                        ..SelectorOption::default()
                    },
                    SelectorOption {
                        id: "free".to_owned(),
                        free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                        weight: 10,
                        ..SelectorOption::default()
                    },
                ];
                self.show_picker("Word separators", options, picker, window, cx);
            }
            Picker::TitlePrefix | Picker::TitleSuffix => self.title_list_picker(picker, window, cx),
            Picker::BackgroundImage => self.background_picker(window, cx),
            Picker::LogDir => self.log_dir_picker(window, cx),
            Picker::AgentPipePath => self.agent_pipe_picker(window, cx),
            Picker::UpdateCheck => cx.emit(SettingsEvent::CheckForUpdates),
            #[cfg(feature = "stats")]
            Picker::StatsBar => self.focus_stats_editor(window, cx),
            #[cfg(feature = "stats")]
            Picker::StatsReset => self.reset_stats_items(cx),
            #[cfg(not(feature = "stats"))]
            Picker::StatsBar | Picker::StatsReset => {}
            #[cfg(feature = "harness")]
            Picker::Harness(index) => self.harness_actions(index, cx),
            #[cfg(not(feature = "harness"))]
            Picker::Harness(_) => {}
            Picker::ThemeEditor => self.open_theme_editor(window, cx),
            Picker::UpdateChannel => {
                let options = [("stable", "Stable"), ("canary", "Canary")]
                    .into_iter()
                    .map(|(id, name)| SelectorOption {
                        id: id.to_owned(),
                        name: tr(name).to_owned(),
                        ..SelectorOption::default()
                    })
                    .collect();
                self.show_picker("Update channel", options, picker, window, cx);
            }
            Picker::UiFont => {
                let mut options = vec![SelectorOption {
                    id: String::new(),
                    name: tr("System default").to_owned(),
                    ..SelectorOption::default()
                }];
                let mut names: Vec<&String> = system
                    .iter()
                    .filter(|name| !name.starts_with('.'))
                    .collect();
                names.sort_by_key(|name| name.to_lowercase());
                names.dedup();
                options.extend(names.into_iter().map(|name| SelectorOption {
                    id: name.clone(),
                    name: name.clone(),
                    ..SelectorOption::default()
                }));
                self.show_picker("Search fonts", options, picker, window, cx);
            }
            Picker::FallbackFont => {
                let mut options = vec![SelectorOption {
                    id: String::new(),
                    name: tr("None").to_owned(),
                    ..SelectorOption::default()
                }];
                options.extend(
                    fonts::options(&[], &system)
                        .into_iter()
                        .filter_map(|mut o| {
                            let name = o.id.strip_prefix("system:")?.to_owned();
                            o.id = name;
                            o.group = None;
                            Some(o)
                        }),
                );
                self.show_picker("Search fonts", options, picker, window, cx);
            }
            Picker::Font => {
                self.font_status = Some(tr("Loading the Nerd Fonts list…").to_owned());
                cx.notify();
                cx.spawn_in(window, async move |this, cx| {
                    let catalog = cx
                        .background_executor()
                        .spawn(async move { fonts::catalog() })
                        .await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.font_status = None;
                        let options = fonts::options(&catalog, &system);
                        this.show_picker("Search fonts", options, picker, window, cx);
                    });
                })
                .detach();
            }
        }
    }

    /// Tabby's agent pipe path: OpenSSH's default pipe, or a typed one.
    fn agent_pipe_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = vec![
            SelectorOption {
                id: String::new(),
                name: tr("Default").to_owned(),
                description: Some(r"\\.\pipe\openssh-ssh-agent".to_owned()),
                ..SelectorOption::default()
            },
            SelectorOption {
                id: "free".to_owned(),
                free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                weight: 10,
                ..SelectorOption::default()
            },
        ];
        self.show_picker(
            "Agent pipe path",
            options,
            Picker::AgentPipePath,
            window,
            cx,
        );
    }

    /// Title control's prefix or suffix list, typed comma-separated, or None to clear it.
    fn title_list_picker(&mut self, picker: Picker, window: &mut Window, cx: &mut Context<Self>) {
        let options = vec![
            SelectorOption {
                id: String::new(),
                name: tr("None").to_owned(),
                ..SelectorOption::default()
            },
            SelectorOption {
                id: "free".to_owned(),
                free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                weight: 10,
                ..SelectorOption::default()
            },
        ];
        let title = if picker == Picker::TitlePrefix {
            "Remove prefix"
        } else {
            "Remove suffix"
        };
        self.show_picker(title, options, picker, window, cx);
    }

    /// The background module's image: a typed path, or None.
    fn background_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = vec![
            SelectorOption {
                id: String::new(),
                name: tr("None").to_owned(),
                ..SelectorOption::default()
            },
            SelectorOption {
                id: "free".to_owned(),
                free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                weight: 10,
                ..SelectorOption::default()
            },
        ];
        self.show_picker(
            "Image file path",
            options,
            Picker::BackgroundImage,
            window,
            cx,
        );
    }

    /// The save-output module's log folder: a typed path, or the default.
    fn log_dir_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = vec![
            SelectorOption {
                id: String::new(),
                name: tr("Default").to_owned(),
                ..SelectorOption::default()
            },
            SelectorOption {
                id: "free".to_owned(),
                free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
                weight: 10,
                ..SelectorOption::default()
            },
        ];
        self.show_picker("Log folder", options, Picker::LogDir, window, cx);
    }

    /// Saves a module picker's answer: the background image, or a title prefix or suffix list.
    fn apply_module_picker(
        &mut self,
        picker: Picker,
        id: &str,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        let this = self;
        if matches!(picker, Picker::BackgroundImage | Picker::LogDir) {
            let (module, key) = if picker == Picker::LogDir {
                ("save-output", "log_dir")
            } else {
                ("background", "image")
            };
            let path = if id == "free" { query.trim() } else { "" };
            // `~/` is the home directory, as typed in a shell.
            let path = match (path.strip_prefix("~/"), std::env::var_os("HOME")) {
                (Some(rest), Some(home)) => {
                    std::path::Path::new(&home).join(rest).display().to_string()
                }
                _ => path.to_owned(),
            };
            crate::settings_model::set_module_value(
                &mut this.config,
                module,
                key,
                toml::Value::String(path),
            );
            cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
            return;
        }
        let text = if id == "free" { query } else { "" };
        let items = text
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .map(|item| toml::Value::String(item.to_owned()))
            .collect();
        let key = if picker == Picker::TitlePrefix {
            "remove_prefix"
        } else {
            "remove_suffix"
        };
        crate::settings_model::set_module_value(
            &mut this.config,
            "title-control",
            key,
            toml::Value::Array(items),
        );
        cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
    }

    /// Stores a choice of a picker that only sets one config value (an empty `id` clears it).
    fn set_picked_value(&mut self, picker: Picker, id: &str) {
        let value = (!id.is_empty()).then(|| id.to_owned());
        match picker {
            Picker::FallbackFont => self.config.terminal.fallback_font = value,
            Picker::UiFont => self.config.appearance.ui_font = value,
            #[cfg(feature = "updater")]
            Picker::UpdateChannel => {
                let channel = if id == "canary" {
                    dt_mod_updater::Channel::Canary
                } else {
                    dt_mod_updater::Channel::Stable
                };
                crate::settings_model::set_channel(&mut self.config, channel);
            }
            _ => {}
        }
    }

    fn show_picker(
        &mut self,
        placeholder: &str,
        options: Vec<SelectorOption>,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let selector = cx.new(|cx| Selector::new(placeholder, options, theme, window, cx));
        let subscription = cx.subscribe_in(&selector, window, move |this, _, event, window, cx| {
            this.base_selector = None;
            window.focus(&this.focus);
            if let SelectorEvent::Chosen { id, query } = event {
                match picker {
                    #[cfg(feature = "ai")]
                    Picker::AiBaseUrl | Picker::AiModel => {
                        let value = if id == FREE {
                            query.trim()
                        } else {
                            id.as_str()
                        };
                        let key = if picker == Picker::AiModel {
                            "model"
                        } else {
                            "base_url"
                        };
                        crate::ai::set_text(&mut this.config, key, value);
                        cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                    }
                    #[cfg(feature = "ai")]
                    Picker::AiKey => {}
                    #[cfg(not(feature = "ai"))]
                    Picker::AiBaseUrl | Picker::AiModel | Picker::AiKey => {}
                    #[cfg(feature = "sync")]
                    Picker::SyncGist => {
                        let value = if id == "free" {
                            query.trim()
                        } else {
                            id.as_str()
                        };
                        // A Gist URL works too: its last path part is the id.
                        let value = value.rsplit('/').next().unwrap_or_default().to_owned();
                        crate::sync_ui::set_value(
                            &mut this.config,
                            "gist_id",
                            toml::Value::String(value),
                        );
                        cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                    }
                    #[cfg(not(feature = "sync"))]
                    Picker::SyncGist => {}
                    Picker::WordSeparators => {
                        // The typed text is kept as is: a space can be a separator.
                        let value = if id == "free" {
                            query.clone()
                        } else {
                            id.clone()
                        };
                        this.config.terminal.word_separator = value;
                        cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                    }
                    Picker::AgentPipePath => {
                        let value = if id == "free" { query.trim() } else { "" };
                        this.config.ssh.agent_path = (!value.is_empty()).then(|| value.to_owned());
                        cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                    }
                    Picker::BackgroundImage
                    | Picker::LogDir
                    | Picker::TitlePrefix
                    | Picker::TitleSuffix => {
                        this.apply_module_picker(picker, id, query, cx);
                    }
                    Picker::UpdateCheck
                    | Picker::Harness(_)
                    | Picker::ThemeEditor
                    | Picker::StatsBar
                    | Picker::StatsReset
                    | Picker::SyncToken
                    | Picker::SyncPassphrase
                    | Picker::SyncNow
                    | Picker::SyncRestore
                    | Picker::TabbyImport => {}
                    Picker::FallbackFont | Picker::UiFont | Picker::UpdateChannel => {
                        this.set_picked_value(picker, id);
                        cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                    }
                    Picker::Font => this.choose_font(id, window, cx),
                }
            }
            this.dump(cx);
            cx.notify();
        });
        self.base_selector = Some((selector, subscription));
        self.dump(cx);
        cx.notify();
    }

    fn choose_font(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        match fonts::choice(id) {
            Some(Choice::Family(family)) => {
                self.config.terminal.font_family = family;
                cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
            }
            Some(Choice::Download(family)) => {
                let progress = Arc::new(AtomicU64::new(0));
                let shown = progress.clone();
                let name = family.asset.clone();
                self.font_status = Some(format!("Downloading {name}…"));
                // Shows the percentage until the download ends.
                cx.spawn_in(window, async move |this, cx| {
                    let work = cx
                        .background_executor()
                        .spawn(async move { fonts::download(&family, &progress) });
                    let mut work = std::pin::pin!(work);
                    let result = loop {
                        let tick = cx.background_executor().timer(Duration::from_millis(250));
                        match futures::future::select(work, tick).await {
                            futures::future::Either::Left((result, _)) => break result,
                            futures::future::Either::Right(((), pending)) => {
                                work = pending;
                                let percent = shown.load(Ordering::Relaxed);
                                let alive = this.update(cx, |this, cx| {
                                    this.font_status =
                                        Some(format!("Downloading {name}… {percent}%"));
                                    cx.notify();
                                });
                                if alive.is_err() {
                                    return;
                                }
                            }
                        }
                    };
                    let _ = this.update(cx, |this, cx| {
                        match result {
                            Ok(family) => {
                                this.font_status = None;
                                this.config.terminal.font_family = Some(family);
                                cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
                            }
                            Err(error) => {
                                tracing::warn!(%error, "font download failed");
                                this.font_status = Some(format!("{name}: {error}"));
                            }
                        }
                        this.dump(cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            None => {}
        }
    }
}

/// The selector row that takes the typed text as the value.
#[cfg(feature = "ai")]
const FREE: &str = "free";

/// Suggestions for the AI base URL and model, plus a row for any typed value.
#[cfg(feature = "ai")]
fn ai_options(picker: Picker, config: &dt_config::Config) -> Vec<SelectorOption> {
    use dt_mod_ai::providers::ProviderKind;
    let provider = crate::ai::AiSettings::read(config).provider;
    let suggestions: &[(&str, &str)] = match (picker, provider) {
        (Picker::AiModel, ProviderKind::Anthropic) => &[
            ("claude-opus-5-5", "Claude Opus 5.5"),
            ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
            ("claude-haiku-5-5", "Claude Haiku 5.5"),
        ],
        (Picker::AiBaseUrl, ProviderKind::OpenAi) => &[
            ("", "Default (OpenAI)"),
            ("http://localhost:11434/v1", "Ollama on this computer"),
            ("http://localhost:1234/v1", "LM Studio on this computer"),
            ("https://openrouter.ai/api/v1", "OpenRouter"),
        ],
        (Picker::AiBaseUrl, _) => &[("", "Default")],
        _ => &[],
    };
    let mut options: Vec<SelectorOption> = suggestions
        .iter()
        .map(|(id, name)| SelectorOption {
            id: (*id).to_owned(),
            name: tr(name).to_owned(),
            description: (!id.is_empty()).then(|| (*id).to_owned()),
            ..SelectorOption::default()
        })
        .collect();
    options.push(SelectorOption {
        id: FREE.to_owned(),
        name: String::new(),
        free_input_pattern: Some(tr("Use \"%s\"").to_owned()),
        weight: 10,
        ..SelectorOption::default()
    });
    options
}
