//! A sound file decoded a piece at a time, from wherever its bytes come: any
//! of its frames asked for in any order, holding a packet of it and never
//! the whole. MP3, AAC (M4A), FLAC, Ogg Vorbis and WAV, as symphonia reads
//! them; the frames are those the file decoded whole has.

use std::io::ErrorKind;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
pub use symphonia::core::io::MediaSource;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::TimeBase;

/// How far before the frame wanted a decoder starts again, frames: a codec's
/// packets lean on the ones before (an MP3's for a few, a Vorbis block's for
/// the last), so its first ones after a jump are not yet right.
const RUN_UP: u64 = 16_384;

/// The least that is kept of what was decoded before the last packet, frames:
/// a piece resampled runs over the one before by its filter's length, 280 from
/// 192 kHz to 44.1.
const KEPT: usize = 512;

/// The furthest ahead that is decoded to, not jumped to, frames.
const NEAR: u64 = 65_536;

/// Why a file can't be read.
#[derive(Debug, thiserror::Error)]
pub enum Unread {
    #[error("no audio in it")]
    NoAudio,
    #[error(transparent)]
    File(#[from] Error),
}

/// An open sound file.
pub struct Pieces {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    base: Option<TimeBase>,
    rate: u32,
    channels: u16,
    frames: u64,
    buffer: Option<SampleBuffer<f32>>,
    /// The packets decoded last, interleaved, and the first frame of them.
    held: Vec<f32>,
    held_from: u64,
    #[cfg(test)]
    jumps: usize,
}

impl Pieces {
    /// Open what's in `source`; `extension`, a file name's, is a hint.
    ///
    /// # Errors
    ///
    /// No sound file this reads.
    pub fn open(source: impl MediaSource + 'static, extension: Option<&str>) -> Result<Pieces, Unread> {
        let stream = MediaSourceStream::new(Box::new(source), Default::default());
        let mut hint = Hint::new();
        if let Some(extension) = extension {
            hint.with_extension(extension);
        }
        let options = FormatOptions {
            enable_gapless: true,
            ..FormatOptions::default()
        };
        let format = symphonia::default::get_probe()
            .format(&hint, stream, &options, &MetadataOptions::default())?
            .format;
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or(Unread::NoAudio)?;
        let parameters = track.codec_params.clone();
        let mut pieces = Pieces {
            decoder: symphonia::default::get_codecs().make(&parameters, &DecoderOptions::default())?,
            track: track.id,
            format,
            base: parameters.time_base,
            rate: parameters.sample_rate.unwrap_or(0),
            channels: 0,
            frames: 0,
            buffer: None,
            held: Vec::new(),
            held_from: 0,
            #[cfg(test)]
            jumps: 0,
        };
        // What decodes says its channels: an M4A's header may not.
        if !pieces.decode_next()? || pieces.rate == 0 {
            return Err(Unread::NoAudio);
        }
        pieces.frames = match parameters.n_frames {
            // In the track's own units, as its timestamps are.
            Some(frames) => pieces.frame(frames),
            None => pieces.counted()?,
        };
        Ok(pieces)
    }

    /// Frames a second, as it is in the file.
    #[must_use]
    pub fn rate(&self) -> u32 {
        self.rate
    }

    #[must_use]
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// How long it is, frames.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Its frames from `from` on, interleaved, into `into`; silence past its
    /// end and where it's damaged.
    ///
    /// # Errors
    ///
    /// Its bytes couldn't be read.
    pub fn read(&mut self, from: u64, into: &mut [f32]) -> Result<(), Unread> {
        into.fill(0.0);
        let channels = usize::from(self.channels);
        let until = (from + (into.len() / channels) as u64).min(self.frames);
        if from >= until {
            return Ok(());
        }
        if from < self.held_from || from > self.held_until() + NEAR {
            self.jump(from)?;
        }
        loop {
            let (start, end) = (from.max(self.held_from), until.min(self.held_until()));
            if start < end {
                let samples = |frames: u64, first: u64| (frames - first) as usize * channels;
                into[samples(start, from)..samples(end, from)]
                    .copy_from_slice(&self.held[samples(start, self.held_from)..samples(end, self.held_from)]);
            }
            if self.held_until() >= until || !self.decode_next()? {
                return Ok(());
            }
        }
    }

