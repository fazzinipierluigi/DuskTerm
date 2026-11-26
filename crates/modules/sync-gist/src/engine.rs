//! Three-way synchronization.

use crate::bundle::{Manifest, SCHEMA, SECTIONS, Sections, apply, extract, sections_hash};
use crate::crypto::SyncCrypto;
use dt_config::Config;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

const BASE_FILE: &str = "sync-base.bin";
const SNAPSHOT_DIR: &str = "sync-snapshots";

static NEXT_SNAPSHOT: AtomicU64 = AtomicU64::new(0);

/// Transport failure.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum BackendError {
    #[error("the remote changed during the sync")]
    RevisionChanged,
    #[error("remote storage failed: {0}")]
    Transport(String),
}

/// Sync failure. Messages never contain settings or secrets.
#[derive(Debug, Error)]
pub enum SyncError {
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error("wrong sync passphrase, or the data was modified")]
    Decrypt,
    #[error("the sync data is damaged: {0}")]
    Corrupt(&'static str),
    #[error("the remote was written by a newer version (schema {0})")]
    NewerSchema(u32),
    #[error("the remote holds an older version than this device has seen")]
    Rollback,
    #[error("cryptographic operation failed")]
    Crypto,
    #[error("sync file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not save local sync state")]
    State,
}

/// The remote document and its revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Remote {
    pub revision: String,
    pub payload: Vec<u8>,
}

/// Remote storage. `push` must fail if the revision is no longer `expected`.
pub trait SyncBackend {
    /// Reads the current remote document.
    ///
    /// # Errors
    /// Returns a transport failure.
    fn fetch(&mut self) -> Result<Option<Remote>, BackendError>;

    /// Replaces the remote document and returns its new revision.
    ///
    /// # Errors
    /// Returns [`BackendError::RevisionChanged`] if another device pushed first.
    fn push(&mut self, payload: &[u8], expected: Option<&str>) -> Result<String, BackendError>;
}

/// How to settle a section changed on both sides.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resolution {
    KeepLocal,
    KeepRemote,
}

/// What a sync did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyncOutcome {
    UpToDate,
    Pushed,
    Pulled {
        sections: Vec<String>,
    },
    Merged {
        pulled: Vec<String>,
        pushed: Vec<String>,
    },
    /// Nothing was changed. These sections need a [`Resolution`].
    Conflicts(Vec<String>),
}

/// Both sides of a conflicting section, as the bundle holds them: module settings and device
/// state are never part of it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Conflict {
    pub section: String,
    /// Empty when the section is missing on this side.
    pub local: String,
    pub remote: String,
}

#[derive(Deserialize, Serialize)]
struct BaseState {
    revision: String,
    #[serde(default)]
    generation: u64,
    sections: Sections,
}

/// Synchronizes one device.
pub struct SyncEngine<B> {
    backend: B,
    crypto: SyncCrypto,
    dir: PathBuf,
    device: String,
    excluded: BTreeSet<String>,
    /// The new base, recorded only by [`SyncEngine::commit`].
    pending: Option<BaseState>,
    /// The sections the last sync reported as conflicts.
    conflicts: Vec<Conflict>,
}

fn differs(a: Option<&String>, b: Option<&String>) -> bool {
    a != b
}

impl<B: SyncBackend> SyncEngine<B> {
    /// Creates an engine storing its state in `dir`. `excluded` sections stay local.
    #[must_use]
    pub fn new(
        backend: B,
        crypto: SyncCrypto,
        dir: PathBuf,
        device: &str,
        excluded: BTreeSet<String>,
    ) -> Self {
        Self {
            backend,
            crypto,
            dir,
            device: device.to_owned(),
            excluded,
            pending: None,
            conflicts: Vec::new(),
        }
    }

