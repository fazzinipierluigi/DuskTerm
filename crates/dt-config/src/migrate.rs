//! Schema migrations.

use toml::{Table, Value};

/// Schema version written by this build.
pub const CURRENT_VERSION: u32 = 1;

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
        version += 1;
    }
    table.insert(
        "version".to_owned(),
        Value::Integer(i64::from(CURRENT_VERSION)),
    );
}
