//! Login scripts, as Tabby's `LoginScriptProcessor`: each output chunk is checked against the
//! pending scripts in order. A match sends its text with a line feed. A required script that does
//! not match blocks the rest. An optional one is dropped instead.

use dt_config::LoginScript;
use regex_lite::Regex;

enum Expect {
    Plain(String),
    Regex(Regex),
    /// An invalid expression never matches and is dropped.
    Invalid,
}

struct Step {
    expect: Option<Expect>,
    send: Vec<u8>,
    optional: bool,
}

/// Runs the login scripts of one connection.
pub struct LoginScriptRunner {
    steps: Vec<Step>,
}

/// Tabby's unescaping: `\xNN`, `\uNNNN`, the C escapes, and `\X` as `X`.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else {
            out.push('\\');
            break;
        };
        let hex = |count: usize, chars: &mut std::iter::Peekable<std::str::Chars<'_>>| {
            let digits: String = chars.clone().take(count).collect();
            let value = (digits.len() == count)
                .then(|| u32::from_str_radix(&digits, 16).ok())
                .flatten()
                .and_then(char::from_u32);
            if value.is_some() {
                for _ in 0..count {
                    chars.next();
                }
            }
            value
        };
        let decoded = match next {
            'x' => hex(2, &mut chars),
            'u' => hex(4, &mut chars),
            'a' => Some('\x07'),
            'b' => Some('\x08'),
            'e' => Some('\x1b'),
            'f' => Some('\x0c'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            'v' => Some('\x0b'),
            other => Some(other),
        };
        out.push(decoded.unwrap_or(next));
    }
    out
}

impl LoginScriptRunner {
    #[must_use]
    pub fn new(scripts: &[LoginScript]) -> Self {
        let steps = scripts
            .iter()
            .map(|script| {
                let expect = (!script.expect.is_empty()).then(|| {
                    if script.regex {
                        Regex::new(&script.expect).map_or(Expect::Invalid, Expect::Regex)
                    } else {
                        Expect::Plain(unescape(&script.expect))
                    }
                });
                let mut send = unescape(&script.send).into_bytes();
                send.push(b'\n');
                Step {
                    expect,
                    send,
                    optional: script.optional,
                }
            })
            .collect();
        Self { steps }
    }

    /// Scripts without `expect` at the start of the list, sent once at connect.
    pub fn start(&mut self) -> Vec<Vec<u8>> {
        let leading = self
            .steps
            .iter()
            .take_while(|step| step.expect.is_none())
            .count();
        self.steps.drain(..leading).map(|step| step.send).collect()
    }

    /// Checks one chunk of output and returns what to send.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        if self.steps.is_empty() {
            return Vec::new();
        }
        let text = String::from_utf8_lossy(chunk);
        let mut sent = Vec::new();
        let mut index = 0;
        while index < self.steps.len() {
            let step = &self.steps[index];
            let matched = match &step.expect {
                // Empty expects after the start are never sent, as in Tabby.
                None => {
                    index += 1;
                    continue;
                }
                Some(Expect::Plain(expect)) => text.contains(expect.as_str()),
                Some(Expect::Regex(regex)) => regex.is_match(&text),
                Some(Expect::Invalid) => false,
            };
            if matched {
                sent.push(self.steps.remove(index).send);
            } else if step.optional || matches!(step.expect, Some(Expect::Invalid)) {
                self.steps.remove(index);
            } else {
                break;
            }
        }
        sent
    }

    /// Whether every script ran.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.steps.is_empty()
    }
}
