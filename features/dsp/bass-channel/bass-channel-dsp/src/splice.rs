//! Pitch by moving two read heads through a rolling history. Compare
//! the waveform before switching heads so a sustained note rejoins at
//! the same phase. The moving delay is part of the sound, not fixed PDC.
pub(super) struct Splicer {
    ring: Box<[f64]>,
    write: usize,
    valid: usize,
    lag: f64,
    next: f64,
    delta: f64,
    frame: usize,
    fade: Box<[f64]>,
    stride: usize,
    limit: usize,
}

impl Splicer {
    pub fn new(rate: f64) -> Self {
        let scale = rate / 48000.;
        let length = (128. * scale).round().max(8.) as usize;
        let limit = (1800. * scale).round().max(128.) as usize;
        Self {
            ring: vec![0.; (limit * 3).next_power_of_two()].into_boxed_slice(),
            write: 0,
            valid: 0,
            lag: 0.,
            next: 0.,
            delta: 0.,
            frame: 0,
            fade: (0..length)
                .map(|i| 0.5 - 0.5 * (std::f64::consts::PI * i as f64 / length as f64).cos())
                .collect(),
            stride: (4. * scale).round().max(1.) as usize,
            limit,
        }
    }

    pub fn tune(&mut self, ratio: f64) {
        let delta = 1. - ratio;
        if self.delta != delta {
            self.delta = delta;
            self.frame = 0;
            self.valid = 0;
            self.lag = 2. + (-delta).max(0.) * self.fade.len() as f64;
            self.next = self.lag;
        }
    }

    fn past(&self, offset: usize) -> f64 {
        if offset >= self.valid {
            return 0.;
        }
        self.ring[self.write.wrapping_sub(offset) & (self.ring.len() - 1)]
    }

    fn read(&self, delay: f64) -> f64 {
        let base = delay as usize;
        let a = self.past(base);
        a + (delay - base as f64) * (self.past(base + 1) - a)
    }

    fn similarity(&self, offset: usize, candidate: usize, step: usize) -> f64 {
        let mut dot = 0.;
        let mut energy = 0.;
        for i in (0..self.stride * 48).step_by(step) {
            let a = self.past(offset + i);
            let b = self.past(candidate + i);
            dot += a * b;
            energy += a * a + b * b;
        }
        if energy < 1e-16 { 1. } else { 2. * dot / energy }
    }

    fn destination(&self) -> f64 {
        let length = self.fade.len();
        let down = self.delta > 0.;
        let travel = self.delta.abs() * length as f64;
        if !down && self.lag > 2. * travel + 2. {
            return self.lag;
        }
        let at = self.lag.round() as usize;
        let max = if down {
            (self.lag as usize).saturating_sub(2).min(self.limit)
        } else {
            self.limit
        };
        if max < length {
            return self.lag;
        }
        // In silence let the heads travel instead of switching at the
        // first possible match. An isolated click then crosses one grain.
        let mut power = 0.;
        let mut roughness = 0.;
        for i in (0..48 * self.stride).step_by(self.stride) {
            let v = self.past(at + i);
            power += v * v;
            roughness += (v - self.past(at + i + 1)).powi(2);
        }
        if power < 1e-16 {
            if down && at < self.limit {
                return self.lag;
            }
            return if down { self.lag - max as f64 } else { self.lag + max as f64 };
        }
        let broadband = roughness > 0.45 * power;
        let max = if !down && broadband { max.min(length * 5) } else { max };
        let offset = |jump| if down { at - jump } else { at + jump };
        let mut best = -2.;
        let mut hop = length;
        // Coarse search then refine locally, bounded independently of
        // sample rate. Prefer a nearby match over skipping multiple notes.
        for k in (length..=max).step_by(self.stride) {
            let score = self.similarity(at, offset(k), self.stride * 2) - 0.00025 * k as f64 / self.limit as f64;
            if score > best {
                hop = k;
                best = score;
            }
        }
        if down && at < self.limit && (best < if broadband { 0.45 } else { 0.999 } || (!broadband && hop + self.stride >= max)) {
            return self.lag;
        }
        let low = hop.saturating_sub(self.stride).max(length);
        let high = (hop + self.stride).min(max);
        best = -2.;
        for k in low..=high {
            let score = self.similarity(at, offset(k), self.stride);
            if score > best {
                best = score;
                hop = k;
            }
        }
        let mut shift = hop as f64;
        if hop > length && hop < max {
            let a = self.similarity(at, offset(hop - 1), self.stride);
            let b = self.similarity(at, offset(hop + 1), self.stride);
            let curvature = 2. * best - a - b;
            if curvature > 1e-9 {
                shift += (0.5 * (b - a) / curvature).clamp(-0.5, 0.5);
            }
        }
        if down { self.lag - shift } else { self.lag + shift }
    }

    pub fn tick(&mut self, sample: f64) -> f64 {
        self.write = (self.write + 1) & (self.ring.len() - 1);
        self.ring[self.write] = sample;
        self.valid = (self.valid + 1).min(self.ring.len());
        if self.frame == 0 {
            self.next = self.destination();
        }
        let a = self.read(self.lag);
        let output = a + self.fade[self.frame] * (self.read(self.next) - a);
        self.lag += self.delta;
        self.next += self.delta;
        self.frame += 1;
        if self.frame == self.fade.len() {
            self.frame = 0;
            self.lag = self.next;
        }
        output
    }
}
