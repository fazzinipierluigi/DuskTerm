//! `cargo xtask win-kit`: the Windows benchmark kit, and the check of its result files.
//!
//! The kit is a zip with the instrumented `duskterm.exe` (feature `bench-telemetry`),
//! `run.ps1`, `build.ps1`, the README and `build-info.json`. The executable is either given
//! with `--exe` (built on the laptop with `build.ps1`) or cross-compiled here for
//! `x86_64-pc-windows-msvc` with cargo-xwin in the Docker image of `bench/windows/cross`. The
//! gnu kit was dropped (owner, 2026-11-28): only the msvc build ships.
//!
//! The kit (owner, 2026-11-28) includes the `ConPTY` bundle by default, and `--system-conpty`
//! adds a plain variant without it. The bundle is Microsoft's `ConPTY` (`conpty.dll`
//! and the `OpenConsole.exe` host it starts, MIT) from the official `NuGet` package, pinned by
//! version and SHA-256. The binaries are fetched at kit build time and never committed.

use anyhow::{Context, bail};
use serde::Serialize;
use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::write::SimpleFileOptions;

/// Files copied from `bench/windows` into the kit, with their name inside the zip.
pub const KIT_FILES: &[(&str, &str)] = &[
    ("run.ps1", "bench/windows/run.ps1"),
    ("build.ps1", "bench/windows/build.ps1"),
    ("README.md", "bench/windows/README.md"),
];

/// Features of the kit build: the default product plus local telemetry and the bench driver.
pub const KIT_FEATURES: &str = "bench-telemetry";
/// Features of the optional profiling build: hot-path timings and allocations too.
pub const PROFILE_FEATURES: &str = "bench-telemetry,hotpath,hotpath-alloc";

pub const MSVC_TARGET: &str = "x86_64-pc-windows-msvc";
/// The cross image cargo-xwin runs in, and the image it builds on (also used for the gnu
/// cross check of Windows-only code).
pub const XWIN_IMAGE: &str = "duskterm-wincross-xwin";
pub const BASE_IMAGE: &str = "duskterm-wincross-gnu";

/// The `ConPTY` `NuGet` package of the `OpenConsole` kit: latest stable on 2026-11-28.
pub const CONPTY_PACKAGE: &str = "Microsoft.Windows.Console.ConPTY";
pub const CONPTY_VERSION: &str = "1.25.261109001";
pub const CONPTY_SHA256: &str = "3d77f535df848e44225c2a8912ac844fecb23f3057732b639f3034b587496f09";
/// Entries taken from the package (x64), with their name in the kit. The DLL starts the
/// `OpenConsole.exe` next to it, so both sit beside `duskterm.exe`.
pub const CONPTY_FILES: &[(&str, &str)] = &[
    ("runtimes/win-x64/native/conpty.dll", "conpty.dll"),
    (
        "build/native/runtimes/x64/OpenConsole.exe",
        "OpenConsole.exe",
    ),
];
/// The same files for Windows on Arm, from the same pinned package.
pub const CONPTY_FILES_ARM64: &[(&str, &str)] = &[
    ("runtimes/win-arm64/native/conpty.dll", "conpty.dll"),
    (
        "build/native/runtimes/arm64/OpenConsole.exe",
        "OpenConsole.exe",
    ),
];

/// The Windows architecture whose `ConPTY` binaries a bundle takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConptyArch {
    #[default]
    X64,
    Arm64,
}

impl ConptyArch {
    /// Parses `x64` or `arm64`.
    ///
    /// # Errors
    /// Returns an error for any other name.
    pub fn parse(name: &str) -> anyhow::Result<Self> {
        match name {
            "x64" => Ok(Self::X64),
            "arm64" => Ok(Self::Arm64),
            _ => bail!("unknown ConPTY architecture: {name} (x64 or arm64)"),
        }
    }

    /// The package entries for this architecture, with their name in the kit.
    #[must_use]
    pub fn files(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::X64 => CONPTY_FILES,
            Self::Arm64 => CONPTY_FILES_ARM64,
        }
    }
}
/// The package's license is the MIT expression of microsoft/terminal; its text goes with the
/// binaries.
pub const CONPTY_LICENSE: (&str, &str) = (
    "LICENSE-ConPTY.txt",
    "bench/windows/conpty/LICENSE-ConPTY.txt",
);

