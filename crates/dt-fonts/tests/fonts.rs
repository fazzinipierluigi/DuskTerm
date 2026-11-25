//! Nerd Fonts catalog and zip extraction.
#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use dt_fonts::{FontError, NerdFamily, family_name, keep_mono_ttf, nerd_font_assets_to_families};
use std::io::Write;

const REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Regular.ttf");

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buffer = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(&mut buffer);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, data) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
    buffer.into_inner()
}

#[test]
fn release_assets_become_families() {
    let json = r#"{"tag_name":"v3.4.0","assets":[
        {"name":"JetBrainsMono.zip"},{"name":"JetBrainsMono.tar.xz"},
        {"name":"FontPatcher.zip"},{"name":"0xProto.zip"},{"name":"../evil.zip"},
        {"name":"CascadiaCode.zip"}]}"#;
    let names: Vec<String> = nerd_font_assets_to_families(json)
        .unwrap()
        .into_iter()
        .map(|family| family.asset)
        .collect();
    assert_eq!(names, ["0xProto", "CascadiaCode", "JetBrainsMono"]);
}

#[test]
fn family_url_is_the_latest_release_download() {
    let family = NerdFamily {
        asset: "Hack".to_owned(),
    };
    assert_eq!(
        family.url(),
        "https://github.com/ryanoasis/nerd-fonts/releases/latest/download/Hack.zip"
    );
}

#[test]
fn keeps_only_mono_ttf_from_zip() {
    let zip = zip_of(&[
        ("JetBrainsMonoNerdFontMono-Regular.ttf", REGULAR),
        ("JetBrainsMonoNerdFont-Regular.ttf", REGULAR),
        ("JetBrainsMonoNerdFontPropo-Regular.ttf", REGULAR),
        ("nested/../../JetBrainsMonoNerdFontMono-Bold.ttf", REGULAR),
        ("README.md", b"readme"),
    ]);
    let names: Vec<String> = keep_mono_ttf(&zip)
        .unwrap()
        .into_iter()
        .map(|font| font.name)
        .collect();
    assert_eq!(
        names,
        [
            "JetBrainsMonoNerdFontMono-Bold.ttf",
            "JetBrainsMonoNerdFontMono-Regular.ttf"
        ]
    );
}

#[test]
fn rejects_non_font_files() {
    let zip = zip_of(&[("FakeNerdFontMono-Regular.ttf", b"not a font at all")]);
    assert!(matches!(keep_mono_ttf(&zip), Err(FontError::NoFonts)));
    assert!(matches!(
        keep_mono_ttf(b"not a zip"),
        Err(FontError::Zip(_))
    ));
}

#[test]
fn reads_the_family_name_from_the_font() {
    let name = family_name(REGULAR).unwrap();
    assert!(name.starts_with("JetBrainsMono"), "{name}");
}

#[test]
fn install_lists_and_removes_a_family() {
    let dir = std::env::temp_dir().join(format!("dt-fonts-{}", std::process::id()));
    let family = NerdFamily {
        asset: "Hack".to_owned(),
    };
    let target = dt_fonts::family_dir(&dir, &family);
    let fonts = keep_mono_ttf(&zip_of(&[("HackNerdFontMono-Regular.ttf", REGULAR)])).unwrap();
    let family = dt_fonts::install(&target, &fonts).unwrap();
    assert!(family.starts_with("JetBrainsMono"), "{family}");
    let installed = dt_fonts::installed(&dir);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].asset, "Hack");
    assert_eq!(installed[0].family, family);
    assert_eq!(
        installed[0].files,
        [target.join("HackNerdFontMono-Regular.ttf")]
    );
    dt_fonts::remove(&dir, "Hack").unwrap();
    assert!(dt_fonts::installed(&dir).is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn catalog_cache_expires() {
    let dir = std::env::temp_dir().join(format!("dt-fonts-cat-{}", std::process::id()));
    dt_fonts::store_catalog(&dir, "{}").unwrap();
    let day = std::time::Duration::from_hours(24);
    assert_eq!(dt_fonts::cached_catalog(&dir, day).as_deref(), Some("{}"));
    assert_eq!(
        dt_fonts::cached_catalog(&dir, std::time::Duration::ZERO),
        None
    );
    std::fs::remove_dir_all(&dir).unwrap();
}
