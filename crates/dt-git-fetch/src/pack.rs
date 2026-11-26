//! Pack files: the header, each object's zlib stream and the delta objects, all in memory.
//!
//! Everything here reads untrusted bytes: every length and offset is checked, the inflated
//! total and every delta result are capped by the caller's limit, and a delta is resolved
//! only from a base that is itself resolved, so chains that loop or point at themselves are
//! never resolved and the pack is refused.

use crate::GitError;
use crate::objects::{Id, Kind, Store, object_id};
use flate2::{Decompress, FlushDecompress, Status};
use sha1::{Digest, Sha1};
use std::collections::HashMap;

/// git's own maximum `pack.depth` is 4095.
const MAX_DEPTH: u32 = 4095;

/// The most entries reserved up front; the vectors grow past it as real entries arrive.
const MAX_RESERVE: usize = 4096;

/// Entries to reserve for a pack announcing `count` objects in `data_len` bytes. The count is
/// untrusted, and every entry takes at least a header byte and a short zlib stream, so a count
/// the data cannot hold reserves no more than the data could.
fn reserve_for(count: usize, data_len: usize) -> usize {
    count.min(data_len / 8).min(MAX_RESERVE)
}

/// What one pack entry holds before deltas are applied.
enum Entry {
    Whole(Kind, Vec<u8>),
    /// A delta against the entry at this index.
    Offset(usize, Vec<u8>),
    /// A delta against the object with this id.
    Reference(Id, Vec<u8>),
}

pub(crate) struct Parsed {
    pub(crate) store: Store,
    pub(crate) ofs_deltas: usize,
    pub(crate) ref_deltas: usize,
}

fn corrupt(what: &str) -> GitError {
    GitError::Corrupt(what.to_owned())
}

/// Parses a whole pack and resolves its deltas. The inflated entries and the rebuilt delta
/// results together take at most `limit` bytes.
pub(crate) fn parse(pack: &[u8], limit: u64) -> Result<Parsed, GitError> {
    let body_len = pack
        .len()
        .checked_sub(20)
        .filter(|len| *len >= 12)
        .ok_or_else(|| corrupt("the pack is too short"))?;
    let (body, trailer) = pack.split_at(body_len);
    let digest: [u8; 20] = Sha1::digest(body).into();
    if digest != trailer {
        return Err(corrupt("the pack checksum does not match"));
    }
    let (header, mut rest) = body.split_at(12);
    if header.get(..4) != Some(b"PACK") {
        return Err(corrupt("not a pack"));
    }
    let word = |at: usize| {
        header
            .get(at..at + 4)
            .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
            .map_or(0, u32::from_be_bytes)
    };
    if !matches!(word(4), 2 | 3) {
        return Err(corrupt("unsupported pack version"));
    }
    let count = usize::try_from(word(8)).map_err(|_| corrupt("too many objects"))?;

    // Each entry takes at least two bytes, so a count larger than that is refused early.
    if count > rest.len() / 2 + 1 {
        return Err(corrupt("the pack holds fewer objects than it announces"));
    }
    let mut offsets = Vec::with_capacity(reserve_for(count, rest.len()));
    let mut entries = Vec::with_capacity(reserve_for(count, rest.len()));
    let mut budget = limit;
    let mut inflater = Decompress::new(true);
    let (mut ofs_deltas, mut ref_deltas) = (0, 0);
    for _ in 0..count {
        let offset = body_len - rest.len();
        let (kind, size, after) = entry_header(rest)?;
        rest = after;
        let base = match kind {
            1..=4 => None,
            6 => {
                let (distance, after) = offset_distance(rest)?;
                rest = after;
                let base_offset = offset
                    .checked_sub(distance)
                    .filter(|_| distance > 0)
                    .ok_or_else(|| corrupt("a delta base before the pack"))?;
                let index = offsets
                    .binary_search(&base_offset)
                    .map_err(|_| corrupt("a delta base that is not an object"))?;
                ofs_deltas += 1;
                Some(Ok(index))
            }
            7 => {
                let (id, after) = rest
                    .split_at_checked(20)
                    .ok_or_else(|| corrupt("the pack ended early"))?;
                rest = after;
                let mut base = [0; 20];
                base.copy_from_slice(id);
                ref_deltas += 1;
                Some(Err(base))
            }
            _ => return Err(corrupt("an unknown object type")),
        };
        if size > budget {
            return Err(GitError::TooLarge);
        }
        budget -= size;
        let size = usize::try_from(size).map_err(|_| GitError::TooLarge)?;
        let (data, used) = inflate(&mut inflater, rest, size)?;
        rest = rest
            .get(used..)
            .ok_or_else(|| corrupt("the pack ended early"))?;
        offsets.push(offset);
        entries.push(match (kind, base) {
            (_, Some(Ok(index))) => Entry::Offset(index, data),
            (_, Some(Err(id))) => Entry::Reference(id, data),
            (1, None) => Entry::Whole(Kind::Commit, data),
            (2, None) => Entry::Whole(Kind::Tree, data),
            (3, None) => Entry::Whole(Kind::Blob, data),
            _ => Entry::Whole(Kind::Tag, data),
        });
    }
    if !rest.is_empty() {
        return Err(corrupt("data after the last object"));
    }
    // Delta results draw on what the inflated entries left, so all of it stays within `limit`.
    let store = resolve(entries, budget)?;
    Ok(Parsed {
        store,
        ofs_deltas,
        ref_deltas,
    })
}

