//! One settings snapshot for the monitor and the background print. The
//! device only receives already constructed, bounded stereo processors.
use super::*;
pub const BLOCK: usize = 1024;

#[derive(Clone, Default, PartialEq)]
pub struct Settings {
    pub version_b: bool,
    pub rack: String,
    pub drive: Option<i16>,
    pub ceiling: Option<i16>,
    pub trim: i16,
}

pub type Factory = Arc<dyn Fn(&Settings) -> Result<Chain, String> + Send + Sync>;
pub struct Chain {
    pub names: Vec<String>,
    pub rack: String,
    pub ceiling: Option<f64>,
    pub latency: usize,
    pub process: Option<Box<dyn FnMut(&mut [f32], usize) + Send>>,
}
impl Chain {
    pub fn empty() -> Self {
        Self {
            names: vec![],
            rack: String::new(),
            ceiling: None,
            latency: 0,
            process: None,
        }
    }
}

#[derive(Clone)]
pub(super) struct Master {
    pub dry: Arc<Vec<f32>>,
    pub make: Factory,
    pub settings: Settings,
    pub head: usize,
    pub tail: usize,
    pub ceiling: Option<f64>,
}

pub(super) struct Live {
    pub start: usize,
    pub end: usize,
    pub incoming: usize,
    pub outgoing: usize,
    pub old: Arc<Vec<f32>>,
    pub master: Master,
    pub chain: Chain,
    pub buffer: [f32; BLOCK * 2],
    pub gain: f32,
    pub primed: bool,
}
impl Master {
    pub fn gain(&self) -> f32 {
        10_f32.powf(f32::from(self.settings.trim) / 200.)
    }
    // Feed the lookahead with real future frames and drain the last delay
    // with zeros. Entry bounds remain sample exact.
    pub fn block(&self, chain: &mut Chain, at: usize, buf: &mut [f32]) {
        let start = (at * 2).min(self.dry.len());
        let count = buf.len().min(self.dry.len() - start);
        buf[..count].copy_from_slice(&self.dry[start..start + count]);
        buf[count..].fill(0.);
        if let Some(process) = &mut chain.process {
            process(buf, at);
        }
    }
    pub fn print(&mut self, rate: u32, stats: &mut AlbumMeasurement, cancel: impl Fn() -> bool) -> Result<Arc<Vec<f32>>, String> {
        let mut chain = (self.make)(&self.settings)?;
        self.ceiling = chain.ceiling;
        stats.chain = std::mem::take(&mut chain.names);
        stats.rack = std::mem::take(&mut chain.rack);
        let length = self.dry.len() / 2;
        let mut samples = if chain.process.is_none() {
            self.dry.clone()
        } else {
            let mut audio = Vec::with_capacity(length * 2);
            let mut buf = [0.; BLOCK * 2];
            for at in (0..length + chain.latency).step_by(BLOCK) {
                if at % (BLOCK * 16) == 0 && cancel() {
                    return Err("settings changed".into());
                }
                let n = (length + chain.latency - at).min(BLOCK);
                self.block(&mut chain, at, &mut buf[..2 * n]);
                audio.extend_from_slice(&buf[chain.latency.saturating_sub(at).min(n) * 2..n * 2]);
            }
            if audio.iter().any(|s| !s.is_finite()) {
                return Err("invalid master output".into());
            }
            Arc::new(audio)
        };
        stats.last_sound = last_sound(&samples, stats.from, rate);
        if self.head + self.tail != 0 {
            fade(Arc::make_mut(&mut samples).as_mut_slice(), self.head, self.tail);
        }
        if self.settings.trim != 0 {
            scale(Arc::make_mut(&mut samples).as_mut_slice(), self.gain());
        }
        if cancel() {
            return Err("settings changed".into());
        }
        stats.loudness = measure::loudness(&samples, rate);
        if let Some(gain) = guard(stats.loudness, self.ceiling) {
            scale(Arc::make_mut(&mut samples).as_mut_slice(), gain);
            stats.loudness = measure::loudness(&samples, rate);
        }
        stats.waveform = waveform(&samples, length);
        stats.spectrum = measure::spectrum(&samples, rate);
        Ok(samples)
    }
}

pub(super) fn guard(level: render::Loudness, ceiling: Option<f64>) -> Option<f32> {
    let excess = level.true_peak_dbtp.max(level.peak_dbfs) - ceiling? + 0.201;
    (excess > 0.).then(|| 10_f32.powf(-excess as f32 / 20.))
}
pub(super) fn scale(audio: &mut [f32], gain: f32) {
    for s in audio {
        *s *= gain;
    }
}
impl Live {
    pub fn apply(&mut self, output: &mut audio::AudioBuffer, at: usize, heard: usize, level: f32) {
        let mut x = at.max(self.start);
        let until = (at + heard).min(self.end);
        if x >= until {
            return;
        }
        if !self.primed {
            let mut pos = x - self.start;
            let end = pos + self.chain.latency;
            while pos < end {
                let n = (end - pos).min(BLOCK);
                self.master.block(&mut self.chain, pos, &mut self.buffer[..n * 2]);
                pos += n;
            }
            self.primed = true;
        }
        let ramp = |i: usize, len: usize| {
            if i >= len {
                1.
            } else {
                i as f32 / len.saturating_sub(1).max(1) as f32
            }
        };
        while x < until {
            let n = (until - x).min(BLOCK);
            let offset = x - self.start + self.chain.latency;
            self.master.block(&mut self.chain, offset, &mut self.buffer[..2 * n]);
            for (side, out) in output.channels_mut().take(2).enumerate() {
                for i in 0..n {
                    let p = x + i - self.start;
                    let q = self.end - 1 - x - i;
                    let fade = ramp(p, self.master.head) * ramp(q, self.master.tail);
                    let blend = ramp(p + 1, self.incoming + 2) * ramp(q + 1, self.outgoing + 2);
                    let new = self.buffer[i * 2 + side] * fade * self.gain;
                    out[x - at + i] += (new - self.old[p * 2 + side]) * blend * level;
                }
            }
            x += n;
        }
    }
}
