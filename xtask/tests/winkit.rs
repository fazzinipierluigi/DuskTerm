//! The Windows benchmark kit: zip layout and the result file check.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Read;
use std::sync::LazyLock;
use xtask::winkit::{BuildInfo, ResultError, build_kit, check_result};

/// A `run.ps1 -DryRun` result made in the PowerShell container (see the kit README), with LF
/// line ends: the tests match multi-line snippets, and a Windows checkout may store CRLF.
static SAMPLE: LazyLock<String> = LazyLock::new(|| {
    include_str!("../../bench/windows/dryrun/sample-result.json").replace("\r\n", "\n")
});

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-winkit-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn info() -> BuildInfo {
    BuildInfo {
        variant: "msvc-xwin".to_owned(),
        target: "x86_64-pc-windows-msvc".to_owned(),
        profile: "release".to_owned(),
        features: "default,bench-telemetry".to_owned(),
        commit: "abc1234".to_owned(),
        conpty_bundle: None,
    }
}

#[test]
fn kit_holds_scripts_exe_and_build_info() {
    let dir = temp_dir("zip");
    let exe = dir.join("duskterm.exe");
    std::fs::write(&exe, b"MZfake").unwrap();
    let out = dir.join("kit.zip");
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let names = build_kit(repo, &exe, None, &info(), &[], &out).unwrap();
    assert_eq!(
        names,
        [
            "run.ps1",
            "build.ps1",
            "README.md",
            "duskterm.exe",
            "build-info.json"
        ]
    );
    let mut archive = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
    let mut text = String::new();
    archive
        .by_name("build-info.json")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert!(text.contains("\"variant\": \"msvc-xwin\""));
    assert!(
        !text.contains("conpty_bundle"),
        "the plain kit names no bundle"
    );
}

#[test]
fn kit_refuses_a_non_windows_executable() {
    let dir = temp_dir("elf");
    let exe = dir.join("duskterm");
    std::fs::write(&exe, b"\x7fELF").unwrap();
    let out = dir.join("kit.zip");
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    assert!(build_kit(repo, &exe, None, &info(), &[], &out).is_err());
    assert!(!out.exists());
}

#[test]
fn dry_run_result_matches_the_schema() {
    check_result(&SAMPLE, &[]).unwrap();
}

#[test]
fn result_with_a_profile_path_is_refused() {
    let leaked = SAMPLE.replacen("Fake Adapter", r"C:\\Users\\someone\\kit", 1);
    assert!(matches!(
        check_result(&leaked, &[]),
        Err(ResultError::Personal { .. })
    ));
}

#[test]
fn result_with_a_named_word_is_refused() {
    assert!(matches!(
        check_result(&SAMPLE, &["Fake Adapter"]),
        Err(ResultError::Personal { .. })
    ));
}

#[test]
fn result_needs_the_schema_and_levels() {
    let wrong = SAMPLE.replacen("duskterm-bench/1", "duskterm-bench/0", 1);
    assert!(matches!(
        check_result(&wrong, &[]),
        Err(ResultError::Schema(_))
    ));
    assert!(matches!(
        check_result("{\"schema\":\"duskterm-bench/1\"}", &[]),
        Err(ResultError::Field(_))
    ));
}

#[test]
fn result_records_the_updater_state() {
    let off = "\"updater\": {\n    \"enabled\": false,\n    \"url_set\": false,\n    \"checked\": false\n  }";
    assert!(SAMPLE.contains(off), "the sample has no updater state");
    let missing = SAMPLE.replacen(off, "\"updater_missing\": {}", 1);
    assert_eq!(
        check_result(&missing, &[]),
        Err(ResultError::Field("updater".to_owned()))
    );
    let wrong = SAMPLE.replacen("\"enabled\": false", "\"enabled\": \"no\"", 1);
    assert_eq!(
        check_result(&wrong, &[]),
        Err(ResultError::Field("updater.enabled".to_owned()))
    );
    let impossible = SAMPLE.replacen("\"checked\": false", "\"checked\": true", 1);
    assert_eq!(
        check_result(&impossible, &[]),
        Err(ResultError::Field("updater.checked".to_owned()))
    );
    let on = off.replace("false", "true");
    check_result(&SAMPLE.replacen(off, &on, 1), &[]).unwrap();
}

