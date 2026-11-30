// This file is an altered Rust port of WDL's resample.h / resample.cpp.
// It is not the original software: it was translated to Rust and changed
// (see "Deviations" below) by FastTrack Studios.
//
// The original's notice, kept as its licence requires:
//
//     WDL - resample.cpp
//     Copyright (C) 2010 and later Cockos Incorporated
//
//     This software is provided 'as-is', without any express or implied
//     warranty.  In no event will the authors be held liable for any damages
//     arising from the use of this software.
//
//     Permission is granted to anyone to use this software for any purpose,
//     including commercial applications, and to alter it and redistribute it
//     freely, subject to the following restrictions:
//
//     1. The origin of this software must not be misrepresented; you must not
//        claim that you wrote the original software. If you use this software
//        in a product, an acknowledgment in the product documentation would be
//        appreciated but is not required.
//     2. Altered source versions must be plainly marked as such, and must not be
//        misrepresented as being the original software.
//     3. This notice may not be removed or altered from any source distribution.
//
//     You may also distribute this software under the LGPL v2 or later.

//! Sample-rate conversion and varispeed: a port of Cockos WDL's
//! `WDL_Resampler`, the resampler behind REAPER's playback modes.
//!
//! One [`Resampler`] converts one interleaved stream of a fixed channel
//! count. Its modes are REAPER's ([`Mode`]): point sampling, linear
//! interpolation (optionally with the IIR pre/post filter), and windowed-sinc
//! (Blackman-Harris × sinc) of 16 to 768 points, interpolated between
//! `oversize` sub-sample phases of the kernel.
//!
//! The call sequence is WDL's:
//!
//! 1. [`Resampler::prepare`] with the output frames wanted (or, in feed mode,
//!    the input frames you have) returns the input slice to fill;
//! 2. write up to that many interleaved frames into it;
//! 3. [`Resampler::resample_out`] with the frames written and the output
//!    room returns the frames produced. Writing fewer frames than asked for
//!    flushes: the rest is padded with silence so every valid output sample
//!    comes out, and only those are counted.
//!
//! The output is time-aligned with the input: output frame `n` is the input
//! at `n × rate_in / rate_out` (the sinc modes pre-fill half a kernel of
//! silence for that). [`Resampler::current_latency`] is how much received
//! input has not been converted yet.
//!
//! # Deviations from WDL
//!
//! - The channel count is fixed at construction.
//! - Every buffer is allocated in [`Resampler::new`], sized for
//!   `max_frames` per call at up to `max_ratio`; nothing allocates after it.
//!   A request past that capacity is clamped (where WDL halved a request its
//!   allocation failed on).
//! - The mode is fixed at construction too (it decides those sizes).
//! - Samples are `f32` (WDL's default is `double`); the sinc coefficients are
//!   `f32` as in WDL, and every sum accumulates in `f64`.
//! - Calling [`Resampler::resample_out`] with more frames than
//!   [`Resampler::prepare`] asked for takes only those asked for (WDL ran the
//!   pre-filter over the extra).

// `suboptimal_flops` fires only where `std` provides `mul_add`; the sums are
// WDL's, in its order, and `no_std` has no fused multiply-add.
#![allow(clippy::suboptimal_flops, reason = "WDL's sums, kept as written")]

mod filter;
mod lowpass;
#[cfg(test)]
mod tests;

use alloc::vec;
use alloc::vec::Vec;

use dsp_core::num::{count_to_f64, f64_to_index};

use filter::PrePostFilter;
use lowpass::LowPass;

/// The sinc kernel's sub-sample phases when a preset doesn't say: WDL's and
/// REAPER's default.
pub const DEFAULT_SINC_OVERSIZE: usize = 32;

/// WDL's cap on the kernel length and the phase count.
const MAX_SINC: usize = 8192;

/// A resampling quality, as REAPER offers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Point sampling: the nearest earlier input sample. Retro, aliased.
    Point,
    /// Linear interpolation between neighbouring input samples.
    Linear,
    /// Linear interpolation inside one IIR low-pass stage before and after.
    FastIir,
    /// Linear interpolation inside two IIR low-pass stages before and after.
    FastIir2,
    /// 16-point windowed sinc.
    Sinc16,
    /// 64-point windowed sinc: the engine's default.
    #[default]
    Sinc64,
    /// 192-point windowed sinc.
    Sinc192,
    /// 384-point windowed sinc.
    Sinc384,
    /// 512-point windowed sinc.
    Sinc512,
    /// 768-point windowed sinc.
    Sinc768,
}

