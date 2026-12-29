//! What a panel draws of the EQ while it plays: each band's gain as its
//! dynamics have moved it and the level that moves it, and the spectra in,
//! out and at the key. The audio thread writes them only while somebody
//! reads ([`eq_dsp::analyzer::AudioFeed::is_watched`]).

use super::*;
use dsp_core::audio::spectrum::spread;
use std::sync::atomic::AtomicU32;

/// Points across a spectrum, 20 Hz to 20 kHz evenly in octaves: about one
/// for every two pixels of the graph, so that a tone stands as a peak and
/// not as a hill.
pub const SPECTRUM_BINS: usize = 480;
/// How wide the spectra are smoothed, in octaves: enough to calm the noise
/// between tones, too little to run two tones into one.
const SMOOTHED_OCTAVES: f32 = 1.0 / 24.0;
/// What a level reads when there's nothing to say.
const SILENT_DB: f32 = -120.0;
/// How often a reader is taken to look while no sound has played since it
/// last did.
const AT_REST_HZ: f32 = 30.0;

/// The audio thread's readings, one per band.
pub struct Bands {
    gain_db: [AtomicU32; BANDS],
    trigger_db: [AtomicU32; BANDS],
    threshold_db: [AtomicU32; BANDS],
    /// Frames played while watched: the reader's clock.
    played: AtomicU64,
}

impl Bands {
    pub(crate) fn new() -> Self {
        let at = |db: f32| std::array::from_fn(|_| AtomicU32::new(db.to_bits()));
        Self {
            gain_db: at(0.0),
            trigger_db: at(SILENT_DB),
            threshold_db: at(0.0),
            played: AtomicU64::new(0),
        }
    }

    /// Real-time safe: the stage's readings after `frames` of it.
    pub(crate) fn publish(&self, stage: &Stage, frames: usize) {
        for band in 0..BANDS {
            // A hardware model plays none of the bands.
            let now = if stage.model == 0 {
                stage.parametric.band_reading(band)
            } else {
                Default::default()
            };
            let store = |to: &AtomicU32, db: f64| to.store((db as f32).to_bits(), Ordering::Relaxed);
            store(&self.gain_db[band], now.gain_db);
            store(
                &self.trigger_db[band],
                now.trigger_db.unwrap_or(f64::from(SILENT_DB)).max(f64::from(SILENT_DB)),
            );
            store(&self.threshold_db[band], now.threshold_db.unwrap_or(0.0));
        }
        self.played.fetch_add(frames as u64, Ordering::Relaxed);
    }
}

/// One look at the EQ ([`Reader::read`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Readings {
    /// Each band's gain now, dB: the set gain and what its dynamics add.
    pub gain_db: [f32; BANDS],
    /// The level each band's dynamics hear, dB (−120 for a band that is
    /// static, spectral or off).
    pub trigger_db: [f32; BANDS],
    /// The threshold that level is held against, dB: the learned one on
    /// Auto (0 where there's no trigger level).
    pub threshold_db: [f32; BANDS],
    /// [`SPECTRUM_BINS`] levels, dB, after the EQ, before it, and at its key.
    pub output_db: Vec<f32>,
    pub input_db: Vec<f32>,
    pub sidechain_db: Vec<f32>,
}

impl Readings {
    /// These by the names a face's meters bind (`effect-schemas`).
    #[must_use]
    pub fn feeds(&self) -> Vec<(String, Vec<f64>)> {
        let wide = |values: &[f32]| values.iter().copied().map(f64::from).collect::<Vec<_>>();
        let mut feeds = vec![
            ("spectrum".to_string(), wide(&self.output_db)),
            ("spectrum_input".to_string(), wide(&self.input_db)),
            ("spectrum_sidechain".to_string(), wide(&self.sidechain_db)),
        ];
        for band in 0..BANDS {
            for (name, values) in [
                ("band_gain", &self.gain_db),
                ("band_trigger", &self.trigger_db),
                ("band_threshold", &self.threshold_db),
            ] {
                feeds.push((eq::band_id(name, band), vec![f64::from(values[band])]));
            }
        }
        feeds
    }
}

/// Reads the EQ for a panel, off the audio thread. Each look keeps the
/// audio thread measuring for the next half second or so.
pub struct Reader {
    analyzer: Arc<Analyzer>,
    bands: Arc<Bands>,
    /// The values as last set or automated.
    values: Box<dyn Fn() -> Values + Send + Sync>,
    rate: f64,
    /// The bands' clock at the last look.
    looked: AtomicU64,
}

impl Reader {
    /// The EQ now. The analyser reads as the `analyzer_*` parameters say.
    #[must_use]
    pub fn read(&self) -> Readings {
        let played = self.bands.played.load(Ordering::Relaxed);
        let since = played.saturating_sub(self.looked.swap(played, Ordering::Relaxed));
        let hz = if since == 0 {
            AT_REST_HZ
        } else {
            (self.rate / since as f64) as f32
        };
        self.analyzer
            .set_settings((self.values)().analyzer(eq_dsp::analyzer::AnalyzerSettings {
                show_pre: true,
                show_post: true,
                show_external: true,
                smoothing_oct: SMOOTHED_OCTAVES,
                ..self.analyzer.settings()
            }));
        self.analyzer.tick(hz.clamp(5.0, 240.0));
        let seen = self.analyzer.snapshot();
        let read = |from: &[AtomicU32; BANDS]| std::array::from_fn(|band| f32::from_bits(from[band].load(Ordering::Relaxed)));
        Readings {
            gain_db: read(&self.bands.gain_db),
            trigger_db: read(&self.bands.trigger_db),
            threshold_db: read(&self.bands.threshold_db),
            output_db: spread(&seen.freq_hz, &seen.post_db, SPECTRUM_BINS),
            input_db: spread(&seen.freq_hz, &seen.pre_db, SPECTRUM_BINS),
            sidechain_db: spread(&seen.ext_freq_hz, &seen.ext_db, SPECTRUM_BINS),
        }
    }
}

impl EqController {
    /// What a panel reads while it's open.
    #[must_use]
    pub fn reader(&self) -> Reader {
        let (held, events) = (self.held.clone(), self.control_events.lock().clone());
        Reader {
            analyzer: self.analyzer(),
            bands: Arc::clone(&self.live.lock()),
            values: Box::new(move || events.read(held.lock().0.values)),
            rate: self.control_latency_info.lock().1,
            looked: AtomicU64::new(0),
        }
    }
}
