//! The timeline played at a rate other than 1 (varispeed: following an
//! outside player pulls Studio's a fraction of a percent either way, old
//! Studio's `clock_run.rate`).
//!
//! The clips are rendered as they always are, a sample a frame, into a
//! [`History`]: contiguous, so a vocoder voice never reseeks, and a little
//! ahead of the playhead. Each output frame is then read from it at the
//! playhead's exact place ([`transport::Run::exact`]) by a windowed-sinc
//! interpolator ([`Kernel`]): 32 taps under a Kaiser window, 1,024
//! phases, so the steps a rate change makes are a fraction of a sample
//! wide and nothing zips. Old Studio read every item by linear
//! interpolation, which dulls the top octave a little more or less as the
//! place between two samples moves: at a varispeed that would be a slow
//! wobble of the highs.
//!
//! What a block played at rate 1 is kept too, so the switch into
//! varispeed carries on from samples already heard. Real-time safe: the
//! history and the scratch block are made with the player.
//!
//! **Pitch kept** ([`History::play_kept`]: following an outside player,
//! whose corrections must never be heard as pitch): the history is played
//! a sample a frame, as recorded, and where that has fallen
//! [`SPLICE_AFTER`] behind the playhead (or run as far ahead) it jumps
//! onto it, crossfaded over [`CROSSFADE`]. Between splices every sample is
//! the recording's own, so pitch is exact; a 0.1 % correction is a 2 ms
//! splice every two seconds. The splice is the timeline's, not the
//! track's (no search for where each track's audio lines up best): every
//! player splices on the same frame by the same jump, so stems that are
//! one sound (a kit's mics) stay together, as one stretcher on the mix
//! would keep them, at a cost of a sample copy a frame.

use std::sync::LazyLock;

use audio::AudioBuffer;
use time::Samples;
use transport::Run;

/// Taps each side of the place read.
pub const HALF: usize = 16;
const TAPS: usize = 2 * HALF;
/// Steps between two samples the kernel is tabled at (read between them
/// by linear interpolation).
const PHASES: usize = 1_024;
/// The Kaiser window's shape: a place between samples read within
/// -90 dB to 16 kHz at 48 kHz (-70 dB at 20 kHz).
const BETA: f64 = 8.6;
/// Samples rendered at a time into the history.
pub const CHUNK: u32 = 256;
/// The history's length: a chunk and the taps, with room (and, pitch
/// kept, a splice's search either side of the place heard). One that is
/// stretched ([`History::for_stretching`]) keeps more.
const RING: usize = 2_048;

/// What the player renders a run of its clips at rate 1 with.
pub trait Render: FnMut(&Run, &mut AudioBuffer) {}
impl<F: FnMut(&Run, &mut AudioBuffer)> Render for F {}
/// Pitch kept: how far (samples) the place heard may fall behind the
/// playhead, or run ahead of it, before a splice (2 ms at 48 kHz).
pub const SPLICE_AFTER: i64 = 96;
/// A splice's crossfade (10 ms at 48 kHz).
pub const CROSSFADE: u32 = 480;
/// A gap past this is the playhead gone somewhere else (a locate, a loop
/// going round): played from there at once.
const JUMPED: f64 = 2_048.0;

/// The interpolator's taps at every phase.
pub struct Kernel {
    /// `PHASES + 1` rows of `TAPS`: row `p` reads the place `p / PHASES`
    /// past sample `HALF - 1` of the taps.
    rows: Vec<[f32; TAPS]>,
}

/// The zeroth modified Bessel function (the Kaiser window's).
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
    while term > sum * 1e-17 {
        term *= (x / (2.0 * k)) * (x / (2.0 * k));
        sum += term;
        k += 1.0;
    }
    sum
}

impl Kernel {
    fn new() -> Kernel {
        let rows = (0..=PHASES)
            .map(|p| {
                let fraction = p as f64 / PHASES as f64;
                let mut row = [0.0f64; TAPS];
                for (k, tap) in row.iter_mut().enumerate() {
                    // How far tap `k`'s sample is from the place read.
                    let t = k as f64 - (HALF as f64 - 1.0) - fraction;
                    let sinc = if t == 0.0 {
                        1.0
                    } else {
                        (std::f64::consts::PI * t).sin() / (std::f64::consts::PI * t)
                    };
                    let w = t / HALF as f64;
                    *tap = if w.abs() < 1.0 {
                        sinc * bessel_i0(BETA * (1.0 - w * w).sqrt()) / bessel_i0(BETA)
                    } else {
                        0.0
                    };
                }
                // On a sample, that sample (exactly); between, normalised
                // so a constant stays itself.
                if p == 0 || p == PHASES {
                    row = [0.0; TAPS];
                    row[if p == 0 { HALF - 1 } else { HALF }] = 1.0;
                }
                let sum: f64 = row.iter().sum();
                row.map(|tap| (tap / sum) as f32)
            })
            .collect();
        Kernel { rows }
    }

