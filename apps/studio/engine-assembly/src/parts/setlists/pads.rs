//! The pads a set plays under its songs' ends: read ahead, off the way of
//! whoever asked, and kept while they may be asked for again.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use media::{MediaStore as _, MediaStoreRef};
use render_engine::pad::{Frames, Pad, round_of};

/// The longest pad kept, seconds: longer, its beginning.
const LONGEST: usize = 600;
/// Pads kept read: the one playing and the next.
const KEPT: usize = 2;

pub(crate) struct Pads {
    pub(crate) pad: Pad,
    media: MediaStoreRef,
    /// Held while one is read, so asking for it waits for that.
    read: Mutex<Vec<(PathBuf, Frames)>>,
}

impl Pads {
    pub(crate) fn new(pad: Pad, media: MediaStoreRef) -> Arc<Pads> {
        Arc::new(Pads {
            pad,
            media,
            read: Mutex::default(),
        })
    }

    /// Read the pad in `file` beside the others.
    pub(crate) fn prepare(self: &Arc<Pads>, file: &Path, rate: u32) {
        let (pads, file) = (self.clone(), file.to_path_buf());
        let spawned = std::thread::Builder::new().name("setlist pad".into()).spawn(move || {
            if let Err(why) = pads.read(&file, rate) {
                tracing::warn!(%why, "a song's pad doesn't read");
            }
        });
        if let Err(why) = spawned {
            tracing::warn!(%why, "no thread to read a pad ahead: it's read when it's played");
        }
    }

    /// The pad in `file`, read if it isn't.
    pub(crate) fn read(&self, file: &Path, rate: u32) -> Result<Frames, String> {
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, frames)) = read.iter().find(|(path, _)| path == file) {
            return Ok(frames.clone());
        }
        let frames = self.decode(file, rate)?;
        if read.len() == KEPT {
            read.remove(0);
        }
        read.push((file.to_path_buf(), frames.clone()));
        Ok(frames)
    }

    fn decode(&self, file: &Path, rate: u32) -> Result<Frames, String> {
        let id = media::MediaId(file.to_string_lossy().into_owned());
        let mut audio = self.media.read(id).map_err(|why| why.to_string())?;
        let (channels, from) = (audio.channels().max(1), audio.rate());
        if from == 0 {
            return Err("the pad has no sample rate".into());
        }
        let most = LONGEST * from as usize;
        let mut sides = [Vec::new(), Vec::new()];
        let mut some = vec![0.0; 4_096 * channels];
        while sides[0].len() < most {
            let read = audio.read(sides[0].len() as u64, &mut some);
            if read == 0 {
                break;
            }
            for frame in some[..read * channels].chunks_exact(channels) {
                sides[0].push(frame[0]);
                sides[1].push(frame[usize::from(channels > 1)]);
            }
        }
        Ok(round_of(sides, from, rate))
    }
}
