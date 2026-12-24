//! The network itself: three spectrograms on one log-frequency scale, a
//! stack of convolutions with skips, and two heads (which pitch, how sure).

use std::sync::Arc;
use std::vec;

use realfft::{RealFftPlanner, RealToComplex};

use super::{F0Frame, HOP};

static WEIGHTS: &[u8] = include_bytes!("weights.bin");

/// Log-frequency bands per spectrogram.
const BANDS: usize = 128;
/// Bands the pitch heads look at, and the pitches they choose from.
const HEAD_BANDS: usize = 96;
const PITCHES: usize = 95;

/// `channels` × `bands` rows of `frames` values each, a row being one band
/// over time (so a convolution is additions of whole rows).
struct Rows {
    channels: usize,
    bands: usize,
    frames: usize,
    data: Vec<f32>,
}

impl Rows {
    fn new(channels: usize, bands: usize, frames: usize) -> Self {
        Self {
            channels,
            bands,
            frames,
            data: vec![0.0; channels * bands * frames],
        }
    }

    fn row(&self, channel: usize, band: usize) -> &[f32] {
        let at = (channel * self.bands + band) * self.frames;
        &self.data[at..at + self.frames]
    }

    fn row_mut(&mut self, channel: usize, band: usize) -> &mut [f32] {
        let at = (channel * self.bands + band) * self.frames;
        &mut self.data[at..at + self.frames]
    }

    fn relu(mut self) -> Self {
        self.data.iter_mut().for_each(|x| *x = x.max(0.0));
        self
    }

    fn plus(mut self, other: &Rows) -> Self {
        self.data.iter_mut().zip(&other.data).for_each(|(x, y)| *x += y);
        self
    }
}

/// A convolution over bands (dilated) and frames, `same` size in time.
struct Conv {
    outputs: usize,
    inputs: usize,
    /// Taps over bands and over frames.
    taps: (usize, usize),
    dilation: usize,
    /// Zero bands before the first and after the last.
    pad: (usize, usize),
    weights: Vec<f32>,
    bias: Vec<f32>,
}

impl Conv {
    fn run(&self, input: &Rows) -> Rows {
        debug_assert_eq!(input.channels, self.inputs);
        let (over_bands, over_frames) = self.taps;
        let bands = input.bands + self.pad.0 + self.pad.1 - self.dilation * (over_bands - 1);
        let mut output = Rows::new(self.outputs, bands, input.frames);
        for channel in 0..self.outputs {
            for band in 0..bands {
                let out = output.row_mut(channel, band);
                out.fill(self.bias[channel]);
                for from in 0..self.inputs {
                    for tap in 0..over_bands {
                        let Some(at) = (band + tap * self.dilation).checked_sub(self.pad.0) else {
                            continue;
                        };
                        if at >= input.bands {
                            continue;
                        }
                        let first = ((channel * self.inputs + from) * over_bands + tap) * over_frames;
                        add_filtered(out, input.row(from, at), &self.weights[first..first + over_frames]);
                    }
                }
            }
        }
        output
    }
}

/// `out[t] += Σ taps[k] · row[t + k - taps/2]`, zeros outside the row.
fn add_filtered(out: &mut [f32], row: &[f32], taps: &[f32]) {
    if let &[before, now, after] = taps
        && row.len() >= 2
    {
        let last = row.len() - 1;
        out[0] += now * row[0] + after * row[1];
        out[last] += before * row[last - 1] + now * row[last];
        for (out, near) in out[1..last].iter_mut().zip(row.windows(3)) {
            *out += before * near[0] + now * near[1] + after * near[2];
        }
        return;
    }
    let half = taps.len() / 2;
    for (k, tap) in taps.iter().enumerate() {
        let (skip_out, skip_row) = (half.saturating_sub(k), k.saturating_sub(half));
        for (out, x) in out.iter_mut().skip(skip_out).zip(row.iter().skip(skip_row)) {
            *out += tap * x;
        }
    }
}

/// One spectrogram: an FFT size, its window, and the bins each band adds up.
struct Spectrum {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// First bin and weights, a band at a time.
    bands: Vec<(usize, Vec<f32>)>,
}

impl Spectrum {
    /// Its log magnitudes into `channel` of `out`, frames centred on hops.
    fn write(&self, audio: &[f32], out: &mut Rows, channel: usize) {
        let size = self.window.len();
        let half = size / 2;
        let (mut time, mut bins) = (self.fft.make_input_vec(), self.fft.make_output_vec());
        let mut magnitudes = vec![0.0f32; bins.len()];
        for frame in 0..out.frames {
            for (n, (x, window)) in time.iter_mut().zip(&self.window).enumerate() {
                let sample = (frame * HOP + n).checked_sub(half).and_then(|at| audio.get(at));
                *x = sample.copied().unwrap_or(0.0) * window;
            }
            self.fft.process(&mut time, &mut bins).expect("the buffers are the plan's own");
            for (magnitude, bin) in magnitudes.iter_mut().zip(&bins) {
                *magnitude = bin.norm();
            }
            for (band, (first, weights)) in self.bands.iter().enumerate() {
                let sum: f32 = weights.iter().zip(&magnitudes[*first..]).map(|(w, m)| w * m).sum();
                out.row_mut(channel, band)[frame] = (sum + 1e-8).ln();
            }
        }
    }
}

pub(super) struct Network {
    spectra: [Spectrum; 3],
    first: Conv,
    /// Pairs, each added onto what went in.
    around: [(Conv, Conv); 6],
    /// The one convolution between the first and the pairs.
    narrow: Conv,
    pitch: Conv,
    sure_view: Conv,
    /// Over frames only: rows of one band.
    sure_mix: Conv,
    sure: Conv,
    /// Each choice's pitch, Hz, as a natural log.
    log_pitches: Vec<f64>,
}

