//! `DuskTerm` highlight module: colors words and patterns in terminal text, as the community
//! plugin `tabby-highlight`. Rules live in `[[module_settings.highlight.rules]]` with `text`,
//! optional `regex = true`, `case_sensitive`, `color` and `background` (`#rrggbb`).

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};
use regex::{Regex, RegexBuilder};

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "highlight",
    name: "Highlight",
    description: "Color words and patterns in terminal output",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: false,
    estimated_kib: 32,
};

pub static MODULE: Highlight = Highlight;

pub struct Highlight;

struct Active;

impl Module for Highlight {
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

/// One rule as written in the configuration.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RuleSpec {
    pub text: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub color: String,
    pub background: Option<String>,
}

struct Rule {
    pattern: Regex,
    color: u32,
    background: Option<u32>,
}

/// Compiled rules.
pub struct Highlighter {
    rules: Vec<Rule>,
}

fn hex(text: &str) -> Option<u32> {
    let digits = text.trim().strip_prefix('#')?;
    (digits.len() == 6)
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
}

impl Highlighter {
    /// Compiles the rules. Invalid rules are skipped and reported by their text.
    #[must_use]
    pub fn new(specs: &[RuleSpec]) -> (Self, Vec<String>) {
        let mut rules = Vec::new();
        let mut skipped = Vec::new();
        for spec in specs {
            let source = if spec.regex {
                spec.text.clone()
            } else {
                regex::escape(&spec.text)
            };
            let pattern = RegexBuilder::new(&source)
                .case_insensitive(!spec.case_sensitive)
                .size_limit(1 << 20)
                .build();
            match (pattern, hex(&spec.color)) {
                (Ok(pattern), Some(color)) if !spec.text.is_empty() => rules.push(Rule {
                    pattern,
                    color,
                    background: spec.background.as_deref().and_then(hex),
                }),
                _ => skipped.push(spec.text.clone()),
            }
        }
        (Self { rules }, skipped)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    /// Colored character column ranges of `line`: `(start, end, color, background)`. The first
    /// rule that covers a column wins.
    #[must_use]
    pub fn ranges(&self, line: &str) -> Vec<(u16, u16, u32, Option<u32>)> {
        let mut out: Vec<(u16, u16, u32, Option<u32>)> = Vec::new();
        for rule in &self.rules {
            for hit in rule.pattern.find_iter(line) {
                if hit.as_str().is_empty() {
                    continue;
                }
                let start = u16::try_from(line[..hit.start()].chars().count()).unwrap_or(u16::MAX);
                let end = start.saturating_add(
                    u16::try_from(hit.as_str().chars().count()).unwrap_or(u16::MAX),
                );
                if out.iter().any(|(s, e, _, _)| start < *e && *s < end) {
                    continue;
                }
                out.push((start, end, rule.color, rule.background));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(text: &str, regex: bool, color: &str) -> RuleSpec {
        RuleSpec {
            text: text.to_owned(),
            regex,
            color: color.to_owned(),
            ..RuleSpec::default()
        }
    }

    #[test]
    fn words_and_patterns() {
        let (highlighter, skipped) = Highlighter::new(&[
            spec("error", false, "#ff0000"),
            spec(r"\d+ms", true, "#00ff00"),
            spec("(", true, "#0000ff"),
            spec("x", false, "red"),
        ]);
        assert_eq!(skipped, ["(", "x"]);
        assert_eq!(
            highlighter.ranges("ERROR after 120ms, error"),
            [
                (0, 5, 0xff_0000, None),
                (19, 24, 0xff_0000, None),
                (12, 17, 0x00_ff00, None)
            ]
        );
    }
}
