//! Bass Channel. The low path is mono, the upper paths share the cabinet.
//! All three meet at the six-band equalizer.
#![forbid(unsafe_code)]
mod cab;
mod drive;
mod dynamic;
mod gate;
mod low;
pub mod pack;
mod splice;
mod weights;

use amp_sim_dsp::Convolver;
use bass_channel::{DEFAULTS, Values};
use eq_dsp::FilterProcessor;
use gate::Gate;
use pitch_dsp::spectral::SpectralShifter;

struct Side {
    gate: Gate,
    lookahead: Box<[f64]>,
    cursor: usize,
    dry: [f64; 6],
    pitch: SpectralShifter,
    splice: splice::Splicer,
    mid: drive::Drive,
    high: drive::Drive,
}
impl Side {
    fn new(rate: f64) -> Self {
        let mut pitch = SpectralShifter::with_max_frame(SpectralShifter::frame_for(2048, rate));
        pitch.fft_size = 2048;
        pitch.mix = 1.;
        pitch.update(rate);
        Self {
            pitch,
            splice: splice::Splicer::new(rate),
            gate: Gate::new(rate),
            lookahead: vec![0.; (Gate::window(rate) - 1).max(1)].into_boxed_slice(),
            cursor: 0,
            dry: [0.; 6],
            mid: drive::Drive::new(rate, false),
            high: drive::Drive::new(rate, true),
        }
    }
    fn prepare(&mut self, input: f64, v: &Values) -> f64 {
        // The envelope follows the raw input even with the gate bypassed.
        // Keep the delay constant across automation and input gain changes.
        self.gate.tick(input, v[3]);
        let delayed = std::mem::replace(&mut self.lookahead[self.cursor], input);
        self.cursor = (self.cursor + 1) % self.lookahead.len();
        let sample = if v[2] >= 0.5 { delayed * self.gate.gain } else { delayed };
        if v[4].round() == 0. {
            sample
        } else if v[40] >= 0.5 {
            self.splice.tick(sample)
        } else {
            self.pitch.tick(sample)
        }
    }
    fn driven(&mut self, x: f64, v: &Values, levels: &[f64; 5]) -> f64 {
        let mid = if v[10] >= 0.5 { self.mid.process(x) * levels[3] } else { 0. };
        let high = if v[13] >= 0.5 { self.high.process(x) * levels[4] } else { 0. };
        mid + high
    }
}

