//! The fetch client against `git http-backend` behind a small local CGI shim; no network.
//!
//! The fixtures need the `git` CLI (test-only). Without it every test prints why and returns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_git_fetch::{Fetched, GitError, RefSpec, fetch};
use dt_http::Client;
use flate2::write::ZlibEncoder;
use flate2::{Compression, Decompress, FlushDecompress};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

const LIMIT: u64 = 16 * 1024 * 1024;

/// The fixture repositories and the empty directory used as the process's working directory.
struct Fixture {
    repos: PathBuf,
    cwd: PathBuf,
    backend: PathBuf,
}

fn fixture() -> Option<&'static Fixture> {
    static FIXTURE: OnceLock<Option<Fixture>> = OnceLock::new();
    FIXTURE
        .get_or_init(|| {
            let exec_path = Command::new("git").arg("--exec-path").output().ok()?;
            if !exec_path.status.success() {
                return None;
            }
            let exec_path = String::from_utf8(exec_path.stdout).ok()?;
            let backend = Path::new(exec_path.trim()).join("git-http-backend");
            if !backend.exists() {
                return None;
            }
            let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dt-git-fetch");
            let _ = std::fs::remove_dir_all(&root);
            let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/make_repos.sh");
            let status = Command::new("sh")
                .arg(&script)
                .arg(root.join("fx"))
                .current_dir(Path::new(env!("CARGO_TARGET_TMPDIR")))
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "make_repos.sh failed");
            let cwd = root.join("cwd");
            std::fs::create_dir_all(&cwd).unwrap();
            std::env::set_current_dir(&cwd).unwrap();
            Some(Fixture {
                repos: root.join("fx/repos"),
                cwd,
                backend,
            })
        })
        .as_ref()
}

/// Returns the fixture, or prints why the test is skipped.
macro_rules! fixture_or_skip {
    () => {
        match fixture() {
            Some(fixture) => fixture,
            None => {
                eprintln!("skipped: `git` and `git http-backend` are not installed");
                return;
            }
        }
    };
}

fn assert_cwd_empty(fixture: &Fixture) {
    let entries: Vec<_> = std::fs::read_dir(&fixture.cwd).unwrap().collect();
    assert!(entries.is_empty(), "the working directory got {entries:?}");
}

fn git(fixture: &Fixture, repo: &str, args: &[&str]) -> Vec<u8> {
    let output = Command::new("git")
        .args(args)
        .current_dir(fixture.repos.join(repo))
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    output.stdout
}

fn show(fixture: &Fixture, repo: &str, rev_path: &str) -> Vec<u8> {
    git(fixture, repo, &["show", rev_path])
}

fn commit_of(fixture: &Fixture, repo: &str, rev: &str) -> String {
    let out = git(fixture, repo, &["rev-parse", &format!("{rev}^{{commit}}")]);
    String::from_utf8(out).unwrap().trim().to_owned()
}

fn hex(id: [u8; 20]) -> String {
    id.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

type Rewrite = Box<dyn Fn(&mut Vec<u8>) + Send>;

/// What the shim changes in the answers.
#[derive(Default)]
struct Mode {
    /// Drops `ofs-delta` from fetch requests, so the server sends `REF_DELTA` objects.
    strip_ofs_delta: bool,
    /// Rewrites the pack inside fetch answers, keeping the pkt-line framing valid.
    pack: Option<Rewrite>,
    /// Rewrites whole answer bodies: index 0 capabilities, 1 ls-refs, 2 fetch.
    raw: Option<(usize, Rewrite)>,
}

struct Shim {
    base: String,
    mode: Arc<Mutex<Mode>>,
}

impl Shim {
    fn start(fixture: &'static Fixture) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let mode = Arc::new(Mutex::new(Mode::default()));
        let shared = Arc::clone(&mode);
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let redirect_base = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                serve(fixture, stream, &shared, &cache, &redirect_base);
            }
        });
        Self { base, mode }
    }

    fn url(&self, repo: &str) -> String {
        format!("{}/{repo}", self.base)
    }

    fn set(&self, mode: Mode) {
        *self.mode.lock().unwrap() = mode;
    }
}

type Answer = (String, Vec<(String, String)>, Vec<u8>);
type Cache = Mutex<HashMap<(String, String, Vec<u8>), Answer>>;

