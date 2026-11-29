//! Interface translations, as Tabby's: the English text is the key, a catalog gives the
//! translation, and missing entries stay in English. Catalogs load on first use, so English
//! costs nothing.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// Interface languages.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Language {
    English,
    Italian,
}

impl Language {
    /// The choices of the Language setting, in order, with their config codes.
    pub const CHOICES: [(Option<&'static str>, &'static str); 3] = [
        (None, "Automatic"),
        (Some("en-US"), "English"),
        (Some("it-IT"), "Italiano"),
    ];

    /// Reads a locale code such as `it-IT`, `it_IT.UTF-8` or `en`.
    #[must_use]
    pub fn from_code(code: &str) -> Self {
        let lower = code.trim().to_ascii_lowercase();
        if lower == "it" || lower.starts_with("it-") || lower.starts_with("it_") {
            Self::Italian
        } else {
            Self::English
        }
    }

    /// The setting's language, or the system's when it is `None` (Tabby's default).
    #[must_use]
    pub fn resolve(setting: Option<&str>) -> Self {
        if let Some(code) = setting {
            return Self::from_code(code);
        }
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty()))
            .map_or(Self::English, |code| Self::from_code(&code))
    }
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Sets the interface language for every later `tr` call.
pub fn set_language(language: Language) {
    CURRENT.store(
        match language {
            Language::English => 0,
            Language::Italian => 1,
        },
        Ordering::Relaxed,
    );
}

#[must_use]
pub fn language() -> Language {
    if CURRENT.load(Ordering::Relaxed) == 1 {
        Language::Italian
    } else {
        Language::English
    }
}

/// Tabby's Italian catalog and `DuskTerm`'s own strings. Tabby's wording wins on conflict, so
/// the interface reads as Tabby's does.
const TABBY_IT: &str = include_str!("../i18n/tabby-it-IT.po");
const DUSKTERM_IT: &str = include_str!("../i18n/duskterm-it-IT.po");

fn italian() -> &'static HashMap<String, String> {
    static CATALOG: OnceLock<HashMap<String, String>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut catalog = parse_po(DUSKTERM_IT);
        catalog.extend(parse_po(TABBY_IT));
        catalog
    })
}

/// The text in the current language.
#[must_use]
pub fn tr(text: &str) -> &str {
    match language() {
        Language::English => text,
        Language::Italian => italian().get(text).map_or(text, String::as_str),
    }
}

/// `tr`, then `{name}` placeholders replaced by their values.
#[must_use]
pub fn tr_with(text: &str, values: &[(&str, &str)]) -> String {
    let mut out = tr(text).to_owned();
    for (name, value) in values {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

fn unquote(line: &str) -> Option<String> {
    let inner = line.trim().strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    Some(out)
}

/// Reads `msgid`/`msgstr` pairs of a gettext catalog. Entries are separated by blank lines;
/// entries with a context, plural forms or an empty translation are skipped.
#[must_use]
pub fn parse_po(text: &str) -> HashMap<String, String> {
    let mut catalog = HashMap::new();
    // Entries are separated by blank lines. `lines()` also drops the `\r` of CRLF endings,
    // which a Windows checkout gives the embedded catalogs.
    let mut lines = text.lines().map(str::trim).peekable();
    while lines.peek().is_some() {
        let mut fields: Vec<(&str, String)> = Vec::new();
        for line in lines.by_ref() {
            if line.is_empty() {
                break;
            }
            if line.starts_with('#') {
                continue;
            }
            if line.starts_with('"') {
                if let (Some(last), Some(piece)) = (fields.last_mut(), unquote(line)) {
                    last.1.push_str(&piece);
                }
                continue;
            }
            if let Some((keyword, rest)) = line.split_once(' ') {
                fields.push((keyword, unquote(rest).unwrap_or_default()));
            }
        }
        let has = |name: &str| fields.iter().any(|(keyword, _)| *keyword == name);
        if has("msgctxt") || has("msgid_plural") {
            continue;
        }
        let get = |name: &str| {
            fields
                .iter()
                .find(|(keyword, _)| *keyword == name)
                .map(|(_, value)| value.clone())
        };
        if let (Some(id), Some(value)) = (get("msgid"), get("msgstr"))
            && !id.is_empty()
            && !value.is_empty()
        {
            catalog.insert(id, value);
        }
    }
    catalog
}