/// An entry's type and inflated size, and the bytes after them.
fn entry_header(data: &[u8]) -> Result<(u8, u64, &[u8]), GitError> {
    let (first, mut rest) = data
        .split_first()
        .ok_or_else(|| corrupt("the pack ended early"))?;
    let kind = (first >> 4) & 7;
    let mut size = u64::from(first & 0x0f);
    let mut shift = 4;
    let mut byte = *first;
    while byte & 0x80 != 0 {
        let (next, after) = rest
            .split_first()
            .ok_or_else(|| corrupt("the pack ended early"))?;
        rest = after;
        byte = *next;
        if shift > 57 {
            return Err(corrupt("an object size is too large"));
        }
        size |= u64::from(byte & 0x7f) << shift;
        shift += 7;
    }
    Ok((kind, size, rest))
}

/// The `OFS_DELTA` distance back to the base entry.
fn offset_distance(data: &[u8]) -> Result<(usize, &[u8]), GitError> {
    let early = || corrupt("the pack ended early");
    let (first, mut rest) = data.split_first().ok_or_else(early)?;
    let mut distance = usize::from(first & 0x7f);
    let mut byte = *first;
    while byte & 0x80 != 0 {
        let (next, after) = rest.split_first().ok_or_else(early)?;
        rest = after;
        byte = *next;
        distance = distance
            .checked_add(1)
            .and_then(|value| value.checked_mul(128))
            .map(|value| value | usize::from(byte & 0x7f))
            .ok_or_else(|| corrupt("a delta offset is too large"))?;
    }
    Ok((distance, rest))
}

/// Inflates one zlib stream that must hold exactly `size` bytes; returns them and the
/// compressed length.
fn inflate(
    inflater: &mut Decompress,
    input: &[u8],
    size: usize,
) -> Result<(Vec<u8>, usize), GitError> {
    inflater.reset(true);
    // One spare byte, so a stream longer than announced shows up instead of stopping short.
    let mut out = Vec::with_capacity(size.saturating_add(1));
    loop {
        let used = usize::try_from(inflater.total_in()).map_err(|_| corrupt("bad stream"))?;
        let produced = out.len();
        let remaining = input.get(used..).ok_or_else(|| corrupt("bad stream"))?;
        let status = inflater
            .decompress_vec(remaining, &mut out, FlushDecompress::None)
            .map_err(|_| corrupt("an object's data does not inflate"))?;
        if out.len() > size {
            return Err(corrupt("an object is larger than its header says"));
        }
        let now_used = usize::try_from(inflater.total_in()).map_err(|_| corrupt("bad stream"))?;
        match status {
            Status::StreamEnd => {
                if out.len() != size {
                    return Err(corrupt("an object is smaller than its header says"));
                }
                return Ok((out, now_used));
            }
            Status::Ok | Status::BufError => {
                if now_used == used && out.len() == produced {
                    return Err(corrupt("the pack ended inside an object"));
                }
                if out.len() == out.capacity() {
                    out.reserve(1);
                }
            }
        }
    }
}

