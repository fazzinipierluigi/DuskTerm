//! Stored tabs and layouts, restored at startup.

use crate::split::Axis;
use crate::window_state::WindowState;
use dt_config::{ConfigError, write_atomic};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Session schema version.
pub const SESSION_VERSION: u32 = 1;

/// Deepest stored layout accepted on load.
const MAX_DEPTH: usize = 64;

/// What is needed to start a pane again.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct PaneState {
    pub profile: Option<String>,
    pub cwd: Option<String>,
}

/// A stored layout node.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LayoutNode {
    Pane {
        pane: PaneState,
    },
    Split {
        axis: Axis,
        ratios: Vec<f32>,
        children: Vec<Self>,
    },
}

impl LayoutNode {
    /// Checks structure: every split has two or more children, within the depth limit.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.valid_at(0)
    }

    fn valid_at(&self, depth: usize) -> bool {
        match self {
            Self::Pane { .. } => true,
            Self::Split { children, .. } => {
                depth < MAX_DEPTH
                    && children.len() >= 2
                    && children.iter().all(|child| child.valid_at(depth + 1))
            }
        }
    }
}

/// A tmux control-mode client, stored as one tab: restoring it attaches to the session again
/// (never creating it), and tmux's windows become the tabs. Older builds ignore it and open the
/// tab's plain layout.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TmuxAttach {
    /// The session's name.
    pub session: String,
    /// The SSH profile whose host runs the session; `None` is this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
}

/// One stored tab.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct TabState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default)]
    pub focused: usize,
    pub layout: LayoutNode,
    /// Set for a tmux control-mode client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmux: Option<TmuxAttach>,
}

/// All stored tabs.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct SessionSnapshot {
    pub version: u32,
    #[serde(default)]
    pub active: usize,
    /// The window's last size and state; anything invalid there is dropped on its own.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::window_state::lenient"
    )]
    pub window: Option<WindowState>,
    #[serde(default)]
    pub tabs: Vec<TabState>,
    /// The app's other windows, opened by dragging a pane out of a window. Older builds ignore
    /// it and open the first window only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<WindowSession>,
}

/// Another window of the app: its tabs, as the first window's.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
pub struct WindowSession {
    #[serde(default)]
    pub active: usize,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "crate::window_state::lenient"
    )]
    pub window: Option<WindowState>,
    #[serde(default)]
    pub tabs: Vec<TabState>,
}

impl WindowSession {
    /// Drops the invalid layouts and an active index past the tabs.
    fn sanitize(&mut self) {
        self.tabs.retain(|tab| tab.layout.is_valid());
        if self.active >= self.tabs.len() {
            self.active = 0;
        }
    }
}

impl Default for SessionSnapshot {
    fn default() -> Self {
        Self {
            version: SESSION_VERSION,
            active: 0,
            window: None,
            tabs: Vec::new(),
            windows: Vec::new(),
        }
    }
}

impl SessionSnapshot {
    /// Loads a session. A missing, corrupt or newer file yields an empty session.
    #[must_use]
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(mut snapshot) = toml::from_str::<Self>(&text) else {
            return Self::default();
        };
        if snapshot.version > SESSION_VERSION {
            return Self::default();
        }
        snapshot.tabs.retain(|tab| tab.layout.is_valid());
        if snapshot.active >= snapshot.tabs.len() {
            snapshot.active = 0;
        }
        for window in &mut snapshot.windows {
            window.sanitize();
        }
        snapshot.windows.retain(|window| !window.tabs.is_empty());
        snapshot
    }

    /// Saves the session atomically.
    ///
    /// # Errors
    /// Returns an error if the session cannot be serialized or written.
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text =
            toml::to_string(self).map_err(|error| ConfigError::Serialize(error.to_string()))?;
        write_atomic(path, &text)
    }
}