/// What `build-info.json` says about the executable; `run.ps1` copies it into the result.
#[derive(Clone, Debug, Serialize)]
pub struct BuildInfo {
    /// `msvc-xwin` or `msvc-laptop` (`gnu-cross` in kits before 2026-11-28).
    pub variant: String,
    pub target: String,
    pub profile: String,
    pub features: String,
    pub commit: String,
    /// `NuGet` version of the bundled `ConPTY` in the `OpenConsole` kit; absent in the plain kit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conpty_bundle: Option<String>,
}

/// Files added to a kit as they are, such as the `ConPTY` bundle: (name in the zip, bytes).
pub type ExtraFiles = Vec<(String, Vec<u8>)>;

/// Writes the kit zip and returns its entry names. Nothing is left at `out` on failure.
///
/// # Errors
/// Returns an error if a kit file or the executable is missing, or the zip cannot be written.
pub fn build_kit(
    repo: &Path,
    exe: &Path,
    profile_exe: Option<&Path>,
    info: &BuildInfo,
    extra: &[(String, Vec<u8>)],
    out: &Path,
) -> anyhow::Result<Vec<String>> {
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, source) in KIT_FILES {
        let bytes = fs::read(repo.join(source)).with_context(|| format!("reading {source}"))?;
        entries.push(((*name).to_owned(), bytes));
    }
    let exe_bytes = fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    if exe_bytes.get(..2) != Some(b"MZ".as_slice()) {
        bail!("{} is not a Windows executable", exe.display());
    }
    entries.push(("duskterm.exe".to_owned(), exe_bytes));
    if let Some(profile) = profile_exe {
        let bytes = fs::read(profile).with_context(|| format!("reading {}", profile.display()))?;
        entries.push(("duskterm-hotpath.exe".to_owned(), bytes));
    }
    entries.extend(extra.iter().cloned());
    entries.push((
        "build-info.json".to_owned(),
        serde_json::to_vec_pretty(info)?,
    ));

    write_zip(&entries, out)?;
    Ok(entries.into_iter().map(|(name, _)| name).collect())
}

/// Cross-compiles the kit executable for `x86_64-pc-windows-msvc` with cargo-xwin in Docker
/// and returns its path under `target/`. The images are built first when missing.
///
/// cargo-xwin downloads Microsoft's CRT and Windows SDK, which needs accepting Microsoft's
/// license (`XWIN_ACCEPT_LICENSE=1`). Only the owner accepts it (done on 2026-11-25), so the
/// caller passes `accept_license` from an explicit flag.
///
/// # Errors
/// Returns an error when the license is not accepted, or Docker or the build fails.
pub fn cross_build_xwin(
    repo: &Path,
    features: &str,
    jobs: u32,
    accept_license: bool,
) -> anyhow::Result<PathBuf> {
    if !accept_license {
        bail!(
            "cargo-xwin needs Microsoft's CRT and SDK license accepted: pass --accept-xwin-license \
             (owner only)"
        );
    }
    let cross = repo.join("bench/windows/cross");
    for (image, dockerfile) in [(BASE_IMAGE, "Dockerfile"), (XWIN_IMAGE, "xwin.Dockerfile")] {
        let present = Command::new("docker")
            .args(["image", "inspect", image])
            .output()
            .context("running docker")?;
        if !present.status.success() {
            run(Command::new("docker")
                .args(["build", "-t", image, "-f"])
                .arg(cross.join(dockerfile))
                .arg(&cross))?;
        }
    }
    let out = repo.join("target/win-kit");
    fs::create_dir_all(&out)?;
    let features = if features.is_empty() {
        String::new()
    } else {
        format!("--features {features} ")
    };
    let script = format!(
        "nice cargo xwin build -p duskterm --release --locked --target {MSVC_TARGET} -j {jobs} \
         {features}&& cp /target/{MSVC_TARGET}/release/duskterm.exe /out/duskterm.exe \
         && chown {uid} /out/duskterm.exe",
        uid = current_uid(),
    );
    run(Command::new("docker")
        .args(["run", "--rm", "-v"])
        .arg(format!("{}:/src:ro", repo.display()))
        .arg("-v")
        .arg(format!("{}:/out", out.display()))
        .args([
            "-v",
            "duskterm-wincross-registry:/root/.cargo/registry",
            "-v",
            "duskterm-xwin-target:/target",
            "-v",
            "duskterm-xwin-cache:/root/.cache",
            "-e",
            "CARGO_TARGET_DIR=/target",
            "-e",
            "XWIN_ACCEPT_LICENSE=1",
            XWIN_IMAGE,
            "bash",
            "-c",
            &script,
        ]))?;
    Ok(out.join("duskterm.exe"))
}

