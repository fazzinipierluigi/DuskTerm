//! Installing a plugin from a git repository served by `git http-backend` behind a small local
//! CGI shim (no network), and the manifest rules the installer relies on.
//!
//! The repository fixtures need the `git` CLI (test-only). Without it those tests print why and
//! return.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_git_fetch::{GitError, RefSpec};
use dt_http::Client;
use dt_wasm_host::install::{
    InstallError, commit, commit_update, forget, permission_changes, prepare, prepare_update,
    read_install_state, recover_interrupted, sweep_stale, uninstall,
};
use dt_wasm_host::{LoadedPlugin, Permission, PluginError, PluginHost, read_manifest};
use std::collections::{BTreeMap, HashMap};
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
    // `/corrupt/<repo>` serves `<repo>` with one byte of every pack flipped.
    let (path, corrupt) = match path.strip_prefix("/corrupt") {
        Some(rest) => (rest, true),
        None => (path, false),
    };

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
    let mut answer = out[split + 4..].to_vec();
    if corrupt && let Some(at) = answer.windows(4).position(|window| window == b"PACK") {
        // Inside the first object's data, past the pack header and the sideband framing.
        let at = (at + 40).min(answer.len() - 8);
        answer[at] ^= 0x55;
    }
    let answer = &answer[..];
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
    assert_eq!(state.reference, "refs/tags/0.2.0");
    assert_eq!(state.commit, fixture.tag_commit("hello", "0.2.0"));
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
    // A Windows checkout may turn the doc's line ends into CRLF.
    let text = std::fs::read_to_string(docs).unwrap().replace("\r\n", "\n");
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

/// Names in `root` starting with `prefix`.
fn leftovers(root: &Path, prefix: &str) -> Vec<String> {
    std::fs::read_dir(root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(prefix))
        .collect()
}

fn installed_version(root: &Path) -> String {
    dt_wasm_host::read_manifest(&root.join("hello"))
        .unwrap()
        .version
}

#[test]
fn update_shows_permission_changes() {
    let fixture = fixture_or_skip!();
    let root = root("update");
    install(
        &root,
        &fixture.url("hello"),
        &RefSpec::Named("0.1.0".into()),
    )
    .unwrap();
    let old = dt_wasm_host::read_manifest(&root.join("hello")).unwrap();
    let host = PluginHost::new().unwrap();
    let candidate = prepare_update(&host, &Client::new(), &root, "hello").unwrap();
    assert_eq!(candidate.manifest.version, "0.2.0");
    assert_eq!(candidate.state.reference, "refs/tags/0.2.0");
    let (added, removed) = permission_changes(&old, &candidate.manifest);
    assert_eq!(added, [Permission::TerminalInput]);
    assert_eq!(removed, []);
    commit_update(candidate, &root).unwrap();
    assert_eq!(installed_version(&root), "0.2.0");
    assert_eq!(entries(&root), [root.join("hello")], "nothing else left");
    let state = read_install_state(&root.join("hello")).unwrap();
    assert_eq!(state.commit, fixture.tag_commit("hello", "0.2.0"));
    // The other way round: a permission that went away.
    let (added, removed) = permission_changes(
        &dt_wasm_host::read_manifest(&root.join("hello")).unwrap(),
        &old,
    );
    assert_eq!(added, []);
    assert_eq!(removed, [Permission::TerminalInput]);
}

#[test]
fn failed_update_keeps_old_version() {
    let fixture = fixture_or_skip!();
    let root = root("failed-update");
    install(
        &root,
        &fixture.url("hello"),
        &RefSpec::Named("0.1.0".into()),
    )
    .unwrap();
    // The repository now answers with a damaged pack.
    let file = root.join("hello/install.toml");
    let text = std::fs::read_to_string(&file).unwrap();
    let corrupt = format!("{}/corrupt/hello.git", fixture.base);
    std::fs::write(&file, text.replace(&fixture.url("hello"), &corrupt)).unwrap();
    let host = PluginHost::new().unwrap();
    let Err(error) = prepare_update(&host, &Client::new(), &root, "hello") else {
        panic!("a damaged pack must fail the update");
    };
    assert!(matches!(error, InstallError::Fetch(_)), "{error:?}");
    assert_eq!(installed_version(&root), "0.1.0");
    assert_eq!(leftovers(&root, ".staging-"), Vec::<String>::new());
    assert_eq!(leftovers(&root, ".old-"), Vec::<String>::new());
    assert_eq!(entries(&root), [root.join("hello")]);
}

