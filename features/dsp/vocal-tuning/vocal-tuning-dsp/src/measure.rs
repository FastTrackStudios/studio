//! Measuring a tuned take: how far each note lands from where it was asked
//! to be, and how much of what wasn't asked for changed.

use vocal_tuning::{Note, NoteId, Tuning};

use crate::Heard;

/// One note, as the rendered take is heard again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landed {
    pub note: NoteId,
    /// Where it was asked to be, a MIDI note number.
    pub asked: f64,
    /// Where it's heard.
    pub heard: f64,
}

impl Landed {
    /// How far off it landed, in cents.
    pub fn off(&self) -> f64 {
        (self.heard - self.asked) * 100.0
    }
}

/// Where each of `tuning`'s notes is in `rendered`, the take heard again
/// after rendering. A note no longer heard as voiced is left out.
pub fn landed(tuning: &Tuning, rendered: &Heard) -> Vec<Landed> {
    tuning
        .notes
        .iter()
        .filter_map(|note: &Note| {
            let (from, to) = note.plays();
            Some(Landed {
                note: note.id,
                asked: note.pitch(),
                heard: rendered.centre(from, to)?,
            })
        })
        .collect()
}

/// Bands of the spectrum compared, a third of an octave or so each.
const BANDS: usize = 32;
/// The bands' lowest and highest frequency, in Hz.
const LOWEST: f64 = 120.0;
const HIGHEST: f64 = 12_000.0;
/// How far under a moment's loudest band, in decibels, a band isn't heard.
const UNHEARD: f64 = 60.0;

/// How different two takes of the same length sound in colour: the mean
/// difference of their spectra in bands wide enough not to see single
/// harmonics, in decibels, each moment's own level set aside. Only moments
/// where `counts` (seconds) says so. The same take is 0; a different vowel
/// is 8 or more.
pub fn colour(a: &[f32], b: &[f32], rate: f64, counts: impl Fn(f64) -> bool) -> f64 {
    let size = 2048;
    let hop = size / 2;
    let fft = realfft::RealFftPlanner::<f32>::new().plan_fft_forward(size);
    let edge = |band: usize| LOWEST * (HIGHEST / LOWEST).powf(band as f64 / BANDS as f64) * size as f64 / rate;
    let bands = |samples: &[f32]| -> Vec<f64> {
        let mut time: Vec<f32> = samples
            .iter()
            .enumerate()
            .map(|(n, x)| x * (0.5 - 0.5 * (std::f32::consts::TAU * n as f32 / size as f32).cos()))
            .collect();
        let mut bins = fft.make_output_vec();
        fft.process(&mut time, &mut bins).expect("the buffers are the plan's size");
        let levels: Vec<f64> = (0..BANDS)
            .map(|band| {
                let (from, to) = (edge(band), edge(band + 1));
                // At least two bins, so a low band isn't one harmonic or none.
                let (first, last) = (from as usize, (to.ceil() as usize).max(from as usize + 2));
                10.0 * (bins[first..last].iter().map(|bin| f64::from(bin.norm_sqr())).sum::<f64>() / (last - first) as f64 + 1e-9).log10()
            })
            .collect();
        // Nothing that far under the loudest band is heard: a band empty in
        // the recording mustn't count for the last bits in it.
        let floor = levels.iter().copied().fold(f64::MIN, f64::max) - UNHEARD;
        let levels: Vec<f64> = levels.into_iter().map(|level| level.max(floor)).collect();
        let mean = levels.iter().sum::<f64>() / BANDS as f64;
        levels.into_iter().map(|level| level - mean).collect()
    };
    let (mut sum, mut moments) = (0.0, 0.0);
    for start in (0..a.len().min(b.len()).saturating_sub(size)).step_by(hop) {
        if counts((start + hop) as f64 / rate) {
            let (a, b) = (bands(&a[start..start + size]), bands(&b[start..start + size]));
            sum += (a.iter().zip(&b).map(|(a, b)| (a - b).powi(2)).sum::<f64>() / BANDS as f64).sqrt();
            moments += 1.0;
        }
    }
    if moments > 0.0 { sum / moments } else { 0.0 }
}
