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
    pub(in crate::settings) fn open_picker(
        &mut self,
        picker: Picker,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let system = cx.text_system().all_font_names();
        match picker {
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
                self.show_picker("Fallback font", options, picker, window, cx);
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
                        this.show_picker("Choose a font", options, picker, window, cx);
                    });
                })
                .detach();
            }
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
            if let SelectorEvent::Chosen { id, .. } = event {
                match picker {
                    Picker::FallbackFont => {
                        this.config.terminal.fallback_font = (!id.is_empty()).then(|| id.clone());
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
