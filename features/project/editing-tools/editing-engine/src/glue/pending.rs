//! The durable part of a glue request. The song only names a final WAV.
//! A sibling recipe is synced before that name is returned and is kept
//! until a complete, synced WAV has been published without replacement.
use super::{Glue, Render};
use item::{Item, ItemEnvelopes, KindValue};
use media::{MediaId, MediaStore as _, MediaStoreRef};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};
use time::SampleRate;

#[derive(Serialize, Deserialize, PartialEq)]
struct Recipe {
    rate: u32,
    stamp: u128,
    items: Vec<Item>,
    sources: BTreeMap<PathBuf, (u64, SystemTime)>,
    envelopes: Vec<Envelope>,
}

// Preserve exactly the rides fed to the player. Only the selected items
// belong here, not a snapshot of every track in the session.
#[derive(Serialize, Deserialize, PartialEq)]
struct Envelope {
    id: item::ItemId,
    origin: f64,
    volume: Vec<curve::Point>,
    volume_scaling: curve::Scaling,
    pan: Vec<curve::Point>,
    mute: Vec<curve::Point>,
    pitch: Vec<curve::Point>,
    takes: Vec<(f64, f64, Vec<curve::Point>, curve::Scaling)>,
}

impl Envelope {
    fn snapshot(id: item::ItemId, curves: &ItemEnvelopes) -> Option<Self> {
        let ride = curves.get(&id).filter(|r| !r.is_empty())?;
        Some(Self {
            id,
            origin: ride.origin,
            volume: ride.volume.clone(),
            volume_scaling: ride.volume_scaling,
            pan: ride.pan.clone(),
            mute: ride.mute.clone(),
            pitch: ride.pitch.clone(),
            takes: ride.takes.iter().map(|t| (t.from, t.to, t.volume.clone(), t.scaling)).collect(),
        })
    }
    fn restore(self) -> (item::ItemId, item::ItemCurves) {
        (
            self.id,
            item::ItemCurves {
                origin: self.origin,
                volume: self.volume,
                volume_scaling: self.volume_scaling,
                pan: self.pan,
                mute: self.mute,
                pitch: self.pitch,
                takes: self
                    .takes
                    .into_iter()
                    .map(|(from, to, volume, scaling)| item::TakeCurve { from, to, volume, scaling })
                    .collect(),
            },
        )
    }
}

fn stamp(path: &Path) -> Result<(u64, SystemTime), String> {
    let metadata = path.metadata().map_err(|e| e.to_string())?;
    Ok((metadata.len(), metadata.modified().map_err(|e| e.to_string())?))
}

fn sync(folder: &Path) -> Result<(), String> {
    #[cfg(unix)]
    File::open(folder).and_then(|f| f.sync_all()).map_err(|e| e.to_string())?;
    Ok(())
}

const MAX: u64 = 16 * 1024 * 1024;

impl Glue {
    pub(super) fn save(&self, media: &MediaStoreRef, row: &[Item], curves: &ItemEnvelopes) -> Result<PathBuf, String> {
        std::fs::create_dir_all(&self.folder).map_err(|e| e.to_string())?;
        let folder = self.folder.canonicalize().map_err(|e| e.to_string())?;
        let mut items = row.to_vec();
        let mut sources = BTreeMap::new();
        for item in &mut items {
            let Some(source) = editing::service::source_of(item) else {
                return self.write(media, row, curves);
            };
            let path = folder.join(source);
            if !sources.contains_key(&path) {
                let Ok(info) = stamp(&path) else {
                    return self.write(media, row, curves);
                };
                sources.insert(path.clone(), info);
            }
            item.data
                .insert("source".into(), KindValue::Text(path.to_string_lossy().into_owned()));
        }
        let recipe = Recipe {
            rate: self.rate.hz(),
            stamp: SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(|e| e.to_string())?
                .as_nanos(),
            envelopes: items.iter().filter_map(|i| Envelope::snapshot(i.id, curves)).collect(),
            items,
            sources,
        };
        let bytes = serde_json::to_vec(&recipe).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX || serde_json::from_slice::<Recipe>(&bytes).ok().as_ref() != Some(&recipe) {
            return self.write(media, row, curves);
        }
        let path = folder.join(format!("Glue-{}.wav", blake3::hash(&bytes).to_hex()));
        let pending = path.with_extension("gluing");
        if path.try_exists().map_err(|e| e.to_string())? || path.with_extension("gluing.partial").symlink_metadata().is_ok() {
            return Err("Glue recording name already in use".into());
        }
        let mut file = File::create_new(&pending).map_err(|e| e.to_string())?;
        if let Err(why) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
            drop(file);
            let _ = std::fs::remove_file(&pending);
            return Err(why.to_string());
        }
        sync(&folder)?;
        Ok(path)
    }
}

