//! Connects a pane to a byte stream that may become available after the pane opens.

use dt_pty::TerminalBackend;
use std::sync::{Arc, Mutex};

const MAX_PENDING: usize = 64 * 1024;

#[derive(Default)]
struct SlotState {
    backend: Option<Arc<dyn TerminalBackend>>,
    pending: Vec<u8>,
    size: Option<(u16, u16)>,
    /// How many backends were attached, so a pane can tell that a connection opened.
    attaches: u64,
}

/// Forwards input to the backend, holding early input until it connects.
#[derive(Default)]
pub struct BackendSlot {
    state: Mutex<SlotState>,
}

impl BackendSlot {
    /// Attaches the backend, then sends held input and the latest size.
    pub fn attach(&self, backend: Arc<dyn TerminalBackend>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if let Some((cols, rows)) = state.size {
            backend.resize(cols, rows);
        }
        let pending = std::mem::take(&mut state.pending);
        if !pending.is_empty() {
            backend.write(pending);
        }
        state.backend = Some(backend);
        state.attaches += 1;
    }

    /// Takes the backend out, so the caller drops it and its connection closes. Input typed
    /// afterwards is not held for a later connection.
    pub fn detach(&self) -> Option<Arc<dyn TerminalBackend>> {
        let Ok(mut state) = self.state.lock() else {
            return None;
        };
        state.pending.clear();
        state.backend.take()
    }

    /// How many backends were attached so far.
    pub fn attaches(&self) -> u64 {
        self.state.lock().map_or(0, |state| state.attaches)
    }

    /// Sends input, or holds it until the backend is attached.
    pub fn write(&self, bytes: Vec<u8>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if let Some(backend) = &state.backend {
            backend.write(bytes);
        } else if state.pending.len() + bytes.len() <= MAX_PENDING {
            state.pending.extend_from_slice(&bytes);
        }
    }

    /// Resizes the backend, or remembers the size until it is attached.
    pub fn resize(&self, cols: u16, rows: u16) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        state.size = Some((cols, rows));
        if let Some(backend) = &state.backend {
            backend.resize(cols, rows);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[derive(Default)]
    struct Fake {
        written: Mutex<Vec<u8>>,
        sizes: Mutex<Vec<(u16, u16)>>,
    }

    impl TerminalBackend for Fake {
        fn write(&self, bytes: Vec<u8>) {
            self.written.lock().unwrap().extend(bytes);
        }

        fn resize(&self, cols: u16, rows: u16) {
            self.sizes.lock().unwrap().push((cols, rows));
        }
    }

    #[test]
    fn early_input_and_size_reach_the_backend_in_order() {
        let slot = BackendSlot::default();
        slot.write(b"ab".to_vec());
        slot.resize(100, 30);
        slot.resize(120, 40);
        slot.write(b"c".to_vec());
        let fake = Arc::new(Fake::default());
        slot.attach(fake.clone());
        slot.write(b"d".to_vec());
        assert_eq!(*fake.written.lock().unwrap(), b"abcd");
        assert_eq!(*fake.sizes.lock().unwrap(), [(120, 40)]);
    }

    #[test]
    fn attaches_are_counted() {
        let slot = BackendSlot::default();
        assert_eq!(slot.attaches(), 0);
        slot.attach(Arc::new(Fake::default()));
        slot.attach(Arc::new(Fake::default()));
        assert_eq!(slot.attaches(), 2);
    }

    #[test]
    fn held_input_is_bounded() {
        let slot = BackendSlot::default();
        slot.write(vec![b'x'; MAX_PENDING]);
        slot.write(b"overflow".to_vec());
        let fake = Arc::new(Fake::default());
        slot.attach(fake.clone());
        assert_eq!(fake.written.lock().unwrap().len(), MAX_PENDING);
    }

    #[test]
    fn dropping_the_slot_releases_the_backend() {
        let slot = BackendSlot::default();
        let fake = Arc::new(Fake::default());
        slot.attach(fake.clone());
        assert_eq!(Arc::strong_count(&fake), 2);
        drop(slot);
        assert_eq!(Arc::strong_count(&fake), 1);
    }
}