impl Mode {
    /// Every mode, cheapest first.
    pub const ALL: [Self; 10] = [
        Self::Point,
        Self::Linear,
        Self::FastIir,
        Self::FastIir2,
        Self::Sinc16,
        Self::Sinc64,
        Self::Sinc192,
        Self::Sinc384,
        Self::Sinc512,
        Self::Sinc768,
    ];

    /// The WDL `SetMode` arguments this mode stands for.
    #[must_use]
    pub const fn settings(self) -> Settings {
        let (interp, filter_count, sinc_size) = match self {
            Self::Point => (false, 0, 0),
            Self::Linear => (true, 0, 0),
            Self::FastIir => (true, 1, 0),
            Self::FastIir2 => (true, 2, 0),
            Self::Sinc16 => (true, 0, 16),
            Self::Sinc64 => (true, 0, 64),
            Self::Sinc192 => (true, 0, 192),
            Self::Sinc384 => (true, 0, 384),
            Self::Sinc512 => (true, 0, 512),
            Self::Sinc768 => (true, 0, 768),
        };
        Settings {
            interp,
            filter_count,
            sinc_size,
            sinc_oversize: DEFAULT_SINC_OVERSIZE,
        }
    }

    /// The name a menu shows.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Point => "Point sampling",
            Self::Linear => "Linear interpolation",
            Self::FastIir => "Fast (IIR + linear interpolation)",
            Self::FastIir2 => "Fast (IIR2 + linear interpolation)",
            Self::Sinc16 => "Medium (16pt sinc)",
            Self::Sinc64 => "Good (64pt sinc)",
            Self::Sinc192 => "Better (192pt sinc)",
            Self::Sinc384 => "Best (384pt sinc)",
            Self::Sinc512 => "HQ (512pt sinc)",
            Self::Sinc768 => "Extreme HQ (768pt sinc)",
        }
    }
}

/// WDL's `SetMode` arguments, for a mode no preset covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Settings {
    /// Linear interpolation (`true`) or point sampling, when not sinc.
    pub interp: bool,
    /// IIR low-pass stages before and after, when not sinc.
    pub filter_count: usize,
    /// Sinc kernel length in input samples; below 4 means no sinc. Even,
    /// at most 8192.
    pub sinc_size: usize,
    /// Sub-sample phases of the sinc kernel, 1 to 8192.
    pub sinc_oversize: usize,
}

impl Settings {
    /// `SetMode`'s normalisation: (sinc size, oversize, filter count, interp).
    fn normalised(self) -> (usize, usize, usize, bool) {
        let sinc_size = if self.sinc_size >= 4 {
            if self.sinc_size > MAX_SINC {
                MAX_SINC
            } else {
                self.sinc_size & !1
            }
        } else {
            0
        };
        let oversize = if sinc_size > 0 {
            self.sinc_oversize.clamp(1, MAX_SINC)
        } else {
            1
        };
        let filter_count = if sinc_size > 0 { 0 } else { self.filter_count };
        (
            sinc_size,
            oversize,
            filter_count,
            self.interp && sinc_size == 0,
        )
    }
}

/// One stream's resampler: WDL's `WDL_Resampler`, preallocated.
#[derive(Clone, Debug)]
pub struct Resampler {
    channels: usize,
    sinc_size: usize,
    interp: bool,
    feed_mode: bool,
    filter_pos: f32,
    filter_q: f32,
    rate_in: f64,
    rate_out: f64,
    ratio: f64,
    fracpos: f64,
    lowpass: LowPass,
    pre: Option<PrePostFilter>,
    post: Option<PrePostFilter>,
    /// `m_rsinbuf`: interleaved input, `held` frames of it valid.
    buf: Vec<f32>,
    /// `m_samples_in_rsinbuf`.
    held: usize,
    /// `m_last_requested`.
    last_requested: usize,
    /// `m_filtlatency`: the silent frames the sinc pre-fill added.
    filt_latency: usize,
    /// The most frames `held` plus a request may reach.
    request_cap: usize,
}

impl Resampler {
    /// A resampler in `mode` for `channels` interleaved channels, able to
    /// take requests of up to `max_frames` at rates up to `max_ratio`
    /// (input rate over output rate). Rates start at 44.1 kHz both ways.
    #[must_use]
    pub fn new(mode: Mode, channels: usize, max_frames: usize, max_ratio: f64) -> Self {
        Self::with_settings(mode.settings(), channels, max_frames, max_ratio)
    }

