//! Configuration text written from the in-app editor.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_config::{Config, ConfigError, save_text, validate_text};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn dir() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("dt-config-text-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn valid_text_saves_and_reloads() {
    let path = dir().join("config.toml");
    let text = toml::to_string(&Config::default()).unwrap();
    assert_eq!(validate_text(&text).unwrap(), Config::default());
    save_text(&path, &text).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    let edited = text.replace("opacity = 1.0", "opacity = 0.5");
    assert_ne!(edited, text);
    save_text(&path, &edited).unwrap();
    let reloaded = validate_text(&fs::read_to_string(&path).unwrap()).unwrap();
    assert!((reloaded.appearance.opacity - 0.5).abs() < f32::EPSILON);
    // The temporary file is renamed over the file, never left beside it.
    let names: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, vec!["config.toml"]);
}

#[test]
fn schema_errors_are_refused() {
    let path = dir().join("config.toml");
    let before = "version = 1\n# mine\n";
    fs::write(&path, before).unwrap();
    for (text, line) in [
        ("version = 99\n", 1),
        ("version = 1\n[appearance]\nopacity = \"x\"\n", 3),
        ("version = 1\n[general]\nlanguage = \"it\n", 3),
    ] {
        let error = validate_text(text).unwrap_err();
        let ConfigError::Invalid(message) = &error else {
            panic!("{text:?} gave {error:?}");
        };
        assert!(
            message.starts_with(&format!("line {line}, column ")),
            "{text:?}: {message}"
        );
        assert!(save_text(&path, text).is_err(), "{text:?} was saved");
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
    }
}

#[test]
fn files_without_a_version_are_still_valid() {
    assert_eq!(validate_text("").unwrap(), Config::default());
    assert!(validate_text("version = \"1\"\n").is_err());
}