#[test]
fn update_whose_rename_fails_puts_the_old_version_back() {
    let fixture = fixture_or_skip!();
    let root = root("update-rename");
    install(
        &root,
        &fixture.url("hello"),
        &RefSpec::Named("0.1.0".into()),
    )
    .unwrap();
    let host = PluginHost::new().unwrap();
    let candidate = prepare_update(&host, &Client::new(), &root, "hello").unwrap();
    // The staged copy vanishes before the rename (a cleaner, a full disk).
    std::fs::remove_dir_all(candidate.staged_path()).unwrap();
    assert!(matches!(
        commit_update(candidate, &root),
        Err(InstallError::Io(_))
    ));
    assert_eq!(installed_version(&root), "0.1.0");
    assert_eq!(entries(&root), [root.join("hello")]);
}

#[test]
fn update_of_a_hand_copied_plugin_is_refused() {
    let root = root("update-hand");
    let dir = local_plugin("update-hand-src", "name = \"hello\"\nversion = \"0.1.0\"\n");
    std::fs::rename(&dir, root.join("hello")).unwrap();
    let host = PluginHost::new().unwrap();
    assert!(matches!(
        prepare_update(&host, &Client::new(), &root, "hello"),
        Err(InstallError::NoSource(id)) if id == "hello"
    ));
}

#[test]
fn uninstall_keeps_data_unless_asked() {
    let fixture = fixture_or_skip!();
    let base = root("uninstall");
    let (plugins, data) = (base.join("plugins"), base.join("plugin-data"));
    let mut modules = BTreeMap::from([
        ("plugin:hello".to_owned(), true),
        ("plugin:other".to_owned(), true),
    ]);
    let mut settings = BTreeMap::from([("plugin:hello".to_owned(), toml::Table::new())]);
    for remove_data in [false, true] {
        std::fs::create_dir_all(&plugins).unwrap();
        install(&plugins, &fixture.url("hello"), &RefSpec::LatestTag).unwrap();
        std::fs::create_dir_all(data.join("hello")).unwrap();
        std::fs::write(data.join("hello/notes.txt"), "kept").unwrap();
        modules.insert("plugin:hello".to_owned(), true);
        settings.insert("plugin:hello".to_owned(), toml::Table::new());
        uninstall(&plugins, &data, "hello", remove_data).unwrap();
        forget(&mut modules, &mut settings, "hello");
        assert_eq!(entries(&plugins), Vec::<PathBuf>::new(), "{remove_data}");
        assert_eq!(data.join("hello").exists(), !remove_data);
        assert!(!modules.contains_key("plugin:hello"));
        assert!(modules.contains_key("plugin:other"));
        assert!(!settings.contains_key("plugin:hello"));
    }
    assert!(matches!(
        uninstall(&plugins, &data, "hello", false),
        Err(InstallError::NotInstalled(_))
    ));
    for bad in ["", "..", ".staging-x", "a/b", "a\\b"] {
        assert!(uninstall(&plugins, &data, bad, false).is_err(), "{bad}");
    }
}

#[test]
fn commit_refuses_an_existing_empty_directory() {
    let fixture = fixture_or_skip!();
    let root = root("commit-empty");
    let host = PluginHost::new().unwrap();
    let candidate = prepare(
        &host,
        &Client::new(),
        &root,
        &fixture.url("hello"),
        &RefSpec::LatestTag,
    )
    .unwrap();
    // Another install made the directory between the check and the rename.
    std::fs::create_dir(root.join("hello")).unwrap();
    assert!(matches!(commit(candidate, &root), Err(InstallError::Exists(id)) if id == "hello"));
    assert_eq!(entries(&root), [root.join("hello")], "staging removed");
    assert_eq!(
        std::fs::read_dir(root.join("hello")).unwrap().count(),
        0,
        "left as it was"
    );
}