    /// [`Resampler::new`] with WDL's `SetMode` arguments spelled out.
    #[must_use]
    pub fn with_settings(
        settings: Settings,
        channels: usize,
        max_frames: usize,
        max_ratio: f64,
    ) -> Self {
        let channels = channels.max(1);
        let (sinc_size, oversize, filter_count, interp) = settings.normalised();
        let max_ratio = if max_ratio.is_finite() && max_ratio > 1.0 {
            max_ratio
        } else {
            1.0
        };
        let scaled = f64_to_index(libm::ceil(max_ratio * count_to_f64(max_frames)));
        let request_cap = scaled
            .saturating_add(4)
            .saturating_add(sinc_size.saturating_mul(2));
        // Room for a full request, and the flush's padding past it:
        // `(last_requested - frames_in) * 2 + sinc_size * 2`.
        let frames = request_cap
            .saturating_mul(3)
            .saturating_add(sinc_size.saturating_mul(2));
        let filter = (filter_count > 0).then(|| PrePostFilter::new(filter_count, channels));
        let mut resampler = Self {
            channels,
            sinc_size,
            interp,
            feed_mode: false,
            filter_pos: 0.693,
            filter_q: 0.707,
            rate_in: 44_100.0,
            rate_out: 44_100.0,
            ratio: 1.0,
            fracpos: 0.0,
            lowpass: LowPass::new(sinc_size, oversize),
            pre: filter.clone(),
            post: filter,
            buf: vec![0.0; frames.saturating_mul(channels)],
            held: 0,
            last_requested: 0,
            filt_latency: 0,
            request_cap,
        };
        resampler.reset(0.0);
        resampler
    }

    /// The interleaved channel count.
    #[must_use]
    pub const fn channels(&self) -> usize {
        self.channels
    }

    /// The input over output rate.
    #[must_use]
    pub const fn ratio(&self) -> f64 {
        self.ratio
    }

    /// The low-pass corner and Q of the IIR pre/post filter (the non-sinc
    /// modes with a filter count). WDL's defaults are 0.693 and 0.707.
    pub const fn set_filter_parms(&mut self, filter_pos: f32, filter_q: f32) {
        self.filter_pos = filter_pos;
        self.filter_q = filter_q;
    }

    /// Feed mode: [`Resampler::prepare`] takes the input frames you have,
    /// not the output frames you want.
    pub const fn set_feed_mode(&mut self, input_driven: bool) {
        self.feed_mode = input_driven;
    }

    /// Drops every held sample and starts again at `fracpos` (a sub-sample
    /// input offset, normally 0): for a seek or any other discontinuity.
    pub fn reset(&mut self, fracpos: f64) {
        self.last_requested = 0;
        self.filt_latency = 0;
        self.fracpos = fracpos;
        self.held = 0;
        self.lowpass.reset();
        if let Some(filter) = self.pre.as_mut() {
            filter.reset();
        }
        if let Some(filter) = self.post.as_mut() {
            filter.reset();
        }
    }

    /// The input and output sample rates (or any two numbers in their
    /// ratio: varispeed is `set_rates(rate × source_rate, output_rate)`).
    /// Each is at least 1.
    #[expect(clippy::float_cmp, reason = "WDL's test: only a changed rate rebuilds")]
    pub fn set_rates(&mut self, rate_in: f64, rate_out: f64) {
        let rate_in = if rate_in < 1.0 { 1.0 } else { rate_in };
        let rate_out = if rate_out < 1.0 { 1.0 } else { rate_out };
        if rate_in != self.rate_in || rate_out != self.rate_out {
            self.rate_in = rate_in;
            self.rate_out = rate_out;
            self.ratio = rate_in / rate_out;
            self.lowpass.rates_changed();
        }
    }

    /// Lets the sinc cutoff (which follows the ratio when downsampling)
    /// move by up to `relative` of itself before the table is rebuilt: for
    /// varispeed, whose ratio wobbles by a hair every block. 0 (the
    /// default) rebuilds on any change, as WDL does. The cutoff keeps 3 %
    /// of headroom below Nyquist, so a tolerance well under that costs
    /// nothing audible.
    pub const fn set_cutoff_tolerance(&mut self, relative: f64) {
        self.lowpass.set_tolerance(relative);
    }

    /// The input received at or after the position the next output frame
    /// plays, in input frames (fractional). The next output plays the
    /// input frame `received − pending_input()`, counting from the first
    /// frame fed after a [`Resampler::reset`].
    #[must_use]
    pub fn pending_input(&self) -> f64 {
        count_to_f64(self.held) - count_to_f64(self.filt_latency) - self.fracpos
    }

