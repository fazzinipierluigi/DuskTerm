//! A minimal client of git's smart-HTTP protocol v2 that fetches one commit into memory, for
//! plugin installs on machines without git.
//!
//! Three requests: the capability advertisement (`GET info/refs`, which also follows a moved
//! repository's redirects), `ls-refs`, then one `fetch` of the wanted commit at depth 1. The
//! answers are untrusted: every length is checked, the total is capped by `limit`, and every
//! object read is checked against its id. Nothing is written to disk.

mod objects;
mod pack;
mod pktline;

use dt_http::{Answer, Client, HttpError};
use objects::{Id, Store, hex, parse_hex_id};
use pktline::{Pkt, Reader, push_delim, push_flush, push_line, text, truncated};

/// Redirects followed for the capability advertisement; the later POSTs follow none.
const MAX_REDIRECTS: usize = 5;
const INFO_REFS: &str = "/info/refs?service=git-upload-pack";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum GitError {
    #[error("the repository could not be reached: {0}")]
    Http(String),
    #[error("the server answered something unexpected: {0}")]
    Protocol(String),
    #[error("{0} was not found in the repository")]
    RefNotFound(String),
    #[error("{0} was not found in the repository")]
    MissingFile(String),
    #[error("the repository data is damaged: {0}")]
    Corrupt(String),
    #[error("an object does not match its id")]
    IdMismatch,
    #[error("the repository is larger than the allowed size")]
    TooLarge,
    #[error("SSH URLs need git; use the repository's HTTPS URL")]
    SshUrl,
    /// The client's cancel flag ([`dt_http::Client::with_cancel`]) was set.
    #[error("the download was cancelled")]
    Cancelled,
}

/// What to fetch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefSpec {
    /// The highest `X.Y.Z` tag (an optional leading `v` is accepted), else `HEAD`.
    LatestTag,
    /// A branch, a tag or a full commit id.
    Named(String),
}

/// One commit's objects, in memory.
pub struct Fetched {
    store: Store,
    commit: Id,
    reference: String,
    ofs_deltas: usize,
    ref_deltas: usize,
}

impl Fetched {
    /// The fetched commit's id.
    #[must_use]
    pub fn commit(&self) -> [u8; 20] {
        self.commit
    }

    /// The resolved ref name, such as `refs/tags/1.2.0` or `HEAD`, or the commit id asked for.
    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// The bytes of the regular file at the `/`-separated `path` in the commit.
    ///
    /// # Errors
    /// [`GitError::MissingFile`] when the path is absent, is not a regular file, crosses a
    /// symlink or submodule, or is absolute or holds empty, `.` or `..` segments;
    /// [`GitError::IdMismatch`] or [`GitError::Corrupt`] when an object on the way is wrong.
    pub fn file(&self, path: &str) -> Result<Vec<u8>, GitError> {
        self.store.file(&self.commit, path)
    }

    /// How many `OFS_DELTA` and `REF_DELTA` objects the pack held. For tests.
    #[doc(hidden)]
    #[must_use]
    pub fn delta_counts(&self) -> (usize, usize) {
        (self.ofs_deltas, self.ref_deltas)
    }
}

/// Fetches the commit `spec` names from the repository at the HTTPS `url`.
///
/// `limit` caps each answer and the inflated size of the pack's objects. A `client` made with
/// [`dt_http::Client::with_cancel`] stops between requests and between the reads of an answer.
///
/// # Errors
/// [`GitError::SshUrl`] for SSH URLs, [`GitError::Protocol`] for other non-HTTPS URLs and
/// unexpected answers, [`GitError::RefNotFound`] when nothing matches `spec`, and the other
/// variants for network failures, damaged data or an answer over `limit`.
pub fn fetch(client: &Client, url: &str, spec: &RefSpec, limit: u64) -> Result<Fetched, GitError> {
    let base = check_url(url)?;
    let (base, capabilities) = discover(client, base, limit)?;
    let refs = ls_refs(client, &base, &capabilities, limit)?;
    let (reference, want) = resolve(spec, &refs)?;
    if client.cancelled() {
        return Err(GitError::Cancelled);
    }
    let pack = fetch_pack(client, &base, &capabilities, &want, limit).map_err(|error| {
        match (&error, spec) {
            (GitError::Protocol(message), RefSpec::Named(name))
                if message.contains("not our ref") =>
            {
                GitError::RefNotFound(name.clone())
            }
            _ => error,
        }
    })?;
    if client.cancelled() {
        return Err(GitError::Cancelled);
    }
    let parsed = pack::parse(&pack, limit)?;
    let commit = parsed.store.peel_to_commit(want)?;
    tracing::debug!(objects = parsed.store.objects.len(), "git fetch done");
    Ok(Fetched {
        store: parsed.store,
        commit,
        reference,
        ofs_deltas: parsed.ofs_deltas,
        ref_deltas: parsed.ref_deltas,
    })
}