    fn load_base(&self) -> Result<Option<BaseState>, SyncError> {
        let bytes = match fs::read(self.dir.join(BASE_FILE)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let plain = self.crypto.open(&bytes)?;
        serde_json::from_slice(&plain)
            .map(Some)
            .map_err(|_| SyncError::Corrupt("local sync state"))
    }

    fn save_base(&self, state: &BaseState) -> Result<(), SyncError> {
        let plain =
            zeroize::Zeroizing::new(serde_json::to_vec(state).map_err(|_| SyncError::State)?);
        let sealed = self.crypto.seal(&plain)?;
        let temp = self
            .dir
            .join(format!("{BASE_FILE}.tmp{}", std::process::id()));
        write_private(&temp, &sealed)?;
        fs::rename(&temp, self.dir.join(BASE_FILE)).map_err(SyncError::from)
    }

    fn read_remote(&self, remote: &Remote) -> Result<(Sections, u64), SyncError> {
        let plain = self.crypto.open(&remote.payload)?;
        let manifest: Manifest =
            serde_json::from_slice(&plain).map_err(|_| SyncError::Corrupt("remote manifest"))?;
        if manifest.schema > SCHEMA {
            return Err(SyncError::NewerSchema(manifest.schema));
        }
        if sections_hash(&manifest.sections) != manifest.hash {
            return Err(SyncError::Corrupt("remote hash mismatch"));
        }
        Ok((manifest.sections, manifest.generation))
    }

    fn seal_sections(&self, sections: &Sections, generation: u64) -> Result<Vec<u8>, SyncError> {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let manifest = Manifest {
            schema: SCHEMA,
            device: self.device.clone(),
            timestamp,
            generation,
            hash: sections_hash(sections),
            sections: sections.clone(),
        };
        let plain =
            zeroize::Zeroizing::new(serde_json::to_vec(&manifest).map_err(|_| SyncError::State)?);
        self.crypto.seal(&plain)
    }

    fn snapshot(&self, config: &Config) -> Result<(), SyncError> {
        save_snapshot(&self.dir, config)
    }

    /// The folder holding the sync state and the snapshots.
    #[must_use]
    pub fn state_dir(&self) -> &Path {
        &self.dir
    }

    /// Local snapshots, oldest first.
    ///
    /// # Errors
    /// Returns an error if the folder cannot be read.
    pub fn snapshots(&self) -> Result<Vec<PathBuf>, SyncError> {
        snapshots_in(&self.dir)
    }

    /// Reads a snapshot back as a configuration.
    ///
    /// # Errors
    /// Returns an error if the snapshot cannot be read.
    pub fn restore(&self, snapshot: &Path) -> Result<Config, SyncError> {
        read_snapshot(snapshot)
    }

    /// Both sides of each section the last sync reported as a conflict, empty otherwise.
    #[must_use]
    pub fn conflict_texts(&self) -> &[Conflict] {
        &self.conflicts
    }

    /// Records the finished sync. Call it only after the returned configuration is saved, so a
    /// crash in between makes the next sync pull again instead of pushing stale values.
    ///
    /// # Errors
    /// Returns an error if the local state cannot be written.
    pub fn commit(&mut self) -> Result<(), SyncError> {
        if let Some(state) = self.pending.take() {
            self.save_base(&state)?;
        }
        Ok(())
    }

    /// The transport, for state it learned such as a newly created remote.
    #[must_use]
    pub const fn backend(&self) -> &B {
        &self.backend
    }

    /// Runs one sync. On conflicts or errors neither side is changed.
    ///
    /// # Errors
    /// Returns an error for a bad passphrase, damaged data or a transport failure.
    pub fn sync(
        &mut self,
        config: &mut Config,
        resolutions: &BTreeMap<String, Resolution>,
    ) -> Result<SyncOutcome, SyncError> {
        self.pending = None;
        self.conflicts.clear();
        let local = extract(config)?;
        let Some(remote) = self.backend.fetch()? else {
            let shared: Sections = local
                .iter()
                .filter(|(name, _)| !self.excluded.contains(*name))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            let generation = self.load_base()?.map_or(0, |state| state.generation) + 1;
            let payload = self.seal_sections(&shared, generation)?;
            self.snapshot(config)?;
            let revision = self.backend.push(&payload, None)?;
            self.pending = Some(BaseState {
                revision,
                generation,
                sections: shared,
            });
            return Ok(SyncOutcome::Pushed);
        };
        let (theirs, their_generation) = self.read_remote(&remote)?;
        let stored = self.load_base()?;
        let seen = stored.as_ref().map_or(0, |state| state.generation);
        if their_generation < seen {
            return Err(SyncError::Rollback);
        }
        let base = stored.map_or_else(Sections::new, |state| state.sections);
        let mut merged = theirs.clone();
        let (mut conflicts, mut pulled, mut pushed) = (Vec::new(), Vec::new(), Vec::new());
        for name in SECTIONS {
            if self.excluded.contains(name) {
                continue;
            }
            let key = name.to_owned();
            let (mine, other, old) = (local.get(name), theirs.get(name), base.get(name));
            let take_mine = if !differs(mine, other) {
                continue;
            } else if !differs(other, old) {
                true
            } else if !differs(mine, old) {
                false
            } else {
                match resolutions.get(name) {
                    Some(Resolution::KeepLocal) => true,
                    Some(Resolution::KeepRemote) => false,
                    None => {
                        conflicts.push(key);
                        continue;
                    }
                }
            };
            if take_mine {
                if let Some(text) = mine {
                    merged.insert(key.clone(), text.clone());
                }
                pushed.push(key);
            } else {
                pulled.push(key);
            }
        }
        if !conflicts.is_empty() {
            let side =
                |sections: &Sections, name: &str| sections.get(name).cloned().unwrap_or_default();
            self.conflicts = conflicts
                .iter()
                .map(|name| Conflict {
                    section: name.clone(),
                    local: side(&local, name),
                    remote: side(&theirs, name),
                })
                .collect();
            return Ok(SyncOutcome::Conflicts(conflicts));
        }
        // Everything is validated on a copy before either side changes.
        let mut next = config.clone();
        apply(&mut next, &merged, |name| self.excluded.contains(name))?;
        let (revision, generation) = if pushed.is_empty() {
            (remote.revision, their_generation)
        } else {
            let generation = their_generation + 1;
            let payload = self.seal_sections(&merged, generation)?;
            (
                self.backend.push(&payload, Some(&remote.revision))?,
                generation,
            )
        };
        if !pulled.is_empty() {
            self.snapshot(config)?;
            *config = next;
        }
        self.pending = Some(BaseState {
            revision,
            generation,
            sections: merged,
        });
        Ok(match (pulled.is_empty(), pushed.is_empty()) {
            (true, true) => SyncOutcome::UpToDate,
            (true, false) => SyncOutcome::Pushed,
            (false, true) => SyncOutcome::Pulled { sections: pulled },
            (false, false) => SyncOutcome::Merged { pulled, pushed },
        })
    }
}

/// The snapshots an engine keeping its state in `dir` has taken, oldest first. The same as
/// [`SyncEngine::snapshots`], without a transport or a passphrase.
///
/// # Errors
/// Returns an error if the folder cannot be read.
pub fn snapshots_in(dir: &Path) -> Result<Vec<PathBuf>, SyncError> {
    let dir = dir.join(SNAPSHOT_DIR);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut files: Vec<PathBuf> = fs::read_dir(dir)?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| describe_snapshot(path).is_some())
        .collect();
    files.sort();
    Ok(files)
}