/// The `ConPTY` files of the `OpenConsole` kit: downloads the pinned `NuGet` package into
/// `target/win-kit` (once), checks its SHA-256, and returns [`CONPTY_FILES`] plus the license.
///
/// # Errors
/// Returns an error when the download fails, the hash differs, or an entry is missing.
pub fn conpty_bundle(repo: &Path) -> anyhow::Result<ExtraFiles> {
    conpty_bundle_for(repo, ConptyArch::X64)
}

/// [`conpty_bundle`] for the binaries of `arch`, from the same pinned, hash-checked package.
///
/// # Errors
/// As [`conpty_bundle`].
pub fn conpty_bundle_for(repo: &Path, arch: ConptyArch) -> anyhow::Result<ExtraFiles> {
    let dir = repo.join("target/win-kit");
    fs::create_dir_all(&dir)?;
    let package = dir.join(format!(
        "{}.{CONPTY_VERSION}.nupkg",
        CONPTY_PACKAGE.to_ascii_lowercase()
    ));
    if !package.exists() {
        let id = CONPTY_PACKAGE.to_ascii_lowercase();
        let url = format!(
            "https://api.nuget.org/v3-flatcontainer/{id}/{CONPTY_VERSION}/{id}.{CONPTY_VERSION}.nupkg"
        );
        let partial = package.with_extension("partial");
        // A generic client name: nothing about the machine or its user goes in the request.
        run(Command::new("curl")
            .args(["-sSfL", "--proto", "=https", "-A", "duskterm-kit"])
            .args([
                "--connect-timeout",
                "20",
                "--max-time",
                "180",
                "--retry",
                "2",
                "-o",
            ])
            .arg(&partial)
            .arg(&url))
        .context("downloading the pinned ConPTY package failed (offline? pre-seed target/win-kit)")
        .inspect_err(|_| {
            let _ = fs::remove_file(&partial);
        })?;
        fs::rename(&partial, &package)?;
    }
    let bytes = fs::read(&package)?;
    if let Err(error) = check_sha256(&bytes, CONPTY_SHA256) {
        let _ = fs::remove_file(&package);
        return Err(error);
    }
    nupkg_files_for(&bytes, repo, arch)
}

/// Copies the `ConPTY` bundle into `dir` (for a release job that builds `duskterm.exe` itself and
/// zips the folder): `conpty.dll`, `OpenConsole.exe` and `LICENSE-ConPTY.txt`. Returns the names.
///
/// # Errors
/// Returns an error when the bundle lacks a file or `dir` cannot be written.
pub fn stage_bundle(bundle: &[(String, Vec<u8>)], dir: &Path) -> anyhow::Result<Vec<String>> {
    for (_, name) in CONPTY_FILES
        .iter()
        .chain([&(CONPTY_LICENSE.1, CONPTY_LICENSE.0)])
    {
        if !bundle.iter().any(|(entry, _)| entry == name) {
            bail!("the bundle has no {name}");
        }
    }
    fs::create_dir_all(dir)?;
    for (name, bytes) in bundle {
        fs::write(dir.join(name), bytes)?;
    }
    Ok(bundle.iter().map(|(name, _)| name.clone()).collect())
}

/// Writes the Windows product zip: `duskterm.exe` plus the `ConPTY` bundle (`conpty.dll`,
/// `OpenConsole.exe`, `LICENSE-ConPTY.txt`), all at the top level so the DLL finds its host
/// beside it. Returns the entry names. Nothing is left at `out` on failure.
///
/// # Errors
/// Returns an error when the executable is not a Windows executable, the bundle lacks one of
/// its files, or the zip cannot be written.
pub fn build_package(
    exe: &Path,
    bundle: &[(String, Vec<u8>)],
    out: &Path,
) -> anyhow::Result<Vec<String>> {
    let exe_bytes = fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    if exe_bytes.get(..2) != Some(b"MZ".as_slice()) {
        bail!("{} is not a Windows executable", exe.display());
    }
    let mut entries = vec![("duskterm.exe".to_owned(), exe_bytes)];
    entries.extend(bundle.iter().cloned());
    for (_, name) in CONPTY_FILES
        .iter()
        .chain([&(CONPTY_LICENSE.1, CONPTY_LICENSE.0)])
    {
        if !entries.iter().any(|(entry, _)| entry == name) {
            bail!("the bundle has no {name}");
        }
    }
    write_zip(&entries, out)?;
    Ok(entries.into_iter().map(|(name, _)| name).collect())
}

