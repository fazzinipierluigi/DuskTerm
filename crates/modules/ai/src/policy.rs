//! Decides whether a proposed command may run.
//!
//! This is a safety net, not a sandbox: shell syntax cannot be fully analyzed statically. Anything
//! that cannot be understood is never run automatically.

use regex::Regex;
use std::sync::OnceLock;

const WRAPPERS: [&str; 11] = [
    "sudo", "doas", "env", "nice", "nohup", "command", "exec", "time", "ionice", "stdbuf",
    "busybox",
];
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "dash", "ksh", "fish", "ash"];
const INTERPRETERS: [&str; 8] = [
    "python", "python2", "python3", "perl", "ruby", "node", "php", "lua",
];
const FETCHERS: [&str; 4] = ["curl", "wget", "fetch", "aria2c"];
const PROTECTED: [&str; 19] = [
    "/", "/bin", "/boot", "/dev", "/etc", "/home", "/lib", "/lib64", "/opt", "/proc", "/root",
    "/sbin", "/srv", "/sys", "/usr", "/var", "~", "$HOME", "${HOME}",
];
const MAX_NESTING: usize = 4;

/// How commands are approved.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ApprovalMode {
    /// Ask before every command.
    #[default]
    AskAlways,
    /// Run allowlisted simple commands, ask for the rest.
    Allowlist,
    /// Run simple commands that pass the blocklist, ask for the rest.
    AutoWithBlocklist,
}

/// Where a command would run.
#[derive(Clone, Debug, Default)]
pub struct CommandContext {
    pub mode: ApprovalMode,
    pub allowlist: Vec<String>,
    /// A host marked as production always asks.
    pub production: bool,
}

/// What may happen to a command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Decision {
    Allow,
    Ask(String),
    /// Refused, even with the user's approval.
    Blocked(String),
}

#[derive(Default)]
struct Parsed {
    /// Simple commands grouped by pipeline.
    pipelines: Vec<Vec<Vec<String>>>,
    /// Uses substitution, redirection or anything else that hides what runs.
    complex: bool,
    unterminated: bool,
}

#[allow(clippy::too_many_lines, reason = "one linear shell tokenizer")]
fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let (mut pipeline, mut words, mut word): (Vec<Vec<String>>, Vec<String>, Option<String>) =
        (Vec::new(), Vec::new(), None);
    let mut chars = text.chars().peekable();
    let end_word = |words: &mut Vec<String>, word: &mut Option<String>| {
        if let Some(done) = word.take() {
            words.push(done);
        }
    };
    let end_command = |pipeline: &mut Vec<Vec<String>>, words: &mut Vec<String>| {
        if !words.is_empty() {
            pipeline.push(std::mem::take(words));
        }
    };
    while let Some(character) = chars.next() {
        match character {
            '\\' => {
                if let Some(next) = chars.next()
                    && next != '\n'
                {
                    word.get_or_insert_default().push(next);
                }
            }
            '\'' => {
                let current = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => current.push(inner),
                        None => {
                            parsed.unterminated = true;
                            break;
                        }
                    }
                }
            }
            '"' => {
                let current = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => {
                            if let Some(next) = chars.next() {
                                current.push(next);
                            }
                        }
                        Some(inner) => {
                            if inner == '`' || (inner == '$' && chars.peek() == Some(&'(')) {
                                parsed.complex = true;
                            }
                            current.push(inner);
                        }
                        None => {
                            parsed.unterminated = true;
                            break;
                        }
                    }
                }
            }
            ' ' | '\t' => end_word(&mut words, &mut word),
            '|' => {
                end_word(&mut words, &mut word);
                end_command(&mut pipeline, &mut words);
                match chars.peek() {
                    Some('|') => {
                        chars.next();
                        parsed.pipelines.push(std::mem::take(&mut pipeline));
                    }
                    Some('&') => {
                        chars.next();
                    }
                    _ => {}
                }
            }
            // Enter arrives as a carriage return when text is typed into a terminal.
            ';' | '\n' | '\r' | '&' => {
                end_word(&mut words, &mut word);
                end_command(&mut pipeline, &mut words);
                parsed.pipelines.push(std::mem::take(&mut pipeline));
                if character == '&' && chars.peek() == Some(&'&') {
                    chars.next();
                }
            }
            '(' | ')' | '{' | '}' | '<' | '>' | '`' => {
                parsed.complex = true;
                end_word(&mut words, &mut word);
                if matches!(character, '(' | ')' | '{' | '}' | '`') {
                    end_command(&mut pipeline, &mut words);
                }
            }
            '$' => {
                if chars.peek() == Some(&'(') {
                    parsed.complex = true;
                }
                word.get_or_insert_default().push('$');
            }
            other => word.get_or_insert_default().push(other),
        }
    }
    end_word(&mut words, &mut word);
    end_command(&mut pipeline, &mut words);
    if !pipeline.is_empty() {
        parsed.pipelines.push(pipeline);
    }
    parsed.pipelines.retain(|commands| !commands.is_empty());
    parsed
}

