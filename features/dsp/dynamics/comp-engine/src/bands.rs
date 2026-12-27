//! Parameter translation and lock-free spectrum handoff. The control side
//! computes the spectrum from a rolling window, outside the audio callback.
use super::{AUTO_THRESHOLD, AtomicU32, MAKEUP, Ordering, SC_LEVEL, Stage, Values};
use comp::{BAND_PARAMS, BAND_START, CompressionStyle, WIDEBAND};
use dynamics_dsp::comp::{CleanLane, CompressionBand, DynamicsMode, ProCControls, SidechainSource, multiband::MultibandConfig};
use multiband_dsp::Phase;
use std::sync::atomic::AtomicUsize;

#[must_use]
pub fn multiband_config(values: &Values) -> MultibandConfig {
    let v = &values.0;
    let bands = core::array::from_fn(|i| {
        let at = BAND_START + i * BAND_PARAMS.len();
        let b = &v[at..at + BAND_PARAMS.len()];
        CompressionBand {
            controls: ProCControls {
                threshold_db: b[0],
                ratio: if comp::is_infinite_ratio(b[1]) { f64::INFINITY } else { b[1] },
                attack_ms: b[2],
                release_ms: b[3],
                knee_db: b[4],
                range_db: b[5],
                style: CompressionStyle::from_id(b[6].round() as i32),
                mode: DynamicsMode::from_id(b[7].round() as i32),
                sc_source: SidechainSource::from_id(b[9].round() as i32),
                sidechain_hp_hz: b[10],
                sidechain_lp_hz: b[11],
                auto_threshold: v[AUTO_THRESHOLD] >= 0.5,
                sc_level_db: v[SC_LEVEL],
                ..Default::default()
            },
            mix: b[8],
            solo: b[12] >= 0.5,
            mute: b[13] >= 0.5,
            bypass: b[14] >= 0.5,
        }
    });
    MultibandConfig {
        count: v[WIDEBAND].round() as usize + 1,
        phase: match v[WIDEBAND + 1].round() as usize {
            0 => Phase::Minimum,
            2 => Phase::Linear,
            _ => Phase::Dynamic,
        },
        edges: core::array::from_fn(|i| v[WIDEBAND + 2 + i]),
        bands,
        mix: values.mix(),
        parallel: values.parallel(),
        output_db: v[MAKEUP],
        lookahead_ms: v[super::LOOKAHEAD],
    }
}

impl Stage {
    /// Borrow a single-band Clean span after the preceding control changes.
    /// A refusal leaves both audio and the block meter ready for process_block.
    pub fn clean_lane<'a>(
        &'a mut self,
        left: &'a mut [f64],
        right: &'a mut [f64],
        key: Option<(&'a [f64], &'a [f64])>,
    ) -> Option<CleanLane<'a>> {
        if self.multi {
            return None;
        }
        Some(self.chain.clean_lane(left, right, key)?.with_meter(&mut self.heard))
    }

    pub fn process_block(&mut self, l: &mut [f64], r: &mut [f64], key: Option<(&[f64], &[f64])>) {
        if !self.multi {
            self.chain.process_block(l, r, key);
            if !l.is_empty() {
                self.heard.raise(&self.chain.meter());
            }
            return;
        }
        for (i, (left, right)) in l.iter_mut().zip(r).enumerate() {
            let side = key.map_or([0.; 2], |(a, b)| [a.get(i).copied().unwrap_or(0.), b.get(i).copied().unwrap_or(0.)]);
            [*left, *right] = self.bank.process_frame([*left, *right], side);
            self.heard.raise(&self.bank.meter);
        }
    }
}

const WINDOW: usize = 2048;
pub(super) struct Display {
    gr: [AtomicU32; 6],
    ring: Box<[AtomicU32]>,
    rate: AtomicU32,
    cursor: AtomicUsize,
}
impl Default for Display {
    fn default() -> Self {
        Self {
            gr: Default::default(),
            rate: Default::default(),
            cursor: Default::default(),
            ring: (0..WINDOW).map(|_| AtomicU32::default()).collect(),
        }
    }
}
impl Display {
    pub fn publish(&self, l: &[f64], r: &[f64], rate: f64, gr: [f64; 6]) {
        for (dst, x) in self.gr.iter().zip(gr) {
            dst.store((x as f32).to_bits(), Ordering::Relaxed);
        }
        self.rate.store(rate as u32, Ordering::Relaxed);
        let mut pos = self.cursor.load(Ordering::Relaxed);
        for (a, b) in l.iter().zip(r) {
            self.ring[pos].store((f64::midpoint(*a, *b) as f32).to_bits(), Ordering::Relaxed);
            pos = (pos + 1) % WINDOW;
        }
        self.cursor.store(pos, Ordering::Release);
    }
    pub fn reductions(&self) -> [f32; 6] {
        self.gr.each_ref().map(|g| f32::from_bits(g.load(Ordering::Relaxed)))
    }
    pub fn spectrum(&self) -> Vec<f32> {
        let pos = self.cursor.load(Ordering::Acquire);
        let rate = f64::from(self.rate.load(Ordering::Relaxed));
        if rate == 0. {
            return Vec::new();
        }
        let samples: Vec<_> = (0..WINDOW)
            .map(|i| f32::from_bits(self.ring[(i + pos) % WINDOW].load(Ordering::Relaxed)))
            .collect();
        dynamics_dsp::comp::multiband::spectrum(&samples, rate)
    }
}
