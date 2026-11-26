//! Git objects: their ids, commits, trees and the walk from a commit to one file.

use crate::GitError;
use sha1::{Digest, Sha1};
use std::collections::HashMap;

pub(crate) type Id = [u8; 20];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Commit,
    Tree,
    Blob,
    Tag,
}

impl Kind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Commit => "commit",
            Kind::Tree => "tree",
            Kind::Blob => "blob",
            Kind::Tag => "tag",
        }
    }
}

/// The id git gives an object: SHA-1 of `"<type> <len>\0"` and the body.
pub(crate) fn object_id(kind: Kind, body: &[u8]) -> Id {
    let mut hasher = Sha1::new();
    hasher.update(kind.name().as_bytes());
    hasher.update(b" ");
    hasher.update(body.len().to_string().as_bytes());
    hasher.update([0]);
    hasher.update(body);
    hasher.finalize().into()
}

pub(crate) fn parse_hex_id(hex: &[u8]) -> Option<Id> {
    if hex.len() != 40 {
        return None;
    }
    let mut id = [0; 20];
    let (pairs, _) = hex.as_chunks::<2>();
    for (byte, [high, low]) in id.iter_mut().zip(pairs) {
        let high = char::from(*high).to_digit(16)?;
        let low = char::from(*low).to_digit(16)?;
        *byte = u8::try_from(high * 16 + low).ok()?;
    }
    Some(id)
}