    /// Input received but not yet converted to output, in seconds of input.
    #[must_use]
    pub fn current_latency(&self) -> f64 {
        let frames = count_to_f64(self.held) - count_to_f64(self.filt_latency);
        (frames / self.rate_in).max(0.0)
    }

    /// Asks for input: `frames` is the output frames wanted (or, in feed
    /// mode, the input frames you have). Returns the interleaved slice to
    /// write the input into; its length over the channel count is how many
    /// frames to write.
    pub fn prepare(&mut self, frames: usize) -> &mut [f32] {
        if let Some(filter) = self.pre.as_mut() {
            filter.set_parms(
                1.0 / self.ratio,
                f64::from(self.filter_pos),
                f64::from(self.filter_q),
            );
        }
        if let Some(filter) = self.post.as_mut() {
            filter.set_parms(
                self.ratio,
                f64::from(self.filter_pos),
                f64::from(self.filter_q),
            );
        }

        let fsize = if self.sinc_size > 1 {
            self.sinc_size
        } else {
            0
        };
        let hfs = fsize / 2;
        let prefill = hfs.saturating_sub(1);
        if hfs > 1 && self.held < prefill {
            self.filt_latency = self
                .filt_latency
                .saturating_add(prefill.saturating_sub(self.held));
            self.held = prefill;
            let end = prefill.saturating_mul(self.channels);
            if let Some(head) = self.buf.get_mut(..end) {
                head.fill(0.0);
            }
        }

        let wanted = if self.feed_mode {
            frames
        } else {
            f64_to_index(self.ratio * count_to_f64(frames))
                .saturating_add(4)
                .saturating_add(fsize)
                .saturating_sub(self.held)
        };
        let room = self.request_cap.saturating_sub(self.held);
        let wanted = wanted.min(room);
        self.last_requested = wanted;

        let start = self.held.saturating_mul(self.channels);
        let end = start.saturating_add(wanted.saturating_mul(self.channels));
        self.buf.get_mut(start..end).unwrap_or_default()
    }

    /// Converts: `frames_in` is how many frames were written into the slice
    /// [`Resampler::prepare`] returned (fewer than it asked for flushes),
    /// `out` the interleaved output and `frames_out` the most frames to
    /// write there. Returns the frames written.
    pub fn resample_out(&mut self, out: &mut [f32], frames_in: usize, frames_out: usize) -> usize {
        let nch = self.channels;
        let frames_out = frames_out.min(out.len().checked_div(nch).unwrap_or(0));
        let taken = frames_in.min(self.last_requested);

        if taken > 0
            && let Some(filter) = self.pre.as_mut()
        {
            let start = self.held.saturating_mul(nch);
            let end = start.saturating_add(taken.saturating_mul(nch));
            if let Some(fresh) = self.buf.get_mut(start..end) {
                filter.apply(fresh, nch);
            }
        }

        // Prevents the caller from corrupting the internal state.
        self.held = self.held.saturating_add(taken);
        let mut avail = self.held;

        if frames_in < self.last_requested {
            // Flush: pad with silence so every valid sample can come out.
            let pad = self
                .last_requested
                .saturating_sub(frames_in)
                .saturating_mul(2)
                .saturating_add(self.sinc_size.saturating_mul(2));
            let start = self.held.saturating_mul(nch);
            let end = start.saturating_add(pad.saturating_mul(nch));
            if let Some(tail) = self.buf.get_mut(start..end) {
                tail.fill(0.0);
                avail = self.held.saturating_add(pad);
            }
        }

        let mut srcpos = self.fracpos;
        let step = self.ratio;
        let mut outlatadj = 0.0;
        let mut ideal = false;
        let out = out
            .get_mut(..frames_out.saturating_mul(nch))
            .unwrap_or_default();
        let input = self
            .buf
            .get(..avail.saturating_mul(nch))
            .unwrap_or_default();

        let ret = if self.sinc_size > 0 {
            let filtpos = if self.ratio > 1.0 {
                1.0 / (self.ratio * 1.03)
            } else {
                1.0
            };
            ideal = self.lowpass.build(
                filtpos,
                Rates {
                    rate_in: self.rate_in,
                    rate_out: self.rate_out,
                    ratio: self.ratio,
                },
                self.fracpos,
            );
            let kernel = self.lowpass.kernel();
            outlatadj = count_to_f64(kernel.size / 2) - 1.0;
            sinc_loop(&kernel, ideal, input, avail, out, nch, &mut srcpos, step)
        } else if self.interp {
            linear_loop(input, avail, out, nch, &mut srcpos, step)
        } else {
            point_loop(input, avail, out, nch, &mut srcpos, step)
        };
        let mut ret = ret;

        if ret > 0
            && let Some(filter) = self.post.as_mut()
            && let Some(produced) = out.get_mut(..ret.saturating_mul(nch))
        {
            filter.apply(produced, nch);
        }

        if ret > 0 && avail > self.held {
            // We had to pad: count only the samples the real input made.
            let adj = (srcpos - count_to_f64(self.held) + outlatadj) / step;
            if adj > 0.0 {
                ret = ret.saturating_sub(f64_to_index(adj + 0.5));
            }
        }

        let consumed = f64_to_index(srcpos).min(self.held);
        self.fracpos = srcpos - count_to_f64(consumed);
        if self.sinc_size > 0 && ideal {
            let oversize = count_to_f64(self.lowpass.oversize());
            self.fracpos = libm::floor(oversize * self.fracpos + 0.5) / oversize;
        }

        self.held = self.held.saturating_sub(consumed);
        if self.held > 0 {
            let from = consumed.saturating_mul(nch);
            let to = from.saturating_add(self.held.saturating_mul(nch));
            if to <= self.buf.len() {
                self.buf.copy_within(from..to, 0);
            }
        }
        ret
    }
}