/// Applies every delta to its base and keys the results by their computed ids.
/// `budget` is what the inflated entries left of the caller's limit.
fn resolve(entries: Vec<Entry>, mut budget: u64) -> Result<Store, GitError> {
    let total = entries.len();
    let mut resolved: Vec<Option<(Kind, Vec<u8>, u32)>> = Vec::with_capacity(total);
    let mut deltas: Vec<Option<Vec<u8>>> = Vec::with_capacity(total);
    let mut by_offset: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut by_id: HashMap<Id, Vec<usize>> = HashMap::new();
    let mut queue = Vec::new();
    for (index, entry) in entries.into_iter().enumerate() {
        match entry {
            Entry::Whole(kind, data) => {
                resolved.push(Some((kind, data, 0)));
                deltas.push(None);
                queue.push(index);
            }
            Entry::Offset(base, data) => {
                resolved.push(None);
                deltas.push(Some(data));
                by_offset.entry(base).or_default().push(index);
            }
            Entry::Reference(base, data) => {
                resolved.push(None);
                deltas.push(Some(data));
                by_id.entry(base).or_default().push(index);
            }
        }
    }
    let mut ids: Vec<Option<Id>> = vec![None; total];
    while let Some(index) = queue.pop() {
        let Some((kind, data, depth)) = resolved.get(index).and_then(Option::as_ref) else {
            continue;
        };
        let (kind, depth) = (*kind, *depth);
        let id = object_id(kind, data);
        if let Some(slot) = ids.get_mut(index) {
            *slot = Some(id);
        }
        let mut children = by_offset.remove(&index).unwrap_or_default();
        children.extend(by_id.remove(&id).unwrap_or_default());
        for child in children {
            if resolved.get(child).is_none_or(Option::is_some) {
                continue;
            }
            if depth >= MAX_DEPTH {
                return Err(corrupt("a delta chain is too deep"));
            }
            let delta = deltas
                .get_mut(child)
                .and_then(Option::take)
                .ok_or_else(|| corrupt("a delta used twice"))?;
            let base = resolved
                .get(index)
                .and_then(Option::as_ref)
                .map(|(_, data, _)| data.as_slice())
                .ok_or_else(|| corrupt("a missing delta base"))?;
            let result = apply_delta(base, &delta, budget)?;
            budget -= result.len() as u64;
            if let Some(slot) = resolved.get_mut(child) {
                *slot = Some((kind, result, depth + 1));
            }
            queue.push(child);
        }
    }
    if resolved.iter().any(Option::is_none) {
        return Err(corrupt("a delta whose base is not in the pack"));
    }
    let mut objects = HashMap::with_capacity(total);
    for (slot, id) in resolved.into_iter().zip(ids) {
        if let (Some((kind, data, _)), Some(id)) = (slot, id) {
            objects.insert(id, (kind, data));
        }
    }
    Ok(Store { objects })
}

/// A delta's size fields: little-endian groups of 7 bits.
fn delta_size(data: &[u8], at: &mut usize) -> Result<u64, GitError> {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = *data.get(*at).ok_or_else(|| corrupt("a truncated delta"))?;
        *at += 1;
        if shift > 63 {
            return Err(corrupt("a delta size is too large"));
        }
        value |= u64::from(byte & 0x7f).checked_shl(shift).unwrap_or(0);
        shift += 7;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
}

