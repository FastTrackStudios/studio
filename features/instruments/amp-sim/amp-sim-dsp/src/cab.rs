//! Movable cabinet and shared microphone grid.
//! Prepare a grid off-thread. Mix any number of aligned microphones into
//! one mono send, or use one send per slot for independent pan and phase.

use crate::convolver::{Convolver, MAX_TAPS, dot};
use std::sync::Arc;

/// Uniform radial position (centre to rim) and distance (near to far).
#[derive(Clone, Copy)]
pub struct Mic {
    pub model: usize,
    pub position: f32,
    pub distance: f32,
    /// Signed linear gain, including polarity.
    pub gain: f32,
}

#[derive(Clone)]
pub struct Cabinet {
    rate: u32,
    positions: usize,
    distances: usize,
    taps: usize,
    nodes: Arc<[f32]>,
    length: usize,
}

impl Cabinet {
    /// CAB1, little-endian u32 rate, models, positions, distances, taps.
    /// Each model, distance, position has a fractional arrival in samples
    /// followed by aligned f32 taps. Reject a mismatched host sample rate.
    pub fn read(bytes: &[u8], rate: u32) -> Option<Self> {
        let (header, data) = bytes.split_at_checked(24)?;
        let word = |i: usize| u32::from_le_bytes(std::array::from_fn(|j| header[i + j])) as usize;
        let (models, positions, distances, taps) = (word(8), word(12), word(16), word(20));
        if &header[..4] != b"CAB1"
            || word(4) != rate as usize
            || !(8000..=384000).contains(&rate)
            || [models, positions, distances, taps].contains(&0)
            || taps > MAX_TAPS
            || models
                .checked_mul(positions)?
                .checked_mul(distances)?
                .checked_mul(taps + 1)?
                .checked_mul(4)?
                != data.len()
        {
            return None;
        }
        let nodes: Vec<_> = data.as_chunks::<4>().0.iter().copied().map(f32::from_le_bytes).collect();
        let mut length = taps;
        for node in nodes.chunks_exact(taps + 1) {
            if !node.iter().all(|x| x.is_finite()) || !(0.0..=(MAX_TAPS - taps) as f32).contains(&node[0]) {
                return None;
            }
            length = length.max(taps + node[0].ceil() as usize);
        }
        Some(Self {
            rate,
            positions,
            distances,
            taps,
            nodes: nodes.into(),
            length,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }
    pub fn models(&self) -> usize {
        self.nodes.len() / (self.taps + 1) / self.positions / self.distances
    }

    /// Prepare all nodes once at the playback rate, preserving arrival times.
    pub fn at_rate(&self, rate: u32) -> Self {
        if rate == self.rate {
            return self.clone();
        }
        let ratio = rate as f32 / self.rate as f32;
        let mut nodes = Vec::new();
        let mut length = 0;
        let mut taps = 0;
        for node in self.nodes.chunks_exact(self.taps + 1) {
            let delay = node[0] * ratio;
            let mut response = dsp_core::resample::resample_response(node[1..].to_vec(), self.rate.into(), rate.into());
            if response.is_empty() {
                response.push(node[1]);
            }
            taps = response.len();
            length = length.max(taps + delay.ceil() as usize);
            nodes.push(delay);
            nodes.extend(response);
        }
        Self {
            rate,
            length,
            taps,
            nodes: nodes.into(),
            ..self.clone()
        }
    }

    fn mix(&self, mics: &[Mic], travel: bool, out: &mut [f32]) {
        out.fill(0.);
        let axis = |v: f32, n: usize| {
            let x = v.clamp(0., 1.) * (n - 1) as f32;
            let i = x as usize;
            [(i, 1. - x.fract()), ((i + 1).min(n - 1), x.fract())]
        };
        let stride = self.taps + 1;
        for mic in mics {
            if mic.model >= self.nodes.len() / stride / self.positions / self.distances
                || ![mic.position, mic.distance, mic.gain].iter().all(|x| x.is_finite())
            {
                continue;
            }
            let mut corners = [(&[][..], 0.); 4];
            let mut delay = 0.;
            for (j, (y, b)) in axis(mic.distance, self.distances).into_iter().enumerate() {
                for (i, (x, a)) in axis(mic.position, self.positions).into_iter().enumerate() {
                    let start = ((mic.model * self.distances + y) * self.positions + x) * stride;
                    let node = &self.nodes[start..start + stride];
                    delay += a * b * node[0];
                    corners[2 * j + i] = (&node[1..], a * b * mic.gain);
                }
            }
            // Interpolate arrival once, so two distances never make two echoes.
            let delay = if travel { delay.min((self.length - self.taps) as f32) } else { 0. };
            let offset = delay as usize;
            for (node, gain) in corners {
                if gain == 0. {
                    continue;
                }
                for (skip, w) in [(offset, 1. - delay.fract()), (offset + 1, delay.fract())] {
                    if w > 0. {
                        for (dst, x) in out.iter_mut().skip(skip).zip(node) {
                            *dst += x * (gain * w);
                        }
                    }
                }
            }
        }
    }

    /// Prepare a fixed cabinet for the existing cab block or a custom slot.
    pub fn snapshot(&self, mics: &[Mic], travel: bool) -> Convolver {
        let mut ir = vec![0.; self.length];
        self.mix(mics, travel, &mut ir);
        Convolver::from_ir(ir, "Movable cab")
    }

    /// Allocate all storage before starting audio.
    pub fn moving(&self, mics: &[Mic], travel: bool) -> Moving {
        let mut current = vec![0.; self.length];
        self.mix(mics, travel, &mut current);
        current.reverse();
        let target = vec![0.; self.length];
        let history = vec![0.; 2 * self.length];
        Moving {
            _resident: realtime_thread::resident::prepared(|held| {
                held.keep(&self.nodes);
                held.keep(&current);
                held.keep(&target);
                held.keep(&history);
            }),
            cab: self.clone(),
            current,
            target,
            history,
            write: 0,
            left: 0,
        }
    }
}

/// Two filters share one input history, including on interrupted fades.
pub struct Moving {
    _resident: Option<realtime_thread::resident::Resident>,
    cab: Cabinet,
    current: Vec<f32>,
    target: Vec<f32>,
    history: Vec<f32>,
    write: usize,
    left: u32,
}

impl Moving {
    /// Set the initial response without fading in from a different microphone.
    pub fn start(&mut self, mics: &[Mic], travel: bool) {
        self.cab.mix(mics, travel, &mut self.current);
        self.current.reverse();
        self.left = 0;
    }

    fn fade(&self) -> f32 {
        1. - self.left as f32 / (self.cab.rate / 100) as f32
    }

    /// Call on changes. Retarget from the instantaneous mix over 10 ms.
    pub fn move_to(&mut self, mics: &[Mic], travel: bool) {
        if self.left != 0 {
            let t = self.fade();
            for (x, y) in self.current.iter_mut().zip(&self.target) {
                *x += t * (y - *x);
            }
        }
        self.cab.mix(mics, travel, &mut self.target);
        self.target.reverse();
        self.left = self.cab.rate / 100;
    }

    pub fn process(&mut self, mono: &mut [f32]) {
        let n = self.current.len();
        for x in mono {
            let w = self.write;
            self.history[w] = *x;
            self.history[w + n] = *x;
            self.write = (w + 1) % n;
            let window = &self.history[w + 1..=w + n];
            *x = dot(&self.current, window);
            if self.left > 0 {
                self.left -= 1;
                *x += self.fade() * (dot(&self.target, window) - *x);
                if self.left == 0 {
                    std::mem::swap(&mut self.current, &mut self.target);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
