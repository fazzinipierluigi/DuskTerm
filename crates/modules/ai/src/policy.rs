//! Decides whether a proposed command may run.
//!
//! This is a safety net, not a sandbox: shell syntax cannot be fully analyzed statically. Anything
//! that cannot be understood is never run automatically.

use regex::Regex;
use std::sync::OnceLock;

const WRAPPERS: [&str; 14] = [
    "sudo", "doas", "pkexec", "env", "nice", "nohup", "command", "exec", "time", "timeout",
    "setsid", "ionice", "stdbuf", "busybox",
];
/// Programs that may name a disk without writing to it.
const DISK_READERS: [&str; 7] = ["ls", "lsblk", "stat", "file", "blkid", "df", "echo"];
const DISK_PREFIXES: [&str; 8] = [
    "/dev/sd",
    "/dev/hd",
    "/dev/vd",
    "/dev/xvd",
    "/dev/nvme",
    "/dev/mmcblk",
    "/dev/disk",
    "/dev/loop",
];
const SHELLS: [&str; 7] = ["sh", "bash", "zsh", "dash", "ksh", "fish", "ash"];
const INTERPRETERS: [&str; 8] = [
    "python", "python2", "python3", "perl", "ruby", "node", "php", "lua",
];
/// Programs that may run without approval when every argument is plain.
const FLAGS_ONLY: [&str; 7] = ["pwd", "whoami", "uname", "df", "free", "uptime", "id"];
const GIT_STATUS_FLAGS: [&str; 5] = ["--short", "-s", "--branch", "-b", "--porcelain"];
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
            '#' if word.is_none() => {
                while chars.peek().is_some_and(|next| *next != '\n') {
                    chars.next();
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
                } else if matches!(wrapper, "nice" | "timeout")
                    && option
                        .trim_end_matches(|c: char| c.is_ascii_alphabetic())
                        .parse::<f64>()
                        .is_ok()
                {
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
    let trimmed = path.trim_end_matches(['*', '/']);
    if !path.starts_with('/') {
        return if trimmed.is_empty() {
            path.to_owned()
        } else {
            trimmed.to_owned()
        };
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in trimmed.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    format!("/{}", parts.join("/"))
}

fn names_disk(argument: &str) -> bool {
    let value = argument
        .split_once('=')
        .map_or(argument, |(_, value)| value);
    if !value.starts_with('/') {
        return false;
    }
    let path = normalize_path(value);
    DISK_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
}

fn is_protected(path: &str) -> bool {
    let normalized = normalize_path(path);
    // A glob near the root can expand to a system folder.
    let shallow_glob = normalized.starts_with('/')
        && normalized.matches('/').count() == 1
        && normalized.contains(['*', '?', '[']);
    shallow_glob || PROTECTED.contains(&normalized.as_str())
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
    if words.first().is_some_and(|word| base(word) == "env")
        && let Some(index) = words
            .iter()
            .position(|word| word == "-S" || word == "--split-string")
        && let Some(reason) = words
            .get(index + 1)
            .and_then(|text| blocked_text(text, depth + 1))
    {
        return Some(reason);
    }
    let words = effective(words);
    let (program, args) = words.split_first()?;
    let name = base(program);
    let targets = || args.iter().filter(|arg| !arg.starts_with('-'));
    if !DISK_READERS.contains(&name) && args.iter().any(|arg| names_disk(arg)) {
        return Some("names a disk device".to_owned());
    }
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
            let script = args.iter().position(|arg| {
                arg.starts_with('-') && !arg.starts_with("--") && arg.contains('c')
            });
            script
                .and_then(|index| args.get(index + 1))
                .and_then(|text| blocked_text(text, depth + 1))
        }
        "su" => {
            let script = args
                .iter()
                .position(|arg| arg == "-c" || arg == "--command");
            script
                .and_then(|index| args.get(index + 1))
                .and_then(|text| blocked_text(text, depth + 1))
        }
        "xargs" => {
            let mut start = 0;
            while let Some(arg) = args.get(start).filter(|arg| arg.starts_with('-')) {
                let takes_value =
                    matches!(arg.as_str(), "-n" | "-I" | "-L" | "-P" | "-d" | "-E" | "-s");
                start += if takes_value { 2 } else { 1 };
            }
            let inner: Vec<String> = args.get(start..).unwrap_or(&[]).to_vec();
            if (piped_input || !inner.is_empty())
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

fn is_interpreter(program: &str) -> bool {
    let family = program
        .split(|c: char| c == '.' || c.is_ascii_digit())
        .next()
        .unwrap_or(program);
    INTERPRETERS.contains(&program) || INTERPRETERS.contains(&family)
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

/// Expands the forms a shell resolves before running anything.
fn expand_tricks(text: &str) -> String {
    let spaced = text.replace("${IFS}", " ").replace("$IFS", " ");
    let mut out = String::with_capacity(spaced.len());
    let mut chars = spaced.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '$' || chars.peek() != Some(&'\'') {
            out.push(character);
            continue;
        }
        chars.next();
        out.push('\'');
        while let Some(inner) = chars.next() {
            match inner {
                '\'' => break,
                '\\' => match chars.next() {
                    Some('x') => {
                        let hex: String = chars.by_ref().take(2).collect();
                        if let Ok(byte) = u8::from_str_radix(&hex, 16) {
                            out.push(char::from(byte));
                        }
                    }
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => {}
                },
                other => out.push(other),
            }
        }
        out.push('\'');
    }
    out
}

/// Why a text must never run, if any.
#[must_use]
pub fn blocked_reason(text: &str) -> Option<String> {
    blocked_text(text, 0)
}

/// Applies what a shell line editor would do with these keys, then checks the result.
#[must_use]
pub fn blocked_keys(keys: &str) -> Option<String> {
    let mut line = String::new();
    let mut chars = keys.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '\u{7f}' | '\u{8}' => {
                line.pop();
            }
            '\u{15}' => line.clear(),
            '\u{17}' => {
                let kept = line
                    .trim_end()
                    .rfind(char::is_whitespace)
                    .map_or(0, |index| index + 1);
                line.truncate(kept);
            }
            '\u{1b}' => {
                if chars.next_if_eq(&'[').is_some() {
                    while chars
                        .next()
                        .is_some_and(|next| !next.is_ascii_alphabetic() && next != '~')
                    {
                    }
                } else {
                    chars.next();
                }
            }
            '\r' | '\n' => {
                if let Some(reason) = blocked_text(&line, 0) {
                    return Some(reason);
                }
                line.clear();
            }
            other if other.is_control() => {}
            other => line.push(other),
        }
    }
    blocked_text(&line, 0)
}

fn has_hidden_characters(text: &str) -> bool {
    text.chars().any(|character| {
        (character.is_control() && !matches!(character, '\n' | '\t'))
            || matches!(character, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
    })
}

fn blocked_text(text: &str, depth: usize) -> Option<String> {
    if depth > MAX_NESTING {
        return Some("too many nested shells to check".to_owned());
    }
    let expanded = expand_tricks(text);
    let text = expanded.as_str();
    if let Some((_, script)) = text.split_once("<<<")
        && let Some(reason) = parse(script)
            .pipelines
            .iter()
            .flatten()
            .flatten()
            .find_map(|word| blocked_text(word, depth + 1))
    {
        return Some(reason);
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
                if fetched && (SHELLS.contains(&program) || is_interpreter(program)) {
                    return Some("runs code downloaded from the network".to_owned());
                }
                fetched = fetched || FETCHERS.contains(&program);
            }
        }
    }
    None
}