#[test]
fn result_records_startup_phases_per_launch() {
    assert!(
        SAMPLE.contains("\"kind\": \"cold\""),
        "the sample has no startup runs"
    );
    let wrong_kind = SAMPLE.replacen("\"kind\": \"cold\"", "\"kind\": \"hot\"", 1);
    assert_eq!(
        check_result(&wrong_kind, &[]),
        Err(ResultError::Field("startup.runs[0].kind".to_owned()))
    );
    let text_phase = SAMPLE.replacen("\"main\": ", "\"main\": \"x\", \"was\": ", 1);
    assert_eq!(
        check_result(&text_phase, &[]),
        Err(ResultError::Field("startup.runs[0].phases_ms".to_owned()))
    );
    // A result from a kit without phases (before 2026-11-28) still passes.
    let mut old: serde_json::Value = serde_json::from_str(&SAMPLE).unwrap();
    let startup = old["startup"].as_object_mut().unwrap();
    for key in ["runs", "warm_phases_median_ms", "phases_definition"] {
        startup.remove(key);
    }
    check_result(&old.to_string(), &[]).unwrap();
}

/// Kit and profiling builds never carry the real-key flows' environment hooks.
#[test]
fn kit_builds_leave_test_hooks_out() {
    for features in [xtask::winkit::KIT_FEATURES, xtask::winkit::PROFILE_FEATURES] {
        assert!(!features.contains("test-hooks"), "{features}");
    }
    let script = include_str!("../../bench/windows/build.ps1");
    assert!(!script.contains("test-hooks"));
}

#[test]
fn result_records_the_conpty_in_use() {
    let sample: serde_json::Value = serde_json::from_str(&SAMPLE).unwrap();
    assert_eq!(
        sample["conpty"]["used"], "system",
        "the dry run sample has no conpty or a bundled one"
    );
    let with = |edit: &dyn Fn(&mut serde_json::Value)| {
        let mut value = sample.clone();
        edit(&mut value["conpty"]);
        check_result(&value.to_string(), &[])
    };
    let field = |name: &str| Err(ResultError::Field(format!("conpty.{name}")));
    assert_eq!(with(&|c| c["used"] = "openconsole".into()), field("used"));
    assert_eq!(
        with(&|c| c["requested"] = "maybe".into()),
        field("requested")
    );
    assert_eq!(
        with(&|c| c["dll_present"] = "yes".into()),
        field("dll_present")
    );
    // Bundled needs the DLL in the kit and must not have been forced off.
    assert_eq!(with(&|c| c["used"] = "bundled".into()), field("used"));
    with(&|c| {
        c["used"] = "bundled".into();
        c["dll_present"] = true.into();
        c["dll_version"] = "1.22.0.0".into();
    })
    .unwrap();
    assert_eq!(
        with(&|c| {
            c["used"] = "bundled".into();
            c["dll_present"] = true.into();
            c["requested"] = "system".into();
        }),
        field("used")
    );
    assert_eq!(with(&|c| c["hosts"] = "conhost.exe".into()), field("hosts"));
    with(&|c| c["hosts"] = serde_json::json!(["OpenConsole.exe"])).unwrap();
    with(&|c| c["used"] = serde_json::Value::Null).unwrap();
    // A result from a kit without the field (before 2026-11-28) still passes.
    let mut old = sample.clone();
    old.as_object_mut().unwrap().remove("conpty");
    check_result(&old.to_string(), &[]).unwrap();
}

/// A fake `ConPTY` package with the real entry layout of the `NuGet` package.
fn fake_nupkg(entries: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write as _;
    let mut archive = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        archive
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(bytes).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

#[test]
fn openconsole_kit_adds_the_conpty_files_and_license() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let package = fake_nupkg(&[
        ("runtimes/win-x64/native/conpty.dll", b"MZdll"),
        ("build/native/runtimes/x64/OpenConsole.exe", b"MZexe"),
        ("runtimes/win-x86/native/conpty.dll", b"MZx86"),
    ]);
    let files = xtask::winkit::nupkg_files(&package, repo).unwrap();
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
    );
    assert_eq!(files[0].1, b"MZdll", "the x64 DLL, not the x86 one");
    let license = String::from_utf8(files[2].1.clone()).unwrap();
    assert!(license.contains("MIT License") && license.contains("Microsoft Corporation"));

    let dir = temp_dir("openconsole");
    let exe = dir.join("duskterm.exe");
    std::fs::write(&exe, b"MZfake").unwrap();
    let out = dir.join("kit.zip");
    let mut info = info();
    info.conpty_bundle = Some(xtask::winkit::CONPTY_VERSION.to_owned());
    let names = build_kit(repo, &exe, None, &info, &files, &out).unwrap();
    assert_eq!(
        names,
        [
            "run.ps1",
            "build.ps1",
            "README.md",
            "duskterm.exe",
            "conpty.dll",
            "OpenConsole.exe",
            "LICENSE-ConPTY.txt",
            "build-info.json"
        ]
    );
}

