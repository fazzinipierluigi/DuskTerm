//! Default actions and Linux bindings, derived from Tabby (MIT).

use crate::commands::Action;

/// Every built-in action.
pub const ACTIONS: &[Action] = &[
    // Global: shows and hides the window from any application, where the platform allows it.
    Action {
        id: "toggle-window",
        title: "Toggle terminal window",
        keys: &["Ctrl-Space"],
    },
    Action {
        id: "toggle-fullscreen",
        title: "Toggle fullscreen mode",
        keys: &["F11"],
    },
    Action {
        id: "close-tab",
        title: "Close tab",
        keys: &["Ctrl-Shift-W"],
    },
    Action {
        id: "reopen-tab",
        title: "Reopen last tab",
        keys: &["Ctrl-Shift-Z"],
    },
    Action {
        id: "toggle-last-tab",
        title: "Toggle last tab",
        keys: &[],
    },
    Action {
        id: "rename-tab",
        title: "Rename tab",
        keys: &["Ctrl-Shift-R"],
    },
    Action {
        id: "next-tab",
        title: "Next tab",
        keys: &["Ctrl-Shift-Right", "Ctrl-Tab"],
    },
    Action {
        id: "previous-tab",
        title: "Previous tab",
        keys: &["Ctrl-Shift-Left", "Ctrl-Shift-Tab"],
    },
    Action {
        id: "next-mru-tab",
        title: "Next tab (MRU order)",
        keys: &[],
    },
    Action {
        id: "previous-mru-tab",
        title: "Previous tab (MRU order)",
        keys: &[],
    },
    Action {
        id: "move-tab-left",
        title: "Move tab to the left",
        keys: &["Ctrl-Shift-PageUp"],
    },
    Action {
        id: "move-tab-right",
        title: "Move tab to the right",
        keys: &["Ctrl-Shift-PageDown"],
    },
    Action {
        id: "rearrange-panes",
        title: "Show pane labels (for rearranging)",
        keys: &[],
    },
    Action {
        id: "duplicate-tab",
        title: "Duplicate tab",
        keys: &[],
    },
    Action {
        id: "pin-tab",
        title: "Pin or unpin tab",
        keys: &[],
    },
    Action {
        id: "restart-tab",
        title: "Restart tab",
        keys: &[],
    },
    Action {
        id: "reconnect-tab",
        title: "Reconnect current tab (Serial/Telnet/SSH)",
        keys: &[],
    },
    Action {
        id: "disconnect-tab",
        title: "Disconnect current tab (Serial/Telnet/SSH)",
        keys: &[],
    },
    Action {
        id: "explode-tab",
        title: "Turn current tab\\'s panes into separate tabs",
        keys: &["Ctrl-Shift-."],
    },
    Action {
        id: "combine-tabs",
        title: "Combine all tabs into the current tab",
        keys: &["Ctrl-Shift-,"],
    },
    Action {
        id: "tab-1",
        title: "Tab 1",
        keys: &["Alt-1"],
    },
    Action {
        id: "tab-2",
        title: "Tab 2",
        keys: &["Alt-2"],
    },
    Action {
        id: "tab-3",
        title: "Tab 3",
        keys: &["Alt-3"],
    },
    Action {
        id: "tab-4",
        title: "Tab 4",
        keys: &["Alt-4"],
    },
    Action {
        id: "tab-5",
        title: "Tab 5",
        keys: &["Alt-5"],
    },
    Action {
        id: "tab-6",
        title: "Tab 6",
        keys: &["Alt-6"],
    },
    Action {
        id: "tab-7",
        title: "Tab 7",
        keys: &["Alt-7"],
    },
    Action {
        id: "tab-8",
        title: "Tab 8",
        keys: &["Alt-8"],
    },
    Action {
        id: "tab-9",
        title: "Tab 9",
        keys: &["Alt-9"],
    },
    Action {
        id: "tab-10",
        title: "Tab 10",
        keys: &["Alt-0"],
    },
    Action {
        id: "tab-11",
        title: "Tab 11",
        keys: &[],
    },
    Action {
        id: "tab-12",
        title: "Tab 12",
        keys: &[],
    },
    Action {
        id: "tab-13",
        title: "Tab 13",
        keys: &[],
    },
    Action {
        id: "tab-14",
        title: "Tab 14",
        keys: &[],
    },
    Action {
        id: "tab-15",
        title: "Tab 15",
        keys: &[],
    },
    Action {
        id: "tab-16",
        title: "Tab 16",
        keys: &[],
    },
    Action {
        id: "tab-17",
        title: "Tab 17",
        keys: &[],
    },
    Action {
        id: "tab-18",
        title: "Tab 18",
        keys: &[],
    },
    Action {
        id: "tab-19",
        title: "Tab 19",
        keys: &[],
    },
    Action {
        id: "tab-20",
        title: "Tab 20",
        keys: &[],
    },
    Action {
        id: "split-right",
        title: "Split to the right",
        keys: &["Ctrl-Shift-S"],
    },
    Action {
        id: "split-bottom",
        title: "Split to the bottom",
        keys: &["Ctrl-Shift-D"],
    },
    Action {
        id: "split-left",
        title: "Split to the left",
        keys: &[],
    },
    Action {
        id: "split-top",
        title: "Split to the top",
        keys: &[],
    },
    Action {
        id: "pane-nav-right",
        title: "Focus the pane on the right",
        keys: &["Ctrl-Alt-Right"],
    },
    Action {
        id: "pane-nav-down",
        title: "Focus the pane below",
        keys: &["Ctrl-Alt-Down"],
    },
    Action {
        id: "pane-nav-up",
        title: "Focus the pane above",
        keys: &["Ctrl-Alt-Up"],
    },
    Action {
        id: "pane-nav-left",
        title: "Focus the pane on the left",
        keys: &["Ctrl-Alt-Left"],
    },
    Action {
        id: "pane-nav-previous",
        title: "Focus previous pane",
        keys: &["Ctrl-Alt-["],
    },
    Action {
        id: "pane-nav-next",
        title: "Focus next pane",
        keys: &["Ctrl-Alt-]"],
    },
    Action {
        id: "pane-nav-1",
        title: "Focus pane 1",
        keys: &[],
    },
    Action {
        id: "pane-nav-2",
        title: "Focus pane 2",
        keys: &[],
    },
    Action {
        id: "pane-nav-3",
        title: "Focus pane 3",
        keys: &[],
    },
    Action {
        id: "pane-nav-4",
        title: "Focus pane 4",
        keys: &[],
    },
    Action {
        id: "pane-nav-5",
        title: "Focus pane 5",
        keys: &[],
    },
    Action {
        id: "pane-nav-6",
        title: "Focus pane 6",
        keys: &[],
    },
    Action {
        id: "pane-nav-7",
        title: "Focus pane 7",
        keys: &[],
    },
    Action {
        id: "pane-nav-8",
        title: "Focus pane 8",
        keys: &[],
    },
    Action {
        id: "pane-nav-9",
        title: "Focus pane 9",
        keys: &[],
    },
    Action {
        id: "pane-maximize",
        title: "Maximize the active pane",
        keys: &["Ctrl-Alt-Enter"],
    },
    Action {
        id: "pane-increase-vertical",
        title: "Increase vertical split size",
        keys: &[],
    },
    Action {
        id: "pane-decrease-vertical",
        title: "Decrease vertical split size",
        keys: &[],
    },
    Action {
        id: "pane-increase-horizontal",
        title: "Increase horizontal split size",
        keys: &[],
    },
    Action {
        id: "pane-decrease-horizontal",
        title: "Decrease horizontal split size",
        keys: &[],
    },
    Action {
        id: "close-pane",
        title: "Close focused pane",
        keys: &[],
    },
    Action {
        id: "switch-profile",
        title: "Switch profile in the active pane",
        keys: &["Ctrl-Alt-T"],
    },
    Action {
        id: "profile-selector",
        title: "Show profile selector",
        keys: &["Ctrl-Shift-E"],
    },
    Action {
        id: "command-selector",
        title: "Show command selector",
        keys: &["Ctrl-Shift-P"],
    },
    Action {
        id: "ctrl-c",
        title: "Intelligent Ctrl-C (copy/abort)",
        keys: &[],
    },
    Action {
        id: "copy",
        title: "Copy to clipboard",
        keys: &["Ctrl-Shift-C"],
    },
    Action {
        id: "paste",
        title: "Paste from clipboard",
        keys: &["Ctrl-Shift-V", "Shift-Insert"],
    },
    Action {
        id: "select-all",
        title: "Select all",
        keys: &["Ctrl-Shift-A"],
    },
    Action {
        id: "clear",
        title: "Clear terminal",
        keys: &[],
    },
    Action {
        id: "zoom-in",
        title: "Zoom in",
        keys: &["Ctrl-=", "Ctrl-Shift-="],
    },
    Action {
        id: "zoom-out",
        title: "Zoom out",
        keys: &["Ctrl--", "Ctrl-Shift--"],
    },
    Action {
        id: "reset-zoom",
        title: "Reset zoom",
        keys: &["Ctrl-0"],
    },
    Action {
        id: "home",
        title: "Beginning of the line",
        keys: &[],
    },
    Action {
        id: "end",
        title: "End of the line",
        keys: &[],
    },
    Action {
        id: "previous-word",
        title: "Jump to previous word",
        keys: &["Ctrl-Left"],
    },
    Action {
        id: "next-word",
        title: "Jump to next word",
        keys: &["Ctrl-Right"],
    },
    Action {
        id: "delete-previous-word",
        title: "Delete previous word",
        keys: &["Ctrl-Backspace"],
    },
    Action {
        id: "delete-line",
        title: "Delete entire line",
        keys: &["Ctrl-Shift-Backspace"],
    },
    Action {
        id: "delete-next-word",
        title: "Delete next word",
        keys: &["Ctrl-Delete"],
    },
    Action {
        id: "search",
        title: "Search",
        keys: &["Ctrl-Shift-F"],
    },
    Action {
        id: "pane-focus-all",
        title: "Focus all panes at once (broadcast)",
        keys: &["Ctrl-Shift-I"],
    },
    Action {
        id: "focus-all-tabs",
        title: "Focus all tabs at once (broadcast)",
        keys: &["Ctrl-Alt-Shift-I"],
    },
    Action {
        id: "insert-new-line",
        title: "Insert new line",
        keys: &["Alt-Shift-Enter"],
    },
    Action {
        id: "scroll-to-top",
        title: "Scroll terminal to top",
        keys: &["Ctrl-PageUp"],
    },
    Action {
        id: "scroll-page-up",
        title: "Scroll terminal one page up",
        keys: &["Alt-PageUp"],
    },
    Action {
        id: "scroll-up",
        title: "Scroll terminal one line up",
        keys: &["Ctrl-Shift-Up"],
    },
    Action {
        id: "scroll-down",
        title: "Scroll terminal one line down",
        keys: &["Ctrl-Shift-Down"],
    },
    Action {
        id: "scroll-page-down",
        title: "Scroll terminal one page down",
        keys: &["Alt-PageDown"],
    },
    Action {
        id: "scroll-to-bottom",
        title: "Scroll terminal to bottom",
        keys: &["Ctrl-PageDown"],
    },
    Action {
        id: "settings",
        title: "Open Settings",
        keys: &["Ctrl-,"],
    },
    Action {
        id: "sync-now",
        title: "Config sync: Sync now",
        keys: &[],
    },
    Action {
        id: "new-tab",
        title: "New tab",
        keys: &["Ctrl-Shift-T"],
    },
    // Tabby's session restart hotkeys (`tabby-ssh`, `tabby-telnet`, `tabby-serial`), unbound.
    Action {
        id: "restart-ssh-session",
        title: "Restart current SSH session",
        keys: &[],
    },
    Action {
        id: "restart-telnet-session",
        title: "Restart current Telnet session",
        keys: &[],
    },
    Action {
        id: "restart-serial-session",
        title: "Restart current serial session",
        keys: &[],
    },
    // Tabby's `open-sftp` has no default key.
    Action {
        id: "open-sftp",
        title: "Open SFTP panel",
        keys: &[],
    },
    Action {
        id: "sftp-refresh",
        title: "SFTP: Refresh",
        keys: &[],
    },
    Action {
        id: "sftp-upload-files",
        title: "SFTP: Upload files",
        keys: &[],
    },
    Action {
        id: "sftp-upload-folder",
        title: "SFTP: Upload folder",
        keys: &[],
    },
    Action {
        id: "sftp-create-directory",
        title: "SFTP: Create directory",
        keys: &[],
    },
    Action {
        id: "sftp-edit",
        title: "SFTP: Edit file",
        keys: &[],
    },
    Action {
        id: "sftp-elevate",
        title: "SFTP: Elevate to superuser",
        keys: &[],
    },
];