/// The kits `win-kit` writes for `out`: `(path, with the ConPTY bundle)`. The bundled kit is
/// always written at `out`; `system` adds the plain kit (system `ConPTY`) as `<stem>-system.zip`.
///
/// # Errors
/// Returns an error when `out` has no file name.
pub fn kit_plan(out: &Path, system: bool) -> anyhow::Result<Vec<(PathBuf, bool)>> {
    let mut plan = vec![(out.to_path_buf(), true)];
    if system {
        let stem = out
            .file_stem()
            .context("--out needs a file name")?
            .to_string_lossy()
            .into_owned();
        plan.push((out.with_file_name(format!("{stem}-system.zip")), false));
    }
    Ok(plan)
}

/// Checks that the committed `ConPTY` license text is there and is the MIT license.
///
/// # Errors
/// Returns an error when the file is missing or is not the MIT text of Microsoft.
pub fn check_conpty_license(repo: &Path) -> anyhow::Result<()> {
    let source = CONPTY_LICENSE.1;
    let text =
        fs::read_to_string(repo.join(source)).with_context(|| format!("reading {source}"))?;
    if !(text.contains("MIT License") && text.contains("Microsoft Corporation")) {
        bail!("{source} is not the MIT license of Microsoft");
    }
    Ok(())
}

/// What the release check needs of the Windows package: the license text and the pinned `NuGet`
/// package (downloaded when missing) matching its SHA-256 and holding every bundle entry, for
/// both shipped architectures (x64 and arm64).
///
/// # Errors
/// Returns an error when the license is wrong, or the package is missing, altered or incomplete.
pub fn check_windows_package(repo: &Path) -> anyhow::Result<()> {
    check_conpty_license(repo)?;
    conpty_bundle_for(repo, ConptyArch::X64)?;
    conpty_bundle_for(repo, ConptyArch::Arm64).map(|_| ())
}

fn write_zip(entries: &[(String, Vec<u8>)], out: &Path) -> anyhow::Result<()> {
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    let partial = out.with_extension("partial");
    let mut archive = zip::ZipWriter::new(fs::File::create(&partial)?);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in entries {
        archive.start_file(name.as_str(), options)?;
        archive.write_all(bytes)?;
    }
    archive.finish()?;
    fs::rename(&partial, out)?;
    Ok(())
}

/// Checks `bytes` against a lowercase hex SHA-256.
///
/// # Errors
/// Returns an error naming both hashes when they differ.
pub fn check_sha256(bytes: &[u8], expected: &str) -> anyhow::Result<()> {
    use sha2::Digest as _;
    use std::fmt::Write as _;
    let digest = sha2::Sha256::digest(bytes);
    let actual = digest.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    });
    if actual != expected {
        bail!("SHA-256 mismatch: expected {expected}, got {actual}");
    }
    Ok(())
}

/// Takes [`CONPTY_FILES`] out of a `ConPTY` package and adds the license text from `repo`.
///
/// # Errors
/// Returns an error when the package is not a zip or lacks an entry.
pub fn nupkg_files(package: &[u8], repo: &Path) -> anyhow::Result<ExtraFiles> {
    nupkg_files_for(package, repo, ConptyArch::X64)
}

/// [`nupkg_files`] for the binaries of `arch`.
///
/// # Errors
/// As [`nupkg_files`].
pub fn nupkg_files_for(
    package: &[u8],
    repo: &Path,
    arch: ConptyArch,
) -> anyhow::Result<ExtraFiles> {
    use std::io::Read as _;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(package))
        .context("the ConPTY package is not a zip")?;
    let mut files = Vec::new();
    for (entry, name) in arch.files() {
        let mut file = archive
            .by_name(entry)
            .with_context(|| format!("the ConPTY package has no {entry}"))?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.get(..2) != Some(b"MZ".as_slice()) {
            bail!("{entry} is not a Windows binary");
        }
        files.push(((*name).to_owned(), bytes));
    }
    let (name, source) = CONPTY_LICENSE;
    let license = fs::read(repo.join(source)).with_context(|| format!("reading {source}"))?;
    files.push((name.to_owned(), license));
    Ok(files)
}

fn current_uid() -> String {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map_or_else(|| "0".to_owned(), |uid| uid.trim().to_owned())
}

fn run(command: &mut Command) -> anyhow::Result<()> {
    let status = command
        .status()
        .with_context(|| format!("running {command:?}"))?;
    if !status.success() {
        bail!("{command:?} failed with {status}");
    }
    Ok(())
}

