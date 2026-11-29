//! Project automation entry point, invoked as `cargo xtask <command>`.

use anyhow::{Context, bail};
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::time::Duration;
#[cfg(target_os = "linux")]
use xtask::bench::{BenchConfig, run_bench};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        #[cfg(target_os = "linux")]
        Some("bench") => bench(args),
        Some("release-check") => release_check(args),
        Some("ci-gate") => ci_gate(args),
        Some("win-bundle") => win_bundle(args),
        Some("win-kit") => win_kit(args),
        Some("win-package") => win_package(args),
        Some("install-desktop") => install_desktop(args),
        Some("plugin-component") => plugin_component(args),
        Some("updater-keygen") => updater_keygen(args),
        Some("updater-sign") => updater_sign(args),
        Some("updater-manifest") => updater_manifest(args),
        Some(command) => bail!("unknown xtask command: {command}"),
        None => bail!("usage: cargo xtask <command>"),
    }
}

fn private_dir() -> anyhow::Result<PathBuf> {
    Ok(PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask has no parent directory")?
        .join(".private"))
}

/// `cargo xtask updater-keygen --name dev|release`: writes `.private/updater-<name>.key`
/// (mode 0600, never overwritten) and prints only the public key.
fn updater_keygen(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let mut name = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--name" => name = Some(args.next().context("--name needs dev or release")?),
            other => bail!("unknown updater-keygen flag: {other}"),
        }
    }
    let name = name.context("--name dev|release is required")?;
    let dir = private_dir()?;
    let public = xtask::updater::keygen(&dir, &name)?;
    println!(
        "{}: new {name} key, mode 0600. Public key:",
        xtask::updater::key_path(&dir, &name)?.display()
    );
    println!("{}", xtask::updater::rust_array(&public));
    Ok(())
}

/// `cargo xtask updater-sign --key dev|release <manifest>`: writes `<manifest>.sig`.
fn updater_sign(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut name, mut manifest) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--key" => name = Some(args.next().context("--key needs dev or release")?),
            flag if flag.starts_with("--") => bail!("unknown updater-sign flag: {flag}"),
            _ => manifest = Some(PathBuf::from(arg)),
        }
    }
    let name = name.context("--key dev|release is required")?;
    let manifest = manifest.context("missing the manifest path")?;
    let key_file = xtask::updater::key_path(&private_dir()?, &name)?;
    let expected = xtask::updater::embedded_public_key(&name)?;
    let (sig, version) = xtask::updater::sign_manifest(&key_file, &manifest, &expected)?;
    println!("{}: {name} signature for version {version}", sig.display());
    Ok(())
}

/// `cargo xtask updater-manifest --version X.Y.Z --base-url URL --dir DIR --out FILE`: the
/// release's unsigned update manifest from the `duskterm-update-*` assets in `DIR`.
fn updater_manifest(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut version, mut base_url, mut dir, mut out) = (None, None, None, None);
    while let Some(flag) = args.next() {
        let mut value = || args.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--version" => version = Some(value()?),
            "--base-url" => base_url = Some(value()?),
            "--dir" => dir = Some(PathBuf::from(value()?)),
            "--out" => out = Some(PathBuf::from(value()?)),
            _ => bail!("unknown updater-manifest flag: {flag}"),
        }
    }
    let version = version.context("--version is required")?;
    let base_url = base_url.context("--base-url is required")?;
    let dir = dir.context("--dir is required")?;
    let out = out.context("--out is required")?;
    let (bytes, manifest) = xtask::updater::release_manifest(&version, &base_url, &dir)?;
    std::fs::write(&out, bytes).with_context(|| format!("writing {}", out.display()))?;
    println!(
        "{}: update manifest for {} with {} targets (unsigned)",
        out.display(),
        manifest.version,
        manifest.targets.len()
    );
    Ok(())
}

/// `cargo xtask plugin-component <core.wasm> <plugin.wasm>`: turns a plugin built for
/// `wasm32-unknown-unknown` with `wit-bindgen` into the component `DuskTerm` loads.
fn plugin_component(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let input = PathBuf::from(args.next().context("missing the core .wasm path")?);
    let output = PathBuf::from(args.next().context("missing the output path")?);
    let core = std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
    let component = wit_component::ComponentEncoder::default()
        .module(&core)?
        .validate(true)
        .encode()?;
    std::fs::write(&output, &component).with_context(|| format!("writing {}", output.display()))?;
    println!("{} ({} bytes)", output.display(), component.len());
    Ok(())
}

/// `cargo xtask install-desktop [--binary PATH]`: the desktop entry and icons for this user.
fn install_desktop(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask has no parent directory")?
        .to_path_buf();
    let mut binary = repo.join("target/release/duskterm");
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--binary" => binary = PathBuf::from(args.next().context("--binary needs a value")?),
            other => bail!("unknown flag: {other}"),
        }
    }
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .context("neither XDG_DATA_HOME nor HOME is set")?;
    for file in xtask::desktop::install(&repo, &data_home, &binary)? {
        println!("{}", file.display());
    }
    Ok(())
}

