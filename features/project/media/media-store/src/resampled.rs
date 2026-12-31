//! Resample one FFT block at a time. The block size and filter match
//! whole-file conversion. On a jump, only the preceding block contributes
//! an overlap tail, so there is no need to replay a period of input chunks.

use media::Frames;
use rubato::{FftFixedInOut, Resampler};

/// Requested input frames per FFT, rounded up to an even multiple of the
/// rate ratio. Good matches the original 1024 / 2 filter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Quality {
    Fast,
    #[default]
    Good,
    Best,
}

impl Quality {
    pub(super) fn converter(self, from: u32, to: u32, channels: usize) -> Result<FftFixedInOut<f32>, String> {
        let size = match self {
            Self::Fast => 256,
            Self::Good => 512,
            Self::Best => 1024,
        };
        let size = even_block(from as usize, to as usize, size);
        FftFixedInOut::new(from as usize, to as usize, size, channels).map_err(|why| why.to_string())
    }
}

/// The frames in of the first block of at least `size` that is even both in
/// and out. rubato centres its filter on a whole frame and gives its delay in
/// whole frames: with an odd block one of them is half a frame off, and all
/// that's heard is half a sample early or late.
fn even_block(from: usize, to: usize, size: usize) -> usize {
    let (mut step, mut rest) = (from, to);
    while rest != 0 {
        (step, rest) = (rest, step % rest);
    }
    let ratio = (from / step.max(1)).max(1);
    size.div_ceil(ratio).next_multiple_of(2) * ratio
}

/// A file's frames at another rate, read as `load` resamples them.
pub struct Resampled<F: Frames> {
    source: F,
    channels: usize,
    to: u32,
    /// Frames at `to`: what `load` keeps.
    frames: u64,
    resampler: FftFixedInOut<f32>,
    /// The resampler's delay, frames out: taken off the front.
    delay: u64,
    block_in: usize,
    /// Frames out one of the resampler's own blocks makes.
    block_out: u64,
    /// The chunk the resampler takes next.
    next: u64,
    /// What it has made and not yet been read past, one buffer a channel,
    /// starting at frame `made_from` of its output (delay included).
    made: Vec<Vec<f32>>,
    made_from: u64,
    /// The file's frames for one chunk, interleaved, and a channel each.
    interleaved: Vec<f32>,
    planar: Vec<Vec<f32>>,
}

impl<F: Frames> Resampled<F> {
    /// `source` read at `to`.
    ///
    /// # Errors
    ///
    /// When the resampler can't be made for its rates.
    pub fn new(source: F, to: u32) -> Result<Resampled<F>, String> {
        Self::with_quality(source, to, Quality::Good)
    }

    /// Read at the chosen filter length.
    pub fn with_quality(source: F, to: u32, quality: Quality) -> Result<Self, String> {
        let (from, channels) = (source.rate(), source.channels().max(1));
        let resampler = quality.converter(from, to, channels)?;
        let delay = resampler.output_delay() as u64;
        let block_in = resampler.input_frames_next();
        let block_out = resampler.output_frames_next() as u64;
        let frames = (source.frames() * u64::from(to) + u64::from(from) / 2) / u64::from(from.max(1));
        Ok(Resampled {
            source,
            channels,
            to,
            frames,
            resampler,
            delay,
            block_in,
            block_out,
            next: 0,
            made: vec![Vec::new(); channels],
            made_from: 0,
            interleaved: vec![0.0; block_in * channels],
            planar: vec![vec![0.0; block_in]; channels],
        })
    }

    /// Add one block to the available output.
    fn run_chunk(&mut self) -> Result<(), String> {
        let at = self.next * self.block_in as u64;
        let total = self.source.frames();
        let read = if at < total {
            let wanted = (total - at).min(self.block_in as u64) as usize;
            let read = self.source.read(at, &mut self.interleaved[..wanted * self.channels]);
            if read < wanted {
                return Err("the file is away".into());
            }
            for (c, channel) in self.planar.iter_mut().enumerate() {
                channel.clear();
                channel.extend(self.interleaved[..read * self.channels].iter().skip(c).step_by(self.channels));
            }
            read
        } else {
            0
        };
        let produced = if read == self.block_in {
            self.resampler.process(&self.planar, None)
        } else if at < total {
            self.resampler.process_partial(Some(&self.planar), None)
        } else {
            self.resampler.process_partial::<Vec<f32>>(None, None)
        }
        .map_err(|why| why.to_string())?;
        self.next += 1;
        for (into, from) in self.made.iter_mut().zip(produced) {
            into.extend(from);
        }
        Ok(())
    }

    /// Made ready to read output frame `start` (delay included) on.
    fn start_at(&mut self, start: u64) -> Result<(), String> {
        let made_to = self.made_from + self.made.first().map_or(0, |made| made.len() as u64);
        if start >= self.made_from && start <= made_to {
            // Carries on: what's before it isn't wanted again.
            let drop = (start - self.made_from) as usize;
            for made in &mut self.made {
                made.drain(..drop.min(made.len()));
            }
            self.made_from = start;
            return Ok(());
        }
        // Rebuild the preceding overlap tail at the same absolute phase.
        self.resampler.reset();
        self.next = (start / self.block_out).saturating_sub(1);
        self.made_from = self.next * self.block_out;
        for made in &mut self.made {
            made.clear();
        }
        // Made up to it, what's before it thrown away as it comes.
        let last_chunk = self.source.frames() / self.block_in as u64 + 64;
        loop {
            let past = ((start - self.made_from) as usize).min(self.made.first().map_or(0, Vec::len));
            for made in &mut self.made {
                made.drain(..past);
            }
            self.made_from += past as u64;
            if self.made_from == start || self.next > last_chunk {
                break;
            }
            self.run_chunk()?;
        }
        self.made_from = start;
        Ok(())
    }
}

impl<F: Frames> Frames for Resampled<F> {
    fn channels(&self) -> usize {
        self.channels
    }

    fn rate(&self) -> u32 {
        self.to
    }

    fn frames(&self) -> u64 {
        self.frames
    }

    fn read(&mut self, from: u64, into: &mut [f32]) -> usize {
        let count = ((into.len() / self.channels) as u64).min(self.frames.saturating_sub(from)) as usize;
        if count == 0 || self.start_at(from + self.delay).is_err() {
            return 0;
        }
        // Enough made for `count` frames: chunk after chunk, as `load`.
        let most_chunks = self.source.frames() / self.block_in as u64 + 64;
        while self.made.first().map_or(0, Vec::len) < count && self.next <= most_chunks {
            if self.run_chunk().is_err() {
                return 0;
            }
        }
        // Past all it makes, silence to the length `load` keeps (its `resize`).
        for made in &mut self.made {
            if made.len() < count {
                made.resize(count, 0.0);
            }
        }
        let have = self.made.first().map_or(0, Vec::len).min(count);
        for (k, frame) in into[..have * self.channels].chunks_exact_mut(self.channels).enumerate() {
            for (c, sample) in frame.iter_mut().enumerate() {
                *sample = self.made[c][k];
            }
        }
        have
    }
}