/// Reads the weights in order.
struct Reader(core::slice::ChunksExact<'static, u8>);

impl Reader {
    fn take(&mut self, count: usize) -> Vec<f32> {
        let values: Vec<f32> = self
            .0
            .by_ref()
            .take(count)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect();
        assert_eq!(values.len(), count, "weights.bin is the size the network was written for");
        values
    }

    fn spectrum(&mut self, planner: &mut RealFftPlanner<f32>, size: usize) -> Spectrum {
        let bands = (0..BANDS)
            .map(|_| {
                let head = self.take(2);
                (head[0] as usize, self.take(head[1] as usize))
            })
            .collect();
        let window = (0..size)
            .map(|n| (0.5 - 0.5 * (core::f64::consts::TAU * n as f64 / size as f64).cos()) as f32)
            .collect();
        Spectrum {
            fft: planner.plan_fft_forward(size),
            window,
            bands,
        }
    }

    fn conv(&mut self, (outputs, inputs): (usize, usize), taps: (usize, usize), dilation: usize) -> Conv {
        let weights = self.take(outputs * inputs * taps.0 * taps.1);
        let same = dilation * (taps.0 - 1) / 2;
        Conv {
            outputs,
            inputs,
            taps,
            dilation,
            pad: (same, same),
            weights,
            bias: self.take(outputs),
        }
    }
}

impl Network {
    pub(super) fn new() -> Self {
        let mut read = Reader(WEIGHTS.chunks_exact(4));
        let mut planner = RealFftPlanner::new();
        let spectra = [1024, 2048, 512].map(|size| read.spectrum(&mut planner, size));
        let first = read.conv((12, 3), (3, 3), 1);
        let mut pair = |taps, dilation| (read.conv((12, 12), taps, dilation), read.conv((12, 12), taps, dilation));
        let around = [
            pair((7, 3), 1),
            pair((7, 1), 17),
            pair((5, 1), 27),
            pair((3, 1), 40),
            pair((3, 1), 48),
            pair((7, 3), 2),
        ];
        let narrow = read.conv((4, 12), (3, 3), 1);
        let sure_view = read.conv((4, 4), (5, 1), 1);
        let pitch = read.conv((1, 4), (1, 1), 1);
        let sure_mix = read.conv((16, 5), (1, 3), 1);
        let sure = read.conv((1, 16), (1, 1), 1);
        let log_pitches = read.take(PITCHES).into_iter().map(|hz| f64::from(hz).ln()).collect();
        assert!(read.0.next().is_none(), "weights.bin holds nothing the network doesn't use");
        Self {
            spectra,
            first,
            around,
            narrow: Conv { pad: (1, 0), ..narrow },
            pitch,
            sure_view,
            sure_mix,
            sure,
            log_pitches,
        }
    }

    /// A frame per hop of `audio` (at 16 kHz).
    pub(super) fn run(&self, audio: &[f32]) -> Vec<F0Frame> {
        let frames = (audio.len() / HOP).max(1);
        let mut heard = Rows::new(3, BANDS, frames);
        for (channel, spectrum) in self.spectra.iter().enumerate() {
            spectrum.write(audio, &mut heard, channel);
        }
        let level: Vec<f32> = (0..frames)
            .map(|t| (0..3 * BANDS).map(|row| heard.data[row * frames + t]).sum::<f32>() / (3 * BANDS) as f32)
            .collect();
        let mut x = self.first.run(&heard).relu();
        for (one, two) in &self.around {
            x = two.run(&one.run(&x).relu()).plus(&x).relu();
        }
        let mut low = Rows::new(x.channels, HEAD_BANDS, frames);
        for channel in 0..x.channels {
            for band in 0..HEAD_BANDS {
                low.row_mut(channel, band).copy_from_slice(x.row(channel, band));
            }
        }
        let narrow = self.narrow.run(&low).relu();
        let choices = self.pitch.run(&narrow);
        let seen = self.sure_view.run(&narrow);
        let mut clues = Rows::new(5, 1, frames);
        for channel in 0..seen.channels {
            let most = clues.row_mut(channel, 0);
            most.fill(f32::NEG_INFINITY);
            for band in 0..seen.bands {
                most.iter_mut()
                    .zip(seen.row(channel, band))
                    .for_each(|(most, x)| *most = most.max(*x));
            }
        }
        clues.row_mut(4, 0).copy_from_slice(&level);
        let sure = self.sure.run(&self.sure_mix.run(&clues).relu());
        (0..frames)
            .map(|t| F0Frame {
                hz: self.pitch_at(&choices, t),
                confidence: 1.0 / (1.0 + (-sure.row(0, 0)[t]).exp()),
            })
            .collect()
    }

    /// The best choice at frame `t`, between it and its neighbours by how
    /// likely each is.
    fn pitch_at(&self, choices: &Rows, t: usize) -> f32 {
        let score = |choice: usize| f64::from(choices.row(0, choice)[t]);
        let best = (1..choices.bands).fold(0, |best, choice| if score(choice) > score(best) { choice } else { best });
        let near = best.saturating_sub(1)..=(best + 1).min(choices.bands - 1);
        let (sum, weights) = near.fold((0.0, 0.0), |(sum, weights), choice| {
            let weight = (score(choice) - score(best)).exp();
            (sum + weight * self.log_pitches[choice], weights + weight)
        });
        (sum / weights).exp() as f32
    }
}