    /// The one kernel, tabled once.
    pub fn get() -> &'static Kernel {
        // layout:allow(static) the interpolator's table, computed once and never changed
        static KERNEL: LazyLock<Kernel> = LazyLock::new(Kernel::new);
        &KERNEL
    }

    /// `samples` (the `TAPS` around the place, the place `fraction` past
    /// the `HALF - 1`th) read at the place.
    fn read(&self, fraction: f64, samples: impl Fn(usize) -> f32) -> f32 {
        let at = fraction.clamp(0.0, 1.0) * PHASES as f64;
        let p = (at as usize).min(PHASES - 1);
        let between = (at - p as f64) as f32;
        let (a, b) = (&self.rows[p], &self.rows[p + 1]);
        let mut sum = 0.0f32;
        for k in 0..TAPS {
            sum += samples(k) * (a[k] + (b[k] - a[k]) * between);
        }
        sum
    }
}

/// What the player has rendered at rate 1, just behind and ahead of the
/// playhead: samples `until - filled..until` of the timeline.
pub struct History {
    left: Vec<f32>,
    right: Vec<f32>,
    until: Option<i64>,
    filled: usize,
    /// Just past the last sample kept that isn't silence.
    sounds_until: i64,
    scratch: AudioBuffer,
    /// Pitch kept: the next sample heard, and a splice under way.
    heard: Option<i64>,
    splice: Option<Splice>,
}

/// A jump being crossfaded into: from the sample heard to `to`, `done`
/// frames of [`CROSSFADE`] in.
#[derive(Debug, Clone, Copy)]
struct Splice {
    to: i64,
    done: u32,
}

impl Default for History {
    fn default() -> History {
        History::new()
    }
}

impl History {
    pub fn new() -> History {
        History::holding(RING)
    }

    /// One long enough for a stretch at any play rate, at
    /// `frames_per_second`: eight of the vocoder's frames (it reads one
    /// and a half round each place, up to four times as far ahead).
    pub fn for_stretching(frames_per_second: f64) -> History {
        History::holding((8 * stretch_dsp::pv::Config::for_sample_rate(frames_per_second).frame).max(RING))
    }

    fn holding(samples: usize) -> History {
        History {
            left: vec![0.0; samples],
            right: vec![0.0; samples],
            until: None,
            filled: 0,
            sounds_until: i64::MIN,
            scratch: AudioBuffer::new(2, CHUNK),
            heard: None,
            splice: None,
        }
    }

    /// Forget it all (stopped, or the playhead jumped).
    pub fn clear(&mut self) {
        self.until = None;
        self.filled = 0;
        self.sounds_until = i64::MIN;
        self.heard = None;
        self.splice = None;
    }

    /// Whether what's heard is a sample at a time, pitch kept.
    pub(crate) fn is_spliced(&self) -> bool {
        self.heard.is_some()
    }

    /// No longer played a sample at a time.
    pub(crate) fn unheard(&mut self) {
        self.heard = None;
        self.splice = None;
    }

    /// Start again from sample `from`, unless what's kept goes back to it.
    pub(crate) fn reach(&mut self, from: i64) {
        if !self.until.is_some_and(|until| from <= until && from >= self.kept_from()) {
            self.until = Some(from);
            self.filled = 0;
            self.sounds_until = i64::MIN;
        }
    }

    /// Whether everything kept from sample `from` on is silence.
    pub(crate) fn silent_from(&self, from: i64) -> bool {
        self.sounds_until <= from
    }

    /// Sample `sample`, silence if it isn't kept.
    pub(crate) fn kept(&self, sample: i64) -> (f32, f32) {
        if sample >= self.kept_from() && self.until.is_some_and(|until| sample < until) {
            self.at(sample)
        } else {
            (0.0, 0.0)
        }
    }

    /// Pitch kept, whether `run` (at rate 1, on a sample) can't be played
    /// as it is: what's heard is off the playhead, or splicing.
    pub fn kept_off(&self, run: &Run) -> bool {
        self.splice.is_some() || self.heard.is_some_and(|heard| heard != run.position.0)
    }