#[test]
fn conpty_package_without_an_entry_or_with_a_wrong_hash_is_refused() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let partial = fake_nupkg(&[("runtimes/win-x64/native/conpty.dll", b"MZdll")]);
    assert!(xtask::winkit::nupkg_files(&partial, repo).is_err());
    let not_pe = fake_nupkg(&[
        ("runtimes/win-x64/native/conpty.dll", b"ELF"),
        ("build/native/runtimes/x64/OpenConsole.exe", b"MZexe"),
    ]);
    assert!(xtask::winkit::nupkg_files(&not_pe, repo).is_err());
    // SHA-256 of "abc".
    xtask::winkit::check_sha256(
        b"abc",
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    )
    .unwrap();
    assert!(xtask::winkit::check_sha256(b"abd", xtask::winkit::CONPTY_SHA256).is_err());
}

#[test]
fn windows_package_holds_the_exe_and_the_conpty_bundle() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let package = fake_nupkg(&[
        ("runtimes/win-x64/native/conpty.dll", b"MZdll"),
        ("build/native/runtimes/x64/OpenConsole.exe", b"MZexe"),
    ]);
    let files = xtask::winkit::nupkg_files(&package, repo).unwrap();
    let dir = temp_dir("package");
    let exe = dir.join("duskterm.exe");
    std::fs::write(&exe, b"MZfake").unwrap();
    let out = dir.join("duskterm-windows-x64.zip");
    let names = xtask::winkit::build_package(&exe, &files, &out).unwrap();
    assert_eq!(
        names,
        [
            "duskterm.exe",
            "conpty.dll",
            "OpenConsole.exe",
            "LICENSE-ConPTY.txt"
        ]
    );
    assert!(
        xtask::winkit::build_package(&exe, &[], &out).is_err(),
        "bundle is required"
    );
    std::fs::write(&exe, b"ELF").unwrap();
    assert!(xtask::winkit::build_package(&exe, &files, &out).is_err());
}

#[test]
fn kit_plan_bundles_by_default_and_adds_the_system_variant_on_request() {
    use std::path::{Path, PathBuf};
    let out = Path::new("dist/duskterm-bench-kit-windows.zip");
    assert_eq!(
        xtask::winkit::kit_plan(out, false).unwrap(),
        [(PathBuf::from("dist/duskterm-bench-kit-windows.zip"), true)]
    );
    assert_eq!(
        xtask::winkit::kit_plan(out, true).unwrap(),
        [
            (PathBuf::from("dist/duskterm-bench-kit-windows.zip"), true),
            (
                PathBuf::from("dist/duskterm-bench-kit-windows-system.zip"),
                false
            )
        ]
    );
}

#[test]
fn conpty_license_check_needs_the_mit_text() {
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    xtask::winkit::check_conpty_license(repo).unwrap();
    let empty = temp_dir("nolicense");
    assert!(xtask::winkit::check_conpty_license(&empty).is_err());
}

#[test]
fn staging_copies_the_bundle_and_needs_all_files() {
    let bundle: Vec<(String, Vec<u8>)> = ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
        .iter()
        .map(|name| ((*name).to_owned(), name.as_bytes().to_vec()))
        .collect();
    let dir = temp_dir("stage");
    let names = xtask::winkit::stage_bundle(&bundle, &dir.join("package")).unwrap();
    assert_eq!(
        names,
        ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
    );
    assert_eq!(
        std::fs::read(dir.join("package/conpty.dll")).unwrap(),
        b"conpty.dll"
    );
    assert!(xtask::winkit::stage_bundle(&bundle[..2], &dir.join("p2")).is_err());
}

#[test]
fn arm64_bundle_takes_the_arm64_binaries() {
    use xtask::winkit::ConptyArch;
    let repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let package = fake_nupkg(&[
        ("runtimes/win-x64/native/conpty.dll", b"MZx64dll"),
        ("build/native/runtimes/x64/OpenConsole.exe", b"MZx64exe"),
        ("runtimes/win-arm64/native/conpty.dll", b"MZarmdll"),
        ("build/native/runtimes/arm64/OpenConsole.exe", b"MZarmexe"),
    ]);
    let files = xtask::winkit::nupkg_files_for(&package, repo, ConptyArch::Arm64).unwrap();
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"]
    );
    assert_eq!(files[0].1, b"MZarmdll");
    assert_eq!(files[1].1, b"MZarmexe");
    let x64 = xtask::winkit::nupkg_files(&package, repo).unwrap();
    assert_eq!(x64[0].1, b"MZx64dll", "the default stays x64");
    let only_x64 = fake_nupkg(&[
        ("runtimes/win-x64/native/conpty.dll", b"MZdll"),
        ("build/native/runtimes/x64/OpenConsole.exe", b"MZexe"),
    ]);
    assert!(xtask::winkit::nupkg_files_for(&only_x64, repo, ConptyArch::Arm64).is_err());
    assert_eq!(ConptyArch::parse("arm64").unwrap(), ConptyArch::Arm64);
    assert_eq!(ConptyArch::parse("x64").unwrap(), ConptyArch::X64);
    assert!(ConptyArch::parse("x86").is_err());
}
