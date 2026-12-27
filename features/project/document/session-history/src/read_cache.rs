//! A local projection of a verified history. Never put this file in a
//! song, accept it from a peer, or use it to reconstruct a damaged log.
use super::{LoroProject, ProjectState};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

const LIMIT: u64 = 96 << 20;

pub(super) fn location(folder: &Path) -> Option<PathBuf> {
    let home = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
    let key = Sha256::digest(folder.canonicalize().ok()?.as_os_str().as_encoded_bytes());
    Some(home.join("fts-studio/reads").join(format!("{key:x}")))
}

/// Bind the read to the actual snapshot and ordered tail, including
/// their boundaries. An identical clock alone needn't mean identical
/// content across two unrelated files. Bump when projection rules change.
fn stamp(all: &[Vec<u8>], at: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(concat!("read-2/", env!("CARGO_PKG_VERSION")));
    for bytes in all.iter().map(Vec::as_slice).chain([at]) {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    hash.finalize().into()
}

fn cached(path: &Path, expected: &[u8; 32]) -> Option<ProjectState> {
    use std::io::Read;
    let file = fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if !(65..=LIMIT).contains(&size) {
        return None;
    }
    let mut bytes = Vec::with_capacity(size as usize);
    file.take(size).read_to_end(&mut bytes).ok()?;
    if bytes.len() != size as usize || &bytes[..32] != expected || Sha256::digest(&bytes[64..])[..] != bytes[32..64] {
        return None;
    }
    decode(&bytes[64..])
}

// Compact JSON escapes newlines inside strings. Each line after the
// first holds an independent batch of items. Validate the whole payload
// before decoding, then apply the project's rules once, in original order.
const BATCHES: usize = 6;

fn encode(state: &ProjectState) -> Option<Vec<u8>> {
    let mut parts = project::Parts::from(state.clone());
    let items = std::mem::take(&mut parts.items);
    let mut bytes = serde_json::to_vec(&parts).ok()?;
    if items.is_empty() {
        return Some(bytes);
    }
    // A few MIDI items can outweigh thousands of audio clips. Record the
    // separators as we write, so each reader gets about the same number
    // of bytes. Never split an item or change the order of the song.
    bytes.extend_from_slice(b"\n[");
    let start = bytes.len();
    let mut separators = Vec::with_capacity(items.len());
    for item in &items {
        if bytes.len() != start {
            separators.push(bytes.len());
            bytes.push(b',');
        }
        serde_json::to_writer(&mut bytes, item).ok()?;
    }
    let size = bytes.len() - start;
    bytes.push(b']');
    let count = items.len().div_ceil(1024).min(BATCHES);
    // Work backwards so earlier offsets stay valid. A single large item
    // can cross several boundaries, which all use one separator.
    let mut end = bytes.len();
    for n in (1..count).rev() {
        let target = start + size.div_ceil(count) * n;
        let index = separators.partition_point(|&at| at < target);
        if let Some(&at) = separators.get(index)
            && at < end
        {
            bytes.splice(at..=at, *b"]\n[");
            end = at;
        }
    }
    Some(bytes)
}

fn decode(bytes: &[u8]) -> Option<ProjectState> {
    let mut lines = bytes.split(|b| *b == b'\n');
    let first = lines.next()?;
    std::thread::scope(|scope| {
        let mut readers = Vec::new();
        for line in lines {
            if readers.len() == BATCHES {
                return None;
            }
            readers.push(
                std::thread::Builder::new()
                    .name("song items".into())
                    .spawn_scoped(scope, move || serde_json::from_slice::<Vec<item::Item>>(line))
                    .ok()?,
            );
        }
        let mut parts: project::Parts = serde_json::from_slice(first).ok()?;
        if !parts.items.is_empty() {
            return None;
        }
        for reader in readers {
            parts.items.append(&mut reader.join().ok()?.ok()?);
        }
        Some(parts.into())
    })
}

fn publish(path: &Path, stamp: &[u8; 32], state: &ProjectState) -> Option<()> {
    let bytes = encode(state)?;
    if bytes.len() as u64 + 64 > LIMIT || decode(&bytes)?.ne(state) {
        return None;
    }
    fs::create_dir_all(path.parent()?).ok()?;
    let temp = path.with_extension(format!("{}.{}", std::process::id(), super::fresh_peer()));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.create_new(true).write(true).open(&temp).ok()?;
    let result = (|| {
        out.write_all(stamp)?;
        out.write_all(&Sha256::digest(&bytes))?;
        out.write_all(&bytes)?;
        drop(out);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.ok()
}

pub(super) fn warm(folder: &Path, doc: &LoroProject, all: &[Vec<u8>]) {
    if all.first().is_none_or(|s| s.len() < 1 << 20) || cfg!(test) && std::env::var_os("OPEN_COPY").is_none() {
        return;
    }
    let Some(path) = location(folder) else { return };
    let at = doc.at();
    let key = stamp(all, &at);
    if let Some(state) = cached(&path, &key)
        && doc.adopt(&at, state)
    {
        return;
    }
    // Take this exact version before any outside text is merged. The
    // background worker never owns an editable document or a folder lock.
    let state = doc.raw();
    let _ = std::thread::Builder::new().name("cache project read".into()).spawn(move || {
        let _ = publish(&path, &key, &state);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cached_batches_keep_every_item_and_reject_a_broken_batch() {
        use track::{Track, TrackId};
        let song = ProjectState::from_parts(
            [Track::new(TrackId(1), "Kit\nMic")],
            (1..2200).map(|n| item::Item::new(item::ItemId(n), TrackId(1), "audio", n as f64, 1.)),
        );
        let mut bytes = encode(&song).unwrap();
        assert_eq!(decode(&bytes), Some(song));
        bytes.pop();
        assert!(decode(&bytes).is_none());
        assert!(decode(b"{}\n[]\n[]\n[]\n[]\n[]\n[]\n[]").is_none());
    }

    #[test]
    fn large_items_share_one_batch_boundary_without_changing_order() {
        use track::{Track, TrackId};
        let song = ProjectState::from_parts(
            [Track::new(TrackId(1), "Kit")],
            (1..2300).map(|n| {
                let mut item = item::Item::new(item::ItemId(n), TrackId(1), "audio", n as f64, 1.);
                if n == 1 {
                    item.notes = "big".repeat(1_000_000);
                }
                item
            }),
        );
        let encoded = encode(&song).unwrap();
        let lines: Vec<_> = encoded.split(|b| *b == b'\n').collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(serde_json::from_slice::<Vec<item::Item>>(lines[1]).unwrap().len(), 1);
        assert_eq!(decode(&encoded), Some(song));
    }

    #[test]
    fn cached_read_requires_exact_history_and_intact_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("projection");
        let key = stamp(&[vec![1], vec![2, 3]], &[8]);
        let state = ProjectState::default();
        assert!(cached(&path, &key).is_none());
        publish(&path, &key, &state).unwrap();
        assert_eq!(cached(&path, &key), Some(state));
        assert!(cached(&path, &stamp(&[vec![1, 2], vec![3]], &[8])).is_none());
        assert!(cached(&path, &stamp(&[vec![1], vec![2, 3]], &[9])).is_none());
        let mut bytes = fs::read(&path).unwrap();
        bytes[64] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(cached(&path, &key).is_none());
        fs::write(&path, &bytes[..30]).unwrap();
        assert!(cached(&path, &key).is_none());
    }
}