    /// Pitch kept: play `run` into `out` a sample of the history a frame,
    /// spliced to keep up with the playhead (the module's notes). `render`
    /// is as for [`play`](Self::play).
    pub fn play_kept(&mut self, run: &Run, out: &mut AudioBuffer, mut render: impl Render) {
        for n in 0..run.frames {
            let place = run.exact(n);
            let aiming = self.splice.map(|splice| splice.to).or(self.heard);
            let heard = match (self.heard, aiming) {
                (Some(heard), Some(aiming)) if (place - aiming as f64).abs() <= JUMPED && heard >= self.kept_from() => heard,
                _ => {
                    // Starting, or the playhead jumped: from there.
                    let at = (place + 0.5).floor() as i64;
                    if !(self.until.is_some() && at >= self.kept_from() && at <= self.until.unwrap_or(at)) {
                        self.until = Some(at);
                        self.filled = 0;
                    }
                    self.splice = None;
                    at
                }
            };
            if self.splice.is_none() {
                let gap = place - heard as f64;
                if gap.abs() >= SPLICE_AFTER as f64 {
                    self.splice = self.splice_to(heard, gap).map(|to| Splice { to, done: 0 });
                }
            }
            let last = self.splice.map_or(heard, |splice| splice.to.max(heard));
            self.render_to(last, run, &mut render);
            let (mut l, mut r) = self.at(heard);
            let mut next = heard + 1;
            if let Some(splice) = self.splice.as_mut() {
                let (l2, r2) = (
                    self.left[ring(splice.to, self.left.len())],
                    self.right[ring(splice.to, self.left.len())],
                );
                let fade = 0.5 - 0.5 * (core::f32::consts::PI * (splice.done as f32 + 0.5) / CROSSFADE as f32).cos();
                l += (l2 - l) * fade;
                r += (r2 - r) * fade;
                splice.to += 1;
                splice.done += 1;
                if splice.done >= CROSSFADE {
                    next = splice.to;
                    self.splice = None;
                }
            }
            self.heard = Some(next);
            let frame = (run.offset + n) as usize;
            if let Some(out) = out.channel_mut(0).get_mut(frame) {
                *out += l;
            }
            if let Some(out) = out.channel_mut(1).get_mut(frame) {
                *out += r;
            }
        }
    }

    /// The first sample kept.
    fn kept_from(&self) -> i64 {
        self.until.map_or(i64::MAX, |until| until - self.filled as i64)
    }

    fn at(&self, sample: i64) -> (f32, f32) {
        (self.left[ring(sample, self.left.len())], self.right[ring(sample, self.left.len())])
    }

    /// Render ahead until sample `last` is kept.
    pub(crate) fn render_to(&mut self, last: i64, run: &Run, render: &mut impl Render) {
        while self.until.is_some_and(|until| until <= last) {
            self.render_chunk(run, render);
        }
    }

    /// Where a splice from `heard`, `gap` behind the playhead (ahead,
    /// negative), jumps to: onto the playhead, by the timeline alone, so
    /// every track's player splices on the same frame by the same jump
    /// (correlated stems, a kit's mics, stay together as one stretcher on
    /// their sum would keep them). None when that isn't kept.
    fn splice_to(&self, heard: i64, gap: f64) -> Option<i64> {
        let to = heard + gap.round() as i64;
        (to >= self.kept_from()).then_some(to)
    }

    /// Whether `run` reads samples kept here: a run at rate 1 that
    /// carries on from them must be read through them, as what's been
    /// rendered ahead can't be rendered again.
    pub fn holds(&self, run: &Run) -> bool {
        self.until
            .is_some_and(|until| run.position.0 < until && run.position.0 >= until - self.filled as i64)
    }

    /// Keep what a run played at rate 1 wrote into `out`, if it carries
    /// on from what's kept (else start again from it).
    /// Only the taps' worth at its end is kept: all a switch into
    /// varispeed reads from before. `whole`: all of it, for a stretch.
    pub fn keep(&mut self, run: &Run, out: &AudioBuffer, whole: bool) {
        self.heard = None;
        self.splice = None;
        let kept = (run.frames as usize).min(if whole { self.left.len() } else { TAPS });
        let first = run.position.0 + i64::from(run.frames) - kept as i64;
        if self.until != Some(first) {
            self.until = Some(first);
            self.filled = 0;
            self.sounds_until = i64::MIN;
        }
        let from = (run.offset + run.frames) as usize - kept;
        for k in from..from + kept {
            let (l, r) = (sample(out, 0, k), sample(out, 1, k));
            self.push(l, r);
        }
    }