/// Accepts only plain words, so nothing can expand, chain or redirect.
fn plain_words(command: &str) -> Option<Vec<&str>> {
    let plain = command
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || " -_./=:,@+%".contains(c));
    let words: Vec<&str> = command.split(' ').filter(|word| !word.is_empty()).collect();
    (plain && !words.is_empty()).then_some(words)
}

/// A closed list of read-only programs. Everything else asks.
fn is_read_only(words: &[&str]) -> bool {
    let Some((program, args)) = words.split_first() else {
        return false;
    };
    match *program {
        "ls" => true,
        "date" | "hostname" => args.is_empty(),
        "git" => {
            args.first() == Some(&"status")
                && args[1..].iter().all(|arg| GIT_STATUS_FLAGS.contains(arg))
        }
        name if FLAGS_ONLY.contains(&name) => args.iter().all(|arg| arg.starts_with('-')),
        _ => false,
    }
}

fn allowlisted(words: &[&str], command: &str, allowlist: &[String]) -> bool {
    allowlist.iter().any(|entry| {
        let wanted: Vec<&str> = entry.split_whitespace().collect();
        let exact = entry.trim() == command.trim();
        let prefix = !wanted.is_empty()
            && words.len() >= wanted.len()
            && words[..wanted.len()] == wanted[..];
        exact || (prefix && is_read_only(words))
    })
}

/// Classifies a command. The blocklist applies in every mode.
#[must_use]
pub fn evaluate(command: &str, context: &CommandContext) -> Decision {
    if has_hidden_characters(command) {
        return Decision::Blocked("it contains control or invisible characters".to_owned());
    }
    if let Some(reason) = blocked_text(command, 0) {
        return Decision::Blocked(reason);
    }
    if context.mode == ApprovalMode::AskAlways {
        return Decision::Ask("every command needs approval".to_owned());
    }
    if context.production {
        return Decision::Ask("this host is marked as production".to_owned());
    }
    let Some(words) = plain_words(command) else {
        return Decision::Ask("it uses shell syntax".to_owned());
    };
    let allowed = match context.mode {
        ApprovalMode::Allowlist => allowlisted(&words, command, &context.allowlist),
        _ => is_read_only(&words),
    };
    if allowed {
        Decision::Allow
    } else {
        Decision::Ask("not on the read-only list".to_owned())
    }
}
