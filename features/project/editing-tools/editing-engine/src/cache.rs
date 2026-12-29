//! A song's prepared, source-relative measurements. The cheap stamp is
//! used only to reuse a digest. On Unix the change time and inode also
//! cover rewrites with preserved modification times. Analysis entries
//! always use the actual bytes and every input to the sample reader.
use std::{
    collections::{HashMap, VecDeque},
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::SystemTime,
};

use crate::arrange::analysis::Analysis;
use item::Item;

type Key = [u8; 32];

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
struct Stamp {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

impl Stamp {
    fn read(path: &Path) -> Option<Self> {
        let file = fs::metadata(path).ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt as _;
        file.is_file().then_some(Self {
            len: file.len(),
            modified: file.modified().ok()?,
            #[cfg(unix)]
            identity: (file.dev(), file.ino(), file.ctime(), file.ctime_nsec()),
        })
    }
}

#[derive(Default)]
struct Entries {
    files: HashMap<PathBuf, (Stamp, Key)>,
    results: HashMap<Key, Arc<Analysis>>,
    order: VecDeque<Key>,
    bytes: usize,
}

pub(crate) const BUDGET: usize = 8 * 1024 * 1024;

#[derive(Default, Clone)]
pub struct Cache(Arc<Mutex<Entries>>);

impl Cache {
    pub fn clear(&self) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Entries::default();
    }

    pub(crate) fn digest(&self, folder: &Path, path: &Path, resume: &dyn Fn() -> bool) -> Option<Key> {
        let before = Stamp::read(path)?;
        if let Some((stamp, key)) = self.0.lock().ok()?.files.get(path)
            && *stamp == before
        {
            return Some(*key);
        }
        if !resume() {
            return None;
        }
        // Do not rehash gigabytes of recordings on every reopen. The
        // hint is private to this song, even for an external source.
        let hint = Hint::new(folder, path, &before);
        if let Some(key) = hint.as_ref().and_then(Hint::read) {
            if Stamp::read(path)? != before {
                return None;
            }
            self.remember_file(path, before, key);
            return Some(key);
        }
        let mut file = File::open(path).ok()?;
        let mut hash = blake3::Hasher::new();
        let mut buffer = vec![0; 128 * 1024];
        while resume() {
            let n = file.read(&mut buffer).ok()?;
            if n == 0 {
                if Stamp::read(path)? != before {
                    return None;
                }
                let key = *hash.finalize().as_bytes();
                if let Some(hint) = hint {
                    hint.save(&key);
                }
                self.remember_file(path, before, key);
                return Some(key);
            }
            hash.update(&buffer[..n]);
        }
        None
    }

    fn remember_file(&self, path: &Path, stamp: Stamp, key: Key) {
        let Ok(mut entries) = self.0.lock() else { return };
        if entries.files.len() >= 4096 {
            entries.files.clear();
        }
        entries.files.insert(path.to_path_buf(), (stamp, key));
    }

    pub(crate) fn key(&self, folder: &Path, item: &Item, rate: f64, resume: &dyn Fn() -> bool) -> Option<Key> {
        let source = audio_item::AudioItem::from_data(&item.data)?;
        let path = folder.join(source.source.0);
        let mut hash = blake3::Hasher::new();
        hash.update(b"session-item-analysis-1");
        hash.update(&self.digest(folder, &path, resume)?);
        for x in [rate, item.position, item.length, item.offset, item.rate] {
            hash.update(&x.to_le_bytes());
        }
        hash.update(&[item.reversed as u8, item.loop_source as u8]);
        hash.update(&serde_json::to_vec(&(source.channels, &item.stretch_markers)).ok()?);
        Some(*hash.finalize().as_bytes())
    }

    fn remember(&self, key: Key, result: Arc<Analysis>) {
        let size = result.bytes() + 192;
        if size > BUDGET {
            return;
        }
        let Ok(mut entries) = self.0.lock() else { return };
        if entries.results.contains_key(&key) {
            return;
        }
        while entries.bytes + size > BUDGET {
            let Some(first) = entries.order.pop_front() else { return };
            if let Some(old) = entries.results.remove(&first) {
                entries.bytes -= old.bytes() + 192
            }
        }
        entries.results.insert(key, result);
        entries.bytes += size;
        entries.order.push_back(key);
    }

    /// Discovery on reopen needs no decoded measurements. A command
    /// still verifies the checksum before using any bytes from disk.
    pub(crate) fn present(&self, folder: &Path, key: Key) -> bool {
        self.0.lock().is_ok_and(|entries| entries.results.contains_key(&key))
            || path_of(folder, key)
                .and_then(|p| p.metadata().ok())
                .is_some_and(|m| m.is_file() && (32..=BUDGET as u64).contains(&m.len()))
    }

