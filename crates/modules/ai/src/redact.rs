//! Removes secrets from text before it leaves the machine or reaches the audit log.

use regex::{Captures, Regex};
use std::sync::OnceLock;

const MASK: &str = "[REDACTED]";
const MIN_SECRET_LEN: usize = 4;
const SENSITIVE_NAMES: [&str; 9] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "PASSPHRASE",
    "API_KEY",
    "APIKEY",
    "CREDENTIAL",
    "PRIVATE_KEY",
];

fn token_patterns() -> &'static [Regex] {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----(?s:.*?)(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
            r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b",
            r"\bgh[pousr]_[A-Za-z0-9]{20,}\b",
            r"\bgithub_pat_[A-Za-z0-9_]{20,}\b",
            r"\bsk-ant-[A-Za-z0-9_-]{16,}",
            r"\bsk-[A-Za-z0-9_-]{20,}",
            r"\bxox[abprs]-[A-Za-z0-9-]{10,}",
            r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
        ]
        .into_iter()
        .filter_map(|pattern| Regex::new(pattern).ok())
        .collect()
    })
}

fn assignment_pattern() -> Option<&'static Regex> {
    static PATTERN: OnceLock<Option<Regex>> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            Regex::new(
                r#"(?i)((?:password|passwd|passphrase|secret|token|api[_-]?key|access[_-]?key)["']?\s*[=:]\s*["']?)[^\s"',;]+"#,
            )
            .ok()
        })
        .as_ref()
}

fn bearer_pattern() -> Option<&'static Regex> {
    static PATTERN: OnceLock<Option<Regex>> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r"(?i)(\b(?:bearer|basic)\s+)[A-Za-z0-9._~+/=-]{6,}").ok())
        .as_ref()
}

fn url_password_pattern() -> Option<&'static Regex> {
    static PATTERN: OnceLock<Option<Regex>> = OnceLock::new();
    PATTERN
        .get_or_init(|| Regex::new(r"([a-z][a-z0-9+.-]*://[^\s:/@]+:)[^\s@/]+(@)").ok())
        .as_ref()
}

/// How many built-in patterns exist.
pub const PATTERN_COUNT: usize = 11;

/// How many built-in patterns compiled. A pattern that fails would silently stop redacting.
#[must_use]
pub fn compiled_pattern_count() -> usize {
    token_patterns().len()
        + usize::from(assignment_pattern().is_some())
        + usize::from(bearer_pattern().is_some())
        + usize::from(url_password_pattern().is_some())
}

/// Replaces known secrets and common credential patterns.
#[derive(Clone, Default)]
pub struct Redactor {
    literals: Vec<String>,
}

impl std::fmt::Debug for Redactor {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Redactor")
            .field("literals", &self.literals.len())
            .finish()
    }
}

fn is_sensitive(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    SENSITIVE_NAMES.iter().any(|marker| upper.contains(marker))
}

impl Redactor {
    /// Builds a redactor from vault secrets and the environment.
    #[must_use]
    pub fn new(secrets: &[String], env: &[(String, String)]) -> Self {
        let mut literals: Vec<String> = secrets
            .iter()
            .cloned()
            .chain(
                env.iter()
                    .filter(|(name, _)| is_sensitive(name))
                    .map(|(_, value)| value.clone()),
            )
            .filter(|value| value.len() >= MIN_SECRET_LEN)
            .collect();
        // Longest first, so a secret containing another one is removed whole.
        literals.sort_by_key(|value| std::cmp::Reverse(value.len()));
        literals.dedup();
        Self { literals }
    }

    /// Returns `text` with secrets masked.
    #[must_use]
    pub fn redact(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for literal in &self.literals {
            if out.contains(literal.as_str()) {
                out = out.replace(literal.as_str(), MASK);
            }
        }
        for pattern in token_patterns() {
            if pattern.is_match(&out) {
                out = pattern.replace_all(&out, MASK).into_owned();
            }
        }
        if let Some(pattern) = assignment_pattern() {
            out = pattern
                .replace_all(&out, |caps: &Captures<'_>| format!("{}{MASK}", &caps[1]))
                .into_owned();
        }
        if let Some(pattern) = bearer_pattern() {
            out = pattern
                .replace_all(&out, |caps: &Captures<'_>| format!("{}{MASK}", &caps[1]))
                .into_owned();
        }
        if let Some(pattern) = url_password_pattern() {
            out = pattern
                .replace_all(&out, |caps: &Captures<'_>| {
                    format!("{}{MASK}{}", &caps[1], &caps[2])
                })
                .into_owned();
        }
        out
    }
}