#[test]
fn commit_rename_error_leaves_nothing() {
    let fixture = fixture_or_skip!();
    let root = root("commit-error");
    let host = PluginHost::new().unwrap();
    let candidate = prepare(
        &host,
        &Client::new(),
        &root,
        &fixture.url("hello"),
        &RefSpec::LatestTag,
    )
    .unwrap();
    std::fs::remove_dir_all(candidate.staged_path()).unwrap();
    assert!(matches!(commit(candidate, &root), Err(InstallError::Io(_))));
    assert_eq!(entries(&root), Vec::<PathBuf>::new());
}

#[test]
fn stale_leftovers_are_swept_but_live_ones_stay() {
    let fixture = fixture_or_skip!();
    let root = root("sweep");
    // Names without a hexadecimal process id, so no running process can own them.
    for name in [
        ".staging-zz-left",
        ".old-zz-left",
        ".trash-zz-left",
        ".other",
    ] {
        std::fs::create_dir_all(root.join(name).join("x")).unwrap();
    }
    std::fs::write(root.join(".staging-zz-file"), "x").unwrap();
    let host = PluginHost::new().unwrap();
    let live = prepare(
        &host,
        &Client::new(),
        &root,
        &fixture.url("hello"),
        &RefSpec::LatestTag,
    )
    .unwrap();
    let now = std::time::SystemTime::now();
    // Nothing is an hour old yet.
    sweep_stale(&root, now);
    assert_eq!(leftovers(&root, ".staging-").len(), 3);
    sweep_stale(&root, now + std::time::Duration::from_hours(2));
    assert!(
        live.staged_path().is_dir(),
        "a live staging directory stays"
    );
    assert_eq!(leftovers(&root, ".staging-").len(), 1);
    assert_eq!(leftovers(&root, ".old-"), Vec::<String>::new());
    assert_eq!(leftovers(&root, ".trash-"), Vec::<String>::new());
    assert!(
        root.join(".other").is_dir(),
        "only installer leftovers are swept"
    );
    drop(live);
}

#[test]
fn a_cancelled_install_leaves_nothing() {
    let fixture = fixture_or_skip!();
    let root = root("cancelled");
    let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let client = Client::new().with_cancel(cancel);
    let host = PluginHost::new().unwrap();
    let Err(error) = prepare(
        &host,
        &client,
        &root,
        &fixture.url("hello"),
        &RefSpec::LatestTag,
    ) else {
        panic!("cancelled");
    };
    assert!(
        matches!(error, InstallError::Fetch(GitError::Cancelled)),
        "{error:?}"
    );
    assert_eq!(entries(&root), Vec::<PathBuf>::new());
}

#[test]
fn windows_reserved_names_are_refused() {
    for id in ["con", "nul", "aux", "prn", "com1", "lpt9"] {
        let dir = local_plugin(
            "reserved-id",
            &format!("id = \"{id}\"\nname = \"x\"\nversion = \"1\"\n"),
        );
        assert!(
            matches!(read_manifest(&dir), Err(PluginError::Manifest(_))),
            "{id}"
        );
    }
    for entry in [
        "CON",
        "nul.wasm",
        "dist/Aux.x.wasm",
        "COM3",
        "lpt1.wasm",
        "dist./x.wasm",
        "x.wasm.",
        "PLUGIN.TOML",
        "Install.Toml",
    ] {
        let dir = local_plugin(
            "reserved-entry",
            &format!("name = \"x\"\nversion = \"1\"\nentry = \"{entry}\"\n"),
        );
        assert!(
            matches!(read_manifest(&dir), Err(PluginError::Manifest(_))),
            "{entry}"
        );
    }
    // Names that only start like a device are fine.
    for entry in ["console.wasm", "com10.wasm", "dist/nullable.wasm"] {
        let dir = local_plugin(
            "fine-entry",
            &format!("name = \"x\"\nversion = \"1\"\nentry = \"{entry}\"\n"),
        );
        assert!(read_manifest(&dir).is_ok(), "{entry}");
    }
}

