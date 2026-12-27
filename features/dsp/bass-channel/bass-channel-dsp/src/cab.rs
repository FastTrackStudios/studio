//! The factory cabinet is synthesized from a damped cone resonance,
//! a low-pass and a short reflection. Custom slots use the amp convolver.
use crate::drive::Pole;
use amp_sim_dsp::{
    Convolver,
    cab::{Cabinet, Mic, Moving},
};

pub struct Slot {
    custom: Option<Convolver>,
    history: [f64; 128],
    write: usize,
    cone: Pole,
    rolloff: [Pole; 2],
    body: Pole,
    feedback: f64,
    delay: usize,
    gains: [f64; 2],
    external: bool,
    voice: Option<Moving>,
    last: Option<(usize, f32, f32)>,
}
impl Slot {
    pub fn new(custom: Option<Convolver>) -> Self {
        Self {
            custom,
            history: [0.; 128],
            write: 0,
            cone: Pole::default(),
            rolloff: [Pole::default(); 2],
            body: Pole::default(),
            feedback: 0.,
            delay: 1,
            gains: [0.; 2],
            external: false,
            voice: None,
            last: None,
        }
    }
    pub fn attach(&mut self, cabinet: &Cabinet) {
        self.voice = Some(cabinet.moving(&[], true));
        self.last = None;
    }
    pub fn update(&mut self, rate: f64, controls: &[f64]) {
        let [on, mic, position, distance, db, pan, reverse] = controls else {
            return;
        };
        let kind = (*mic as usize).min(6);
        self.external = kind == 6;
        let cutoff = [5250., 5050., 5400., 5950., 4900., 5100., 5100.][kind] * (1. - 0.25 * position) * (1. - 0.1 * distance);
        self.cone.tune([74., 65., 58., 45., 38., 55., 55.][kind], rate, 0.85);
        self.body.tune(210., rate, 0.65);
        // Fourth-order Butterworth falloff above the cone's useful range.
        self.rolloff[0].tune(cutoff, rate, 0.5411961);
        self.rolloff[1].tune(cutoff, rate, 1.306563);
        self.delay = ((0.00015 + distance * 0.00048) * rate).round().clamp(1., 127.) as usize;
        self.feedback = 0.06 + 0.25 * distance;
        let gain = if *on < 0.5 {
            0.
        } else {
            10_f64.powf(db / 20.) * if *reverse >= 0.5 { -1. } else { 1. }
        };
        if let Some(voice) = &mut self.voice {
            let mic = Mic {
                model: kind,
                position: *position as f32,
                distance: *distance as f32,
                gain: 1.,
            };
            let key = (kind, mic.position, mic.distance);
            if self.last.is_none() {
                voice.start(&[mic], true);
            } else if self.last != Some(key) {
                voice.move_to(&[mic], true);
            }
            self.last = Some(key);
            // Quadratic balance through unity at centre and +3 dB at the edge.
            let side = |x: f64| gain * (1. + x) * (1. - (1. - 0.5 * 10_f64.powf(3. / 20.)) * x);
            self.gains = [side(-pan), side(*pan)];
            return;
        }
        self.gains = [gain * (1. - pan.max(0.)), gain * (1. + pan.min(0.))];
    }
    pub fn process(&mut self, input: f64) -> [f64; 2] {
        if self.gains == [0.; 2] {
            return [0.; 2];
        }
        let value = if let Some(voice) = &mut self.voice {
            let mut sample = [input as f32];
            voice.process(&mut sample);
            f64::from(sample[0])
        } else if self.external {
            let Some(c) = &mut self.custom else { return [0.; 2] };
            let mut pair = [input as f32; 2];
            c.process_interleaved(&mut pair);
            f64::from(pair[0])
        } else {
            let (band, low) = self.cone.tick(input);
            let dry = input - low - band / 0.85;
            let (_, body) = self.body.tick(dry);
            let (_, first) = self.rolloff[0].tick(dry + 0.55 * body);
            let (_, filtered) = self.rolloff[1].tick(first);
            let reflected = self.history[(self.write + 128 - self.delay) % 128];
            self.history[self.write] = filtered;
            self.write = (self.write + 1) % 128;
            filtered - self.feedback * reflected
        };
        self.gains.map(|gain| value * gain)
    }
}
