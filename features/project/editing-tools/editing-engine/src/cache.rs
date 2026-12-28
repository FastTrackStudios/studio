//! A song's prepared, source-relative measurements. The cheap stamp is
//! only a way to reuse a digest within this open song. Persistent entries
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

#[derive(Clone, Debug, PartialEq)]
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

    pub(crate) fn digest(&self, path: &Path, resume: &dyn Fn() -> bool) -> Option<Key> {
        let before = Stamp::read(path)?;
        if let Some((stamp, key)) = self.0.lock().ok()?.files.get(path)
            && *stamp == before
        {
            return Some(*key);
        }
        if !resume() {
            return None;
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
                let mut entries = self.0.lock().ok()?;
                if entries.files.len() >= 4096 {
                    entries.files.clear()
                }
                entries.files.insert(path.to_path_buf(), (before, key));
                return Some(key);
            }
            hash.update(&buffer[..n]);
        }
        None
    }

    pub(crate) fn key(&self, folder: &Path, item: &Item, rate: f64, resume: &dyn Fn() -> bool) -> Option<Key> {
        let source = audio_item::AudioItem::from_data(&item.data)?;
        let path = folder.join(source.source.0);
        let mut hash = blake3::Hasher::new();
        hash.update(b"session-item-analysis-1");
        hash.update(&self.digest(&path, resume)?);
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
        fs::create_dir_all(path.parent()?).ok()?;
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

fn path_of(folder: &Path, key: Key) -> Option<PathBuf> {
    if !folder.is_absolute() {
        return None;
    }
    Some(folder.join("Peaks").join(format!("{}.analysis", blake3::Hash::from(key).to_hex())))
}
