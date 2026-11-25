//! `DuskTerm` title-control module: trims tab titles, as the community plugin
//! `terminus-title-control`. Settings in `[module_settings.title-control]`:
//! `remove_prefix` and `remove_suffix` (lists of texts) and `max_length` (characters, 0 = none).

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "title-control",
    name: "Title control",
    description: "Remove prefixes and suffixes from tab titles and limit their length",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: false,
    estimated_kib: 4,
};

pub static MODULE: TitleControl = TitleControl;

pub struct TitleControl;

struct Active;

impl Module for TitleControl {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// How titles are trimmed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Rules {
    pub remove_prefix: Vec<String>,
    pub remove_suffix: Vec<String>,
    pub max_length: usize,
}

/// The title with the first matching prefix and suffix removed, then cut to `max_length`
/// characters with an ellipsis. An empty result keeps the original title.
#[must_use]
pub fn apply(title: &str, rules: &Rules) -> String {
    let mut out = title;
    if let Some(rest) = rules
        .remove_prefix
        .iter()
        .filter(|prefix| !prefix.is_empty())
        .find_map(|prefix| out.strip_prefix(prefix.as_str()))
    {
        out = rest;
    }
    if let Some(rest) = rules
        .remove_suffix
        .iter()
        .filter(|suffix| !suffix.is_empty())
        .find_map(|suffix| out.strip_suffix(suffix.as_str()))
    {
        out = rest;
    }
    let out = out.trim();
    if out.is_empty() {
        return title.to_owned();
    }
    if rules.max_length > 0 && out.chars().count() > rules.max_length {
        let cut: String = out
            .chars()
            .take(rules.max_length.saturating_sub(1))
            .collect();
        return format!("{}\u{2026}", cut.trim_end());
    }
    out.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_suffixes_and_length() {
        let rules = Rules {
            remove_prefix: vec!["root@".to_owned()],
            remove_suffix: vec![" - vim".to_owned()],
            max_length: 10,
        };
        assert_eq!(apply("root@server:~", &rules), "server:~");
        assert_eq!(apply("notes.md - vim", &rules), "notes.md");
        assert_eq!(
            apply("a very long title indeed", &rules),
            "a very lo\u{2026}"
        );
        assert_eq!(apply("root@", &rules), "root@");
    }
}
