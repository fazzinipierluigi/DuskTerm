//! Auto sudo password in SSH tabs, as Tabby's `tabby-auto-sudo-password`: a sudo prompt in the
//! output shows a hint, Enter pastes the saved SSH password, and any other key dismisses it.

use dt_mod_auto_sudo::SudoPromptMatcher;
use dt_mod_ssh::SshTarget;
use dt_pty::PtySink;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use zeroize::Zeroizing;

/// Shown after the prompt, never sent to the server. Tabby's hint with this app's name.
const HINT_BADGE: &str = " DuskTerm ";
const HINT_TEXT: &str = "Press Enter to paste saved password";

use crate::ssh::SinkWrap;

/// A sudo prompt seen in the output, with the prompt generation it belongs to.
pub(crate) struct SudoPrompt {
    pub user: String,
    pub generation: u64,
}

/// What a pane receives to offer sudo passwords for one connection.
pub(crate) struct SudoWatch {
    pub(crate) state: PaneSudo,
    pub(crate) prompts: UnboundedReceiver<SudoPrompt>,
    /// The SSH login. Its user stands in when the prompt names none (sudo-rs).
    pub(crate) target: SshTarget,
}

/// Per-pane state shared with the output tee.
pub(crate) struct PaneSudo {
    generation: Arc<AtomicU64>,
    matcher: Arc<Mutex<SudoPromptMatcher>>,
    offer: Option<Zeroizing<String>>,
}

/// What a key does while a password may be offered.
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SudoKey {
    /// Send these bytes to the server instead of the key.
    Paste(Zeroizing<Vec<u8>>),
    /// Write these bytes to the terminal to erase the hint, then handle the key.
    Erase(Vec<u8>),
    /// Handle the key as usual.
    Pass,
}

struct SudoTee {
    inner: Arc<dyn PtySink>,
    matcher: Arc<Mutex<SudoPromptMatcher>>,
    generation: Arc<AtomicU64>,
    prompts: UnboundedSender<SudoPrompt>,
}

impl PtySink for SudoTee {
    fn output(&self, bytes: &[u8]) {
        self.inner.output(bytes);
        // Any finished line makes an earlier prompt stale, as in Tabby.
        if bytes.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
            self.generation.fetch_add(1, Ordering::AcqRel);
        }
        let user = self
            .matcher
            .lock()
            .ok()
            .and_then(|mut matcher| matcher.push(bytes));
        if let Some(user) = user {
            let generation = self.generation.load(Ordering::Acquire);
            let _ = self.prompts.unbounded_send(SudoPrompt { user, generation });
        }
    }

    fn exited(&self, code: Option<i32>) {
        self.inner.exited(code);
    }
}

/// Creates the watch for a pane and the wrap for its connection's output.
pub(crate) fn watch(target: SshTarget) -> (SudoWatch, SinkWrap) {
    let generation = Arc::new(AtomicU64::new(0));
    let matcher = Arc::new(Mutex::new(SudoPromptMatcher::default()));
    let (sender, prompts) = unbounded();
    let wrap: SinkWrap = {
        let (generation, matcher) = (generation.clone(), matcher.clone());
        Arc::new(move |inner| {
            Arc::new(SudoTee {
                inner,
                matcher: matcher.clone(),
                generation: generation.clone(),
                prompts: sender.clone(),
            }) as Arc<dyn PtySink>
        })
    };
    let state = PaneSudo {
        generation,
        matcher,
        offer: None,
    };
    (
        SudoWatch {
            state,
            prompts,
            target,
        },
        wrap,
    )
}

fn hint_width() -> usize {
    HINT_BADGE.chars().count() + 1 + HINT_TEXT.chars().count()
}

impl PaneSudo {
    /// Offers `password` if no line or key arrived since the prompt. Returns the hint to show.
    pub(crate) fn offer(
        &mut self,
        password: Zeroizing<String>,
        generation: u64,
    ) -> Option<Vec<u8>> {
        if self.generation.load(Ordering::Acquire) != generation {
            return None;
        }
        self.offer = Some(password);
        Some(format!("\x1b[30;100m{HINT_BADGE}\x1b[0m \x1b[90m{HINT_TEXT}\x1b[0m").into_bytes())
    }

