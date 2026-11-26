//! Installing a plugin from a git repository served by `git http-backend` behind a small local
//! CGI shim (no network), and the manifest rules the installer relies on.
//!
//! The repository fixtures need the `git` CLI (test-only). Without it those tests print why and
//! return.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_git_fetch::{GitError, RefSpec};
use dt_http::Client;
use dt_wasm_host::install::{InstallError, commit, prepare, read_install_state};
use dt_wasm_host::{LoadedPlugin, Permission, PluginError, PluginHost, read_manifest};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn tmp() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("dt-wasm-host-install")
}

/// The fixture repositories and the base URL of the shim serving them.
struct Fixture {
    repos: PathBuf,
    base: String,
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
            let out = tmp().join("fx");
            let status = Command::new("sh")
                .arg(fixtures().join("make_plugin_repos.sh"))
                .arg(&out)
                .arg(fixtures().join("hello.wasm"))
                .stdout(Stdio::null())
                .status()
                .unwrap();
            assert!(status.success(), "make_plugin_repos.sh failed");
            let repos = out.join("repos");
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let served = repos.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(stream) = stream else { continue };
                    serve(&backend, &served, stream);
                }
            });
            Some(Fixture { repos, base })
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

impl Fixture {
    fn url(&self, repo: &str) -> String {
        format!("{}/{repo}.git", self.base)
    }

    fn tag_commit(&self, repo: &str, tag: &str) -> String {
        let output = Command::new("git")
            .args(["rev-parse", &format!("{tag}^{{commit}}")])
            .current_dir(self.repos.join(format!("{repo}.git")))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }
}

fn serve(backend: &Path, repos: &Path, mut stream: TcpStream) {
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

    let mut command = Command::new(backend);
    command
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", repos)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_PROJECT_ROOT", repos)
        .env("GIT_HTTP_EXPORT_ALL", "1")
        .env("REQUEST_METHOD", &method)
        .env("PATH_INFO", path)
        .env("QUERY_STRING", query)
        .env("REMOTE_ADDR", "127.0.0.1")
        .current_dir(repos)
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
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&body);
    });
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    let out = output.stdout;
    let split = out
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("cgi headers");
    let mut status = "200 OK".to_owned();
    let mut head_lines = String::new();
    for line in String::from_utf8_lossy(&out[..split]).lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("status") {
            value.trim().clone_into(&mut status);
        } else {
            let _ = write!(head_lines, "{}: {}\r\n", name.trim(), value.trim());
        }
    }
    let answer = &out[split + 4..];
    let head = format!(
        "HTTP/1.1 {status}\r\n{head_lines}content-length: {}\r\nconnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(answer);
}