/// Rebuilds an object from its base and a delta; the result may take at most `budget` bytes.
fn apply_delta(base: &[u8], delta: &[u8], budget: u64) -> Result<Vec<u8>, GitError> {
    let mut at = 0;
    if delta_size(delta, &mut at)? != base.len() as u64 {
        return Err(corrupt("a delta for a base of another size"));
    }
    let size = delta_size(delta, &mut at)?;
    if size > budget {
        return Err(GitError::TooLarge);
    }
    let size = usize::try_from(size).map_err(|_| GitError::TooLarge)?;
    let mut out = Vec::with_capacity(size);
    while let Some(command) = delta.get(at).copied() {
        at += 1;
        let piece = if command & 0x80 != 0 {
            let mut fields = [0u8; 7];
            for (bit, field) in fields.iter_mut().enumerate() {
                if command & (1 << bit) != 0 {
                    *field = *delta.get(at).ok_or_else(|| corrupt("a truncated delta"))?;
                    at += 1;
                }
            }
            let [o0, o1, o2, o3, s0, s1, s2] = fields;
            let offset = u32::from_le_bytes([o0, o1, o2, o3]) as usize;
            let length = match u32::from_le_bytes([s0, s1, s2, 0]) as usize {
                0 => 0x10000,
                length => length,
            };
            offset
                .checked_add(length)
                .and_then(|end| base.get(offset..end))
                .ok_or_else(|| corrupt("a delta copies outside its base"))?
        } else if command != 0 {
            let length = usize::from(command);
            let piece = at
                .checked_add(length)
                .and_then(|end| delta.get(at..end))
                .ok_or_else(|| corrupt("a truncated delta"))?;
            at += length;
            piece
        } else {
            return Err(corrupt("a reserved delta instruction"));
        };
        if out.len().saturating_add(piece.len()) > size {
            return Err(corrupt("a delta result larger than announced"));
        }
        out.extend_from_slice(piece);
    }
    if out.len() != size {
        return Err(corrupt("a delta result smaller than announced"));
    }
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::cast_possible_truncation)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::ZlibEncoder;
    use std::io::Write;

    enum Raw<'a> {
        Whole(u8, &'a [u8]),
        Offset(usize, &'a [u8]),
        Reference(Id, &'a [u8]),
        /// A header announcing `size` bytes over a stream holding `data`.
        Lying(u64, &'a [u8]),
    }

    fn zlib(data: &[u8]) -> Vec<u8> {
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(data).unwrap();
        encoder.finish().unwrap()
    }

    fn header(kind: u8, size: u64) -> Vec<u8> {
        let mut out = Vec::new();
        let mut byte = (kind << 4) | (size & 0x0f) as u8;
        let mut size = size >> 4;
        while size != 0 {
            out.push(byte | 0x80);
            byte = (size & 0x7f) as u8;
            size >>= 7;
        }
        out.push(byte);
        out
    }

    /// Builds a pack; `Offset` names the earlier entry by index.
    fn pack(raw: &[Raw]) -> Vec<u8> {
        let mut out = b"PACK\0\0\0\x02".to_vec();
        out.extend_from_slice(&u32::try_from(raw.len()).unwrap().to_be_bytes());
        let mut starts = Vec::new();
        for entry in raw {
            let start = out.len();
            starts.push(start);
            match entry {
                Raw::Whole(kind, data) => {
                    out.extend(header(*kind, data.len() as u64));
                    out.extend(zlib(data));
                }
                Raw::Lying(size, data) => {
                    out.extend(header(3, *size));
                    out.extend(zlib(data));
                }
                Raw::Offset(base, data) => {
                    out.extend(header(6, data.len() as u64));
                    let mut distance = start - starts[*base];
                    let mut bytes = vec![(distance & 0x7f) as u8];
                    distance >>= 7;
                    while distance != 0 {
                        distance -= 1;
                        bytes.push(0x80 | (distance & 0x7f) as u8);
                        distance >>= 7;
                    }
                    bytes.reverse();
                    out.extend(bytes);
                    out.extend(zlib(data));
                }
                Raw::Reference(id, data) => {
                    out.extend(header(7, data.len() as u64));
                    out.extend_from_slice(id);
                    out.extend(zlib(data));
                }
            }
        }
        let digest: [u8; 20] = Sha1::digest(&out).into();
        out.extend_from_slice(&digest);
        out
    }

    /// A delta that copies `copy` bytes of a base of `base_len` and appends `insert`.
    fn delta(base_len: u8, copy: u8, insert: &[u8], result_len: u8) -> Vec<u8> {
        let mut out = vec![base_len, result_len];
        if copy > 0 {
            out.extend([0x80 | 0x10, copy]);
        }
        if !insert.is_empty() {
            out.push(u8::try_from(insert.len()).unwrap());
            out.extend_from_slice(insert);
        }
        out
    }

    fn blob_id(data: &[u8]) -> Id {
        object_id(Kind::Blob, data)
    }

    #[test]
    fn resolves_offset_and_reference_deltas() {
        let base = b"hello world";
        let first = delta(11, 5, b"!", 6);
        let second = delta(6, 6, b"?", 7);
        let parsed = parse(
            &pack(&[
                Raw::Whole(3, base),
                Raw::Offset(0, &first),
                Raw::Reference(blob_id(b"hello!"), &second),
            ]),
            1 << 20,
        )
        .unwrap();
        assert_eq!((parsed.ofs_deltas, parsed.ref_deltas), (1, 1));
        let store = parsed.store;
        assert_eq!(
            store.get(&blob_id(b"hello!"), Kind::Blob).unwrap(),
            b"hello!"
        );
        assert_eq!(
            store.get(&blob_id(b"hello!?"), Kind::Blob).unwrap(),
            b"hello!?"
        );
    }

    #[test]
    fn self_and_looping_reference_deltas_are_refused() {
        let first = delta(3, 3, b"", 3);
        // Ids that would only exist once the deltas were resolved.
        let looped = [
            pack(&[Raw::Reference(blob_id(b"abc"), &first)]),
            pack(&[
                Raw::Reference(blob_id(b"abc"), &first),
                Raw::Reference(blob_id(b"abc"), &first),
            ]),
        ];
        for data in looped {
            assert!(matches!(parse(&data, 1 << 20), Err(GitError::Corrupt(_))));
        }
    }

    #[test]
    fn bad_deltas_are_refused() {
        let base = b"hello world";
        for (bad, error) in [
            // The base size does not match.
            (delta(10, 5, b"", 5), "base"),
            // Copies past the end of the base.
            (vec![11, 20, 0x80 | 0x10, 20], "copy"),
            // More bytes than announced.
            (delta(11, 5, b"xyz", 6), "larger"),
            // Fewer bytes than announced.
            (delta(11, 5, b"", 9), "smaller"),
            // The reserved instruction 0.
            (vec![11, 1, 0], "reserved"),
            // An insert cut short.
            (vec![11, 5, 5, b'a'], "truncated"),
        ] {
            let data = pack(&[Raw::Whole(3, base), Raw::Offset(0, &bad)]);
            assert!(
                matches!(parse(&data, 1 << 20), Err(GitError::Corrupt(_))),
                "{error}"
            );
        }
        // A result over the limit stops before it is built.
        let big = [11, 0xff, 0xff, 0x03, 0x80 | 0x10, 1];
        let data = pack(&[Raw::Whole(3, base), Raw::Offset(0, &big)]);
        assert_eq!(parse(&data, 4096).err(), Some(GitError::TooLarge));
    }

    #[test]
    fn deep_chains_stop() {
        let base = b"x";
        let step = delta(1, 1, b"", 1);
        let mut raw = vec![Raw::Whole(3, base)];
        for index in 0..=MAX_DEPTH as usize {
            raw.push(Raw::Offset(index, &step));
        }
        let error = parse(&pack(&raw), 1 << 30).err().unwrap();
        assert_eq!(error, GitError::Corrupt("a delta chain is too deep".into()));
    }

    #[test]
    fn inflated_objects_and_delta_results_share_one_budget() {
        // A 30 kB base and a delta rebuilding all 30 kB: 60 kB in all, over a 50 kB limit.
        let base = vec![b'a'; 30_000];
        let copy = [
            0xb0,
            0xea,
            0x01,
            0xb0,
            0xea,
            0x01,
            0x80 | 0x10 | 0x20,
            0x30,
            0x75,
        ];
        let data = pack(&[Raw::Whole(3, &base), Raw::Offset(0, &copy)]);
        assert!(parse(&data, 100_000).is_ok());
        assert_eq!(parse(&data, 50_000).err(), Some(GitError::TooLarge));
    }

    #[test]
    fn a_forged_count_reserves_little() {
        // About 4 kB of incompressible data announcing half as many objects as it has bytes:
        // refused, and the vectors start small.
        let mut seed = 1u32;
        let noise: Vec<u8> = (0..4096)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                (seed >> 16) as u8
            })
            .collect();
        let mut data = pack(&[Raw::Whole(3, &noise)]);
        let count = u32::try_from((data.len() - 32) / 2).unwrap();
        data[8..12].copy_from_slice(&count.to_be_bytes());
        let body = data.len() - 20;
        let digest: [u8; 20] = Sha1::digest(&data[..body]).into();
        data[body..].copy_from_slice(&digest);
        assert!(matches!(parse(&data, 1 << 20), Err(GitError::Corrupt(_))));
        assert!(reserve_for(2000, 100) <= 100 / 8);
        assert!(reserve_for(u32::MAX as usize, usize::MAX) <= MAX_RESERVE);
    }

    #[test]
    fn sizes_are_checked_and_capped() {
        // The stream holds more or fewer bytes than the header.
        for raw in [Raw::Lying(3, b"four"), Raw::Lying(5, b"four")] {
            assert!(matches!(
                parse(&pack(&[raw]), 1 << 20),
                Err(GitError::Corrupt(_))
            ));
        }
        // A zip bomb: the announced size alone is over the limit.
        let zeros = vec![0; 100_000];
        assert_eq!(
            parse(&pack(&[Raw::Whole(3, &zeros)]), 50_000).err(),
            Some(GitError::TooLarge)
        );
        // The total over several objects is capped too.
        let half = vec![0; 30_000];
        assert_eq!(
            parse(&pack(&[Raw::Whole(3, &half), Raw::Whole(3, &half)]), 50_000).err(),
            Some(GitError::TooLarge)
        );
    }

    #[test]
    fn headers_and_counts_are_checked() {
        let mut data = pack(&[Raw::Whole(3, b"abc")]);
        // An announced count far over the data.
        data[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        let body = data.len() - 20;
        let digest: [u8; 20] = Sha1::digest(&data[..body]).into();
        data[body..].copy_from_slice(&digest);
        assert!(matches!(parse(&data, 1 << 20), Err(GitError::Corrupt(_))));
        // A wrong checksum.
        let mut data = pack(&[Raw::Whole(3, b"abc")]);
        let last = data.len() - 1;
        data[last] ^= 1;
        assert!(matches!(parse(&data, 1 << 20), Err(GitError::Corrupt(_))));
        // Object types 0 and 5 do not exist.
        for kind in [0, 5] {
            assert!(matches!(
                parse(&pack(&[Raw::Whole(kind, b"abc")]), 1 << 20),
                Err(GitError::Corrupt(_))
            ));
        }
    }

    #[test]
    fn every_change_to_a_pack_is_an_error_or_harmless() {
        let base = b"hello world, hello world";
        let first = delta(24, 12, b"!", 13);
        let good = pack(&[
            Raw::Whole(3, base),
            Raw::Offset(0, &first),
            Raw::Reference(blob_id(b"hello world,!"), &delta(13, 13, b"?", 14)),
        ]);
        let body = good.len() - 20;
        for at in 0..body {
            for flip in [0x01, 0x80, 0xff] {
                let mut data = good.clone();
                data[at] ^= flip;
                let digest: [u8; 20] = Sha1::digest(&data[..body]).into();
                data[body..].copy_from_slice(&digest);
                if let Ok(parsed) = parse(&data, 1 << 16) {
                    // Whatever survives is keyed by its true id.
                    for (id, (kind, body)) in &parsed.store.objects {
                        assert_eq!(object_id(*kind, body), *id);
                    }
                }
            }
            let mut cut = good[..at].to_vec();
            let digest: [u8; 20] = Sha1::digest(&cut).into();
            cut.extend_from_slice(&digest);
            assert!(parse(&cut, 1 << 16).is_err(), "cut at {at}");
        }
    }
}
