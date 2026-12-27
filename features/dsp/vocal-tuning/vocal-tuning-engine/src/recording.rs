//! A recording read whole, at its own rate, and a take written to a file.

use std::{fs::File, io::BufWriter, path::Path};

use media::{Availability, MediaId, MediaStore as _, MediaStoreRef};

/// Frames read at a time.
const PIECE: usize = 1 << 16;

pub struct Recording {
    pub rate: u32,
    pub channels: Vec<Vec<f32>>,
}

impl Recording {
    pub fn read(media: &MediaStoreRef, source: &MediaId) -> Result<Recording, String> {
        let mut frames = media.read(source.clone()).map_err(|why| why.to_string())?;
        let count = frames.channels().max(1);
        let mut channels = vec![Vec::with_capacity(frames.frames() as usize); count];
        let mut piece = vec![0.0; PIECE * count];
        loop {
            let read = frames.read(channels[0].len() as u64, &mut piece);
            if read == 0 {
                break;
            }
            for (n, channel) in channels.iter_mut().enumerate() {
                channel.extend(piece[..read * count].iter().skip(n).step_by(count));
            }
        }
        if (channels[0].len() as u64) < frames.frames() {
            return Err(format!("only {} of its {} frames were read", channels[0].len(), frames.frames()));
        }
        Ok(Recording {
            rate: frames.rate(),
            channels,
        })
    }

    /// [`read`](Self::read), or its proxy where only that is here: it's what
    /// plays, and sings the same notes.
    pub fn to_hear(media: &MediaStoreRef, source: &MediaId) -> Result<Recording, String> {
        let read = Recording::read(media, source);
        if read.is_err()
            && let Availability::Proxy { path } = media.availability(source.clone())
        {
            return Recording::read(media, &MediaId(path));
        }
        read
    }

    /// The voice in it: its channels' mean.
    pub fn voice(&self) -> Vec<f32> {
        match &self.channels[..] {
            [one] => one.clone(),
            many => (0..many[0].len())
                .map(|n| many.iter().map(|channel| channel[n]).sum::<f32>() / many.len() as f32)
                .collect(),
        }
    }

    /// Write it as a new WAV file of 32-bit floats: never over one that's
    /// there.
    pub fn write(&self, path: &str) -> Result<(), String> {
        let file = File::create_new(path).map_err(|why| why.to_string())?;
        let spec = hound::WavSpec {
            channels: self.channels.len() as u16,
            sample_rate: self.rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let words = |why: hound::Error| why.to_string();
        let mut wav = audio_files::wave::Writer::new(BufWriter::new(file), spec).map_err(words)?;
        for n in 0..self.channels[0].len() {
            self.channels
                .iter()
                .try_for_each(|channel| wav.write_sample(channel[n]))
                .map_err(words)?;
        }
        wav.finalize().map_err(words)
    }
}

/// Whether a file can be written at `path`: a full path, nothing there yet.
pub fn free(path: &str) -> Result<(), String> {
    match Path::new(path) {
        path if !path.is_absolute() => Err("give its full path".into()),
        path if path.exists() => Err("there's a file there already".into()),
        _ => Ok(()),
    }
}