fn serve(
    fixture: &Fixture,
    mut stream: TcpStream,
    mode: &Mutex<Mode>,
    cache: &Cache,
    redirect_base: &str,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    if reader.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut headers = HashMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.insert(name.trim().to_lowercase(), value.trim().to_owned());
        }
    }
    let length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();

    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    if let Some(rest) = path.strip_prefix("/moved/") {
        let location = if rest.starts_with("offsite") {
            format!("http://example.invalid/{rest}?{query}")
        } else {
            format!("{redirect_base}/{rest}?{query}")
        };
        let answer = format!(
            "HTTP/1.1 301 Moved Permanently\r\nlocation: {location}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        );
        stream.write_all(answer.as_bytes()).unwrap();
        return;
    }

    let mode = mode.lock().unwrap();
    if mode.strip_ofs_delta {
        let needle = b"000eofs-delta\n";
        if let Some(at) = body
            .windows(needle.len())
            .position(|window| window == needle)
        {
            body.drain(at..at + needle.len());
        }
    }
    let stage = if method == "GET" {
        0
    } else if body.windows(15).any(|window| window == b"command=ls-refs") {
        1
    } else {
        2
    };
    let key = (method.clone(), target.clone(), body.clone());
    let cached = cache.lock().unwrap().get(&key).cloned();
    let (status, answer_headers, mut answer) = cached.unwrap_or_else(|| {
        let answer = run_backend(fixture, &method, path, query, &headers, &body);
        cache.lock().unwrap().insert(key, answer.clone());
        answer
    });
    if stage == 2
        && let Some(rewrite) = &mode.pack
    {
        answer = reframe_pack(&answer, rewrite);
    }
    if let Some((which, rewrite)) = &mode.raw
        && *which == stage
    {
        rewrite(&mut answer);
    }
    drop(mode);
    let mut head = format!("HTTP/1.1 {status}\r\n");
    for (name, value) in &answer_headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    let _ = write!(
        head,
        "content-length: {}\r\nconnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&answer);
}

fn run_backend(
    fixture: &Fixture,
    method: &str,
    path: &str,
    query: &str,
    headers: &HashMap<String, String>,
    body: &[u8],
) -> Answer {
    let mut command = Command::new(&fixture.backend);
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &fixture.repos)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_PROJECT_ROOT", &fixture.repos)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", method)
        .env("PATH_INFO", path)
        .env("QUERY_STRING", query)
        .env("REMOTE_ADDR", "127.0.0.1")
        .current_dir(&fixture.repos)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(protocol) = headers.get("git-protocol") {
        command.env("GIT_PROTOCOL", protocol);
    }
    if method == "POST" {
        command.env("CONTENT_LENGTH", body.len().to_string()).env(
            "CONTENT_TYPE",
            headers.get("content-type").cloned().unwrap_or_default(),
        );
    }
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = body.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let out = output.stdout;
    let split = out
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("cgi headers");
    let head = String::from_utf8_lossy(&out[..split]).into_owned();
    let mut status = "200 OK".to_owned();
    let mut answer_headers = Vec::new();
    for line in head.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("status") {
            value.trim().clone_into(&mut status);
        } else {
            answer_headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    (status, answer_headers, out[split + 4..].to_vec())
}

/// Splits a fetch answer into the bytes before the pack and the pack itself.
fn split_pack(answer: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut at = 0;
    let mut prefix = Vec::new();
    let mut pack = Vec::new();
    let mut in_pack = false;
    while at + 4 <= answer.len() {
        let length =
            usize::from_str_radix(std::str::from_utf8(&answer[at..at + 4]).unwrap(), 16).unwrap();
        if length < 4 {
            if !in_pack {
                prefix.extend_from_slice(&answer[at..at + 4]);
            }
            at += 4;
            continue;
        }
        let payload = &answer[at + 4..at + length];
        if in_pack {
            if payload[0] == 1 {
                pack.extend_from_slice(&payload[1..]);
            }
        } else {
            prefix.extend_from_slice(&answer[at..at + length]);
            if payload == b"packfile\n" {
                in_pack = true;
            }
        }
        at += length;
    }
    (prefix, pack)
}

