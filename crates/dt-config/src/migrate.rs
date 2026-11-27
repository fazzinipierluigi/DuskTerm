//! Schema migrations.

use toml::{Table, Value};

/// Schema version written by this build.
pub const CURRENT_VERSION: u32 = 2;

/// Reads the schema version. A file without one predates versioning.
pub(crate) fn file_version(table: &Table) -> u32 {
    table
        .get("version")
        .and_then(Value::as_integer)
        .and_then(|version| u32::try_from(version).ok())
        .unwrap_or(0)
}

/// Upgrades a raw table to the current schema, one version at a time.
pub(crate) fn migrate(table: &mut Table, from: u32) {
    let mut version = from;
    while version < CURRENT_VERSION {
        // Version 0 to 1 only introduces the version field.
        if version == 1 {
            default_theme_became_dusk_raccoon(table);
        }
        version += 1;
    }
    table.insert(
        "version".to_owned(),
        Value::Integer(i64::from(CURRENT_VERSION)),
    );
}

/// Version 1 to 2: the default UI theme became Dusk Raccoon (owner, 2026-11-26). Version 1
/// saved its default, "Follow the color scheme", in every config, so that value moves to the new
/// default once. Choosing "Follow the color scheme" again is kept by later loads. The value stays
/// Dusk Raccoon after the default moved to Dusk Term (2026-11-27), so a migration never changes.
fn default_theme_became_dusk_raccoon(table: &mut Table) {
    let Some(appearance) = table.get_mut("appearance").and_then(Value::as_table_mut) else {
        return;
    };
    if appearance.get("theme").and_then(Value::as_str) == Some(crate::schema::FOLLOW_SCHEME) {
        appearance.insert("theme".to_owned(), Value::String("Dusk Raccoon".to_owned()));
    }
}