pub(super) fn pending(id: &MediaId, folder: &Path) -> Option<PathBuf> {
    let path = Path::new(&id.0);
    let name = path.file_name()?.to_str()?.strip_prefix("Glue-")?.strip_suffix(".wav")?;
    if name.len() != 64 || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let path = folder.join(path);
    if path.is_file() || !path.with_extension("gluing").is_file() || path.parent()?.canonicalize().ok()? != folder.canonicalize().ok()? {
        return None;
    }
    Some(path)
}

fn reader_for<'a>(
    playback: &MediaStoreRef,
    rate: SampleRate,
    mut paths: impl Iterator<Item = &'a PathBuf>,
    make: fn(SampleRate) -> MediaStoreRef,
) -> MediaStoreRef {
    if paths.all(|path| {
        playback
            .audio(MediaId(path.to_string_lossy().into_owned()))
            .is_some_and(|audio| audio.info.rate == rate.hz())
    }) {
        playback.clone()
    } else {
        make(rate)
    }
}

pub(super) fn complete(
    path: &Path,
    render: Render,
    playback: &MediaStoreRef,
    make: fn(SampleRate) -> MediaStoreRef,
    jobs: Option<&jobs::JobsRef>,
) -> Result<(), String> {
    let folder = path.parent().ok_or("no recording folder")?;
    let pending = path.with_extension("gluing");
    let file = match File::open(&pending) {
        Ok(file) => file,
        Err(_) if path.is_file() => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    file.lock().map_err(|e| e.to_string())?;
    if path.exists() {
        return Ok(());
    }
    let mut bytes = Vec::new();
    (&file).take(MAX + 1).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX || path.file_stem().and_then(|s| s.to_str()) != Some(&format!("Glue-{}", blake3::hash(&bytes).to_hex())) {
        return Err("damaged glue recipe".into());
    }
    let recipe: Recipe = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let validate = || {
        for (source, expected) in &recipe.sources {
            if &stamp(source)? != expected {
                return Err(format!("recording changed during glue: {}", source.display()));
            }
        }
        Ok(())
    };
    validate()?;
    let rate = SampleRate::new(recipe.rate).map_err(|e| e.to_string())?;
    // The recipe lock reserves this sibling for one writer. A crash
    // can leave a prefix of its WAV. Never reopen it for writing, even
    // if the name has been replaced with a link.
    let tmp = path.with_extension("gluing.partial");
    if tmp.symlink_metadata().is_ok_and(|m| m.is_file()) {
        std::fs::remove_file(&tmp).map_err(|e| e.to_string())?;
    }
    let out = File::create_new(&tmp).map_err(|e| e.to_string())?;
    let envelopes = recipe.envelopes.into_iter().map(Envelope::restore).collect();
    // All paths in a recipe are absolute. Reuse the open song's samples
    // when possible, even if its working folder changes during the print.
    let media = reader_for(playback, rate, recipe.sources.keys(), make);
    let printed = super::print(rate, render, &out, &media, &recipe.items, &envelopes, jobs);
    drop(out);
    let result = printed
        .and_then(|()| validate())
        .and_then(|()| std::fs::hard_link(&tmp, path).map_err(|e| e.to_string()));
    let _ = std::fs::remove_file(&tmp);
    result?;
    sync(folder)?;
    let _ = std::fs::remove_file(&pending);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::support::{Memory, RATE};

    fn reader(_: SampleRate) -> MediaStoreRef {
        Memory::with([])
    }
    type WriteBlock<'a> = dyn FnMut(&[f32], &[f32]) -> Result<(), String> + 'a;
    fn print_block(
        _: &MediaStoreRef,
        _: SampleRate,
        items: &[Item],
        curves: &ItemEnvelopes,
        write: &mut WriteBlock<'_>,
    ) -> Result<(), String> {
        assert_eq!(items.len(), 1);
        let ride = curves.get(&items[0].id).ok_or("missing item ride")?;
        let volume = ride.volume[0].value as f32;
        let take = ride.takes[0].volume[0].value as f32;
        write(&[volume, 0.2], &[-0.3, take])
    }

    #[test]
    fn glue_shares_only_complete_recordings_at_the_original_rate() {
        let playback = Memory::with([("source.wav", vec![0.1])]);
        let paths = [PathBuf::from("source.wav"), PathBuf::from("other.wav")];
        let uses_playback = |hz, n| {
            let store = reader_for(&playback, SampleRate::new(hz).unwrap(), paths[..n].iter(), reader);
            std::sync::Arc::ptr_eq(&store, &playback)
        };
        assert!(uses_playback(RATE, 1));
        assert!(!uses_playback(RATE, 2));
        assert!(!uses_playback(RATE * 2, 1));
    }

    fn setup(folder: &Path) -> (Glue, Vec<Item>) {
        std::fs::write(folder.join("source.wav"), b"recording").unwrap();
        let item = audio_item::AudioItem::new("source.wav").item(item::ItemId(1), track::TrackId(2), 1., 1.);
        (
            Glue {
                rate: SampleRate::new(RATE).unwrap(),
                folder: folder.to_path_buf(),
                curves: |_| ItemEnvelopes::new(),
                render: print_block,
            },
            vec![item],
        )
    }

    #[test]
    fn a_glue_recovers_from_just_its_recipe_and_publishes_the_same_wav() {
        let dir = tempfile::tempdir().unwrap();
        let (glue, row) = setup(dir.path());
        let curves = ItemEnvelopes::from([(
            row[0].id,
            item::ItemCurves {
                volume: vec![curve::Point::new(0., 0.1)],
                takes: vec![item::TakeCurve {
                    volume: vec![curve::Point::new(0., 0.4)],
                    ..item::TakeCurve::default()
                }],
                ..item::ItemCurves::default()
            },
        )]);
        let old = glue.write(&reader(glue.rate), &row, &curves).unwrap();
        let path = glue.save(&reader(glue.rate), &row, &curves).unwrap();
        drop(curves);
        assert!(!path.exists());
        assert!(path.with_extension("gluing").is_file());
        let partial = path.with_extension("gluing.partial");
        std::fs::write(&partial, b"RIFF").unwrap();
        drop(glue);
        drop(row);
        let fresh = super::super::with_glue_files(Memory::with([]), print_block, reader, None);
        fresh.set_folder(dir.path().display().to_string());
        let _ = fresh.load_later(MediaId(path.display().to_string()));
        assert!(fresh.wait_loaded(std::time::Duration::from_secs(10)));
        assert_eq!(std::fs::read(&old).unwrap(), std::fs::read(&path).unwrap());
        assert!(!path.with_extension("gluing").exists());
        assert!(!partial.exists());
        assert_eq!(fresh.loads_ended(), 1);
    }

    #[test]
    fn a_failed_glue_keeps_the_recipe_and_never_exposes_partial_audio() {
        let dir = tempfile::tempdir().unwrap();
        let (glue, row) = setup(dir.path());
        let path = glue.save(&reader(glue.rate), &row, &ItemEnvelopes::new()).unwrap();
        assert!(
            complete(
                &path,
                |_, _, _, _, write| {
                    write(&[0.2], &[0.3])?;
                    Err("disk full".into())
                },
                &reader(glue.rate),
                reader,
                None
            )
            .is_err()
        );
        assert!(!path.exists());
        assert!(path.with_extension("gluing").is_file());
        std::fs::write(dir.path().join("source.wav"), b"changed").unwrap();
        assert!(complete(&path, print_block, &reader(glue.rate), reader, None).is_err());
        assert!(!path.exists());
    }
}