/// Rewrites the pack in a fetch answer and frames it again in sideband pkt-lines.
fn reframe_pack(answer: &[u8], rewrite: &Rewrite) -> Vec<u8> {
    let (mut out, mut pack) = split_pack(answer);
    rewrite(&mut pack);
    for chunk in pack.chunks(1000) {
        out.extend_from_slice(format!("{:04x}", chunk.len() + 5).as_bytes());
        out.push(1);
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(b"0000");
    out
}

/// Recomputes a pack's trailing checksum after a rewrite.
fn fix_trailer(pack: &mut [u8]) {
    if pack.len() < 20 {
        return;
    }
    let body = pack.len() - 20;
    let digest: [u8; 20] = Sha1::digest(&pack[..body]).into();
    pack[body..].copy_from_slice(&digest);
}

fn fetch_ok(shim: &Shim, repo: &str, spec: &RefSpec) -> Fetched {
    fetch(&Client::new(), &shim.url(repo), spec, LIMIT).unwrap()
}

#[test]
fn fetches_files_at_latest_tag() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let fetched = fetch_ok(&shim, "plugin.git", &RefSpec::LatestTag);
    assert_eq!(
        hex(fetched.commit()),
        commit_of(fixture, "plugin.git", "0.2.0")
    );
    assert_eq!(fetched.reference(), "refs/tags/0.2.0");
    for path in ["plugin.toml", "build/hello.wasm", "docs/readme.txt"] {
        assert_eq!(
            fetched.file(path).unwrap(),
            show(fixture, "plugin.git", &format!("0.2.0:{path}")),
            "{path}"
        );
    }
    assert_cwd_empty(fixture);
}

#[test]
fn latest_tag_falls_back_to_head() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let fetched = fetch_ok(&shim, "untagged.git", &RefSpec::LatestTag);
    assert_eq!(fetched.reference(), "HEAD");
    assert_eq!(
        hex(fetched.commit()),
        commit_of(fixture, "untagged.git", "HEAD")
    );
    assert_eq!(
        fetched.file("plugin.toml").unwrap(),
        show(fixture, "untagged.git", "HEAD:plugin.toml")
    );
    assert_cwd_empty(fixture);
}

#[test]
fn resolves_named_branch_and_commit() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let branch = fetch_ok(&shim, "plugin.git", &RefSpec::Named("feature".into()));
    assert_eq!(branch.reference(), "refs/heads/feature");
    assert_eq!(
        hex(branch.commit()),
        commit_of(fixture, "plugin.git", "feature")
    );
    assert_eq!(
        branch.file("feature.txt").unwrap(),
        show(fixture, "plugin.git", "feature:feature.txt")
    );

    let tag = fetch_ok(&shim, "plugin.git", &RefSpec::Named("0.1.0".into()));
    assert_eq!(tag.reference(), "refs/tags/0.1.0");
    assert_eq!(
        tag.file("plugin.toml").unwrap(),
        show(fixture, "plugin.git", "0.1.0:plugin.toml")
    );

    // A commit that no ref points at directly.
    let id = commit_of(fixture, "plugin.git", "main~1");
    let commit = fetch_ok(&shim, "plugin.git", &RefSpec::Named(id.clone()));
    assert_eq!(hex(commit.commit()), id);
    assert_eq!(commit.reference(), id);
    assert_eq!(
        commit.file("plugin.toml").unwrap(),
        show(fixture, "plugin.git", "main~1:plugin.toml")
    );
    assert_cwd_empty(fixture);
}

#[test]
fn delta_pack_is_resolved() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let files: Vec<String> = (0..40)
        .map(|index| format!("dir{}/file{index}.txt", index % 4))
        .chain(["plugin.toml".to_owned()])
        .collect();
    let check = |fetched: &Fetched| {
        for path in &files {
            assert_eq!(
                fetched.file(path).unwrap(),
                show(fixture, "delta.git", &format!("v1.0.0:{path}")),
                "{path}"
            );
        }
    };
    let ofs = fetch_ok(&shim, "delta.git", &RefSpec::LatestTag);
    assert_eq!(ofs.reference(), "refs/tags/v1.0.0");
    let (ofs_deltas, _) = ofs.delta_counts();
    assert!(ofs_deltas > 10, "{:?}", ofs.delta_counts());
    check(&ofs);

    // Without `ofs-delta` the server names every delta base by id.
    shim.set(Mode {
        strip_ofs_delta: true,
        ..Mode::default()
    });
    let refs = fetch_ok(&shim, "delta.git", &RefSpec::LatestTag);
    let (_, ref_deltas) = refs.delta_counts();
    assert!(ref_deltas > 10, "{:?}", refs.delta_counts());
    check(&refs);
    assert_cwd_empty(fixture);
}

#[test]
fn missing_ref_is_refused() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let result = fetch(
        &Client::new(),
        &shim.url("plugin.git"),
        &RefSpec::Named("no-such-branch".into()),
        LIMIT,
    );
    assert_eq!(
        result.err(),
        Some(GitError::RefNotFound("no-such-branch".into()))
    );
    assert_cwd_empty(fixture);
}