    pub(crate) fn get(&self, folder: &Path, key: Key) -> Option<Arc<Analysis>> {
        if let Some(hit) = self.0.lock().ok()?.results.get(&key).cloned() {
            return Some(hit);
        }
        let file = File::open(path_of(folder, key)?).ok()?;
        let mut data = Vec::new();
        file.take((BUDGET + 1) as u64).read_to_end(&mut data).ok()?;
        if data.len() > BUDGET || data.len() < 32 {
            return None;
        }
        let (signature, data) = data.split_at(32);
        if blake3::keyed_hash(&key, data).as_bytes() != signature {
            return None;
        }
        let hit = Arc::new(Analysis::decode(data)?);
        self.remember(key, hit.clone());
        Some(hit)
    }

    pub(crate) fn store(&self, folder: &Path, key: Key, result: Arc<Analysis>) -> Option<()> {
        if result.bytes() > BUDGET {
            return None;
        }
        self.remember(key, result.clone());
        let path = path_of(folder, key)?;
        let bytes = result.encode()?;
        if bytes.len() > BUDGET {
            return None;
        }
        make_peaks(&path);
        let tmp = path.with_extension(format!("{}.partial", std::process::id()));
        let mut out = File::create_new(&tmp).ok()?;
        let written = out
            .write_all(blake3::keyed_hash(&key, &bytes).as_bytes())
            .and_then(|()| out.write_all(&bytes));
        drop(out);
        if written.and_then(|()| fs::rename(&tmp, &path)).is_err() {
            let _ = fs::remove_file(tmp);
            return None;
        }
        Some(())
    }
}

/// The song's `Peaks` folder made for `file`, and never the song's own again:
/// its drive may be gone, and one made where it was passes for the song.
/// Writing the file says when it isn't there.
fn make_peaks(file: &Path) {
    if let Some(folder) = file.parent() {
        let _ = fs::create_dir(folder);
    }
}

fn path_of(folder: &Path, key: Key) -> Option<PathBuf> {
    if !folder.is_absolute() {
        return None;
    }
    Some(folder.join("Peaks").join(format!("{}.analysis", blake3::Hash::from(key).to_hex())))
}

struct Hint {
    path: PathBuf,
    stamp: Key,
}

impl Hint {
    fn new(folder: &Path, path: &Path, stamp: &Stamp) -> Option<Self> {
        if !cfg!(unix) || !folder.is_absolute() {
            return None;
        }
        let name = blake3::hash(path.as_os_str().as_encoded_bytes()).to_hex();
        Some(Self {
            path: folder.join("Peaks").join(format!("{name}.digest")),
            stamp: *blake3::hash(&serde_json::to_vec(stamp).ok()?).as_bytes(),
        })
    }

    fn read(&self) -> Option<Key> {
        let mut bytes = [0u8; 64];
        File::open(&self.path).ok()?.read_exact(&mut bytes).ok()?;
        let (proof, key) = bytes.split_at(32);
        (proof == blake3::keyed_hash(&self.stamp, key).as_bytes())
            .then(|| key.try_into().ok())
            .flatten()
    }

    fn save(&self, key: &Key) {
        make_peaks(&self.path);
        let tmp = self.path.with_extension(format!("{}.partial", std::process::id()));
        let Ok(mut file) = File::create_new(&tmp) else { return };
        let proof = blake3::keyed_hash(&self.stamp, key);
        let result = file.write_all(proof.as_bytes()).and_then(|()| file.write_all(key));
        drop(file);
        if result.and_then(|()| fs::rename(&tmp, &self.path)).is_err() {
            let _ = fs::remove_file(tmp);
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_reopen_reuses_a_digest_but_not_a_replaced_recording_or_damaged_hint() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("take.wav");
    fs::write(&path, b"aaaa").unwrap();
    let first = Cache::default().digest(root, &path, &|| true).unwrap();
    let calls = std::cell::Cell::new(0);
    let hit = Cache::default().digest(root, &path, &|| {
        calls.set(calls.get() + 1);
        calls.get() == 1
    });
    assert_eq!(hit, Some(first));
    assert_eq!(calls.get(), 1);
    let hint = Hint::new(root, &path, &Stamp::read(&path).unwrap()).unwrap();
    fs::write(&hint.path, [0u8; 64]).unwrap();
    assert_eq!(Cache::default().digest(root, &path, &|| true), Some(first));
    let next = root.join("next.wav");
    fs::write(&next, b"bbbb").unwrap();
    File::options()
        .write(true)
        .open(&next)
        .unwrap()
        .set_modified(path.metadata().unwrap().modified().unwrap())
        .unwrap();
    fs::rename(next, &path).unwrap();
    assert_eq!(
        Cache::default().digest(root, &path, &|| true),
        Some(*blake3::hash(b"bbbb").as_bytes())
    );
}

#[cfg(all(test, unix))]
#[test]
fn a_song_whose_drive_has_gone_isnt_made_again_for_its_digests() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("take.wav");
    fs::write(&path, b"aaaa").unwrap();
    let song = root.path().join("Songs/River");
    assert!(Cache::default().digest(&song, &path, &|| true).is_some());
    assert!(!root.path().join("Songs").exists());
    fs::create_dir_all(&song).unwrap();
    assert!(Cache::default().digest(&song, &path, &|| true).is_some());
    assert_eq!(fs::read_dir(song.join("Peaks")).unwrap().count(), 1, "kept once it's there");
}
