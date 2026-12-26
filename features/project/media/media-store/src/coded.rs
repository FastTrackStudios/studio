//! A compressed file (FLAC, MP3, AAC in an M4A) or an AIFF, decoded where
//! it's asked as it plays: the samples decoding it whole gives, a packet
//! held at a time.

use std::{
    path::{Path, PathBuf},
    time::Instant,
};

use media::Frames;
use symphonia::core::{
    audio::SampleBuffer,
    codecs::{CODEC_TYPE_AAC, CODEC_TYPE_NULL, CODEC_TYPE_VORBIS, Decoder, DecoderOptions},
    errors::Error,
    formats::{FormatReader, SeekMode, SeekTo},
};

use crate::stream::{AWAY, BAD_SPOT};

/// Decoded before the frame sought, and dropped: a packet's sound overlaps
/// the ones before it (four of MP3's, four and a half of AAC's).
const LEAD_IN: u64 = 4 * 1_152;

pub struct CodedFrames {
    path: PathBuf,
    /// None while the file is away…
    decoding: Option<Decoding>,
    /// …and looked for again from then.
    look_at: Instant,
    /// Where it's there and doesn't read, and since when.
    failing: Option<(u64, Instant)>,
    rate: u32,
    channels: usize,
    frames: u64,
    /// The file's, bytes.
    length: u64,
}

impl CodedFrames {
    /// `path`, when it can be read from anywhere in it.
    pub fn open(path: &Path) -> Result<CodedFrames, String> {
        let (decoding, frames) = Decoding::open(path)?;
        Ok(CodedFrames {
            path: path.to_path_buf(),
            look_at: Instant::now(),
            failing: None,
            rate: decoding.rate,
            channels: decoding.channels,
            frames,
            length: decoding.length,
            decoding: Some(decoding),
        })
    }

    /// The file opened again; none while it's away, or another is there.
    fn again(&self) -> Option<Decoding> {
        let (decoding, frames) = Decoding::open(&self.path).ok()?;
        (decoding.length == self.length && frames == self.frames && decoding.rate == self.rate && decoding.channels == self.channels)
            .then_some(decoding)
    }
}

impl Frames for CodedFrames {
    fn channels(&self) -> usize {
        self.channels
    }

    fn rate(&self) -> u32 {
        self.rate
    }

    fn frames(&self) -> u64 {
        self.frames
    }

    /// Nothing while the file is away; silence where it doesn't read: as
    /// [`crate::stream::WavFrames`].
    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let count = (into.len() / self.channels).min(self.frames.saturating_sub(from) as usize);
        if count == 0 {
            return 0;
        }
        let into = &mut into[..count * self.channels];
        if let Some(decoding) = &mut self.decoding {
            match decoding.read(from, into) {
                Ok(()) => {
                    self.failing = None;
                    return count;
                }
                Err(why) => tracing::warn!(path = %self.path.display(), %why, "it stopped reading: opened again"),
            }
        }
        if self.decoding.take().is_none() && Instant::now() < self.look_at {
            return 0;
        }
        let Some(mut decoding) = self.again() else {
            self.look_at = Instant::now() + AWAY;
            return 0;
        };
        if decoding.read(from, into).is_ok() {
            self.failing = None;
            self.decoding = Some(decoding);
            return count;
        }
        let since = match self.failing {
            // The rest of one spot isn't waited for again.
            Some((place, since)) if from.abs_diff(place) <= u64::from(self.rate) => since,
            _ => Instant::now(),
        };
        self.failing = Some((from, since));
        if since.elapsed() < BAD_SPOT {
            self.look_at = Instant::now() + AWAY;
            return 0;
        }
        into.fill(0.0);
        self.decoding = self.again();
        count
    }
}

struct Decoding {
    path: PathBuf,
    /// The file's bytes as it was opened.
    length: u64,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    rate: u32,
    channels: usize,
    buffer: Option<SampleBuffer<f32>>,
    /// The packet decoded last, and its first frame.
    packet: Vec<f32>,
    start: u64,
}