fn base(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// Skips wrappers such as `sudo -u root` and environment assignments.
fn effective(words: &[String]) -> &[String] {
    let mut index = 0;
    while let Some(word) = words.get(index) {
        if is_assignment(word) {
            index += 1;
        } else if WRAPPERS.contains(&base(word)) {
            let wrapper = base(word);
            index += 1;
            while let Some(option) = words.get(index) {
                if is_assignment(option) {
                    index += 1;
                } else if option.starts_with('-') {
                    let takes_value = matches!(
                        (wrapper, option.as_str()),
                        ("sudo", "-u" | "-g" | "-h" | "-p" | "-C")
                            | ("nice", "-n")
                            | ("ionice", "-c" | "-n")
                            | ("env", "-u" | "-C")
                            | ("doas", "-u")
                    );
                    index += if takes_value { 2 } else { 1 };
                } else if wrapper == "nice" && option.parse::<i32>().is_ok() {
                    index += 1;
                } else {
                    break;
                }
            }
        } else {
            break;
        }
    }
    words.get(index..).unwrap_or(&[])
}

fn normalize_path(path: &str) -> String {
    let mut text = path.trim_end_matches('*').to_owned();
    while text.ends_with("/.") {
        text.truncate(text.len() - 1);
    }
    while text.contains("//") {
        text = text.replace("//", "/");
    }
    if text.len() > 1 {
        text.truncate(text.trim_end_matches('/').len().max(1));
    }
    text
}

fn is_protected(path: &str) -> bool {
    let normalized = normalize_path(path);
    PROTECTED.contains(&normalized.as_str())
}

fn has_short_flag(args: &[String], flag: char) -> bool {
    args.iter()
        .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(flag))
}

fn is_recursive(args: &[String]) -> bool {
    has_short_flag(args, 'r')
        || has_short_flag(args, 'R')
        || args.iter().any(|arg| arg == "--recursive")
}

fn blocked_simple(words: &[String], piped_input: bool, depth: usize) -> Option<String> {
    let words = effective(words);
    let (program, args) = words.split_first()?;
    let name = base(program);
    let targets = || args.iter().filter(|arg| !arg.starts_with('-'));
    match name {
        "rm" if is_recursive(args) => {
            if args.iter().any(|arg| arg == "--no-preserve-root")
                || targets().any(|arg| is_protected(arg))
            {
                return Some("recursive delete of a system or home folder".to_owned());
            }
            None
        }
        "chmod" | "chown" | "chgrp"
            if is_recursive(args) && targets().any(|arg| is_protected(arg)) =>
        {
            Some("recursive permission change on a system folder".to_owned())
        }
        "find"
            if args.first().is_some_and(|path| is_protected(path))
                && args
                    .iter()
                    .any(|arg| arg == "-delete" || arg == "-exec" || arg == "-execdir") =>
        {
            Some("mass change from a system folder".to_owned())
        }
        "mke2fs" | "wipefs" | "blkdiscard" => Some("erases a disk".to_owned()),
        program_name if program_name.starts_with("mkfs") => Some("formats a disk".to_owned()),
        "shred" if targets().any(|arg| arg.starts_with("/dev/")) => {
            Some("erases a disk".to_owned())
        }
        "dd" if args.iter().any(|arg| {
            arg.strip_prefix("of=")
                .is_some_and(|path| path.starts_with("/dev/") && !is_null_device(path))
        }) =>
        {
            Some("writes directly to a device".to_owned())
        }
        "eval" => blocked_text(&args.join(" "), depth + 1),
        shell if SHELLS.contains(&shell) => {
            let script = args
                .iter()
                .position(|arg| arg.starts_with('-') && arg.contains('c'));
            script
                .and_then(|index| args.get(index + 1))
                .and_then(|text| blocked_text(text, depth + 1))
        }
        "xargs" => {
            let inner: Vec<String> = args
                .iter()
                .skip_while(|arg| arg.starts_with('-'))
                .cloned()
                .collect();
            if piped_input
                && effective(&inner)
                    .first()
                    .is_some_and(|tool| base(tool) == "rm")
                && is_recursive(&inner)
            {
                return Some("recursive delete with arguments from a pipe".to_owned());
            }
            blocked_simple(&inner, false, depth + 1)
        }
        _ => None,
    }
}