/// `cargo xtask win-kit [--build xwin --accept-xwin-license | --exe PATH --variant NAME
/// --target TRIPLE] [--hotpath | --profile-exe PATH] [--system-conpty] [--jobs N] [--out PATH]`:
/// the Windows benchmark kit zip, with the pinned `ConPTY` bundle (`conpty.dll`,
/// `OpenConsole.exe`, license) as the product ships it. `--system-conpty` also writes
/// `<out>-system.zip`, the same kit without the bundle, for comparisons.
/// `cargo xtask win-package [--exe PATH | --build xwin --accept-xwin-license] [--jobs N]
/// [--out PATH]`: `dist/duskterm-windows-x64.zip`, the product build plus the bundle. With no
/// `--exe`, it builds in the xwin image (needs `--accept-xwin-license`). `--exe` takes any
/// Windows executable and does not check that it is the product build (no telemetry).
/// `win-package --stage DIR` only copies the bundle files into `DIR` (the release workflow).
/// `--arch arm64` takes the Windows on Arm binaries of the same package (default `x64`).
/// `cargo xtask win-kit check FILE [--personal WORD,...]`: checks a result file.
fn win_kit(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    use xtask::winkit;
    let repo = std::env::current_dir()?;
    let mut out = PathBuf::from("dist/duskterm-bench-kit-windows.zip");
    let (mut exe, mut profile_exe, mut build) = (None, None, None::<String>);
    let mut variant = None;
    let mut target = winkit::MSVC_TARGET.to_owned();
    let (mut hotpath, mut jobs, mut accept, mut system) = (false, 4_u32, false, false);
    let mut check = None;
    let mut personal = String::new();
    while let Some(flag) = args.next() {
        let mut value = || args.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "check" => check = Some(PathBuf::from(value()?)),
            "--personal" => personal = value()?,
            "--out" => out = PathBuf::from(value()?),
            "--exe" => exe = Some(PathBuf::from(value()?)),
            "--profile-exe" => profile_exe = Some(PathBuf::from(value()?)),
            "--build" => build = Some(value()?),
            "--variant" => variant = Some(value()?),
            "--target" => target = value()?,
            "--jobs" => jobs = value()?.parse().context("invalid --jobs")?,
            "--hotpath" => hotpath = true,
            "--accept-xwin-license" => accept = true,
            "--system-conpty" => system = true,
            _ => bail!("unknown win-kit flag: {flag}"),
        }
    }
    if let Some(file) = check {
        let text = std::fs::read_to_string(&file)?;
        let words: Vec<&str> = personal.split(',').filter(|w| !w.is_empty()).collect();
        winkit::check_result(&text, &words)?;
        println!("{}: valid duskterm-bench/1 result", file.display());
        return Ok(());
    }
    match build.as_deref() {
        Some("xwin") => {
            if hotpath {
                let profiled =
                    winkit::cross_build_xwin(&repo, winkit::PROFILE_FEATURES, jobs, accept)?;
                let kept = profiled.with_file_name("duskterm-hotpath.exe");
                std::fs::rename(&profiled, &kept)?;
                profile_exe = Some(kept);
            }
            exe = Some(winkit::cross_build_xwin(
                &repo,
                winkit::KIT_FEATURES,
                jobs,
                accept,
            )?);
            variant.get_or_insert_with(|| "msvc-xwin".to_owned());
            winkit::MSVC_TARGET.clone_into(&mut target);
        }
        Some(other) => bail!(
            "unknown --build {other}: only xwin builds here (the gnu kit was dropped); \
             use build.ps1 and --exe for a laptop build"
        ),
        None => {}
    }
    let exe = exe.context("pass --build xwin or --exe PATH")?;
    let bundle = winkit::conpty_bundle(&repo)?;
    let mut info = winkit::BuildInfo {
        variant: variant.unwrap_or_else(|| "unknown".to_owned()),
        target,
        profile: "release".to_owned(),
        features: format!("default,{}", winkit::KIT_FEATURES),
        commit: winkit::commit(&repo),
        conpty_bundle: None,
    };
    for (path, bundled) in winkit::kit_plan(&out, system)? {
        let extra = if bundled { bundle.as_slice() } else { &[] };
        info.conpty_bundle = bundled.then(|| winkit::CONPTY_VERSION.to_owned());
        let names = winkit::build_kit(&repo, &exe, profile_exe.as_deref(), &info, extra, &path)?;
        let size = std::fs::metadata(&path)?.len();
        println!("{}: {} files, {size} bytes", path.display(), names.len());
    }
    Ok(())
}