/// The short commit of `repo`'s HEAD, with `-dirty` when the tree has changes.
#[must_use]
pub fn commit(repo: &Path) -> String {
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let sha = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    let dirty = git(&["status", "--porcelain"]).is_some_and(|out| !out.is_empty());
    if dirty { format!("{sha}-dirty") } else { sha }
}

/// A problem in a result file.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResultError {
    #[error("not JSON: {0}")]
    Json(String),
    #[error("missing or wrong type: {0}")]
    Field(String),
    #[error("unknown schema {0}")]
    Schema(String),
    #[error("personal data at {path}: {what}")]
    Personal { path: String, what: String },
}

const LEVEL_NAMES: &[&str] = &["Low", "Medium", "High", "Extreme"];
const STAT_KEYS: &[&str] = &["min", "median", "p95", "max"];

/// Checks a `duskterm-bench-<machine>-<date>.json` against the `duskterm-bench/1` layout,
/// and that no Windows profile path or UNC host is left in it. `personal` lists further
/// strings that must not appear (the user and host names, when known).
///
/// # Errors
/// Returns the first problem found.
pub fn check_result(text: &str, personal: &[&str]) -> Result<(), ResultError> {
    let root: Value = serde_json::from_str(text).map_err(|e| ResultError::Json(e.to_string()))?;
    let schema = str_at(&root, "schema")?;
    if schema != "duskterm-bench/1" {
        return Err(ResultError::Schema(schema.to_owned()));
    }
    let machine = str_at(&root, "machine")?;
    if machine.is_empty()
        || machine.len() > 32
        || !machine
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ResultError::Field("machine".to_owned()));
    }
    str_at(&root, "date")?;
    for key in ["system", "build", "startup", "machine_load", "logs"] {
        if !root.get(key).is_some_and(Value::is_object) {
            return Err(ResultError::Field(key.to_owned()));
        }
    }
    if !root.get("dry_run").is_some_and(Value::is_boolean) {
        return Err(ResultError::Field("dry_run".to_owned()));
    }
    for key in ["variant", "sha256", "size_bytes"] {
        if root["build"].get(key).is_none() {
            return Err(ResultError::Field(format!("build.{key}")));
        }
    }
    if root["failures"].as_array().is_none() {
        return Err(ResultError::Field("failures".to_owned()));
    }
    check_updater(&root["updater"])?;
    if let Some(conpty) = root.get("conpty") {
        check_conpty(conpty)?;
    }
    check_startup_phases(&root["startup"])?;
    let levels = root["levels"]
        .as_array()
        .ok_or_else(|| ResultError::Field("levels".to_owned()))?;
    for (index, level) in levels.iter().enumerate() {
        let name = str_at(level, "name")?;
        if !LEVEL_NAMES.contains(&name) {
            return Err(ResultError::Field(format!("levels[{index}].name")));
        }
        let measurements = level["measurements"]
            .as_object()
            .ok_or_else(|| ResultError::Field(format!("{name}.measurements")))?;
        for (key, entry) in measurements {
            let n = entry["n"]
                .as_u64()
                .ok_or_else(|| ResultError::Field(format!("{name}.{key}.n")))?;
            if entry["unit"].as_str().is_none() {
                return Err(ResultError::Field(format!("{name}.{key}.unit")));
            }
            if n > 0 {
                for stat in STAT_KEYS {
                    if !entry[*stat].is_number() {
                        return Err(ResultError::Field(format!("{name}.{key}.{stat}")));
                    }
                }
            }
        }
        if !level["memory"].is_object() || !level["modules"].is_array() {
            return Err(ResultError::Field(format!("{name}.memory or modules")));
        }
    }
    find_personal(&root, "$", personal)
}

/// `"updater": {"enabled", "url_set", "checked"}`, all booleans. A check needs the module on
/// and a feed URL, so `checked` without both is refused as a corrupt result.
fn check_updater(updater: &Value) -> Result<(), ResultError> {
    if !updater.is_object() {
        return Err(ResultError::Field("updater".to_owned()));
    }
    let flag = |key: &str| {
        updater[key]
            .as_bool()
            .ok_or_else(|| ResultError::Field(format!("updater.{key}")))
    };
    let (enabled, url_set, checked) = (flag("enabled")?, flag("url_set")?, flag("checked")?);
    if checked && !(enabled && url_set) {
        return Err(ResultError::Field("updater.checked".to_owned()));
    }
    Ok(())
}