    /// Handles a key typed in the pane. Every key ends the current prompt, as in Tabby.
    pub(crate) fn on_key(&mut self, plain_enter: bool) -> SudoKey {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut matcher) = self.matcher.lock() {
            matcher.reset();
        }
        let Some(password) = self.offer.take() else {
            return SudoKey::Pass;
        };
        if plain_enter {
            let mut bytes = Zeroizing::new(password.as_bytes().to_vec());
            bytes.push(b'\n');
            return SudoKey::Paste(bytes);
        }
        let width = hint_width();
        let mut erase = vec![b'\x08'; width];
        erase.extend(std::iter::repeat_n(b' ', width));
        erase.extend(std::iter::repeat_n(b'\x08', width));
        SudoKey::Erase(erase)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[derive(Default)]
    struct Collect(Mutex<Vec<u8>>);

    impl PtySink for Collect {
        fn output(&self, bytes: &[u8]) {
            self.0.lock().unwrap().extend_from_slice(bytes);
        }

        fn exited(&self, _: Option<i32>) {}
    }

    fn setup() -> (SudoWatch, Arc<dyn PtySink>, Arc<Collect>) {
        let (watch, wrap) = watch(SshTarget {
            host: "h".to_owned(),
            port: 22,
            user: "dusk".to_owned(),
        });
        let inner = Arc::new(Collect::default());
        let tee = wrap(inner.clone());
        (watch, tee, inner)
    }

    #[test]
    fn prompt_is_reported_and_output_forwarded() {
        let (mut watch, tee, inner) = setup();
        tee.output(b"$ sudo ls\r\n[sudo] password for dusk: ");
        let prompt = watch.prompts.try_recv().unwrap();
        assert_eq!(prompt.user, "dusk");
        assert_eq!(
            inner.0.lock().unwrap().as_slice(),
            b"$ sudo ls\r\n[sudo] password for dusk: "
        );
        assert!(
            watch
                .state
                .offer(Zeroizing::new("pw".to_owned()), prompt.generation)
                .is_some()
        );
    }

    #[test]
    fn enter_pastes_password_with_line_feed() {
        let (mut watch, tee, _) = setup();
        tee.output(b"[sudo] password for dusk: ");
        let prompt = watch.prompts.try_recv().unwrap();
        watch
            .state
            .offer(Zeroizing::new("pw".to_owned()), prompt.generation);
        assert_eq!(
            watch.state.on_key(true),
            SudoKey::Paste(Zeroizing::new(b"pw\n".to_vec()))
        );
        assert_eq!(watch.state.on_key(true), SudoKey::Pass);
    }

    #[test]
    fn other_key_erases_the_hint() {
        let (mut watch, tee, _) = setup();
        tee.output(b"[sudo] password for dusk: ");
        let prompt = watch.prompts.try_recv().unwrap();
        watch
            .state
            .offer(Zeroizing::new("pw".to_owned()), prompt.generation);
        let SudoKey::Erase(bytes) = watch.state.on_key(false) else {
            panic!("expected an erase");
        };
        assert_eq!(bytes.len(), hint_width() * 3);
        assert_eq!(watch.state.on_key(true), SudoKey::Pass);
    }

    #[test]
    fn stale_prompt_is_not_offered() {
        let (mut watch, tee, _) = setup();
        tee.output(b"[sudo] password for dusk: ");
        let prompt = watch.prompts.try_recv().unwrap();
        tee.output(b"\r\nmore output");
        assert!(
            watch
                .state
                .offer(Zeroizing::new("pw".to_owned()), prompt.generation)
                .is_none()
        );
        assert_eq!(watch.state.on_key(true), SudoKey::Pass);
    }

    #[test]
    fn a_key_during_the_lookup_cancels_the_offer() {
        let (mut watch, tee, _) = setup();
        tee.output(b"[sudo] password for dusk: ");
        let prompt = watch.prompts.try_recv().unwrap();
        assert_eq!(watch.state.on_key(false), SudoKey::Pass);
        assert!(
            watch
                .state
                .offer(Zeroizing::new("pw".to_owned()), prompt.generation)
                .is_none()
        );
    }
}