/// `cargo xtask win-package`: the Windows product zip (see [`xtask::winkit::build_package`]).
fn win_package(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    use xtask::winkit;
    let repo = std::env::current_dir()?;
    let mut out = PathBuf::from("dist/duskterm-windows-x64.zip");
    let mut stage = None;
    let mut arch = winkit::ConptyArch::X64;
    let (mut exe, mut build, mut jobs, mut accept) = (None, None::<String>, 4_u32, false);
    while let Some(flag) = args.next() {
        let mut value = || args.next().with_context(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--out" => out = PathBuf::from(value()?),
            "--stage" => stage = Some(PathBuf::from(value()?)),
            "--arch" => arch = winkit::ConptyArch::parse(&value()?)?,
            "--exe" => exe = Some(PathBuf::from(value()?)),
            "--build" => build = Some(value()?),
            "--jobs" => jobs = value()?.parse().context("invalid --jobs")?,
            "--accept-xwin-license" => accept = true,
            _ => bail!("unknown win-package flag: {flag}"),
        }
    }
    if let Some(dir) = stage {
        let names = winkit::stage_bundle(&winkit::conpty_bundle_for(&repo, arch)?, &dir)?;
        println!("{}: {}", dir.display(), names.join(", "));
        return Ok(());
    }
    let exe = match (exe, build.as_deref()) {
        (Some(exe), None) => exe,
        (None, None | Some("xwin")) => winkit::cross_build_xwin(&repo, "", jobs, accept)?,
        _ => bail!("pass either --exe PATH or --build xwin"),
    };
    let bundle = winkit::conpty_bundle_for(&repo, arch)?;
    let names = winkit::build_package(&exe, &bundle, &out)?;
    let size = std::fs::metadata(&out)?.len();
    println!("{}: {} files, {size} bytes", out.display(), names.len());
    Ok(())
}

fn win_bundle(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let mut out = PathBuf::from("dist/duskterm-phase0-windows.zip");
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--out" => out = PathBuf::from(args.next().context("--out needs a value")?),
            _ => bail!("unknown win-bundle flag: {flag}"),
        }
    }
    let names = xtask::bundle::build_bundle(&std::env::current_dir()?, &out)?;
    println!("{}: {} files", out.display(), names.len());
    Ok(())
}

fn ci_gate(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let mut file = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--file" => file = Some(PathBuf::from(args.next().context("--file needs a value")?)),
            _ => bail!("unknown ci-gate flag: {flag}"),
        }
    }
    let file = file.context("--file is required")?;
    let runs: Vec<xtask::release_check::CheckRun> = serde_json::from_slice(&std::fs::read(file)?)?;
    xtask::release_check::ci_green(&runs)?;
    println!("all required CI jobs are green");
    Ok(())
}

fn release_check(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut tag, mut sha) = (None, None);
    let (mut main_ref, mut develop_ref) = ("origin/main".to_owned(), "origin/develop".to_owned());
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--tag" => tag = Some(value),
            "--sha" => sha = Some(value),
            "--main-ref" => main_ref = value,
            "--develop-ref" => develop_ref = value,
            _ => bail!("unknown release-check flag: {flag}"),
        }
    }
    let tag = tag.context("--tag is required")?;
    let sha = sha.context("--sha is required")?;
    xtask::release_check::release_key_is_embedded()?;
    xtask::winkit::check_windows_package(&std::env::current_dir()?)?;
    xtask::release_check::check_release(
        &std::env::current_dir()?,
        &tag,
        &sha,
        &main_ref,
        &develop_ref,
    )?;
    println!("release {tag} at {sha} is valid");
    Ok(())
}

#[cfg(target_os = "linux")]
fn bench(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut target, mut command, mut out) = (None, None, None);
    let (mut runs, mut settle_ms, mut timeout_ms) = (10_usize, 2_000_u64, 30_000_u64);
    let mut allow_few_runs = false;
    while let Some(flag) = args.next() {
        if flag == "--allow-few-runs" {
            allow_few_runs = true;
            continue;
        }
        let value = args
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--target" => target = Some(value),
            "--cmd" => command = Some(value),
            "--out" => out = Some(PathBuf::from(value)),
            "--runs" => runs = value.parse().context("invalid --runs")?,
            "--settle-ms" => settle_ms = value.parse().context("invalid --settle-ms")?,
            "--ready-timeout-ms" => {
                timeout_ms = value.parse().context("invalid --ready-timeout-ms")?;
            }
            _ => bail!("unknown bench flag: {flag}"),
        }
    }
    if runs < 10 && !allow_few_runs {
        bail!("--runs must be at least 10, or pass --allow-few-runs for a non-reportable run");
    }
    let config = BenchConfig {
        target: target.context("--target is required")?,
        command: command.context("--cmd is required")?,
        runs,
        out: out.context("--out is required")?,
        ready_timeout: Duration::from_millis(timeout_ms),
        settle: Duration::from_millis(settle_ms),
    };
    let report = run_bench(&config)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