/// Saves `config` as a new snapshot of the engine state folder `dir`.
fn save_snapshot(dir: &Path, config: &Config) -> Result<(), SyncError> {
    let dir = dir.join(SNAPSHOT_DIR);
    fs::create_dir_all(&dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let serial = NEXT_SNAPSHOT.fetch_add(1, Ordering::Relaxed);
    let text = toml::to_string(config).map_err(|_| SyncError::State)?;
    write_private(
        &dir.join(format!("{stamp:032}-{serial:06}.toml")),
        text.as_bytes(),
    )
}

/// Reads `snapshot` for restoring, after saving `current` as a new snapshot of `dir`, so a
/// wrong choice can be undone from the same list. Nothing is saved if the snapshot cannot be read.
///
/// # Errors
/// Returns an error if the snapshot cannot be read or the current settings cannot be saved.
pub fn restore_snapshot(
    dir: &Path,
    snapshot: &Path,
    current: &Config,
) -> Result<Config, SyncError> {
    let restored = read_snapshot(snapshot)?;
    save_snapshot(dir, current)?;
    Ok(restored)
}

/// Reads a snapshot back as a configuration. The same as [`SyncEngine::restore`].
///
/// # Errors
/// Returns an error if the snapshot cannot be read.
pub fn read_snapshot(snapshot: &Path) -> Result<Config, SyncError> {
    let text = fs::read_to_string(snapshot)?;
    toml::from_str(&text).map_err(|_| SyncError::Corrupt("snapshot"))
}

/// When a snapshot was taken, from its file name. `None` for a file that is not a snapshot.
#[must_use]
pub fn describe_snapshot(path: &Path) -> Option<std::time::SystemTime> {
    let name = path.file_name()?.to_str()?.strip_suffix(".toml")?;
    let (stamp, serial) = name.split_once('-')?;
    if stamp.len() != 32 || serial.len() != 6 || !serial.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let nanos: u128 = stamp.parse().ok()?;
    let secs = u64::try_from(nanos / 1_000_000_000).ok()?;
    let rest = u32::try_from(nanos % 1_000_000_000).ok()?;
    std::time::UNIX_EPOCH.checked_add(std::time::Duration::new(secs, rest))
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