/// The rates the ideal-table logic reads.
#[derive(Clone, Copy, Debug)]
struct Rates {
    rate_in: f64,
    rate_out: f64,
    ratio: f64,
}

/// The sinc modes' output loop: one kernel per output frame.
#[expect(
    clippy::too_many_arguments,
    reason = "the loop's state, kept flat for the hot path"
)]
fn sinc_loop(
    kernel: &lowpass::Kernel<'_>,
    ideal: bool,
    input: &[f32],
    avail: usize,
    out: &mut [f32],
    nch: usize,
    srcpos: &mut f64,
    step: f64,
) -> usize {
    let mut ret = 0_usize;
    if kernel.size == 0 {
        return ret;
    }
    for frame in out.chunks_exact_mut(nch) {
        let ipos = f64_to_index(*srcpos);
        // WDL: `if (ipos >= filtlen-1) break;` with `filtlen = avail - filtsz`.
        if ipos.saturating_add(kernel.size).saturating_add(1) >= avail {
            break;
        }
        let start = ipos.saturating_mul(nch);
        let end = start.saturating_add(kernel.size.saturating_mul(nch));
        let Some(window) = input.get(start..end) else {
            break;
        };
        let frac = *srcpos - count_to_f64(ipos);
        if ideal {
            kernel.sample_nearest(frame, window, frac);
        } else {
            kernel.sample(frame, window, frac);
        }
        *srcpos += step;
        ret = ret.saturating_add(1);
    }
    ret
}

/// Point sampling's output loop.
fn point_loop(
    input: &[f32],
    avail: usize,
    out: &mut [f32],
    nch: usize,
    srcpos: &mut f64,
    step: f64,
) -> usize {
    let mut ret = 0_usize;
    for frame in out.chunks_exact_mut(nch) {
        let ipos = f64_to_index(*srcpos);
        if ipos >= avail {
            break;
        }
        let start = ipos.saturating_mul(nch);
        let Some(source) = input.get(start..start.saturating_add(nch)) else {
            break;
        };
        frame.copy_from_slice(source);
        *srcpos += step;
        ret = ret.saturating_add(1);
    }
    ret
}

/// Linear interpolation's output loop.
fn linear_loop(
    input: &[f32],
    avail: usize,
    out: &mut [f32],
    nch: usize,
    srcpos: &mut f64,
    step: f64,
) -> usize {
    let mut ret = 0_usize;
    for frame in out.chunks_exact_mut(nch) {
        let ipos = f64_to_index(*srcpos);
        if ipos.saturating_add(1) >= avail {
            break;
        }
        let frac = *srcpos - count_to_f64(ipos);
        let ifrac = 1.0 - frac;
        let start = ipos.saturating_mul(nch);
        let Some(pair) = input.get(start..start.saturating_add(nch.saturating_mul(2))) else {
            break;
        };
        let (now, next) = pair.split_at(nch);
        for ((sample, a), b) in frame.iter_mut().zip(now).zip(next) {
            *sample = dsp_core::num::narrow(f64::from(*a) * ifrac + f64::from(*b) * frac);
        }
        *srcpos += step;
        ret = ret.saturating_add(1);
    }
    ret
}