/// An update that stopped between its two renames (a crash) left the previous version in
/// `.old-*` and no plugin directory: the sweep puts it back instead of deleting it, whatever
/// its age and modification time.
#[test]
fn interrupted_update_is_put_back() {
    let fixture = fixture_or_skip!();
    let root = root("interrupted");
    install(
        &root,
        &fixture.url("hello"),
        &RefSpec::Named("0.1.0".into()),
    )
    .unwrap();
    // A dead owner (no hexadecimal pid) and a creation time in 1970.
    let aside = root.join(".old-zz-1-0-0");
    std::fs::rename(root.join("hello"), &aside).unwrap();
    assert_eq!(dt_wasm_host::installed(&root), Vec::<PathBuf>::new());
    let later = std::time::SystemTime::now() + std::time::Duration::from_hours(2);
    sweep_stale(&root, later);
    assert_eq!(dt_wasm_host::installed(&root), [root.join("hello")]);
    assert_eq!(installed_version(&root), "0.1.0");
    assert_eq!(leftovers(&root, ".old-"), Vec::<String>::new());
    // The listing path puts it back too.
    std::fs::rename(root.join("hello"), &aside).unwrap();
    recover_interrupted(&root);
    assert_eq!(entries(&root), [root.join("hello")]);
    // A previous version whose plugin is installed again is only a leftover: swept.
    std::fs::create_dir(&aside).unwrap();
    std::fs::write(
        aside.join("plugin.toml"),
        std::fs::read(root.join("hello/plugin.toml")).unwrap(),
    )
    .unwrap();
    sweep_stale(&root, later);
    assert_eq!(entries(&root), [root.join("hello")]);
}

#[test]
fn uninstall_whose_data_stays_still_removes_the_plugin() {
    let fixture = fixture_or_skip!();
    let base = root("data-stays");
    let (plugins, data) = (base.join("plugins"), base.join("plugin-data"));
    std::fs::create_dir_all(&plugins).unwrap();
    install(&plugins, &fixture.url("hello"), &RefSpec::LatestTag).unwrap();
    // A file where the data directory should be cannot be removed as a directory.
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("hello"), "x").unwrap();
    assert!(matches!(
        uninstall(&plugins, &data, "hello", true),
        Err(InstallError::DataStays(path)) if path.ends_with("hello")
    ));
    assert_eq!(entries(&plugins), Vec::<PathBuf>::new());
}

/// A plugin's data lives outside its install directory, which an update replaces: the update
/// never touches `<data dir>/plugin-data/<id>/`.
#[test]
fn update_keeps_plugin_data() {
    let fixture = fixture_or_skip!();
    let base = root("update-data");
    let (plugins, data) = (base.join("plugins"), base.join("plugin-data"));
    std::fs::create_dir_all(&plugins).unwrap();
    install(
        &plugins,
        &fixture.url("hello"),
        &RefSpec::Named("0.1.0".into()),
    )
    .unwrap();
    std::fs::create_dir_all(data.join("hello/sub")).unwrap();
    std::fs::write(data.join("hello/settings.toml"), "kept = true\n").unwrap();
    std::fs::write(data.join("hello/sub/store.bin"), [1, 2, 3]).unwrap();
    let host = PluginHost::new().unwrap();
    let candidate = prepare_update(&host, &Client::new(), &plugins, "hello").unwrap();
    commit_update(candidate, &plugins).unwrap();
    assert_eq!(installed_version(&plugins), "0.2.0");
    assert_eq!(
        std::fs::read_to_string(data.join("hello/settings.toml")).unwrap(),
        "kept = true\n"
    );
    assert_eq!(
        std::fs::read(data.join("hello/sub/store.bin")).unwrap(),
        [1, 2, 3]
    );
}
