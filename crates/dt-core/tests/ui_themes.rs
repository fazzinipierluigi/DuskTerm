//! Custom UI themes read from `<config dir>/themes/*.toml`.
#![allow(clippy::unwrap_used)]

use dt_core::schemes::find_scheme;
use dt_core::theme::{UiTheme, dark_base, light_base, ui_theme};
use dt_core::ui_themes::load_ui_themes;
use std::path::{Path, PathBuf};

/// A fresh directory per test, removed when dropped.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("dt-ui-themes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, file: &str, text: &str) -> &Self {
        std::fs::write(self.0.join(file), text).unwrap();
        self
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const FOREST: &str = r##"version = 1
name = "Forest"
background = "#102010"
panel = "#1A2E1A"
chrome = "#081008"
chrome_text = "#9FB59F"
muted = "#7A907A"
accent = "#E0C060"
"##;

#[test]
fn theme_file_loads() {
    let dir = Dir::new("loads");
    dir.write("forest.toml", FOREST);
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(
        themes,
        [UiTheme {
            name: "Forest".to_owned(),
            background: 0x10_20_10,
            panel: 0x1A_2E_1A,
            chrome: 0x08_10_08,
            chrome_text: 0x9F_B5_9F,
            muted: 0x7A_90_7A,
            accent: 0xE0_C0_60,
            ..dark_base().clone()
        }]
    );
}

#[test]
fn missing_directory_gives_two_empty_lists() {
    let dir = std::env::temp_dir().join(format!("dt-ui-themes-none-{}", std::process::id()));
    let (themes, errors) = load_ui_themes(&dir);
    assert!(themes.is_empty(), "{themes:?}");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn broken_file_is_reported_and_others_load() {
    let dir = Dir::new("broken");
    dir.write("forest.toml", FOREST)
        .write(
            "bad-color.toml",
            "version = 1\nname = \"Bad color\"\nchrome = \"#12345\"\n",
        )
        .write("bad-toml.toml", "version = = 1\n")
        .write("notes.txt", "not a theme");
    let (themes, errors) = load_ui_themes(dir.path());
    let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Forest"]);
    let mut files: Vec<PathBuf> = errors.iter().map(|e| e.file.clone()).collect();
    files.sort();
    assert_eq!(
        files,
        [
            dir.path().join("bad-color.toml"),
            dir.path().join("bad-toml.toml")
        ]
    );
    let color = errors
        .iter()
        .find(|e| e.file.ends_with("bad-color.toml"))
        .unwrap();
    assert!(color.message.contains("chrome"), "{}", color.message);
    assert!(errors.iter().all(|e| !e.message.is_empty()));
}

#[test]
fn missing_tokens_take_the_base() {
    let dir = Dir::new("base");
    dir.write(
        "light.toml",
        "version = 1\nname = \"Mine\"\nbase = \"light\"\naccent = \"#ff0000\"\n",
    )
    .write("dark.toml", "version = 1\nname = \"Dark mine\"\n");
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    let light = light_base();
    assert_eq!(light.name, "Light Raccoon");
    let dark = dark_base();
    // Sorted by name: "Dark mine" before "Mine".
    assert_eq!(
        themes,
        [
            UiTheme {
                name: "Dark mine".to_owned(),
                ..dark.clone()
            },
            UiTheme {
                name: "Mine".to_owned(),
                accent: 0xFF_00_00,
                ..light.clone()
            },
        ]
    );
}

#[test]
fn unknown_version_is_refused() {
    let dir = Dir::new("version");
    dir.write("future.toml", &FOREST.replace("version = 1", "version = 2"))
        .write("none.toml", &FOREST.replace("version = 1\n", ""));
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(themes.is_empty(), "{themes:?}");
    assert_eq!(errors.len(), 2, "{errors:?}");
}

#[test]
fn terminal_colors_are_not_theme_keys() {
    let dir = Dir::new("terminal");
    dir.write(
        "terminal.toml",
        &format!("{FOREST}terminal_background = \"#000000\"\n"),
    );
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(themes.is_empty(), "{themes:?}");
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("terminal_background"));
}