/// Checks the URL and returns it without trailing slashes.
fn check_url(url: &str) -> Result<String, GitError> {
    let protocol = |what: &str| GitError::Protocol(what.to_owned());
    if ["ssh://", "git+ssh://", "ssh+git://"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
    {
        return Err(GitError::SshUrl);
    }
    if !url.contains("://") {
        // git reads `host:path` and `user@host:path`, with the colon before any slash, as SSH.
        let colon = url.find(':');
        let slash = url.find('/');
        if colon.is_some_and(|colon| slash.is_none_or(|slash| colon < slash)) {
            return Err(GitError::SshUrl);
        }
        return Err(protocol("only https:// repository URLs are supported"));
    }
    if !(url.starts_with("https://") || dt_http::loopback_http(url)) {
        return Err(protocol("only https:// repository URLs are supported"));
    }
    if url.contains(['?', '#']) {
        return Err(protocol("a repository URL has no query or fragment"));
    }
    if authority(url).contains('@') {
        return Err(protocol("a repository URL cannot hold credentials"));
    }
    Ok(url.trim_end_matches('/').to_owned())
}

/// The `host[:port]` part of a URL that has a scheme.
fn authority(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    rest.get(..end).unwrap_or(rest)
}

fn http_error(error: HttpError) -> GitError {
    match error {
        HttpError::TooLarge(_) => GitError::TooLarge,
        HttpError::Cancelled => GitError::Cancelled,
        HttpError::Status { status, body } => GitError::Http(format!(
            "the server answered {status}: {}",
            printable(body.as_bytes())
        )),
        other => GitError::Http(printable(other.to_string().as_bytes())),
    }
}

/// Untrusted text for an error message: printable ASCII only, at most 200 characters.
fn printable(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| {
            if byte.is_ascii_graphic() || *byte == b' ' {
                char::from(*byte)
            } else {
                '?'
            }
        })
        .take(200)
        .collect::<String>()
        .trim()
        .to_owned()
}

const POST_HEADERS: [(&str, &str); 3] = [
    ("content-type", "application/x-git-upload-pack-request"),
    ("accept", "application/x-git-upload-pack-result"),
    ("git-protocol", "version=2"),
];

/// What the server's capability advertisement allows.
struct Capabilities {
    shallow: bool,
    object_format: bool,
}

/// GETs the capability advertisement, following redirects, and returns the final base URL.
fn discover(
    client: &Client,
    mut base: String,
    limit: u64,
) -> Result<(String, Capabilities), GitError> {
    for _ in 0..=MAX_REDIRECTS {
        let url = format!("{base}{INFO_REFS}");
        match client
            .get_once(&url, &[("git-protocol", "version=2")], limit)
            .map_err(http_error)?
        {
            Answer::Body(body) => return Ok((base, capabilities(&body)?)),
            Answer::Redirect(location) => base = redirect_base(&url, &location)?,
        }
    }
    Err(GitError::Protocol("too many redirects".into()))
}

/// The repository base a redirect of the capability request at `from` points to. It passes
/// the same checks as a URL the user gave.
fn redirect_base(from: &str, location: &str) -> Result<String, GitError> {
    let target = redirect_target(from, location)?;
    let base = target
        .strip_suffix(INFO_REFS)
        .ok_or_else(|| GitError::Protocol("a redirect to another kind of address".into()))?;
    check_url(base)
}

/// Resolves a `Location` against `from`: only to https, or from loopback http to loopback
/// http, and never with credentials.
fn redirect_target(from: &str, location: &str) -> Result<String, GitError> {
    let refused = || GitError::Protocol("a redirect to a non-https address was refused".into());
    let (scheme, _) = from.split_once("://").ok_or_else(refused)?;
    let target = if location.contains("://") {
        location.to_owned()
    } else if location.starts_with("//") {
        format!("{scheme}:{location}")
    } else if location.starts_with('/') {
        format!("{scheme}://{}{location}", authority(from))
    } else {
        return Err(refused());
    };
    let allowed = target.starts_with("https://")
        || (dt_http::loopback_http(&target) && dt_http::loopback_http(from));
    if !allowed || authority(&target).contains('@') {
        return Err(refused());
    }
    Ok(target)
}

