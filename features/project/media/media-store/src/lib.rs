//! Media from files: a WAV file (8 to 32-bit integer, or 32-bit float)
//! decoded with `hound`, resampled to the engine's rate with `rubato` when
//! its own rate differs, and held once, shared by everything that plays it.
//!
//! Resampling: `rubato`'s FFT resampler (0.16.2, today's Studio's version),
//! because `dsp-core` has no general resampler (it oversamples by 2 and 4
//! only). Its delay is taken off, and the result is exactly
//! `frames × engine rate ÷ file rate` frames long, rounded.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use media::{Decoded, MediaError, MediaId, MediaInfo};
use rubato::{FftFixedIn, Resampler};
use time::SampleRate;

/// The store: media files, loaded once each.
pub struct FileStore {
    rate: u32,
    folder: Mutex<PathBuf>,
    loaded: Mutex<HashMap<MediaId, Arc<Decoded>>>,
}

impl FileStore {
    /// A store that holds media at `rate`, finding relative ids from the
    /// current folder until told otherwise.
    pub fn new(rate: SampleRate) -> FileStore {
        FileStore {
            rate: rate.hz(),
            folder: Mutex::new(PathBuf::from(".")),
            loaded: Mutex::new(HashMap::new()),
        }
    }

    fn path(&self, id: &MediaId) -> PathBuf {
        let path = Path::new(&id.0);
        if path.is_absolute() {
            return path.to_path_buf();
        }
        self.folder.lock().unwrap_or_else(PoisonError::into_inner).join(path)
    }
}

impl media::MediaStore for FileStore {
    fn load(&self, id: MediaId) -> Result<MediaInfo, MediaError> {
        if let Some(decoded) = self.audio(id.clone()) {
            return Ok(decoded.info);
        }
        let path = self.path(&id);
        if !path.is_file() {
            return Err(MediaError::NotFound { id });
        }
        let unreadable = |why: String| MediaError::Unreadable { id: id.clone(), why };
        let (source_rate, channels) = read_wav(&path).map_err(|why| unreadable(why.to_string()))?;
        let channels = if source_rate == self.rate {
            channels
        } else {
            resample(channels, source_rate, self.rate).map_err(unreadable)?
        };
        let decoded = Arc::new(Decoded::new(source_rate, self.rate, channels));
        let info = decoded.info;
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner).insert(id, decoded);
        Ok(info)
    }

    fn audio(&self, id: MediaId) -> Option<Arc<Decoded>> {
        self.loaded.lock().unwrap_or_else(PoisonError::into_inner).get(&id).cloned()
    }

    fn set_folder(&self, folder: String) {
        *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = PathBuf::from(folder);
    }
}

/// A WAV file's rate and its channels as `f32` from −1 to 1.
fn read_wav(path: &Path) -> Result<(u32, Vec<Vec<f32>>), hound::Error> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let full_scale = (1_i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|sample| sample.map(|sample| sample as f32 / full_scale))
                .collect::<Result<_, _>>()?
        }
    };
    let count = usize::from(spec.channels.max(1));
    let channels = (0..count)
        .map(|channel| interleaved.iter().skip(channel).step_by(count).copied().collect())
        .collect();
    Ok((spec.sample_rate, channels))
}

/// `channels` at `from` Hz, resampled to `to` Hz: as long as the same time
/// at the new rate, rounded to the nearest frame, starting on the same instant.
fn resample(channels: Vec<Vec<f32>>, from: u32, to: u32) -> Result<Vec<Vec<f32>>, String> {
    let frames_in = channels.first().map_or(0, Vec::len);
    let wanted = ((frames_in as u64 * u64::from(to) + u64::from(from) / 2) / u64::from(from)) as usize;
    let mut resampler = FftFixedIn::<f32>::new(from as usize, to as usize, 1_024, 2, channels.len()).map_err(|why| why.to_string())?;
    let delay = resampler.output_delay();
    let mut out: Vec<Vec<f32>> = vec![Vec::with_capacity(wanted + delay + 4_096); channels.len()];
    let mut at = 0;
    // Each round takes a chunk (the last one short, then nothing but its
    // tail), so this ends; the bound is there in case it doesn't.
    for _ in 0..=frames_in / 64 + 64 {
        if out.first().map_or(0, Vec::len) >= wanted + delay {
            break;
        }
        let need = resampler.input_frames_next();
        let chunk: Vec<&[f32]> = channels
            .iter()
            .map(|channel| &channel[at.min(frames_in)..(at + need).min(frames_in)])
            .collect();
        let produced = if at + need <= frames_in {
            resampler.process(&chunk, None)
        } else if at < frames_in {
            resampler.process_partial(Some(&chunk), None)
        } else {
            // Nothing left to give: flush what it holds (an empty chunk
            // is refused, and the whole load with it).
            resampler.process_partial::<&[f32]>(None, None)
        }
        .map_err(|why| why.to_string())?;
        at += need;
        for (into, from) in out.iter_mut().zip(produced) {
            into.extend(from);
        }
    }
    for channel in &mut out {
        channel.drain(..delay.min(channel.len()));
        channel.resize(wanted, 0.0);
    }
    Ok(out)
}