#[test]
fn custom_name_wins_over_builtin() {
    let dir = Dir::new("wins");
    dir.write("dusk.toml", &FOREST.replace("Forest", "Dusk"));
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    let scheme = find_scheme("Tabby Default").unwrap();
    let theme = ui_theme("Dusk", &themes, scheme, true);
    assert_eq!(theme.chrome, 0x08_10_08);
    assert_eq!(theme.accent, 0xE0_C0_60);
    // The terminal keeps the scheme's colors.
    assert_eq!(theme.terminal_background, scheme.background);
    assert_eq!(theme.ansi, scheme.ansi);
}

#[test]
fn theme_file_without_semantic_keys_loads() {
    let dir = Dir::new("semantic");
    dir.write("forest.toml", FOREST).write(
        "paper.toml",
        "version = 1\nname = \"Paper\"\nbase = \"light\"\nchrome = \"#FAFAFA\"\n",
    );
    let (themes, errors) = load_ui_themes(dir.path());
    assert!(errors.is_empty(), "{errors:?}");
    let semantic = |t: &UiTheme| [t.primary, t.success, t.warning, t.error, t.info];
    // Forest has no base: the five keys come from Dusk Raccoon; Paper's from Light Raccoon.
    assert_eq!(
        semantic(&themes[0]),
        [0x4E_A8_DE, 0x6E_E7_B7, 0xFC_D3_4D, 0xF8_71_71, 0x7D_D3_FC]
    );
    assert_eq!(
        semantic(&themes[1]),
        [0x11_3E_5D, 0x11_7B_38, 0xA1_58_04, 0xDC_26_26, 0x02_84_C7]
    );
}

#[test]
fn semantic_keys_and_text_muted_load() {
    let dir = Dir::new("keys");
    dir.write(
        "mine.toml",
        "version = 1\nname = \"Mine\"\nprimary = \"#010203\"\nsuccess = \"#040506\"\n\
         warning = \"#070809\"\nerror = \"#0A0B0C\"\ninfo = \"#0D0E0F\"\ntext_muted = \"#101112\"\n",
    )
    .write(
        "old.toml",
        "version = 1\nname = \"Old\"\nmuted = \"#202122\"\n",
    )
    .write("bad.toml", "version = 1\nname = \"Bad\"\nerror = \"red\"\n");
    let (themes, errors) = load_ui_themes(dir.path());
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.contains("error"), "{}", errors[0].message);
    let mine = themes.iter().find(|t| t.name == "Mine").unwrap();
    assert_eq!(
        [
            mine.primary,
            mine.success,
            mine.warning,
            mine.error,
            mine.info,
            mine.muted
        ],
        [
            0x01_02_03, 0x04_05_06, 0x07_08_09, 0x0A_0B_0C, 0x0D_0E_0F, 0x10_11_12
        ]
    );
    let old = themes.iter().find(|t| t.name == "Old").unwrap();
    assert_eq!(old.muted, 0x20_21_22);
}

#[test]
fn violet_key_loads_and_defaults_to_the_base() {
    let dir = Dir::new("violet");
    dir.write(
        "mine.toml",
        "version = 1\nname = \"Mine\"\nviolet = \"#123456\"\n",
    )
    .write(
        "paper.toml",
        "version = 1\nname = \"Paper\"\nbase = \"light\"\n",
    )
    .write(
        "system.toml",
        "version = 1\nname = \"Follow the system theme\"\n",
    );
    let (themes, errors) = load_ui_themes(dir.path());
    // The name of a dropdown entry is refused, as "Follow the color scheme" is.
    assert_eq!(errors.len(), 1, "{errors:?}");
    let mine = themes.iter().find(|t| t.name == "Mine").unwrap();
    assert_eq!(mine.violet, 0x12_34_56);
    let paper = themes.iter().find(|t| t.name == "Paper").unwrap();
    assert_eq!(paper.violet, light_base().violet);
}