#[test]
fn missing_file_is_refused() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let fetched = fetch_ok(&shim, "plugin.git", &RefSpec::LatestTag);
    assert_eq!(
        fetched.file("plugin.wasm"),
        Err(GitError::MissingFile("plugin.wasm".into()))
    );
    // A directory is not a file.
    assert!(matches!(
        fetched.file("build"),
        Err(GitError::MissingFile(_))
    ));
    assert_cwd_empty(fixture);
}

#[test]
fn path_escape_is_refused() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let fetched = fetch_ok(&shim, "plugin.git", &RefSpec::LatestTag);
    for path in [
        "../x",
        "/etc/passwd",
        "build/../plugin.toml",
        "./plugin.toml",
        "build//hello.wasm",
        "",
        "build/",
        // A symlink in the repository is never followed.
        "docs/link",
    ] {
        assert!(fetched.file(path).is_err(), "{path:?}");
    }
    assert_cwd_empty(fixture);
}

#[test]
fn corrupt_pack_is_refused() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    shim.set(Mode {
        pack: Some(Box::new(|pack: &mut Vec<u8>| pack.truncate(pack.len() / 2))),
        ..Mode::default()
    });
    let result = fetch(
        &Client::new(),
        &shim.url("plugin.git"),
        &RefSpec::LatestTag,
        LIMIT,
    );
    assert!(
        matches!(result, Err(GitError::Corrupt(_))),
        "{:?}",
        result.err()
    );
    assert_cwd_empty(fixture);
}

/// Edits the commit entry of a pack that has no `OFS_DELTA` objects: inflates it, lets
/// `change` edit it in place, deflates it again and fixes the trailer, so the pack itself is
/// valid and only the commit's content no longer matches its id.
fn rewrite_commit(pack: &mut Vec<u8>, change: impl Fn(&mut [u8])) {
    let count = u32::from_be_bytes(pack[8..12].try_into().unwrap());
    let mut out = pack[..12].to_vec();
    let mut at = 12;
    let mut rewritten = false;
    for _ in 0..count {
        let start = at;
        let mut byte = pack[at];
        at += 1;
        let kind = (byte >> 4) & 7;
        while byte & 0x80 != 0 {
            byte = pack[at];
            at += 1;
        }
        assert_ne!(kind, 6, "the pack must have no OFS_DELTA objects");
        if kind == 7 {
            at += 20;
        }
        let header_end = at;
        let mut inflater = Decompress::new(true);
        let mut data = Vec::with_capacity(1 << 20);
        inflater
            .decompress_vec(&pack[at..], &mut data, FlushDecompress::Finish)
            .unwrap();
        at += usize::try_from(inflater.total_in()).unwrap();
        if kind == 1 {
            change(&mut data);
            out.extend_from_slice(&pack[start..header_end]);
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
            encoder.write_all(&data).unwrap();
            out.extend(encoder.finish().unwrap());
            rewritten = true;
        } else {
            out.extend_from_slice(&pack[start..at]);
        }
    }
    assert!(rewritten, "the pack holds no commit");
    out.extend_from_slice(&[0; 20]);
    fix_trailer(&mut out);
    *pack = out;
}

#[test]
fn id_mismatch_is_refused() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    // One byte of the commit changes; the zlib stream and the pack checksum stay valid.
    shim.set(Mode {
        strip_ofs_delta: true,
        pack: Some(Box::new(|pack: &mut Vec<u8>| {
            rewrite_commit(pack, |commit| {
                let last = commit.len() - 1;
                commit[last] ^= 0x01;
            });
        })),
        ..Mode::default()
    });
    let result = fetch(
        &Client::new(),
        &shim.url("plugin.git"),
        &RefSpec::LatestTag,
        LIMIT,
    );
    assert_eq!(result.err(), Some(GitError::IdMismatch));
    assert_cwd_empty(fixture);
}

#[test]
fn ssh_url_is_refused() {
    let client = Client::new();
    for url in ["git@host:x/y.git", "ssh://git@host/x/y.git", "host:x/y.git"] {
        assert_eq!(
            fetch(&client, url, &RefSpec::LatestTag, LIMIT).err(),
            Some(GitError::SshUrl),
            "{url}"
        );
    }
    for url in [
        "http://example.invalid/x.git",
        "git://host/x.git",
        "file:///tmp/x.git",
        "https://user:secret@example.invalid/x.git",
    ] {
        assert!(
            matches!(
                fetch(&client, url, &RefSpec::LatestTag, LIMIT),
                Err(GitError::Protocol(_))
            ),
            "{url}"
        );
    }
}