fn capabilities(body: &[u8]) -> Result<Capabilities, GitError> {
    let not_v2 = || GitError::Protocol("the server does not speak git protocol v2".into());
    let mut reader = Reader::new(body);
    let mut first = reader.expect_pkt()?;
    // Some servers send the protocol v0 service line before the v2 advertisement.
    if matches!(first, Pkt::Data(line) if line.starts_with(b"# service=")) {
        if reader.expect_pkt()? != Pkt::Flush {
            return Err(not_v2());
        }
        first = reader.expect_pkt()?;
    }
    if first != Pkt::Data(b"version 2\n") {
        return Err(not_v2());
    }
    let (mut ls_refs, mut fetch, mut shallow, mut object_format) = (false, false, false, false);
    loop {
        match reader.expect_pkt()? {
            Pkt::Flush => break,
            Pkt::Data(line) => {
                let line = text(line);
                let (key, value) = match line.iter().position(|byte| *byte == b'=') {
                    Some(at) => (line.get(..at).unwrap_or_default(), line.get(at + 1..)),
                    None => (line, None),
                };
                match key {
                    b"ls-refs" => ls_refs = true,
                    b"fetch" => {
                        fetch = true;
                        shallow = value.is_some_and(|value| {
                            value.split(|byte| *byte == b' ').any(|f| f == b"shallow")
                        });
                    }
                    b"object-format" => {
                        if value != Some(b"sha1") {
                            return Err(GitError::Protocol(
                                "only SHA-1 repositories are supported".into(),
                            ));
                        }
                        object_format = true;
                    }
                    _ => {}
                }
            }
            _ => return Err(not_v2()),
        }
    }
    if !(ls_refs && fetch) {
        return Err(not_v2());
    }
    Ok(Capabilities {
        shallow,
        object_format,
    })
}

/// One advertised ref.
struct Ref {
    name: String,
    id: Id,
    peeled: Option<Id>,
}

impl Ref {
    /// The commit it points at, through an annotated tag when the server peeled it.
    fn target(&self) -> Id {
        self.peeled.unwrap_or(self.id)
    }
}

fn command(name: &str, capabilities: &Capabilities) -> Vec<u8> {
    let mut body = Vec::new();
    push_line(&mut body, &format!("command={name}"));
    if capabilities.object_format {
        push_line(&mut body, "object-format=sha1");
    }
    push_delim(&mut body);
    body
}

fn ls_refs(
    client: &Client,
    base: &str,
    capabilities: &Capabilities,
    limit: u64,
) -> Result<Vec<Ref>, GitError> {
    let mut body = command("ls-refs", capabilities);
    for line in [
        "peel",
        "symrefs",
        "ref-prefix HEAD",
        "ref-prefix refs/heads/",
        "ref-prefix refs/tags/",
    ] {
        push_line(&mut body, line);
    }
    push_flush(&mut body);
    let answer = client
        .post_bytes(
            &format!("{base}/git-upload-pack"),
            &POST_HEADERS,
            &body,
            limit,
        )
        .map_err(http_error)?;
    parse_refs(&answer)
}

fn parse_refs(answer: &[u8]) -> Result<Vec<Ref>, GitError> {
    let malformed = || GitError::Protocol("a malformed ref line".into());
    let mut reader = Reader::new(answer);
    let mut refs = Vec::new();
    loop {
        let line = match reader.expect_pkt()? {
            Pkt::Flush => return Ok(refs),
            Pkt::Data(line) => text(line),
            _ => return Err(malformed()),
        };
        if let Some(message) = line.strip_prefix(b"ERR ") {
            return Err(GitError::Protocol(printable(message)));
        }
        let mut fields = line.split(|byte| *byte == b' ');
        let id = fields.next().and_then(parse_hex_id).ok_or_else(malformed)?;
        let name = fields
            .next()
            .filter(|name| !name.is_empty())
            .and_then(|name| std::str::from_utf8(name).ok())
            .ok_or_else(malformed)?
            .to_owned();
        let mut peeled = None;
        for attribute in fields {
            if let Some(value) = attribute.strip_prefix(b"peeled:") {
                peeled = Some(parse_hex_id(value).ok_or_else(malformed)?);
            }
        }
        refs.push(Ref { name, id, peeled });
    }
}