impl Decoding {
    /// `path` opened at its start, and how many frames it holds.
    fn open(path: &Path) -> Result<(Decoding, u64), String> {
        let length = std::fs::metadata(path).map_err(|why| why.to_string())?.len();
        let format = crate::probe(path, true)?;
        let track = format
            .tracks()
            .iter()
            .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or("no audio in it")?;
        let params = &track.codec_params;
        let rate = params.sample_rate.ok_or("no rate in it")?;
        let frames = params.n_frames.ok_or("it doesn't say how long it is")?;
        // A bare AAC stream's (no header of the decoder's) is a guess too, and
        // a fragmented M4A says 0: loaded whole, all of it plays.
        let bare = params.codec == CODEC_TYPE_AAC && params.extra_data.is_none();
        if frames == 0 || bare || crate::length_is_a_guess(params) {
            return Err("how long it says it is may be a guess".into());
        }
        // Its packets are placed by a clock of their own.
        if params.time_base.is_some_and(|base| (base.numer, base.denom) != (1, rate)) || params.codec == CODEC_TYPE_VORBIS {
            return Err("its packets aren't placed by the frame".into());
        }
        let decoder = symphonia::default::get_codecs()
            .make(params, &DecoderOptions::default())
            .map_err(|why| why.to_string())?;
        let mut decoding = Decoding {
            path: path.to_path_buf(),
            length,
            track: track.id,
            rate,
            channels: 0,
            buffer: None,
            packet: Vec::new(),
            start: 0,
            decoder,
            format,
        };
        if !decoding.next().map_err(|why| why.to_string())? || decoding.start != 0 {
            return Err("no audio in it".into());
        }
        Ok((decoding, frames))
    }

    /// All of `into` from frame `from`; silence for what the file lacks (a
    /// damaged packet, an end before what it says).
    fn read(&mut self, from: u64, into: &mut [f32]) -> Result<(), Error> {
        let end = |this: &Decoding| this.start + (this.packet.len() / this.channels) as u64;
        if from < self.start || from > end(self) + u64::from(self.rate) {
            let ts = from.saturating_sub(LEAD_IN);
            let track_id = self.track;
            self.unchanged()?;
            self.format.seek(SeekMode::Accurate, SeekTo::TimeStamp { ts, track_id })?;
            self.decoder.reset();
            self.packet.clear();
            self.start = ts;
        }
        into.fill(0.0);
        let count = into.len() / self.channels;
        let mut got = 0;
        while got < count {
            let want = from + got as u64;
            if want < self.start {
                got = count.min((self.start - from) as usize);
            } else if want >= end(self) {
                if !self.next()? {
                    self.unchanged()?;
                    break;
                }
            } else {
                let at = (want - self.start) as usize * self.channels;
                let samples = (self.packet.len() - at).min((count - got) * self.channels);
                into[got * self.channels..][..samples].copy_from_slice(&self.packet[at..at + samples]);
                got += samples / self.channels;
            }
        }
        Ok(())
    }

    /// The file is as long as when it was opened: one cut short since is
    /// never sought in (symphonia panics past its end).
    fn unchanged(&self) -> Result<(), Error> {
        if std::fs::metadata(&self.path)?.len() == self.length {
            return Ok(());
        }
        Err(Error::IoError(std::io::Error::other("the file changed")))
    }

    /// The next packet decoded; false at the file's end.
    fn next(&mut self) -> Result<bool, Error> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(why)) if why.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
                Err(Error::ResetRequired) => return Ok(false),
                Err(why) => return Err(why),
            };
            if packet.track_id() != self.track {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(Error::DecodeError(_)) => continue,
                Err(why) => return Err(why),
            };
            let spec = *decoded.spec();
            let channels = spec.channels.count();
            if self.channels == 0 && spec.rate == self.rate {
                self.channels = channels;
            }
            if channels == 0 || channels != self.channels || decoded.frames() == 0 {
                continue;
            }
            let samples = self
                .buffer
                .get_or_insert_with(|| SampleBuffer::new(decoded.capacity() as u64, spec));
            if samples.capacity() < decoded.capacity() * channels {
                *samples = SampleBuffer::new(decoded.capacity() as u64, spec);
            }
            samples.copy_interleaved_ref(decoded);
            self.packet.clear();
            self.packet.extend_from_slice(samples.samples());
            self.start = packet.ts();
            return Ok(true);
        }
    }
}