pub struct Channel {
    rate: f64,
    values: Values,
    levels: [f64; 5],
    sides: [Side; 2],
    history: [[f64; 2]; 4],
    slots: [[cab::Slot; 2]; 2],
    pack_models: Option<usize>,
    cabinet_active: bool,
    alignment: u32,
    low: low::Low,
    last_low: [f64; 6],
    eq: FilterProcessor,
}
impl Channel {
    /// The expander and low-band compressor track input level, even in bypass.
    pub fn restart_dynamics(&mut self) {
        for side in &mut self.sides {
            side.gate = Gate::new(self.rate);
        }
        self.low.reset_reduction();
    }
    pub fn new(rate: f64, custom: [[Option<Convolver>; 2]; 2]) -> Result<Self, eq_dsp::Error> {
        let mut channel = Self {
            rate,
            values: [f64::NAN; bass_channel::PARAMETER_COUNT],
            levels: [0.; 5],
            history: [[0.; 2]; 4],
            sides: std::array::from_fn(|_| Side::new(rate)),
            pack_models: None,
            cabinet_active: false,
            alignment: 0,
            slots: custom.map(|pair| pair.map(cab::Slot::new)),
            last_low: [0.; 6],
            low: low::Low::new(rate, 200., 0.5)?,
            eq: FilterProcessor::new(&low::equalizer(rate, [0.; 6])?),
        };
        channel.configure(DEFAULTS);
        Ok(channel)
    }
    /// Prepare the selected local grid before playback. A missing named
    /// grid bypasses the entire cabinet, leaving the channel strip intact.
    pub fn set_cabinet(&mut self, grid: Option<&amp_sim_dsp::cab::Cabinet>) {
        self.pack_models = Some(0);
        self.alignment = 0;
        if let Some(grid) = grid {
            let grid = grid.at_rate(self.rate as u32);
            self.pack_models = Some(grid.models());
            for pair in &mut self.slots {
                for slot in pair {
                    slot.attach(&grid);
                }
            }
        }
        // Force initial microphone selection even when the host sends defaults.
        self.values[24] = -1.;
    }
    pub fn set_alignment(&mut self, frames: u32) {
        if self.pack_models.is_some_and(|n| n > 0) {
            self.alignment = frames.min(64);
        }
    }
    pub fn meters(&self) -> [f64; 2] {
        [
            if self.values[5] >= 0.5 && self.values[6] >= 0.5 {
                self.low.gain_reduction()
            } else {
                0.
            },
            if self.values[2] >= 0.5 { self.sides[0].gate.gain } else { 1. },
        ]
    }
    pub fn base_latency(&self) -> u32 {
        // Six frames for drive filtering, four more to align the low path at 44.1 kHz.
        self.alignment + self.sides[0].lookahead.len() as u32 + 6 + if self.rate as u32 == 44100 { 4 } else { 0 }
    }
    pub fn spectral_latency(&self) -> u32 {
        self.sides[0].pitch.latency() as u32
    }
    pub fn pitch_latency(&self) -> u32 {
        if self.values[40] >= 0.5 { 0 } else { self.spectral_latency() }
    }
    pub fn configure(&mut self, v: Values) {
        if v == self.values {
            return;
        }
        // Driven paths were calibrated at their default −12 dB level.
        self.levels = [v[0], v[1], v[9], v[12] + 12., v[16] + 12.].map(|value| 10_f64.powf(value / 20.));
        let a = v[25] >= 0.5;
        let b = v[32] >= 0.5;
        let linked = v[42] >= 0.5;
        let available = self
            .pack_models
            .is_none_or(|n| n > 0 && (!a || (v[26] as usize) < n) && (!b || (v[33] as usize) < n));
        self.cabinet_active = v[24] >= 0.5 && available && (!linked || a || b);
        // Imported presets keep the low path dry but share the active
        // microphones' mean trim in dB. Pan and polarity affect only the cones.
        if linked && self.cabinet_active {
            let trim = match (a, b) {
                (true, true) => (v[29] + v[36]) * 0.5,
                (true, false) => v[29],
                (false, true) => v[36],
                _ => 0.,
            };
            self.levels[2] *= 10_f64.powf(trim / 20.);
        }
        if self.values[7..9] != v[7..9] {
            self.low.update(self.rate, v[8], v[7]);
        }
        for side in &mut self.sides {
            if (self.values[4].round() == 0. || self.values[40] >= 0.5) && v[4].round() != 0. && v[40] < 0.5 {
                side.pitch.reset();
            }
            side.pitch.speed = 2_f64.powf(v[4].round() / 12.);
            side.splice.tune(if v[40] >= 0.5 { side.pitch.speed } else { 1. });
            side.mid.dynamic = v[41] >= 0.5;
            side.high.dynamic = v[41] >= 0.5;
            side.mid.update(v[11], 400., v[0]);
            side.high.update(v[14], v[15], v[0]);
        }
        for pair in &mut self.slots {
            pair[0].update(self.rate, &v[25..32]);
            pair[1].update(self.rate, &v[32..39]);
        }
        if self.values[18..24] != v[18..24]
            && let Ok(filter) = low::equalizer(self.rate, std::array::from_fn(|i| v[18 + i]))
        {
            self.eq.install(&filter);
        }
        self.values = v;
    }
    pub fn frame(&mut self, input: [f64; 2]) -> [f64; 2] {
        let v = &self.values;
        let stereo = v[39] >= 0.5;
        let left = self.sides[0].prepare(input[0], v) * self.levels[0];
        let right = if stereo {
            self.sides[1].prepare(input[1], v) * self.levels[0]
        } else {
            left
        };
        let strip = v[5] >= 0.5 && (v[6] >= 0.5 || v[10] >= 0.5 || v[13] >= 0.5);
        let bass = if strip && v[6] >= 0.5 {
            self.low.process((left + right) * 0.5) * self.levels[2]
        } else {
            0.
        };
        self.last_low.rotate_left(1);
        let bass = std::mem::replace(&mut self.last_low[5], bass);
        let [left, right] = if self.rate as u32 == 44100 {
            let delayed = self.history[3];
            self.history.rotate_right(1);
            self.history[0] = [left, right];
            delayed
        } else {
            [left, right]
        };
        let mut mix = [bass; 2];
        for (i, x) in [left, right].into_iter().take(if stereo { 2 } else { 1 }).enumerate() {
            self.sides[i].dry.rotate_left(1);
            let dry = std::mem::replace(&mut self.sides[i].dry[5], x);
            let upper = if strip { self.sides[i].driven(x, v, &self.levels) } else { dry };
            let pair = if self.cabinet_active {
                let send = if strip { upper * 7.943282347 } else { upper };
                let a = self.slots[i][0].process(send);
                let b = self.slots[i][1].process(send);
                let trim = if v[25] >= 0.5 && v[32] >= 0.5 { 0.5011872336272722 } else { 1. };
                [(a[0] + b[0]) * trim, (a[1] + b[1]) * trim]
            } else {
                [upper; 2]
            };
            if stereo {
                mix[i] += pair[i]
            } else {
                mix[0] += pair[0];
                mix[1] += pair[1]
            }
        }
        if v[5] >= 0.5 && v[17] >= 0.5 {
            mix = self.eq.process_frame(mix)
        }
        mix.map(|x| x * self.levels[1])
    }
}
#[cfg(test)]
mod tests;