#[test]
fn oversized_pack_stops() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    // `main` holds a 200 kB incompressible file.
    let result = fetch(
        &Client::new(),
        &shim.url("plugin.git"),
        &RefSpec::Named("main".into()),
        64 * 1024,
    );
    assert_eq!(result.err(), Some(GitError::TooLarge));
    assert_cwd_empty(fixture);
}

#[test]
fn redirects_are_followed_only_to_allowed_hosts() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let fetched = fetch_ok(&shim, "moved/plugin.git", &RefSpec::LatestTag);
    assert_eq!(
        hex(fetched.commit()),
        commit_of(fixture, "plugin.git", "0.2.0")
    );
    // From loopback http to a public http host: refused before any connection.
    let result = fetch(
        &Client::new(),
        &shim.url("moved/offsite/plugin.git"),
        &RefSpec::LatestTag,
        LIMIT,
    );
    assert!(
        matches!(result, Err(GitError::Protocol(_))),
        "{:?}",
        result.err()
    );
    assert_cwd_empty(fixture);
}

/// Runs one fetch that must not panic; when it succeeds, every file read must be either
/// refused or exactly the real bytes.
fn fetch_survives(shim: &Shim, expected: &[(String, Vec<u8>)], what: &str) -> bool {
    let result = std::panic::catch_unwind(AssertUnwindSafe(|| {
        fetch(
            &Client::new(),
            &shim.url("delta.git"),
            &RefSpec::LatestTag,
            LIMIT,
        )
    }));
    match result {
        Err(payload) => {
            eprintln!("fetch panicked on {what}");
            std::panic::resume_unwind(payload)
        }
        Ok(Err(_)) => false,
        Ok(Ok(fetched)) => {
            for (path, bytes) in expected {
                if let Ok(read) = fetched.file(path) {
                    assert_eq!(&read, bytes, "{what}: wrong content for {path}");
                }
            }
            true
        }
    }
}

#[test]
fn garbled_answers_never_panic() {
    let fixture = fixture_or_skip!();
    let shim = Shim::start(fixture);
    let expected: Vec<(String, Vec<u8>)> = (0..40)
        .map(|index| format!("dir{}/file{index}.txt", index % 4))
        .chain(["plugin.toml".to_owned()])
        .map(|path| {
            let bytes = show(fixture, "delta.git", &format!("v1.0.0:{path}"));
            (path, bytes)
        })
        .collect();
    // Fills the shim's cache and measures the pack.
    let pack_len = Arc::new(Mutex::new(0));
    let seen = Arc::clone(&pack_len);
    shim.set(Mode {
        pack: Some(Box::new(move |pack: &mut Vec<u8>| {
            *seen.lock().unwrap() = pack.len();
        })),
        ..Mode::default()
    });
    assert!(fetch_survives(&shim, &expected, "the intact pack"));
    let pack_len = *pack_len.lock().unwrap();
    assert!(pack_len > 100);

    let step = (pack_len / 400).max(1);
    for at in (0..pack_len).step_by(step) {
        for fix in [false, true] {
            shim.set(Mode {
                pack: Some(Box::new(move |pack: &mut Vec<u8>| {
                    pack[at] ^= 0x5a;
                    if fix {
                        fix_trailer(pack);
                    }
                })),
                ..Mode::default()
            });
            let ok = fetch_survives(&shim, &expected, &format!("pack flip at {at}, fix {fix}"));
            // Without a fresh checksum any change is caught by the trailer.
            assert!(fix || !ok, "pack flip at {at} accepted");
        }
        shim.set(Mode {
            pack: Some(Box::new(move |pack: &mut Vec<u8>| {
                pack.truncate(at);
                fix_trailer(pack);
            })),
            ..Mode::default()
        });
        assert!(
            !fetch_survives(&shim, &expected, &format!("pack cut at {at}")),
            "pack cut at {at} accepted"
        );
    }

    // Garbled pkt-lines in each of the three answers.
    for stage in 0..3 {
        for at in 0..400 {
            shim.set(Mode {
                raw: Some((
                    stage,
                    Box::new(move |body: &mut Vec<u8>| {
                        if let Some(byte) = body.get_mut(at) {
                            *byte ^= 0x5a;
                        }
                    }),
                )),
                ..Mode::default()
            });
            fetch_survives(&shim, &expected, &format!("answer {stage} flip at {at}"));
            shim.set(Mode {
                raw: Some((stage, Box::new(move |body: &mut Vec<u8>| body.truncate(at)))),
                ..Mode::default()
            });
            fetch_survives(&shim, &expected, &format!("answer {stage} cut at {at}"));
        }
    }
    assert_cwd_empty(fixture);
}