    fn held_until(&self) -> u64 {
        self.held_from + (self.held.len() / usize::from(self.channels.max(1))) as u64
    }

    /// `ts`, in the track's own units, as a frame.
    fn frame(&self, ts: u64) -> u64 {
        match self.base {
            Some(base) if u64::from(base.denom) != u64::from(base.numer) * u64::from(self.rate) => {
                let (numer, denom) = (u128::from(base.numer) * u128::from(self.rate), u128::from(base.denom.max(1)));
                (u128::from(ts) * numer / denom) as u64
            }
            _ => ts,
        }
    }

    /// Decode on from [`RUN_UP`] before `frame`.
    fn jump(&mut self, frame: u64) -> Result<(), Unread> {
        #[cfg(test)]
        {
            self.jumps += 1;
        }
        let from = frame.saturating_sub(RUN_UP);
        let ts = match self.base {
            Some(base) => u128::from(from) * u128::from(base.denom) / (u128::from(base.numer.max(1)) * u128::from(self.rate)),
            None => u128::from(from),
        };
        let to = SeekTo::TimeStamp {
            ts: ts as u64,
            track_id: self.track,
        };
        self.format.seek(SeekMode::Accurate, to)?;
        self.decoder.reset();
        self.held.clear();
        self.held_from = 0;
        // Its packets say where they are.
        self.decode_next()?;
        Ok(())
    }

    /// The next packet that decodes to something, held. Whether there was one.
    fn decode_next(&mut self) -> Result<bool, Unread> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(why)) if why.kind() == ErrorKind::UnexpectedEof => return Ok(false),
                Err(Error::ResetRequired) => return Ok(false),
                Err(why) => return Err(why.into()),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let from = self.frame(packet.ts());
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                // A damaged packet is silent, as a player has it.
                Err(Error::DecodeError(_)) => continue,
                Err(why) => return Err(why.into()),
            };
            let spec = *decoded.spec();
            let count = spec.channels.count();
            if self.channels == 0 {
                self.channels = count as u16;
                self.rate = spec.rate;
            }
            if count != usize::from(self.channels) || decoded.frames() == 0 {
                continue;
            }
            let (capacity, held_until) = (decoded.capacity(), self.held_from + (self.held.len() / count) as u64);
            let samples = match &mut self.buffer {
                Some(samples) if samples.capacity() >= capacity * count => samples,
                buffer => buffer.insert(SampleBuffer::new(capacity as u64, spec)),
            };
            samples.copy_interleaved_ref(decoded);
            // The end of what came before it, where it goes on from there.
            let before = if held_until == from { self.held.len().min(KEPT * count) } else { 0 };
            self.held.drain(..self.held.len() - before);
            self.held.extend_from_slice(samples.samples());
            self.held_from = from - (before / count) as u64;
            return Ok(true);
        }
    }

    /// How many frames there are, when the file doesn't say: its packets
    /// counted, none decoded. Back at its start after.
    fn counted(&mut self) -> Result<u64, Unread> {
        let mut end = self.held_until();
        loop {
            match self.format.next_packet() {
                Ok(packet) if packet.track_id() == self.track => end = end.max(self.frame(packet.ts() + packet.dur())),
                Ok(_) => {}
                Err(Error::IoError(why)) if why.kind() == ErrorKind::UnexpectedEof => break,
                Err(Error::ResetRequired) => break,
                Err(why) => return Err(why.into()),
            }
        }
        self.jump(0)?;
        Ok(end)
    }
}

#[cfg(test)]
mod tests;