/// `"conpty"` (kits from 2026-11-28 on): `used` is `bundled`, `system` or null (no telemetry
/// `start` event, or not Windows), `requested` is `auto` or `system`, the file flags are
/// booleans, the versions strings or null, and `hosts` the console host process names seen. `bundled` without a `conpty.dll` in the kit, or with `system` requested, is refused
/// as a corrupt result.
fn check_conpty(conpty: &Value) -> Result<(), ResultError> {
    let field = |name: &str| ResultError::Field(format!("conpty.{name}"));
    let used = match &conpty["used"] {
        Value::Null => None,
        Value::String(text) if text == "bundled" || text == "system" => Some(text.as_str()),
        _ => return Err(field("used")),
    };
    let requested = conpty["requested"].as_str();
    if !matches!(requested, Some("auto" | "system")) {
        return Err(field("requested"));
    }
    let dll = conpty["dll_present"]
        .as_bool()
        .ok_or_else(|| field("dll_present"))?;
    if !conpty["openconsole_present"].is_boolean() {
        return Err(field("openconsole_present"));
    }
    for key in ["dll_version", "openconsole_version"] {
        if !(conpty[key].is_string() || conpty[key].is_null()) {
            return Err(field(key));
        }
    }
    let hosts_ok = conpty["hosts"]
        .as_array()
        .is_some_and(|hosts| hosts.iter().all(Value::is_string));
    if !hosts_ok {
        return Err(field("hosts"));
    }
    if used == Some("bundled") && (!dll || requested == Some("system")) {
        return Err(field("used"));
    }
    Ok(())
}

/// The per-launch startup phases (kits from 2026-11-28 on; older results have none): `runs` is
/// a list of `{run, kind: cold|warm, ready_ms, launch_ms, phases_ms: {phase: ms}}` and
/// `warm_phases_median_ms` maps each phase to a number. `launch_ms` may be null (no process
/// creation time).
fn check_startup_phases(startup: &Value) -> Result<(), ResultError> {
    let field = |name: String| ResultError::Field(format!("startup.{name}"));
    let numbers = |value: &Value, name: String| match value.as_object() {
        Some(map) if map.values().all(Value::is_number) => Ok(()),
        _ => Err(field(name)),
    };
    if let Some(runs) = startup.get("runs") {
        let runs = runs.as_array().ok_or_else(|| field("runs".to_owned()))?;
        for (index, run) in runs.iter().enumerate() {
            if !matches!(run["kind"].as_str(), Some("cold" | "warm")) {
                return Err(field(format!("runs[{index}].kind")));
            }
            if !run["run"].is_u64() || !run["ready_ms"].is_number() {
                return Err(field(format!("runs[{index}].run or ready_ms")));
            }
            if !(run["launch_ms"].is_number() || run["launch_ms"].is_null()) {
                return Err(field(format!("runs[{index}].launch_ms")));
            }
            numbers(&run["phases_ms"], format!("runs[{index}].phases_ms"))?;
        }
    }
    if let Some(medians) = startup.get("warm_phases_median_ms") {
        numbers(medians, "warm_phases_median_ms".to_owned())?;
    }
    Ok(())
}

fn str_at<'a>(value: &'a Value, key: &str) -> Result<&'a str, ResultError> {
    value[key]
        .as_str()
        .ok_or_else(|| ResultError::Field(key.to_owned()))
}

fn find_personal(value: &Value, path: &str, personal: &[&str]) -> Result<(), ResultError> {
    match value {
        Value::String(text) => {
            let lower = text.to_ascii_lowercase();
            let found = [r"c:\users\", "c:/users/", r"c:\\users\\", "/home/"]
                .into_iter()
                .find(|needle| lower.contains(needle))
                .map(str::to_owned)
                .or_else(|| {
                    personal
                        .iter()
                        .filter(|word| word.len() >= 3)
                        .find(|word| lower.contains(&word.to_ascii_lowercase()))
                        .map(|word| (*word).to_owned())
                });
            match found {
                Some(what) => Err(ResultError::Personal {
                    path: path.to_owned(),
                    what,
                }),
                None => Ok(()),
            }
        }
        Value::Array(items) => items.iter().enumerate().try_for_each(|(index, item)| {
            find_personal(item, &format!("{path}[{index}]"), personal)
        }),
        Value::Object(map) => map
            .iter()
            .try_for_each(|(key, item)| find_personal(item, &format!("{path}.{key}"), personal)),
        _ => Ok(()),
    }
}
