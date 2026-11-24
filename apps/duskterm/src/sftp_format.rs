//! Text of the SFTP panel rows, as Tabby shows them.

use dt_mod_sftp::RemoteEntry;

/// Human size: `512 B`, `1.2 kB`, `3.4 MB`, decimal units as Tabby's `filesize` pipe.
#[must_use]
pub(crate) fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["kB", "MB", "GB", "TB", "PB"];
    if bytes < 1000 {
        return format!("{bytes} B");
    }
    #[allow(clippy::cast_precision_loss, reason = "display only")]
    let mut value = bytes as f64 / 1000.0;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    format!("{value:.1} {}", UNITS[unit])
}

/// Tabby's mode column: `SGdrwxrwxrwx`, with spaces and dashes for unset bits.
#[must_use]
pub(crate) fn mode(entry: &RemoteEntry) -> String {
    let Some(mode) = entry.mode else {
        return "   ---------".to_owned();
    };
    let bit = |mask: u32, on: char, off: char| if mode & mask != 0 { on } else { off };
    let mut text = String::with_capacity(12);
    text.push(bit(0o4000, 'S', ' '));
    text.push(bit(0o2000, 'G', ' '));
    text.push(if entry.is_dir {
        'd'
    } else if entry.is_symlink {
        'l'
    } else {
        '-'
    });
    for shift in [6, 3, 0] {
        text.push(bit(0o4 << shift, 'r', '-'));
        text.push(bit(0o2 << shift, 'w', '-'));
        text.push(bit(0o1 << shift, 'x', '-'));
    }
    text
}

/// `YYYY-MM-DD HH:MM`, in UTC.
#[must_use]
pub(crate) fn date(seconds: Option<u64>) -> String {
    let Some(seconds) = seconds else {
        return String::new();
    };
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let rest = seconds % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60
    )
}

/// The parent of an absolute remote path. The root is its own parent.
#[must_use]
pub(crate) fn parent(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) | None => "/".to_owned(),
        Some(index) => trimmed[..index].to_owned(),
    }
}

/// Joins a directory and a name.
#[must_use]
pub(crate) fn join(dir: &str, name: &str) -> String {
    format!("{}/{name}", dir.trim_end_matches('/'))
}

/// Breadcrumb segments: each label with the path it opens.
#[must_use]
pub(crate) fn breadcrumb(path: &str) -> Vec<(String, String)> {
    let mut current = String::new();
    path.split('/')
        .filter(|part| !part.is_empty())
        .map(|part| {
            current.push('/');
            current.push_str(part);
            (part.to_owned(), current.clone())
        })
        .collect()
}

/// Directories first, then by name, as Tabby lists them.
pub(crate) fn sort(entries: &mut [RemoteEntry]) {
    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, is_dir: bool, mode: Option<u32>) -> RemoteEntry {
        RemoteEntry {
            name: name.to_owned(),
            is_dir,
            is_symlink: false,
            size: 0,
            modified: None,
            mode,
        }
    }

    #[test]
    fn sizes_use_decimal_units() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(999), "999 B");
        assert_eq!(size(1_200), "1.2 kB");
        assert_eq!(size(3_400_000), "3.4 MB");
    }

    #[test]
    fn modes_follow_tabby() {
        assert_eq!(mode(&entry("d", true, Some(0o040_755))), "  drwxr-xr-x");
        assert_eq!(mode(&entry("f", false, Some(0o104_644))), "S -rw-r--r--");
        assert_eq!(mode(&entry("f", false, None)), "   ---------");
    }

    #[test]
    fn dates_are_utc() {
        assert_eq!(date(Some(1_700_000_000)), "2023-11-14 22:13");
        assert_eq!(date(Some(0)), "1970-01-01 00:00");
        assert_eq!(date(None), "");
    }

    #[test]
    fn paths() {
        assert_eq!(parent("/a/b/"), "/a");
        assert_eq!(parent("/a"), "/");
        assert_eq!(parent("/"), "/");
        assert_eq!(join("/", "x"), "/x");
        assert_eq!(join("/a/", "x"), "/a/x");
        assert_eq!(
            breadcrumb("/srv/app"),
            [
                ("srv".to_owned(), "/srv".to_owned()),
                ("app".to_owned(), "/srv/app".to_owned())
            ]
        );
    }

    #[test]
    fn directories_come_first() {
        let mut entries = vec![
            entry("b", false, None),
            entry("z", true, None),
            entry("a", false, None),
        ];
        sort(&mut entries);
        let names: Vec<&str> = entries.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, ["z", "a", "b"]);
    }
}