    fn push(&mut self, left: f32, right: f32) {
        let Some(until) = self.until.as_mut() else { return };
        let slot = ring(*until, self.left.len());
        self.left[slot] = left;
        self.right[slot] = right;
        *until += 1;
        if left != 0.0 || right != 0.0 {
            self.sounds_until = *until;
        }
        self.filled = (self.filled + 1).min(self.left.len());
    }

    /// Play `run` (any rate, from any place between two samples) into
    /// `out`: `render` adds the clips' samples of a run at rate 1 into a
    /// buffer, as the player does; it's asked for a chunk at a time, ahead.
    pub fn play(&mut self, run: &Run, out: &mut AudioBuffer, mut render: impl Render) {
        let kernel = Kernel::get();
        self.heard = None;
        self.splice = None;
        for n in 0..run.frames {
            let place = run.exact(n);
            let below = floor(place);
            let first = below - (HALF as i64 - 1);
            let last = below + HALF as i64;
            // Jumped (or nothing kept): start again from the taps.
            let kept_from = self.until.map(|until| until - self.filled as i64);
            if !matches!((kept_from, self.until), (Some(from), Some(until)) if first >= from && first <= until) {
                self.until = Some(first);
                self.filled = 0;
            }
            while self.until.is_some_and(|until| until <= last) {
                self.render_chunk(run, &mut render);
            }
            let (left, right) = (&self.left, &self.right);
            let at = |k: usize| ring(first + k as i64, left.len());
            let fraction = place - below as f64;
            let l = kernel.read(fraction, |k| left[at(k)]);
            let r = kernel.read(fraction, |k| right[at(k)]);
            let frame = (run.offset + n) as usize;
            if let Some(out) = out.channel_mut(0).get_mut(frame) {
                *out += l;
            }
            if let Some(out) = out.channel_mut(1).get_mut(frame) {
                *out += r;
            }
        }
    }

    /// The next chunk, rendered at rate 1 from where the history ends.
    fn render_chunk(&mut self, run: &Run, render: &mut impl Render) {
        let Some(until) = self.until else { return };
        for channel in self.scratch.channels_mut() {
            channel.fill(0.0);
        }
        let ahead = Run {
            offset: 0,
            frames: CHUNK,
            position: Samples(until),
            playing: true,
            rate: 1.0,
            fraction: 0.0,
            ..*run
        };
        render(&ahead, &mut self.scratch);
        for k in 0..CHUNK as usize {
            let (l, r) = (sample(&self.scratch, 0, k), sample(&self.scratch, 1, k));
            self.push(l, r);
        }
    }
}

/// Where `sample` is kept in a ring of `length`, a power of two.
fn ring(sample: i64, length: usize) -> usize {
    sample.rem_euclid(length as i64) as usize
}

/// Frame `k` of channel `n` (the first, for a mono buffer's second).
fn sample(buffer: &AudioBuffer, n: usize, k: usize) -> f32 {
    let n = n.min(buffer.channels().saturating_sub(1));
    buffer.channel(n).get(k).copied().unwrap_or(0.0)
}