const fn null_devices() -> [&'static str; 3] {
    ["/dev/null", "/dev/zero", "/dev/stdout"]
}

fn is_null_device(path: &str) -> bool {
    null_devices().contains(&path)
}

fn raw_patterns() -> &'static [(Regex, &'static str)] {
    static PATTERNS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    PATTERNS.get_or_init(|| {
        [
            (r":\s*\(\s*\)\s*\{.*:\s*\|\s*:.*&.*\}", "fork bomb"),
            (r"(?:^|[^\w])(?:sh|bash|zsh|dash|ksh)\b[^|;]*(?:<\(|\$\(|`)\s*(?:curl|wget|fetch)\b", "runs code downloaded from the network"),
            (r">\s*/dev/(?:sd|hd|vd|xvd|nvme|mmcblk|disk|loop)", "writes directly to a device"),
        ]
        .into_iter()
        .filter_map(|(pattern, reason)| Regex::new(pattern).ok().map(|regex| (regex, reason)))
        .collect()
    })
}

fn strip_quoted(text: &str) -> String {
    // Quoted text is data unless a shell runs it, and that case is parsed separately.
    let mut out = String::with_capacity(text.len());
    let mut quote = None;
    for character in text.chars() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => {}
            None if character == '\'' => quote = Some(character),
            None => out.push(character),
        }
    }
    out
}

fn blocked_text(text: &str, depth: usize) -> Option<String> {
    if depth > MAX_NESTING {
        return Some("too many nested shells to check".to_owned());
    }
    let visible = strip_quoted(text);
    for (pattern, reason) in raw_patterns() {
        if pattern.is_match(&visible) {
            return Some((*reason).to_owned());
        }
    }
    for pipeline in parse(text).pipelines {
        let mut fetched = false;
        for (index, words) in pipeline.iter().enumerate() {
            if let Some(reason) = blocked_simple(words, index > 0, depth) {
                return Some(reason);
            }
            let inner = effective(words);
            if let Some(program) = inner.first().map(|word| base(word)) {
                if fetched && (SHELLS.contains(&program) || INTERPRETERS.contains(&program)) {
                    return Some("runs code downloaded from the network".to_owned());
                }
                fetched = fetched || FETCHERS.contains(&program);
            }
        }
    }
    None
}

fn complexity(parsed: &Parsed) -> Option<&'static str> {
    if parsed.unterminated {
        return Some("the quoting could not be understood");
    }
    if parsed.complex {
        return Some("it uses shell substitution or redirection");
    }
    for pipeline in &parsed.pipelines {
        for words in pipeline {
            let inner = effective(words);
            if inner.len() != words.len() {
                return Some("it changes user or environment");
            }
            let Some(program) = inner.first().map(|word| base(word)) else {
                continue;
            };
            if SHELLS.contains(&program)
                || program == "eval"
                || program == "source"
                || program == "."
            {
                return Some("it starts another shell");
            }
            if INTERPRETERS.contains(&program)
                && inner.iter().any(|arg| arg.starts_with("-c") || arg == "-e")
            {
                return Some("it runs inline code");
            }
            if program == "xargs" {
                return Some("it builds commands from input");
            }
        }
    }
    None
}

fn allowlisted(parsed: &Parsed, allowlist: &[String]) -> bool {
    let [pipeline] = parsed.pipelines.as_slice() else {
        return false;
    };
    let [words] = pipeline.as_slice() else {
        return false;
    };
    allowlist.iter().any(|entry| {
        let wanted: Vec<&str> = entry.split_whitespace().collect();
        !wanted.is_empty()
            && words.len() >= wanted.len()
            && words
                .iter()
                .zip(&wanted)
                .all(|(word, expected)| word == expected)
    })
}

/// Classifies a command. The blocklist applies in every mode.
#[must_use]
pub fn evaluate(command: &str, context: &CommandContext) -> Decision {
    if let Some(reason) = blocked_text(command, 0) {
        return Decision::Blocked(reason);
    }
    if context.mode == ApprovalMode::AskAlways {
        return Decision::Ask("every command needs approval".to_owned());
    }
    if context.production {
        return Decision::Ask("this host is marked as production".to_owned());
    }
    let parsed = parse(command);
    if let Some(reason) = complexity(&parsed) {
        return Decision::Ask(format!("needs approval because {reason}"));
    }
    match context.mode {
        ApprovalMode::Allowlist if allowlisted(&parsed, &context.allowlist) => Decision::Allow,
        ApprovalMode::Allowlist => Decision::Ask("not on the allowlist".to_owned()),
        _ if parsed.pipelines.is_empty() => Decision::Ask("empty command".to_owned()),
        _ => Decision::Allow,
    }
}