/// `X.Y.Z` with an optional leading `v`.
fn version(tag: &str) -> Option<(u64, u64, u64)> {
    let tag = tag.strip_prefix('v').unwrap_or(tag);
    let mut parts = tag.split('.').map(|part| {
        if !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()) {
            part.parse::<u64>().ok()
        } else {
            None
        }
    });
    let version = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(version)
}

/// The ref name and the id to fetch.
fn resolve(spec: &RefSpec, refs: &[Ref]) -> Result<(String, Id), GitError> {
    let named = |name: &str| refs.iter().find(|reference| reference.name == name);
    match spec {
        RefSpec::LatestTag => {
            let latest = refs
                .iter()
                .filter_map(|reference| {
                    let tag = reference.name.strip_prefix("refs/tags/")?;
                    // Same version with and without `v`: the plain one wins.
                    Some(((version(tag)?, !tag.starts_with('v')), reference))
                })
                .max_by_key(|(key, _)| *key)
                .map(|(_, reference)| reference)
                .or_else(|| named("HEAD"))
                .ok_or_else(|| GitError::RefNotFound("HEAD".into()))?;
            Ok((latest.name.clone(), latest.target()))
        }
        RefSpec::Named(name) => {
            if let Some(id) = parse_hex_id(name.as_bytes()) {
                return Ok((hex(&id), id));
            }
            let found = if name == "HEAD" || name.starts_with("refs/") {
                named(name)
            } else {
                named(&format!("refs/heads/{name}")).or_else(|| named(&format!("refs/tags/{name}")))
            };
            found
                .map(|reference| (reference.name.clone(), reference.target()))
                .ok_or_else(|| GitError::RefNotFound(name.clone()))
        }
    }
}

fn fetch_pack(
    client: &Client,
    base: &str,
    capabilities: &Capabilities,
    want: &Id,
    limit: u64,
) -> Result<Vec<u8>, GitError> {
    let mut body = command("fetch", capabilities);
    push_line(&mut body, &format!("want {}", hex(want)));
    if capabilities.shallow {
        push_line(&mut body, "deepen 1");
    }
    for line in ["ofs-delta", "no-progress", "done"] {
        push_line(&mut body, line);
    }
    push_flush(&mut body);
    let answer = client
        .post_bytes(
            &format!("{base}/git-upload-pack"),
            &POST_HEADERS,
            &body,
            limit,
        )
        .map_err(http_error)?;
    unpack_answer(&answer)
}

