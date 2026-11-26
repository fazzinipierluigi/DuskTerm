//! The AI harnesses page: each harness's version or "Not installed", read off the UI thread
//! when the page opens, and Enter on a row asks the workspace for its actions.

use crate::settings::{Settings, SettingsEvent};
use gpui::Context;

impl Settings {
    /// Starts reading every harness's state; the rows show it when it answers.
    pub(in crate::settings) fn survey_harnesses(&mut self, cx: &mut Context<Self>) {
        let survey = crate::harness::survey_task(cx);
        self.harness_task = Some(cx.spawn(async move |this, cx| {
            let found = survey.await;
            let _ = this.update(cx, |this, cx| {
                crate::harness::dump_page(&found);
                this.harness_rows = Some(found);
                cx.notify();
            });
        }));
    }

    /// The text under row `index`: the version and path, "Not installed", or nothing yet.
    pub(in crate::settings) fn harness_state(&self, index: u8) -> Option<String> {
        let rows = self.harness_rows.as_ref()?;
        rows.get(usize::from(index)).map(crate::harness::state_text)
    }

    pub(in crate::settings) fn harness_actions(&self, index: u8, cx: &mut Context<Self>) {
        let Some(harness) = dt_mod_harness::ALL.get(usize::from(index)) else {
            return;
        };
        cx.emit(SettingsEvent::HarnessActions(
            harness.id().to_owned(),
            self.harness_rows.clone().unwrap_or_default(),
        ));
    }
}
