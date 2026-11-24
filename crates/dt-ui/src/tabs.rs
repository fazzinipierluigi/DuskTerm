//! Ordered tabs with most-recently-used tracking.

use std::collections::VecDeque;

/// Stable tab identifier.
pub type TabId = u64;

/// Ordered tabs and the active one.
#[derive(Clone, Debug)]
pub struct TabSet<T> {
    items: Vec<(TabId, T)>,
    /// Most recent first.
    recent: Vec<TabId>,
    next_id: TabId,
}

impl<T> Default for TabSet<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> TabSet<T> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            recent: Vec::new(),
            next_id: 1,
        }
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.items.iter().position(|(tab, _)| *tab == id)
    }

    fn active_index(&self) -> Option<usize> {
        self.index_of(self.active_id()?)
    }

    /// Appends a tab and activates it.
    pub fn add(&mut self, value: T) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        self.items.push((id, value));
        self.recent.insert(0, id);
        id
    }

    /// Removes a tab. The most recently used remaining tab becomes active.
    pub fn close(&mut self, id: TabId) -> Option<T> {
        let index = self.index_of(id)?;
        self.recent.retain(|tab| *tab != id);
        Some(self.items.remove(index).1)
    }

    /// Activates a tab if it exists.
    pub fn activate(&mut self, id: TabId) -> bool {
        if self.index_of(id).is_none() {
            return false;
        }
        self.recent.retain(|tab| *tab != id);
        self.recent.insert(0, id);
        true
    }

    /// Activates the tab at a position.
    pub fn activate_index(&mut self, index: usize) -> bool {
        match self.items.get(index) {
            Some(&(id, _)) => self.activate(id),
            None => false,
        }
    }

    fn step(&mut self, forward: bool, cycle: bool) {
        let Some(index) = self.active_index() else {
            return;
        };
        let len = self.items.len();
        let target = match (forward, cycle) {
            (true, true) => (index + 1) % len,
            (false, true) => (index + len - 1) % len,
            (true, false) => (index + 1).min(len - 1),
            (false, false) => index.saturating_sub(1),
        };
        self.activate_index(target);
    }

    /// Activates the next tab.
    pub fn next(&mut self, cycle: bool) {
        self.step(true, cycle);
    }

    /// Activates the previous tab.
    pub fn previous(&mut self, cycle: bool) {
        self.step(false, cycle);
    }

    /// Returns to the previously active tab.
    pub fn toggle_last(&mut self) {
        if let Some(&id) = self.recent.get(1) {
            self.activate(id);
        }
    }

    /// Moves the active tab by an offset, clamped to the bar.
    pub fn move_active(&mut self, offset: isize) {
        let Some(index) = self.active_index() else {
            return;
        };
        let target = index
            .saturating_add_signed(offset)
            .min(self.items.len() - 1);
        let item = self.items.remove(index);
        self.items.insert(target, item);
    }

    /// Moves a tab to a position, clamped to the bar.
    pub fn move_to(&mut self, id: TabId, position: usize) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let item = self.items.remove(index);
        self.items.insert(position.min(self.items.len()), item);
    }

    #[must_use]
    pub fn active_id(&self) -> Option<TabId> {
        self.recent.first().copied()
    }

    #[must_use]
    pub fn active(&self) -> Option<&T> {
        self.get(self.active_id()?)
    }

    pub fn active_mut(&mut self) -> Option<&mut T> {
        let id = self.active_id()?;
        self.get_mut(id)
    }

    /// Position of the active tab in the bar.
    #[must_use]
    pub fn active_position(&self) -> Option<usize> {
        self.active_index()
    }

    #[must_use]
    pub fn get(&self, id: TabId) -> Option<&T> {
        self.items
            .iter()
            .find(|(tab, _)| *tab == id)
            .map(|(_, value)| value)
    }

    pub fn get_mut(&mut self, id: TabId) -> Option<&mut T> {
        self.items
            .iter_mut()
            .find(|(tab, _)| *tab == id)
            .map(|(_, value)| value)
    }

    pub fn iter(&self) -> impl Iterator<Item = (TabId, &T)> {
        self.items.iter().map(|(id, value)| (*id, value))
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Bounded stack of recently closed tabs.
#[derive(Clone, Debug)]
pub struct ClosedTabs<C> {
    items: VecDeque<C>,
    capacity: usize,
}

impl<C> ClosedTabs<C> {
    #[must_use]
    pub const fn with_capacity(capacity: usize) -> Self {
        Self {
            items: VecDeque::new(),
            capacity,
        }
    }

    /// Remembers a closed tab, forgetting the oldest beyond capacity.
    pub fn push(&mut self, item: C) {
        self.items.push_back(item);
        while self.items.len() > self.capacity {
            self.items.pop_front();
        }
    }

    /// Takes the most recently closed tab.
    pub fn pop(&mut self) -> Option<C> {
        self.items.pop_back()
    }
}
