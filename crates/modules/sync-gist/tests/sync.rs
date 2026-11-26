//! Sync behavior with an in-memory backend. No network is used.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_config::{Config, ProfileConfig};
use dt_mod_sync_gist::diff::{DiffLine, line_diff};
use dt_mod_sync_gist::{
    BackendError, KdfCost, Remote, Resolution, SyncBackend, SyncCrypto, SyncEngine, SyncError,
    SyncOutcome, describe_snapshot, restore_snapshot, snapshots_in,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

const CHEAP: KdfCost = KdfCost {
    memory_kib: 256,
    iterations: 1,
    parallelism: 1,
};
static NEXT: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Store {
    revision: u32,
    payload: Option<Vec<u8>>,
    race: bool,
}

#[derive(Clone, Default)]
struct Memory(Rc<RefCell<Store>>);

impl SyncBackend for Memory {
    fn fetch(&mut self) -> Result<Option<Remote>, BackendError> {
        let store = self.0.borrow();
        Ok(store.payload.clone().map(|payload| Remote {
            revision: store.revision.to_string(),
            payload,
        }))
    }

    fn push(&mut self, payload: &[u8], expected: Option<&str>) -> Result<String, BackendError> {
        let mut store = self.0.borrow_mut();
        if store.race {
            store.race = false;
            store.revision += 1;
            return Err(BackendError::RevisionChanged);
        }
        let current = store.payload.as_ref().map(|_| store.revision.to_string());
        if current.as_deref() != expected {
            return Err(BackendError::RevisionChanged);
        }
        store.revision += 1;
        store.payload = Some(payload.to_vec());
        Ok(store.revision.to_string())
    }
}

fn dir() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("dt-sync-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

fn engine(backend: &Memory, passphrase: &str) -> SyncEngine<Memory> {
    SyncEngine::new(
        backend.clone(),
        SyncCrypto::new(passphrase, CHEAP),
        dir(),
        "device",
        BTreeSet::new(),
    )
}

/// Syncs and commits, as an application does after saving its configuration.
trait Full {
    fn full(
        &mut self,
        config: &mut Config,
        resolutions: &BTreeMap<String, Resolution>,
    ) -> Result<SyncOutcome, SyncError>;
}

impl Full for SyncEngine<Memory> {
    fn full(
        &mut self,
        config: &mut Config,
        resolutions: &BTreeMap<String, Resolution>,
    ) -> Result<SyncOutcome, SyncError> {
        let outcome = self.sync(config, resolutions)?;
        self.commit()?;
        Ok(outcome)
    }
}

fn none() -> BTreeMap<String, Resolution> {
    BTreeMap::new()
}

fn profile(id: &str) -> ProfileConfig {
    ProfileConfig {
        id: id.to_owned(),
        name: id.to_owned(),
        command: "sh".to_owned(),
        ..ProfileConfig::default()
    }
}

/// Two devices that have completed a first sync with the same settings.
fn paired() -> (
    Memory,
    SyncEngine<Memory>,
    Config,
    SyncEngine<Memory>,
    Config,
) {
    let backend = Memory::default();
    let (mut a, mut b) = (engine(&backend, "phrase"), engine(&backend, "phrase"));
    let (mut config_a, mut config_b) = (Config::default(), Config::default());
    assert_eq!(a.full(&mut config_a, &none()).unwrap(), SyncOutcome::Pushed);
    assert_eq!(
        b.full(&mut config_b, &none()).unwrap(),
        SyncOutcome::UpToDate
    );
    (backend, a, config_a, b, config_b)
}

#[test]
fn encrypted_round_trip() {
    let crypto = SyncCrypto::new("phrase", CHEAP);
    let sealed = crypto.seal(b"payload").unwrap();
    assert_eq!(&*crypto.open(&sealed).unwrap(), b"payload");
}

#[test]
fn wrong_passphrase_fails() {
    let sealed = SyncCrypto::new("phrase", CHEAP).seal(b"payload").unwrap();
    assert!(matches!(
        SyncCrypto::new("wrong", CHEAP).open(&sealed),
        Err(SyncError::Decrypt)
    ));
}

#[test]
fn tampering_is_detected() {
    let crypto = SyncCrypto::new("phrase", CHEAP);
    let sealed = crypto.seal(b"payload").unwrap();
    for index in 0..sealed.len() {
        let mut bytes = sealed.clone();
        bytes[index] ^= 1;
        assert!(crypto.open(&bytes).is_err(), "byte {index}");
    }
    assert!(crypto.open(&sealed[..sealed.len() - 1]).is_err());
}

#[test]
fn hostile_kdf_is_rejected() {
    let crypto = SyncCrypto::new("phrase", CHEAP);
    let mut sealed = crypto.seal(b"payload").unwrap();
    sealed[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(crypto.open(&sealed), Err(SyncError::Corrupt(_))));
}

#[test]
fn hostile_parallelism_is_rejected() {
    let crypto = SyncCrypto::new("phrase", CHEAP);
    let mut sealed = crypto.seal(b"payload").unwrap();
    sealed[17..21].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(crypto.open(&sealed), Err(SyncError::Corrupt(_))));
}

#[test]
fn header_carries_parallelism_like_the_vault() {
    let cost = KdfCost {
        parallelism: 2,
        ..CHEAP
    };
    let sealed = SyncCrypto::new("phrase", cost).seal(b"payload").unwrap();
    assert_eq!(&sealed[17..21], &2u32.to_le_bytes());
    assert_eq!(
        SyncCrypto::new("phrase", CHEAP)
            .open(&sealed)
            .unwrap()
            .as_slice(),
        b"payload"
    );
}

#[test]
fn remote_payload_is_opaque() {
    let backend = Memory::default();
    let mut config = Config::default();
    config.profiles.push(profile("very-private-profile"));
    engine(&backend, "phrase")
        .full(&mut config, &none())
        .unwrap();
    let payload = backend.0.borrow().payload.clone().unwrap();
    assert!(!payload.windows(12).any(|window| window == b"very-private"));
}

#[test]
fn separate_sections_merge() {
    let (_, mut a, mut config_a, mut b, mut config_b) = paired();
    config_a.terminal.font_size = 20.0;
    assert_eq!(a.full(&mut config_a, &none()).unwrap(), SyncOutcome::Pushed);
    config_b.profiles.push(profile("from-b"));
    assert!(matches!(
        b.full(&mut config_b, &none()).unwrap(),
        SyncOutcome::Merged { .. }
    ));
    assert!((config_b.terminal.font_size - 20.0).abs() < f32::EPSILON);
    assert!(matches!(
        a.full(&mut config_a, &none()).unwrap(),
        SyncOutcome::Pulled { .. }
    ));
    assert_eq!(config_a.profiles[0].id, "from-b");
}

#[test]
fn conflict_changes_nothing() {
    let (backend, mut a, mut config_a, mut b, mut config_b) = paired();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    config_b.terminal.font_size = 11.0;
    let before = config_b.clone();
    let remote = backend.0.borrow().payload.clone();
    assert_eq!(
        b.full(&mut config_b, &none()).unwrap(),
        SyncOutcome::Conflicts(vec!["settings".to_owned()])
    );
    assert_eq!(config_b, before);
    assert_eq!(backend.0.borrow().payload, remote);
}

#[test]
fn conflict_resolutions_apply() {
    let (_, mut a, mut config_a, mut b, mut config_b) = paired();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    config_b.terminal.font_size = 11.0;
    let keep_local = BTreeMap::from([("settings".to_owned(), Resolution::KeepLocal)]);
    b.full(&mut config_b, &keep_local).unwrap();
    assert!((config_b.terminal.font_size - 11.0).abs() < f32::EPSILON);
    a.full(&mut config_a, &none()).unwrap();
    assert!((config_a.terminal.font_size - 11.0).abs() < f32::EPSILON);
}

#[test]
fn first_sync_with_existing_remote_never_overwrites_silently() {
    let backend = Memory::default();
    let mut remote_config = Config::default();
    remote_config.terminal.font_size = 20.0;
    engine(&backend, "phrase")
        .full(&mut remote_config, &none())
        .unwrap();
    let mut local = Config::default();
    local.terminal.font_size = 12.0;
    let outcome = engine(&backend, "phrase")
        .full(&mut local, &none())
        .unwrap();
    assert!(matches!(outcome, SyncOutcome::Conflicts(_)));
    assert!((local.terminal.font_size - 12.0).abs() < f32::EPSILON);
}

#[test]
fn snapshot_is_taken_before_overwriting_and_restores() {
    let (_, mut a, mut config_a, mut b, mut config_b) = paired();
    config_b.profiles.clear();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    let before = config_b.clone();
    b.full(&mut config_b, &none()).unwrap();
    assert_ne!(config_b, before);
    let snapshots = b.snapshots().unwrap();
    assert_eq!(b.restore(snapshots.last().unwrap()).unwrap(), before);
}

#[test]
fn concurrent_change_is_not_overwritten() {
    let (backend, mut a, mut config_a, _, _) = paired();
    config_a.terminal.font_size = 20.0;
    backend.0.borrow_mut().race = true;
    let before = backend.0.borrow().payload.clone();
    assert!(matches!(
        a.full(&mut config_a, &none()),
        Err(SyncError::Backend(BackendError::RevisionChanged))
    ));
    assert_eq!(backend.0.borrow().payload, before);
}

#[test]
fn failed_push_leaves_local_config_untouched() {
    let (backend, mut a, mut config_a, mut b, mut config_b) = paired();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    config_b.profiles.push(profile("local"));
    let before = config_b.clone();
    backend.0.borrow_mut().race = true;
    assert!(b.full(&mut config_b, &none()).is_err());
    assert_eq!(config_b, before);
}

#[test]
fn excluded_sections_stay_local_and_survive_remotely() {
    let backend = Memory::default();
    let mut a = engine(&backend, "phrase");
    let mut config_a = Config::default();
    config_a
        .hotkeys
        .insert("new-tab".to_owned(), vec!["Ctrl-N".to_owned()]);
    a.full(&mut config_a, &none()).unwrap();
    let excluded = BTreeSet::from(["hotkeys".to_owned()]);
    let mut b = SyncEngine::new(
        backend.clone(),
        SyncCrypto::new("phrase", CHEAP),
        dir(),
        "b",
        excluded,
    );
    let mut config_b = Config::default();
    config_b.terminal.font_size = 0.0 + Config::default().terminal.font_size;
    b.full(&mut config_b, &none()).unwrap();
    assert!(
        config_b.hotkeys.is_empty(),
        "an excluded section must not be applied"
    );
    config_b.terminal.font_size = 22.0;
    b.full(&mut config_b, &none()).unwrap();
    a.full(&mut config_a, &none()).unwrap();
    assert_eq!(
        config_a.hotkeys["new-tab"],
        ["Ctrl-N"],
        "an excluded section must survive remotely"
    );
    assert!((config_a.terminal.font_size - 22.0).abs() < f32::EPSILON);
}

#[test]
fn module_settings_are_never_synchronized() {
    let backend = Memory::default();
    let mut config = Config::default();
    let table: toml::Table = "api_key = \"do-not-sync\"".parse().unwrap();
    config.module_settings.insert("ai".to_owned(), table);
    let mut device = engine(&backend, "phrase");
    device.full(&mut config, &none()).unwrap();
    let payload = backend.0.borrow().payload.clone().unwrap();
    let opened = SyncCrypto::new("phrase", CHEAP).open(&payload).unwrap();
    assert!(!String::from_utf8_lossy(&opened).contains("do-not-sync"));
}

#[test]
fn newer_schema_is_refused() {
    let backend = Memory::default();
    let crypto = SyncCrypto::new("phrase", CHEAP);
    let manifest = br#"{"schema":999,"device":"x","timestamp":0,"hash":"","sections":{}}"#;
    let sealed = crypto.seal(manifest).unwrap();
    backend.0.borrow_mut().payload = Some(sealed);
    let mut config = Config::default();
    assert!(matches!(
        engine(&backend, "phrase").full(&mut config, &none()),
        Err(SyncError::NewerSchema(999))
    ));
}

#[test]
fn manifest_hash_is_verified() {
    let backend = Memory::default();
    let crypto = SyncCrypto::new("phrase", CHEAP);
    let manifest =
        br#"{"schema":1,"device":"x","timestamp":0,"hash":"bad","sections":{"hotkeys":"x"}}"#;
    backend.0.borrow_mut().payload = Some(crypto.seal(manifest).unwrap());
    let mut config = Config::default();
    assert!(matches!(
        engine(&backend, "phrase").full(&mut config, &none()),
        Err(SyncError::Corrupt(_))
    ));
}

#[test]
fn crash_before_saving_config_does_not_push_stale_values() {
    let (_, mut a, mut config_a, mut b, config_b) = paired();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    let mut in_memory = config_b.clone();
    b.sync(&mut in_memory, &none()).unwrap();
    // The process dies here: `commit` never ran and the config on disk is still the old one.
    let mut reloaded = config_b;
    assert!(matches!(
        b.full(&mut reloaded, &none()).unwrap(),
        SyncOutcome::Pulled { .. }
    ));
    assert!((reloaded.terminal.font_size - 20.0).abs() < f32::EPSILON);
    a.full(&mut config_a, &none()).unwrap();
    assert!((config_a.terminal.font_size - 20.0).abs() < f32::EPSILON);
}

#[test]
fn replayed_old_payload_is_rejected() {
    let (backend, mut a, mut config_a, mut b, mut config_b) = paired();
    let old = backend.0.borrow().payload.clone();
    config_a.terminal.font_size = 30.0;
    a.full(&mut config_a, &none()).unwrap();
    b.full(&mut config_b, &none()).unwrap();
    backend.0.borrow_mut().payload = old;
    backend.0.borrow_mut().revision += 1;
    let before = config_b.clone();
    assert!(matches!(
        b.full(&mut config_b, &none()),
        Err(SyncError::Rollback)
    ));
    assert_eq!(config_b, before);
}

/// The approved v1 format: a payload sealed by the first release's crates must still open.
#[test]
fn opens_the_v1_fixture() {
    let sealed = include_bytes!("fixtures/v1.sync");
    let crypto = SyncCrypto::new("fixture passphrase", CHEAP);
    assert_eq!(crypto.open(sealed).unwrap().as_slice(), b"{\"schema\":1}");
}

#[test]
fn diff_marks_changed_lines() {
    assert_eq!(
        line_diff("a\nb\nc", "a\nx\nc"),
        [
            DiffLine::Same("a".to_owned()),
            DiffLine::Local("b".to_owned()),
            DiffLine::Remote("x".to_owned()),
            DiffLine::Same("c".to_owned()),
        ]
    );
}

#[test]
fn identical_texts_are_all_same() {
    let text = "one\ntwo\nthree";
    let diff = line_diff(text, text);
    assert_eq!(diff.len(), 3);
    assert!(diff.iter().all(|line| matches!(line, DiffLine::Same(_))));
}

#[test]
fn diff_handles_insertions_and_empty_sides() {
    assert_eq!(
        line_diff("a\nc", "a\nb\nc"),
        [
            DiffLine::Same("a".to_owned()),
            DiffLine::Remote("b".to_owned()),
            DiffLine::Same("c".to_owned()),
        ]
    );
    assert_eq!(line_diff("", "x"), [DiffLine::Remote("x".to_owned())]);
    assert_eq!(line_diff("x", ""), [DiffLine::Local("x".to_owned())]);
}

#[test]
fn huge_diff_falls_back_to_whole_sides() {
    let side = |prefix: char| -> String {
        let lines: Vec<String> = (0..5000).map(|n| format!("{prefix}{n}")).collect();
        lines.join("\n")
    };
    let (local, remote) = (side('l'), side('r'));
    let diff = line_diff(&local, &remote);
    assert_eq!(diff.len(), 10_000);
    assert!(diff[..5000].iter().all(|l| matches!(l, DiffLine::Local(_))));
    assert!(
        diff[5000..]
            .iter()
            .all(|l| matches!(l, DiffLine::Remote(_)))
    );
}

#[test]
fn conflict_texts_show_both_sides_without_module_settings() {
    let (_, mut a, mut config_a, mut b, mut config_b) = paired();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    config_b.terminal.font_size = 11.0;
    let table: toml::Table = "api_key = \"do-not-show\"".parse().unwrap();
    config_b.module_settings.insert("ai".to_owned(), table);
    assert!(matches!(
        b.full(&mut config_b, &none()).unwrap(),
        SyncOutcome::Conflicts(_)
    ));
    let texts = b.conflict_texts();
    assert_eq!(texts.len(), 1);
    assert_eq!(texts[0].section, "settings");
    assert!(texts[0].local.contains("font_size = 11"));
    assert!(texts[0].remote.contains("font_size = 20"));
    assert!(!texts[0].local.contains("do-not-show"));
    let changed: Vec<_> = line_diff(&texts[0].local, &texts[0].remote)
        .into_iter()
        .filter(|line| !matches!(line, DiffLine::Same(_)))
        .collect();
    assert_eq!(
        changed,
        [
            DiffLine::Local("font_size = 11.0".to_owned()),
            DiffLine::Remote("font_size = 20.0".to_owned()),
        ]
    );
    b.full(
        &mut config_b,
        &BTreeMap::from([("settings".to_owned(), Resolution::KeepRemote)]),
    )
    .unwrap();
    assert!(b.conflict_texts().is_empty());
}

#[test]
fn restore_replaces_config() {
    let (_, mut a, mut config_a, mut b, mut config_b) = paired();
    let oldest = config_b.clone();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    b.full(&mut config_b, &none()).unwrap();
    config_a.terminal.font_size = 24.0;
    a.full(&mut config_a, &none()).unwrap();
    b.full(&mut config_b, &none()).unwrap();
    let snapshots = b.snapshots().unwrap();
    assert_eq!(snapshots.len(), 2);
    let restored = b.restore(&snapshots[0]).unwrap();
    assert_eq!(restored, oldest);
    assert_ne!(restored, config_b);
    let (first, second) = (
        describe_snapshot(&snapshots[0]).unwrap(),
        describe_snapshot(&snapshots[1]).unwrap(),
    );
    assert!(first <= second);
    assert!(first > std::time::UNIX_EPOCH);
    assert!(describe_snapshot(std::path::Path::new("not-a-snapshot.toml")).is_none());
}

#[test]
fn restore_snapshots_the_current_config_first() {
    let (_, mut a, mut config_a, mut b, mut config_b) = paired();
    let state = b.state_dir().to_path_buf();
    let older = config_b.clone();
    config_a.terminal.font_size = 20.0;
    a.full(&mut config_a, &none()).unwrap();
    b.full(&mut config_b, &none()).unwrap();
    let current = config_b.clone();
    let chosen = snapshots_in(&state).unwrap().pop().unwrap();
    let restored = restore_snapshot(&state, &chosen, &current).unwrap();
    assert_eq!(restored, older);
    // The replaced settings are now the newest snapshot and restore back.
    let snapshots = snapshots_in(&state).unwrap();
    assert_eq!(snapshots.len(), 2);
    let back = restore_snapshot(&state, snapshots.last().unwrap(), &restored).unwrap();
    assert_eq!(back, current);
    // A snapshot that cannot be read leaves no new snapshot behind.
    let count = snapshots_in(&state).unwrap().len();
    assert!(restore_snapshot(&state, &state.join("missing.toml"), &current).is_err());
    assert_eq!(snapshots_in(&state).unwrap().len(), count);
}
