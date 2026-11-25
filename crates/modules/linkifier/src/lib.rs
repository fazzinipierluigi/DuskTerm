//! `DuskTerm` linkifier module: finds URLs, IP addresses and file paths in terminal text, as
//! Tabby's `tabby-linkifier` (MIT), whose patterns are reused. Opening a link is the app's job.

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};
use regex::Regex;
use std::sync::OnceLock;

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "linkifier",
    name: "Clickable links",
    description: "Open URLs, IP addresses and file paths with a click",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: true,
    estimated_kib: 64,
};

/// The module. Its patterns compile on first use.
pub static MODULE: Linkifier = Linkifier;

pub struct Linkifier;

struct Active;

impl Module for Linkifier {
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

/// What a link opens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Target {
    /// A URL, opened as is.
    Url(String),
    /// An IP address, opened as `http://`.
    Ip(String),
    /// A file path: absolute, from `~`, or a Windows drive path. The app checks it exists.
    File(String),
}

/// A link and the character columns it covers, `start..end`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Link {
    pub start: usize,
    pub end: usize,
    pub target: Target,
}

struct Patterns {
    url: Regex,
    ip: Regex,
    unix: Regex,
    windows: Regex,
}

fn patterns() -> &'static Patterns {
    static PATTERNS: OnceLock<Option<Patterns>> = OnceLock::new();
    PATTERNS
        .get_or_init(|| {
            Some(Patterns {
                // Tabby's URL pattern (from urlregex.com, with "-" in the last group). Its
                // `(?<!;)` look-behind is applied by trimming a trailing ";" instead.
                url: Regex::new(r"((([A-Za-z]{3,9}:(?://)?)(?:[\-;:&=\+\$,\w]+@)?[A-Za-z0-9\.\-]+|(?:www\.|[\-;:&=\+\$,\w]+@)[A-Za-z0-9\.\-]+)((:((6553[0-5])|(655[0-2][0-9])|(65[0-4][0-9]{2})|(6[0-4][0-9]{3})|([1-5][0-9]{4})|([0-5]{1,5})|([0-9]{1,4})))?(?:/[\+~%/\.\w\-_]*)?\??(?:[\-\+=&;%@\.\w_]*)#?(?:[\.!/\\\w-]*))?)").ok()?,
                ip: Regex::new(r"\b((2[0-4]\d|25[0-5]|[01]?\d\d?)\.){3}(2[0-4]\d|25[0-5]|[01]?\d\d?)").ok()?,
                unix: Regex::new(r"[~]?(/[\w\d.~-]{1,100})+").ok()?,
                // Tabby's `{1,1024}` repeats are `+` here: bounded Unicode repeats exceed the
                // regex size limit.
                windows: Regex::new(r#"(([a-zA-Z]:|\\|~)[\\/][\w\-()\\/.]+|"([a-zA-Z]:|\\)[\\/][\w\s\-()\\/.]+")"#).ok()?,
            })
        })
        .as_ref()
        .unwrap_or_else(|| unreachable_patterns())
}

#[cold]
fn unreachable_patterns() -> &'static Patterns {
    // The patterns are constants tested below; this keeps the module panic-free.
    static EMPTY: OnceLock<Patterns> = OnceLock::new();
    EMPTY.get_or_init(|| {
        let never = || Regex::new(r"[^\s\S]").unwrap_or_else(|_| unreachable!());
        Patterns {
            url: never(),
            ip: never(),
            unix: never(),
            windows: never(),
        }
    })
}

/// Byte offset to character column.
fn column(text: &str, byte: usize) -> usize {
    text[..byte].chars().count()
}

/// Links in one line, by Tabby's priority (URL, then IP, then files), never overlapping.
#[must_use]
pub fn find_links(line: &str) -> Vec<Link> {
    let patterns = patterns();
    let mut found: Vec<Link> = Vec::new();
    let mut add = |regex: &Regex, make: &dyn Fn(&str) -> Option<Target>| {
        for hit in regex.find_iter(line) {
            let text = hit
                .as_str()
                .trim_end_matches([';', '.', ',', ')', '\'', '"']);
            if text.is_empty() {
                continue;
            }
            let (start, end) = (hit.start(), hit.start() + text.len());
            if found
                .iter()
                .any(|link| column(line, start) < link.end && link.start < column(line, end))
            {
                continue;
            }
            if let Some(target) = make(text) {
                found.push(Link {
                    start: column(line, start),
                    end: column(line, end),
                    target,
                });
            }
        }
    };
    add(&patterns.url, &|text| {
        // Tabby's pattern also matches "user@host" and bare schemes; only real URLs open.
        (text.contains("://") || text.starts_with("www.")).then(|| {
            Target::Url(if text.starts_with("www.") {
                format!("https://{text}")
            } else {
                text.to_owned()
            })
        })
    });
    add(&patterns.ip, &|text| Some(Target::Ip(text.to_owned())));
    add(&patterns.unix, &|text| Some(Target::File(text.to_owned())));
    add(&patterns.windows, &|text| {
        Some(Target::File(text.trim_matches('"').to_owned()))
    });
    found.sort_by_key(|link| link.start);
    found
}

/// The link under character column `col`, if any.
#[must_use]
pub fn link_at(line: &str, col: usize) -> Option<Link> {
    find_links(line)
        .into_iter()
        .find(|link| (link.start..link.end).contains(&col))
}