/// The pack inside a fetch answer: sections up to `packfile`, then sideband pkt-lines.
fn unpack_answer(answer: &[u8]) -> Result<Vec<u8>, GitError> {
    let unexpected = |what: &str| GitError::Protocol(what.to_owned());
    let mut reader = Reader::new(answer);
    loop {
        let line = match reader.expect_pkt()? {
            Pkt::Data(line) => text(line),
            _ => return Err(unexpected("the server sent no pack")),
        };
        if let Some(message) = line.strip_prefix(b"ERR ") {
            return Err(GitError::Protocol(printable(message)));
        }
        match line {
            b"packfile" => break,
            b"acknowledgments" | b"shallow-info" | b"wanted-refs" | b"packfile-uris" => loop {
                match reader.expect_pkt()? {
                    Pkt::Delim => break,
                    Pkt::Data(_) => {}
                    _ => return Err(unexpected("the server sent no pack")),
                }
            },
            _ => return Err(unexpected("an unknown section in the fetch answer")),
        }
    }
    let mut pack = Vec::new();
    loop {
        match reader.next_pkt()? {
            Some(Pkt::Flush | Pkt::End) => return Ok(pack),
            Some(Pkt::Data(payload)) => match payload.split_first() {
                Some((1, data)) => pack.extend_from_slice(data),
                Some((2, _)) => {}
                Some((3, message)) => return Err(GitError::Protocol(printable(message))),
                _ => return Err(unexpected("an unknown sideband channel")),
            },
            Some(Pkt::Delim) => return Err(unexpected("a delimiter inside the pack")),
            None => return Err(truncated()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    fn line(id: char, name: &str, extra: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let id: String = std::iter::repeat_n(id, 40).collect();
        push_line(&mut out, &format!("{id} {name}{extra}"));
        out
    }

    fn refs(lines: &[Vec<u8>]) -> Vec<Ref> {
        let mut answer: Vec<u8> = lines.concat();
        push_flush(&mut answer);
        parse_refs(&answer).unwrap()
    }

    #[test]
    fn latest_tag_picks_the_highest_version() {
        let peeled = format!(" peeled:{}", "e".repeat(40));
        let all = refs(&[
            line('a', "HEAD", ""),
            line('b', "refs/tags/0.9.0", ""),
            line('c', "refs/tags/v0.10.0", &peeled),
            line('d', "refs/tags/0.10.0-rc1", ""),
            line('f', "refs/tags/nightly", ""),
            line('1', "refs/heads/main", ""),
        ]);
        let (name, id) = resolve(&RefSpec::LatestTag, &all).unwrap();
        assert_eq!(name, "refs/tags/v0.10.0");
        assert_eq!(id, [0xee; 20]);
        let none = refs(&[line('a', "HEAD", ""), line('f', "refs/tags/nightly", "")]);
        assert_eq!(resolve(&RefSpec::LatestTag, &none).unwrap().0, "HEAD");
        assert_eq!(version("1.2.3"), Some((1, 2, 3)));
        for bad in [
            "1.2",
            "1.2.3.4",
            "1..3",
            "v",
            "1.2.x",
            "+1.2.3",
            "99999999999999999999.0.0",
        ] {
            assert_eq!(version(bad), None, "{bad}");
        }
    }

    #[test]
    fn urls_are_checked() {
        assert_eq!(check_url("git@github.com:a/b.git"), Err(GitError::SshUrl));
        assert_eq!(check_url("ssh://h/a"), Err(GitError::SshUrl));
        assert_eq!(check_url("https://h/a.git/").unwrap(), "https://h/a.git");
        for bad in [
            "http://h/a",
            "./a",
            "https://u@h/a",
            "https://h/a?x",
            "ftp://h/a",
        ] {
            assert!(
                matches!(check_url(bad), Err(GitError::Protocol(_))),
                "{bad}"
            );
        }
        let from = "https://h/a/info/refs?service=git-upload-pack";
        assert_eq!(redirect_target(from, "/b/x").unwrap(), "https://h/b/x");
        assert_eq!(redirect_target(from, "//g/b").unwrap(), "https://g/b");
        for bad in [
            "http://g/b",
            "relative/b",
            "https://u:p@g/b",
            "http://127.0.0.1/b",
        ] {
            assert!(redirect_target(from, bad).is_err(), "{bad}");
        }
        let local = "http://127.0.0.1:9/a/info/refs?service=git-upload-pack";
        assert!(redirect_target(local, "http://127.0.0.1:9/b").is_ok());

        // The base taken from a redirect passes the same checks as the URL the user gave.
        let full = |path: &str| format!("https://g{path}{INFO_REFS}");
        assert_eq!(
            redirect_base(from, &full("/b.git")).unwrap(),
            "https://g/b.git"
        );
        for bad in ["/b?x", "/b#x", "/b?x=/c"] {
            assert!(
                matches!(redirect_base(from, &full(bad)), Err(GitError::Protocol(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn garbled_answers_are_errors() {
        let mut good = Vec::new();
        push_line(&mut good, "version 2");
        push_line(&mut good, "ls-refs");
        push_line(&mut good, "fetch=shallow");
        push_flush(&mut good);
        assert!(capabilities(&good).is_ok());
        for cut in 0..good.len() {
            assert!(capabilities(&good[..cut]).is_err(), "cut at {cut}");
        }
        let mut v0 = Vec::new();
        push_line(&mut v0, "# service=git-upload-pack");
        push_flush(&mut v0);
        push_line(&mut v0, &format!("{} HEAD\0multi_ack", "a".repeat(40)));
        assert!(capabilities(&v0).is_err());
        let mut sha256 = good.clone();
        sha256.truncate(sha256.len() - 4);
        push_line(&mut sha256, "object-format=sha256");
        push_flush(&mut sha256);
        assert!(capabilities(&sha256).is_err());

        let mut answer = Vec::new();
        push_line(&mut answer, "packfile");
        answer.extend_from_slice(b"0009\x01PACK");
        answer.extend_from_slice(b"0008\x03bad");
        assert_eq!(
            unpack_answer(&answer),
            Err(GitError::Protocol("bad".into()))
        );
        let mut error = Vec::new();
        push_line(&mut error, "ERR upload-pack: not our ref");
        assert!(matches!(unpack_answer(&error), Err(GitError::Protocol(_))));
        assert!(unpack_answer(&answer[..answer.len() - 8]).is_err());
    }
}