pub(crate) fn hex(id: &Id) -> String {
    use std::fmt::Write;
    id.iter().fold(String::with_capacity(40), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

/// The objects of one fetch, keyed by the id computed from their content.
pub(crate) struct Store {
    pub(crate) objects: HashMap<Id, (Kind, Vec<u8>)>,
}

impl Store {
    /// The object named `id`, of kind `kind`, with its id checked again against its content.
    pub(crate) fn get(&self, id: &Id, kind: Kind) -> Result<&[u8], GitError> {
        let (found, body) = self.objects.get(id).ok_or(GitError::IdMismatch)?;
        if object_id(*found, body) != *id {
            return Err(GitError::IdMismatch);
        }
        if *found != kind {
            return Err(GitError::Corrupt(format!(
                "{} is a {}, not a {}",
                hex(id),
                found.name(),
                kind.name()
            )));
        }
        Ok(body)
    }

    /// Follows annotated tags from `id` to a commit.
    pub(crate) fn peel_to_commit(&self, id: Id) -> Result<Id, GitError> {
        let mut current = id;
        for _ in 0..8 {
            let (kind, _) = self.objects.get(&current).ok_or(GitError::IdMismatch)?;
            match kind {
                Kind::Commit => {
                    self.get(&current, Kind::Commit)?;
                    return Ok(current);
                }
                Kind::Tag => current = header_id(self.get(&current, Kind::Tag)?, b"object ")?,
                other => {
                    return Err(GitError::Corrupt(format!(
                        "the ref names a {}, not a commit",
                        other.name()
                    )));
                }
            }
        }
        Err(GitError::Corrupt("too many nested tags".into()))
    }

    /// Reads the regular file at `path` in `commit`'s tree.
    pub(crate) fn file(&self, commit: &Id, path: &str) -> Result<Vec<u8>, GitError> {
        let missing = || GitError::MissingFile(path.to_owned());
        let segments = split_path(path).ok_or_else(missing)?;
        let mut tree = header_id(self.get(commit, Kind::Commit)?, b"tree ")?;
        let last = segments.len().saturating_sub(1);
        for (index, segment) in segments.iter().enumerate() {
            let entries = self.get(&tree, Kind::Tree)?;
            let (mode, id) = find_entry(entries, segment.as_bytes())?.ok_or_else(missing)?;
            if index < last {
                if mode != b"40000" {
                    return Err(missing());
                }
                tree = id;
            } else {
                // Regular files only: no directories, symlinks (120000) or submodules (160000).
                if !matches!(mode, b"100644" | b"100755" | b"100664") {
                    return Err(missing());
                }
                return Ok(self.get(&id, Kind::Blob)?.to_vec());
            }
        }
        Err(missing())
    }
}

/// `/`-separated segments, refusing absolute paths, empty segments, `.`, `..`, backslashes
/// and NUL.
fn split_path(path: &str) -> Option<Vec<&str>> {
    if path.is_empty() || path.contains(['\\', '\0']) {
        return None;
    }
    let segments: Vec<&str> = path.split('/').collect();
    segments
        .iter()
        .all(|segment| !matches!(*segment, "" | "." | ".."))
        .then_some(segments)
}

/// The id after `field` (`tree ` or `object `) in the header lines of a commit or tag.
fn header_id(body: &[u8], field: &[u8]) -> Result<Id, GitError> {
    body.split(|byte| *byte == b'\n')
        .take_while(|line| !line.is_empty())
        .find_map(|line| line.strip_prefix(field))
        .and_then(parse_hex_id)
        .ok_or_else(|| GitError::Corrupt("an object without its header".into()))
}

/// Looks `name` up in a tree's entries (`<mode> <name>\0<20-byte id>` each).
fn find_entry<'a>(mut entries: &'a [u8], name: &[u8]) -> Result<Option<(&'a [u8], Id)>, GitError> {
    let bad = || GitError::Corrupt("a malformed tree".into());
    while !entries.is_empty() {
        let space = entries
            .iter()
            .position(|byte| *byte == b' ')
            .ok_or_else(bad)?;
        let (mode, rest) = entries.split_at(space);
        let rest = rest.get(1..).ok_or_else(bad)?;
        let nul = rest.iter().position(|byte| *byte == 0).ok_or_else(bad)?;
        let (entry_name, rest) = rest.split_at(nul);
        let id_bytes = rest.get(1..21).ok_or_else(bad)?;
        if entry_name.is_empty() || entry_name.contains(&b'/') || mode.is_empty() {
            return Err(bad());
        }
        if entry_name == name {
            let mut id = [0; 20];
            id.copy_from_slice(id_bytes);
            return Ok(Some((mode, id)));
        }
        entries = rest.get(21..).ok_or_else(bad)?;
    }
    Ok(None)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    fn store(objects: &[(Kind, Vec<u8>)]) -> Store {
        Store {
            objects: objects
                .iter()
                .map(|(kind, body)| (object_id(*kind, body), (*kind, body.clone())))
                .collect(),
        }
    }

    fn tree(entries: &[(&str, &str, Id)]) -> Vec<u8> {
        let mut out = Vec::new();
        for (mode, name, id) in entries {
            out.extend_from_slice(format!("{mode} {name}\0").as_bytes());
            out.extend_from_slice(id);
        }
        out
    }

    fn commit(tree: Id) -> Vec<u8> {
        format!("tree {}\nauthor a <a> 0 +0000\n\nmessage\n", hex(&tree)).into_bytes()
    }

    #[test]
    fn known_ids() {
        // `git hash-object` of an empty blob and an empty tree.
        assert_eq!(
            hex(&object_id(Kind::Blob, b"")),
            "e69de29bb2d1d6434b8b29ae775ad8c2e48c5391"
        );
        assert_eq!(
            hex(&object_id(Kind::Tree, b"")),
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
        );
        assert_eq!(parse_hex_id(b"zz"), None);
        assert_eq!(parse_hex_id(&[b'g'; 40]), None);
    }

    #[test]
    fn walks_and_refuses_links_and_escapes() {
        let blob = b"data".to_vec();
        let blob_id = object_id(Kind::Blob, &blob);
        let sub = tree(&[("100644", "file", blob_id)]);
        let sub_id = object_id(Kind::Tree, &sub);
        let root = tree(&[
            ("40000", "dir", sub_id),
            ("100755", "run", blob_id),
            ("120000", "link", blob_id),
            ("160000", "module", blob_id),
            ("40000", "linkdir", blob_id),
        ]);
        let root_id = object_id(Kind::Tree, &root);
        let commit_body = commit(root_id);
        let commit_id = object_id(Kind::Commit, &commit_body);
        let store = store(&[
            (Kind::Blob, blob.clone()),
            (Kind::Tree, sub),
            (Kind::Tree, root),
            (Kind::Commit, commit_body),
        ]);
        assert_eq!(store.file(&commit_id, "dir/file").unwrap(), blob);
        assert_eq!(store.file(&commit_id, "run").unwrap(), blob);
        for path in [
            "link",
            "module",
            "dir",
            "dir/",
            "/dir/file",
            "../run",
            "dir/./file",
            "a\\b",
        ] {
            assert!(store.file(&commit_id, path).is_err(), "{path:?}");
        }
        // A tree entry naming a blob as a directory is not walked as a tree.
        assert!(store.file(&commit_id, "linkdir/x").is_err());
    }

    #[test]
    fn refuses_object_whose_content_differs_from_its_id() {
        let blob = b"data".to_vec();
        let blob_id = object_id(Kind::Blob, &blob);
        let root = tree(&[("100644", "file", blob_id)]);
        let root_id = object_id(Kind::Tree, &root);
        let commit_body = commit(root_id);
        let commit_id = object_id(Kind::Commit, &commit_body);
        let mut objects = store(&[(Kind::Tree, root), (Kind::Commit, commit_body)]);
        // The blob stored under its id holds other bytes.
        objects
            .objects
            .insert(blob_id, (Kind::Blob, b"evil".to_vec()));
        assert_eq!(objects.file(&commit_id, "file"), Err(GitError::IdMismatch));
        objects.objects.remove(&blob_id);
        assert_eq!(objects.file(&commit_id, "file"), Err(GitError::IdMismatch));
    }

    #[test]
    fn malformed_trees_are_refused() {
        let id = [7; 20];
        let mut slash = tree(&[("100644", "a/b", id)]);
        let store_slash = store(&[(Kind::Tree, slash.clone())]);
        let slash_id = object_id(Kind::Tree, &slash);
        let commit_body = commit(slash_id);
        let commit_id = object_id(Kind::Commit, &commit_body);
        let mut objects = store_slash.objects;
        objects.insert(commit_id, (Kind::Commit, commit_body));
        let s = Store { objects };
        assert!(matches!(s.file(&commit_id, "a"), Err(GitError::Corrupt(_))));
        // Every truncation of a tree is refused or misses, never panics.
        slash.truncate(slash.len() - 1);
        for cut in 0..slash.len() {
            let _ = find_entry(&slash[..cut], b"zzz");
        }
    }
}