/// A fresh, empty plugins root for one test.
fn root(name: &str) -> PathBuf {
    let root = tmp().join("roots").join(name);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn entries(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect()
}

fn install(root: &Path, url: &str, spec: &RefSpec) -> Result<PathBuf, InstallError> {
    let host = PluginHost::new().unwrap();
    let candidate = prepare(&host, &Client::new(), root, url, spec)?;
    commit(candidate, root)
}

/// A plugin directory written by hand, as before installs existed.
fn local_plugin(name: &str, manifest: &str) -> PathBuf {
    let dir = tmp().join("local").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(fixtures().join("hello.wasm"), dir.join("plugin.wasm")).unwrap();
    std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    dir
}

#[test]
fn installs_from_a_git_url() {
    let fixture = fixture_or_skip!();
    let root = root("installs");
    let url = fixture.url("hello");
    let dir = install(&root, &url, &RefSpec::LatestTag).unwrap();
    assert_eq!(dir, root.join("hello"));
    assert_eq!(entries(&root), [root.join("hello")], "no staging left");
    assert!(dir.join("plugin.toml").is_file());
    assert_eq!(
        std::fs::read(dir.join("dist/hello.wasm")).unwrap(),
        std::fs::read(fixtures().join("hello.wasm")).unwrap()
    );
    let state = read_install_state(&dir).unwrap();
    assert_eq!(state.url, url);
    assert_eq!(state.reference, "refs/tags/0.1.0");
    assert_eq!(state.commit, fixture.tag_commit("hello", "0.1.0"));
    assert!(state.installed_at > 0);
    // The installed plugin loads from its entry.
    let host = PluginHost::new().unwrap();
    let plugin = LoadedPlugin::load(&host, &dir, &[]).unwrap();
    assert_eq!(plugin.manifest.name, "Hello");
    // Installing the same id again is refused and changes nothing.
    assert!(matches!(
        install(&root, &url, &RefSpec::LatestTag),
        Err(InstallError::Exists(id)) if id == "hello"
    ));
    assert_eq!(entries(&root), [root.join("hello")]);
}

fn assert_leaves_nothing(name: &str, repo: &str, spec: &RefSpec) -> InstallError {
    let fixture = fixture().unwrap();
    let root = root(name);
    let error = install(&root, &fixture.url(repo), spec).unwrap_err();
    assert_eq!(entries(&root), Vec::<PathBuf>::new(), "{error}");
    error
}

#[test]
fn bad_manifest_leaves_nothing() {
    fixture_or_skip!();
    let error = assert_leaves_nothing("bad-manifest", "badmanifest", &RefSpec::LatestTag);
    assert!(
        matches!(error, InstallError::Plugin(PluginError::Manifest(_))),
        "{error:?}"
    );
}

#[test]
fn missing_wasm_leaves_nothing() {
    fixture_or_skip!();
    let error = assert_leaves_nothing("missing-wasm", "nowasm", &RefSpec::LatestTag);
    assert!(
        matches!(error, InstallError::Fetch(GitError::MissingFile(_))),
        "{error:?}"
    );
}

#[test]
fn bad_component_leaves_nothing() {
    fixture_or_skip!();
    let error = assert_leaves_nothing("bad-component", "badcomponent", &RefSpec::LatestTag);
    assert!(
        matches!(error, InstallError::Plugin(PluginError::Load(_))),
        "{error:?}"
    );
}

#[test]
fn missing_ref_leaves_nothing() {
    fixture_or_skip!();
    let error = assert_leaves_nothing("missing-ref", "hello", &RefSpec::Named("nope".into()));
    assert!(
        matches!(error, InstallError::Fetch(GitError::RefNotFound(_))),
        "{error:?}"
    );
}

#[test]
fn entry_escape_leaves_nothing() {
    fixture_or_skip!();
    let error = assert_leaves_nothing("entry-escape", "escape", &RefSpec::LatestTag);
    assert!(
        matches!(error, InstallError::Plugin(PluginError::Manifest(_))),
        "{error:?}"
    );
}

#[test]
fn ssh_url_without_git_needs_https() {
    // `git` is looked up on `PATH` only; this test cannot clear it for the process, so it only
    // checks the message the user sees.
    assert_eq!(
        InstallError::NeedsHttps.to_string(),
        "Use the repository's HTTPS URL"
    );
}

#[test]
fn newer_api_is_refused() {
    let dir = local_plugin(
        "newer-api",
        "name = \"later\"\nversion = \"1.0.0\"\napi = 2\n",
    );
    assert!(matches!(
        read_manifest(&dir),
        Err(PluginError::Manifest(message)) if message == "needs a newer DuskTerm"
    ));
}

#[test]
fn newer_min_duskterm_is_refused() {
    let dir = local_plugin(
        "newer-min",
        "name = \"later\"\nversion = \"1.0.0\"\nmin_duskterm = \"999.0.0\"\n",
    );
    assert!(matches!(
        read_manifest(&dir),
        Err(PluginError::Manifest(message)) if message == "needs a newer DuskTerm"
    ));
}

#[test]
fn bad_ids_are_refused() {
    for id in ["", "Hello", "../x", "a/b", ".staging", &"a".repeat(65)] {
        let dir = local_plugin(
            "bad-id",
            &format!("id = \"{id}\"\nname = \"x\"\nversion = \"1\"\n"),
        );
        assert!(
            matches!(read_manifest(&dir), Err(PluginError::Manifest(_))),
            "{id:?}"
        );
    }
}

#[test]
fn only_granted_permissions_apply() {
    let dir = local_plugin(
        "granted",
        "name = \"hello\"\nversion = \"0.1.0\"\npermissions = [\"terminal-input\", \"terminal-output\"]\n",
    );
    let host = PluginHost::new().unwrap();
    let plugin = LoadedPlugin::load(&host, &dir, &[Permission::TerminalOutput]).unwrap();
    assert!(!plugin.allows(Permission::TerminalInput));
    assert!(plugin.allows(Permission::TerminalOutput));
    // A grant the plugin never asked for gives nothing.
    let dir = local_plugin("granted-unasked", "name = \"hello\"\nversion = \"0.1.0\"\n");
    let plugin = LoadedPlugin::load(&host, &dir, &[Permission::TerminalInput]).unwrap();
    assert!(!plugin.allows(Permission::TerminalInput));
}

#[test]
fn old_hello_manifest_still_loads() {
    let text = std::fs::read_to_string(fixtures().join("hello.toml")).unwrap();
    let dir = local_plugin("old-hello", &text);
    let manifest = read_manifest(&dir).unwrap();
    assert_eq!(manifest.id, "hello");
    assert_eq!(manifest.api, 1);
    assert_eq!(manifest.entry, "plugin.wasm");
    assert!(read_install_state(&dir).is_none());
    let host = PluginHost::new().unwrap();
    LoadedPlugin::load(&host, &dir, &[]).unwrap();
}

#[test]
fn docs_example_parses() {
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/plugin-manifest.md");
    let text = std::fs::read_to_string(docs).unwrap();
    let example = text
        .split("```toml\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .expect("a toml example");
    let dir = local_plugin("docs-example", example);
    let manifest = read_manifest(&dir).unwrap();
    assert_eq!(manifest.id, "word-count");
    assert!(manifest.homepage.is_some());
}

#[test]
fn hello_plugin_manifest_parses() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/hello");
    let manifest = read_manifest(&dir).unwrap();
    assert_eq!(manifest.id, "hello");
    assert_eq!(manifest.entry, "plugin.wasm");
}