fn floor(x: f64) -> i64 {
    x.floor() as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sine at `hz` of 48 kHz, read at places between samples by the
    /// kernel, against the sine there: the worst error, dB.
    fn worst_error_db(hz: f64) -> f64 {
        let kernel = Kernel::get();
        let sine = |t: f64| (std::f64::consts::TAU * hz / 48_000.0 * t).sin();
        let mut worst = 0.0f64;
        for step in 0..97 {
            let fraction = step as f64 / 97.0;
            for base in [1_000i64, 1_777, 2_345] {
                let read = kernel.read(fraction, |k| sine((base - (HALF as i64 - 1) + k as i64) as f64) as f32);
                worst = worst.max((f64::from(read) - sine(base as f64 + fraction)).abs());
            }
        }
        20.0 * worst.max(1e-12).log10()
    }

    #[test]
    fn the_kernel_reads_between_samples_cleanly_across_the_band() {
        // Measured: -114 dB at 100 Hz, -92 to -95 dB to 16 kHz (the
        // window's ripple; more phases change nothing), -70 dB at 20 kHz.
        for (hz, under) in [
            (100.0, -105.0),
            (1_000.0, -90.0),
            (8_000.0, -90.0),
            (16_000.0, -90.0),
            (20_000.0, -65.0),
        ] {
            let error = worst_error_db(hz);
            assert!(
                error < under,
                "{hz} Hz read between samples is off by {error:.1} dB (wanted under {under})"
            );
        }
    }

    #[test]
    fn on_a_sample_the_kernel_reads_that_sample_exactly() {
        let kernel = Kernel::get();
        let read = kernel.read(0.0, |k| k as f32 * 0.37 - 2.0);
        assert_eq!(read, (HALF - 1) as f32 * 0.37 - 2.0);
    }

    fn ramp(run: &Run, out: &mut AudioBuffer) {
        // Each sample its own place: what's read back is where it was read.
        for k in 0..run.frames as usize {
            let value = (run.position.0 + k as i64) as f32 * 1e-4;
            out.channel_mut(0)[run.offset as usize + k] += value;
            out.channel_mut(1)[run.offset as usize + k] -= value;
        }
    }

    #[test]
    fn a_run_at_a_varispeed_reads_its_exact_places_and_carries_on_across_blocks() {
        let mut history = History::new();
        let mut out = AudioBuffer::new(2, 128);
        let mut place = 4_000.0;
        for _ in 0..20 {
            out.channels_mut().for_each(|channel| channel.fill(0.0));
            let whole = place as i64;
            let run = Run {
                offset: 0,
                frames: 128,
                position: Samples(whole),
                playing: true,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.003,
                fraction: place - whole as f64,
                looping: Default::default(),
                meter: Default::default(),
            };
            history.play(&run, &mut out, ramp);
            for n in 0..128 {
                let wanted = run.exact(n) as f32 * 1e-4;
                assert!(
                    (out.channel(0)[n as usize] - wanted).abs() < 2e-5,
                    "frame {n}: {} not {wanted}",
                    out.channel(0)[n as usize]
                );
                assert!((out.channel(1)[n as usize] + wanted).abs() < 2e-5);
            }
            place = run.exact(128);
        }
    }

    #[test]
    fn rendering_is_contiguous_from_where_rate_one_left_off() {
        // Rate 1 first (kept), then varispeed: the renders carry on from
        // the sample after the last played, never again from before it.
        let mut history = History::new();
        let mut out = AudioBuffer::new(2, 64);
        let run = Run {
            offset: 0,
            frames: 64,
            position: Samples(1_000),
            playing: true,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        };
        ramp(&run, &mut out);
        history.keep(&run, &out, false);
        let mut asked = vec![];
        let varispeed = Run {
            position: Samples(1_064),
            rate: 0.999,
            ..run
        };
        history.play(&varispeed, &mut AudioBuffer::new(2, 64), |run, out| {
            asked.push(run.position.0);
            ramp(run, out);
        });
        assert_eq!(asked, [1_064], "one chunk, from the next sample");
        assert!(
            history.holds(&Run {
                position: Samples(1_128),
                ..run
            }),
            "rate 1 again reads through what's rendered ahead"
        );
    }

    #[test]
    fn pitch_kept_what_is_heard_follows_the_playhead_either_way() {
        // A ramp says which sample is heard: always within a splice's
        // reach of the playhead, faster or slower, across blocks.
        for rate in [1.001, 0.999, 1.01, 0.99] {
            let mut history = History::new();
            let mut out = AudioBuffer::new(2, 128);
            let mut place = 4_000.0;
            let mut worst = 0.0f64;
            for _ in 0..2_000 {
                out.channels_mut().for_each(|channel| channel.fill(0.0));
                let whole = place as i64;
                let run = Run {
                    offset: 0,
                    frames: 128,
                    position: Samples(whole),
                    playing: true,
                    bpm: 120.0,
                    quarters_past: 0.0,
                    metronome: false,
                    rate,
                    fraction: place - whole as f64,
                    looping: Default::default(),
                    meter: Default::default(),
                };
                history.play_kept(&run, &mut out, ramp);
                for n in 0..128 {
                    let heard = f64::from(out.channel(0)[n as usize]) * 1e4;
                    worst = worst.max((heard - run.exact(n)).abs());
                    assert!((out.channel(1)[n as usize] + out.channel(0)[n as usize]).abs() < 1e-3);
                }
                place = run.exact(128);
            }
            assert!(
                worst <= SPLICE_AFTER as f64 + 2.0,
                "at {rate}: heard {worst:.1} samples off the playhead"
            );
        }
    }

    #[test]
    fn pitch_kept_at_rate_one_on_the_playhead_is_every_sample_as_it_is() {
        let mut history = History::new();
        let mut out = AudioBuffer::new(2, 64);
        for block in 0..10 {
            out.channels_mut().for_each(|channel| channel.fill(0.0));
            let run = Run {
                offset: 0,
                frames: 64,
                position: Samples(1_000 + block * 64),
                playing: true,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            };
            history.play_kept(&run, &mut out, ramp);
            for n in 0..64 {
                assert_eq!(out.channel(0)[n as usize], (run.position.0 + i64::from(n)) as f32 * 1e-4);
            }
        }
    }
}
