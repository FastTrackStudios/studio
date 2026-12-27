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
    hash.update(concat!("read-1/", env!("CARGO_PKG_VERSION")));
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
    serde_json::from_slice(&bytes[64..]).ok()
}

fn publish(path: &Path, stamp: &[u8; 32], state: &ProjectState) -> Option<()> {
    let bytes = serde_json::to_vec(state).ok()?;
    if bytes.len() as u64 + 64 > LIMIT || serde_json::from_slice::<ProjectState>(&bytes).ok()?.ne(state) {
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
