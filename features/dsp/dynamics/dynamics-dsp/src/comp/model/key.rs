//! The detector's key on its way in: its level, then its EQ. A band
//! switched, or a cut given another slope, fades over from the EQ as it was,
//! so a compressor quick enough to follow its key's every move doesn't click.

use super::levels::Glide;
use super::{ProCControls, SidechainBand, SidechainFilterBank, db_gain};
use ::comp::SC_EQ_BANDS;

/// How long one EQ takes to give way to the next.
const SWITCH_SECONDS: f64 = 0.01;

/// The key's level and EQ, playing.
#[derive(Debug, Clone)]
pub(in crate::comp) struct KeyPath {
    level_db: Glide,
    gain: f64,
    now: SidechainFilterBank,
    /// The EQ before the last switch, and how much of it is left, 0 to 1.
    leaving: SidechainFilterBank,
    much: f64,
    /// The bands as set: a switch during a fade waits for its end.
    wanted: [SidechainBand; SC_EQ_BANDS],
}

fn switched(a: &[SidechainBand; SC_EQ_BANDS], b: &[SidechainBand; SC_EQ_BANDS]) -> bool {
    a.iter().zip(b).any(|(a, b)| a.on != b.on || a.slope != b.slope)
}

impl KeyPath {
    pub(in crate::comp) fn new(filters: SidechainFilterBank, level_db: f64) -> Self {
        Self {
            level_db: Glide::resting_at(level_db),
            gain: db_gain(level_db),
            wanted: filters.bands,
            leaving: SidechainFilterBank::bypassed(),
            much: 0.0,
            now: filters,
        }
    }

    pub(in crate::comp) fn configure(&mut self, c: &ProCControls, sample_rate: f64) {
        self.level_db.aim(c.sc_level_db, sample_rate);
        self.wanted = c.sc_eq;
        let mut playing = *c;
        if (self.now.sample_rate - sample_rate).abs() > 0.01 {
            // Every filter starts over.
            self.much = 0.0;
        } else if switched(&self.wanted, &self.now.bands) {
            if self.much > 0.0 {
                for (band, now) in playing.sc_eq.iter_mut().zip(&self.now.bands) {
                    (band.on, band.slope) = (now.on, now.slope);
                }
            } else {
                self.fade();
            }
        }
        self.now.update_from_controls(&playing, sample_rate, false);
    }

    fn fade(&mut self) {
        self.leaving = self.now.clone();
        self.much = 1.0;
    }

    pub(in crate::comp) fn reset(&mut self) {
        self.settle();
        self.now.reset();
    }

    /// As set at once: whatever was on its way wasn't playing.
    pub(in crate::comp) fn settle(&mut self) {
        self.level_db.snap();
        self.gain = db_gain(self.level_db.now());
        self.much = 0.0;
        let wanted = self.wanted;
        self.now.set_bands(&wanted, false);
    }

    #[inline]
    pub(in crate::comp) fn tick(&mut self, [left, right]: [f64; 2]) -> [f64; 2] {
        // Nothing to do to it, as mostly: a gain of 1 on the pair, just
        // written a side at a time, would wait for both.
        if self.much == 0.0 && self.level_db.rests_at(0.0) {
            return self.now.tick(left, right);
        }
        self.moved(left, right)
    }

    #[inline(never)]
    fn moved(&mut self, left: f64, right: f64) -> [f64; 2] {
        if self.level_db.is_moving() {
            self.gain = db_gain(self.level_db.step());
        }
        let key = [left * self.gain, right * self.gain];
        let heard = self.now.tick(key[0], key[1]);
        if self.much > 0.0 { self.faded(key, heard) } else { heard }
    }

    #[cold]
    #[inline(never)]
    fn faded(&mut self, key: [f64; 2], heard: [f64; 2]) -> [f64; 2] {
        let gone = self.leaving.tick(key[0], key[1]);
        let heard = core::array::from_fn(|ch| self.much.mul_add(gone[ch] - heard[ch], heard[ch]));
        self.much = (self.much - 1.0 / (SWITCH_SECONDS * self.now.sample_rate)).max(0.0);
        if self.much == 0.0 && switched(&self.wanted, &self.now.bands) {
            self.fade();
            let wanted = self.wanted;
            self.now.set_bands(&wanted, false);
        }
        heard
    }

    pub(in crate::comp) fn magnitude_db(&self, freq_hz: f64, sample_rate: f64) -> f64 {
        self.now.magnitude_db(freq_hz, sample_rate)
    }
}
