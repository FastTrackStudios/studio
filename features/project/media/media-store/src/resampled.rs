//! A file at another rate, streamed at the engine's: its frames resampled
//! as they're read, exactly as [`crate::load`] resamples the whole file.
//!
//! `load` runs `rubato`'s FFT resampler over the file in fixed chunks from
//! its first frame, takes the resampler's delay off and keeps
//! `frames × engine rate ÷ file rate` frames. [`Resampled`] runs the same
//! resampler over the same chunks, so the frames it reads are the frames
//! `load` would have held, sample for sample:
//!
//! - **Read on.** A read that carries on from the last one goes on from
//!   the chunks already made.
//! - **A jump.** Elsewhere, the resampler starts again from a *period*
//!   before the frame wanted, and what it makes before that frame is
//!   thrown away. Inside, it works in blocks of its own (588 frames in and
//!   640 out from 44.1 to 48 kHz) and carries what's left of a chunk to the
//!   next, so a chunk's output depends on where the blocks fall: only
//!   where a chunk and a block begin together (every period, 147 chunks
//!   there) is a fresh start in step with going through from the start.
//!   Its first block after a start lacks the one before's tail, so the
//!   period is at least one block before the frame wanted.
//! - **The end.** The file's last chunk short and then the resampler's
//!   tail, as `load` flushes it.

use media::Frames;
use rubato::{FftFixedIn, Resampler};

/// The file's chunk, frames: `load`'s.
pub const CHUNK: usize = 1_024;

/// A file's frames at another rate, read as `load` resamples them.
pub struct Resampled<F: Frames> {
    source: F,
    channels: usize,
    to: u32,
    /// Frames at `to`: what `load` keeps.
    frames: u64,
    resampler: FftFixedIn<f32>,
    /// The resampler's delay, frames out: taken off the front.
    delay: u64,
    /// Chunks in a period, and the frames out one makes: where a fresh
    /// start is in step with going through from the start.
    period_chunks: u64,
    period_out: u64,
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
        let (from, channels) = (source.rate(), source.channels().max(1));
        let resampler = FftFixedIn::<f32>::new(from as usize, to as usize, CHUNK, 2, channels).map_err(|why| why.to_string())?;
        let delay = resampler.output_delay() as u64;
        let (block_in, block_out) = blocks(from, to, channels)?;
        let period_in = lcm(CHUNK as u64, block_in);
        let frames = (source.frames() * u64::from(to) + u64::from(from) / 2) / u64::from(from.max(1));
        Ok(Resampled {
            source,
            channels,
            to,
            frames,
            resampler,
            delay,
            period_chunks: period_in / CHUNK as u64,
            period_out: period_in / block_in * block_out,
            block_out,
            next: 0,
            made: vec![Vec::new(); channels],
            made_from: 0,
            interleaved: vec![0.0; CHUNK * channels],
            planar: vec![vec![0.0; CHUNK]; channels],
        })
    }

    /// Run the resampler over chunk `self.next`, as `load` would at that
    /// round; its output added to what's made when `keep`.
    fn run_chunk(&mut self, keep: bool) -> Result<(), String> {
        let at = self.next * CHUNK as u64;
        let total = self.source.frames();
        let read = if at < total {
            let wanted = (total - at).min(CHUNK as u64) as usize;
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
        let produced = if read == CHUNK {
            self.resampler.process(&self.planar, None)
        } else if at < total {
            self.resampler.process_partial(Some(&self.planar), None)
        } else {
            self.resampler.process_partial::<Vec<f32>>(None, None)
        }
        .map_err(|why| why.to_string())?;
        self.next += 1;
        if keep {
            for (into, from) in self.made.iter_mut().zip(produced) {
                into.extend(from);
            }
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
        // A jump: start again at the period before it, a block at least
        // before it (the first block after a start lacks the tail before).
        let mut period = start / self.period_out.max(1);
        if period > 0 && start - period * self.period_out < self.block_out {
            period -= 1;
        }
        self.resampler.reset();
        self.next = period * self.period_chunks;
        self.made_from = period * self.period_out;
        for made in &mut self.made {
            made.clear();
        }
        // Made up to it, what's before it thrown away as it comes.
        let last_chunk = self.source.frames() / CHUNK as u64 + 64;
        loop {
            let past = ((start - self.made_from) as usize).min(self.made.first().map_or(0, Vec::len));
            for made in &mut self.made {
                made.drain(..past);
            }
            self.made_from += past as u64;
            if self.made_from == start || self.next > last_chunk {
                break;
            }
            self.run_chunk(true)?;
        }
        self.made_from = start;
        Ok(())
    }
}

/// The resampler's own blocks, frames in and out, as one made for `from`
/// to `to` works them: the fewest frames out a chunk ever makes, measured
/// on one fed silence (the sizes don't depend on what it's fed).
fn blocks(from: u32, to: u32, channels: usize) -> Result<(u64, u64), String> {
    let mut probe = FftFixedIn::<f32>::new(from as usize, to as usize, CHUNK, 2, channels).map_err(|why| why.to_string())?;
    let silence = vec![vec![0.0_f32; CHUNK]; channels];
    let mut fewest = u64::MAX;
    for _ in 0..16 {
        let made = probe.process(&silence, None).map_err(|why| why.to_string())?;
        let count = made.first().map_or(0, Vec::len) as u64;
        if count > 0 {
            fewest = fewest.min(count);
        }
    }
    if fewest == u64::MAX {
        return Err(format!("no output from {from} Hz to {to} Hz"));
    }
    // The fewest a chunk makes is one block's: its frames in, by the rates.
    let block_in = fewest * u64::from(from) / u64::from(to.max(1));
    if block_in == 0 || block_in * u64::from(to) != fewest * u64::from(from) {
        return Err(format!("{from} Hz to {to} Hz: a block of {fewest} out isn't a whole number in"));
    }
    Ok((block_in, fewest))
}

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn lcm(a: u64, b: u64) -> u64 {
    a / gcd(a, b) * b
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
        let most_chunks = self.source.frames() / CHUNK as u64 + 64;
        while self.made.first().map_or(0, Vec::len) < count && self.next <= most_chunks {
            if self.run_chunk(true).is_err() {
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
