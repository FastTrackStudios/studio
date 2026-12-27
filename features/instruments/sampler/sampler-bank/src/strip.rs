//! Stereo processing between a module's input sum and its output taps.
//! Coefficients and delay storage are prepared when the preset is opened.
use crate::engine_spec::FxChainSlot;
use dsp_core::audio::biquad::{Biquad, FilterType};

pub(crate) struct Stage {
    effect: Effect,
    dry: f32,
    wet: f32,
}

enum Effect {
    Balance([f32; 2]),
    Filter(Biquad),
    Drive {
        level: f32,
        mode: u8,
    },
    Dynamics {
        sidechain: Option<Biquad>,
        attack: f32,
        release: f32,
        threshold: f32,
        slope: f32,
        knee: f32,
        reduction: f32,
    },
    Transient {
        fast: f32,
        slow: f32,
        short: f32,
        long: f32,
        attack: f32,
        sustain: f32,
    },
    Room(Box<Room>),
}

fn pole(seconds: f32, rate: f32) -> f32 {
    (-1.0 / (seconds.max(0.00001) * rate)).exp()
}
fn amp(db: f32) -> f32 {
    10.0_f32.powf(db.clamp(-150., 48.) / 20.)
}
fn filter(kind: FilterType, hz: f32, q: f32, rate: f32) -> Biquad {
    let mut b = Biquad::new();
    b.set(kind, hz.clamp(1., rate * 0.49) as f64, q.clamp(0.1, 24.) as f64, rate as f64);
    b
}

impl Stage {
    pub(crate) fn prepare(slot: &FxChainSlot, rate: u32) -> Option<Self> {
        if slot.bypass {
            return None;
        }
        let rate = rate.max(1000) as f32;
        let at = |name: &str, default: f32| {
            slot.overrides
                .iter()
                .find(|p| p.param == name)
                .map(|p| p.value)
                .filter(|x| x.is_finite())
                .unwrap_or(default)
        };
        let mut gain = at("gain", 1.).clamp(-64., 64.);
        let effect = match slot.fx_type.as_str() {
            "balance" => {
                let angle = (at("pan", 0.).clamp(-1., 1.) + 1.) * std::f32::consts::FRAC_PI_4;
                let (r, l) = angle.sin_cos();
                Effect::Balance([l * std::f32::consts::SQRT_2, r * std::f32::consts::SQRT_2])
            }
            "filter" => {
                let gain_db = at("db", 0.).clamp(-36., 36.) as f64;
                let kind = match at("mode", 0.) as u8 {
                    1 => FilterType::Highpass,
                    2 => FilterType::Lowpass,
                    3 => FilterType::HighShelf { gain_db },
                    4 => FilterType::LowShelf { gain_db },
                    _ => FilterType::Peak { gain_db },
                };
                Effect::Filter(filter(kind, at("hz", 1000.), at("q", 0.707), rate))
            }
            // In compensated mode the drive is a linear input multiplier.
            // Every doubling adds 6 dB before clipping and takes 3 dB back.
            "drive" if at("compensated", 0.) > 0. => {
                let input = at("input", 1.).clamp(1., 128.);
                let ceiling = amp(at("ceiling_db", 0.).clamp(-48., 0.));
                gain *= ceiling / input.sqrt();
                Effect::Drive {
                    level: input / ceiling,
                    mode: at("mode", 0.) as u8,
                }
            }
            "drive" => Effect::Drive {
                level: 1. + 25. * at("drive", 0.).clamp(0., 1.),
                mode: at("mode", 0.) as u8,
            },
            "compressor" | "limiter" => {
                let limit = slot.fx_type == "limiter";
                Effect::Dynamics {
                    sidechain: (at("highpass", 0.) > 0.).then(|| filter(FilterType::Highpass, 100., 0.707, rate)),
                    attack: if limit { 0. } else { pole(at("attack", 0.01), rate) },
                    release: pole(at("release", 0.1), rate),
                    threshold: at("threshold", -18.).clamp(-96., 12.),
                    slope: if limit { 1. } else { 1. - at("slope", 0.25).clamp(0., 1.) },
                    knee: at("knee", 0.).clamp(0., 36.),
                    reduction: 0.,
                }
            }
            "transient" => Effect::Transient {
                fast: 0.,
                slow: 0.,
                short: pole(0.002, rate),
                long: pole(0.04, rate),
                attack: at("attack", 0.),
                sustain: at("sustain", 0.),
            },
            "room" => Effect::Room(Box::new(Room::new(
                rate,
                at("pre", 0.),
                at("decay", 0.5),
                at("lo", 0.),
                at("hi", 1.),
                at("hall", 0.) > 0.,
            ))),
            _ => return None,
        };
        let mix = at("mix", 1.).clamp(0., 1.);
        let (wet, dry) = if at("equal_power", 0.) > 0. && mix > 0. && mix < 1. {
            (mix * std::f32::consts::FRAC_PI_2).sin_cos()
        } else {
            (mix, 1. - mix)
        };
        Some(Self {
            effect,
            dry,
            wet: gain * wet,
        })
    }

    pub(crate) fn reset(&mut self) {
        match &mut self.effect {
            Effect::Filter(b) => b.reset(),
            Effect::Transient { fast, slow, .. } => {
                *fast = 0.;
                *slow = 0.;
            }
            Effect::Dynamics { sidechain, reduction, .. } => {
                *reduction = 0.;
                if let Some(b) = sidechain {
                    b.reset();
                }
            }
            Effect::Room(room) => {
                room.highpass.reset();
                room.lowpass.reset();
                room.previous.fill(0.);
                for delay in room.lines.iter_mut().chain(&mut room.predelay) {
                    delay.data.fill(0.);
                    delay.cursor = 0;
                }
            }
            Effect::Balance(_) | Effect::Drive { .. } => {}
        }
    }

    pub(crate) fn process(&mut self, buffer: &mut [f32]) {
        for frame in buffer.as_chunks_mut::<2>().0 {
            let dry = *frame;
            let peak = |v: [f32; 2]| v[0].abs().max(v[1].abs());
            let wet = match &mut self.effect {
                Effect::Balance(g) => [dry[0] * g[0], dry[1] * g[1]],
                Effect::Filter(b) => [b.tick(dry[0] as f64, 0) as f32, b.tick(dry[1] as f64, 1) as f32],
                Effect::Drive { level, mode } => dry.map(|x| {
                    let v = x * *level;
                    match mode {
                        1 => v.tanh(),
                        2 => v / (1. + v * v).sqrt(),
                        3 => {
                            let x = v.clamp(-1., 1.);
                            x - x * x * x / 3.
                        }
                        _ => v.clamp(-1., 1.),
                    }
                }),
                Effect::Dynamics {
                    sidechain,
                    attack,
                    release,
                    threshold,
                    slope,
                    knee,
                    reduction,
                } => {
                    let detector = if let Some(b) = sidechain {
                        [b.tick(dry[0] as f64, 0) as f32, b.tick(dry[1] as f64, 1) as f32]
                    } else {
                        dry
                    };
                    let over = 20. * peak(detector).max(1e-10).log10() - *threshold;
                    let target = *slope
                        * if over.abs() < *knee * 0.5 {
                            (over + *knee * 0.5).powi(2) / (2. * *knee)
                        } else {
                            over.max(0.)
                        };
                    let coefficient = if target > *reduction { *attack } else { *release };
                    *reduction = target + coefficient * (*reduction - target);
                    let g = amp(-*reduction);
                    dry.map(|x| x * g)
                }
                Effect::Transient {
                    fast,
                    slow,
                    short,
                    long,
                    attack,
                    sustain,
                } => {
                    let p = peak(dry);
                    *fast = p + *short * (*fast - p);
                    *slow = p + *long * (*slow - p);
                    let onset = ((*fast - *slow) / (*fast + 1e-6)).clamp(0., 1.);
                    let g = amp(12. * (*attack * onset + *sustain * (1. - onset)));
                    dry.map(|x| x * g)
                }
                Effect::Room(room) => room.tick(dry),
            };
            for i in 0..2 {
                frame[i] = self.dry * dry[i] + self.wet * wet[i];
            }
        }
    }
}

struct Delay {
    data: Vec<f32>,
    cursor: usize,
}
impl Delay {
    fn new(frames: usize) -> Self {
        Self {
            data: vec![0.; frames],
            cursor: 0,
        }
    }
    fn tick(&mut self, input: f32) -> f32 {
        if self.data.is_empty() {
            return input;
        }
        let out = std::mem::replace(&mut self.data[self.cursor], input);
        self.cursor += 1;
        if self.cursor == self.data.len() {
            self.cursor = 0;
        }
        out
    }
}

struct Room {
    predelay: [Delay; 2],
    lines: [Delay; 4],
    feedback: [f32; 4],
    previous: [f32; 4],
    highpass: Biquad,
    lowpass: Biquad,
}
impl Room {
    fn new(rate: f32, pre: f32, decay: f32, lo: f32, hi: f32, hall: bool) -> Self {
        let scale = if hall { 1.8 } else { 1. };
        let lengths = [0.0113, 0.0179, 0.0233, 0.0311].map(|t| t * scale);
        let seconds = 0.12 + decay.clamp(0., 1.).powi(2) * 3.8 * scale;
        Self {
            predelay: std::array::from_fn(|_| Delay::new((pre.clamp(0., 0.5) * rate) as usize)),
            lines: lengths.map(|s| Delay::new((s * rate) as usize)),
            feedback: lengths.map(|s| amp(-60. * s / seconds)),
            previous: [0.; 4],
            highpass: filter(FilterType::Highpass, 20. * 100_f32.powf(lo.clamp(0., 1.)), 0.707, rate),
            lowpass: filter(FilterType::Lowpass, 500. * 40_f32.powf(hi.clamp(0., 1.)), 0.707, rate),
        }
    }
    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let [l, r] = std::array::from_fn(|i| self.predelay[i].tick(x[i]));
        let [a, b, c, d] = self.previous;
        let scatter = [a + b + c + d, a - b + c - d, a + b - c - d, a - b - c + d];
        for (i, tap) in scatter.into_iter().enumerate() {
            self.previous[i] = self.lines[i].tick([l, r, -r, l][i] + 0.5 * tap * self.feedback[i]);
        }
        std::array::from_fn(|i| {
            let y = self.highpass.tick([a + c, b + d][i] as f64 * 0.35, i);
            self.lowpass.tick(y, i) as f32
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::ParamOverride;
    fn slot(kind: &str) -> FxChainSlot {
        FxChainSlot {
            fx_type: kind.into(),
            overrides: vec![ParamOverride::new("gain", 0.5)],
            bypass: false,
        }
    }
    #[test]
    fn strip_state_survives_splits_at_midi_events() {
        for kind in ["room", "filter", "transient", "drive", "compressor", "limiter", "balance"] {
            let mut a = vec![0f32; 16384];
            a[0] = 0.9;
            a[1] = -0.7;
            let mut b = a.clone();
            let mut one = Stage::prepare(&slot(kind), 44100).unwrap();
            let mut split = Stage::prepare(&slot(kind), 44100).unwrap();
            one.process(&mut a);
            for chunk in b.chunks_mut(74) {
                split.process(chunk);
            }
            assert_eq!(a, b, "{kind}");
            split.reset();
            b.fill(0.0);
            split.process(&mut b);
            assert!(b.iter().all(|v| *v == 0.), "{kind}");
            assert!(a.iter().all(|s| s.is_finite()));
            assert!(a.iter().any(|s| s.abs() > 0.01), "{kind}");
            if kind == "room" {
                assert_eq!(a[0], 0.);
            }
        }
    }
    #[test]
    fn strip_parallel_mix_and_compensated_clipping() {
        let run = |params: &[(&str, f32)], mut x: [f32; 2]| {
            let mut s = slot("drive");
            s.overrides = params.iter().map(|&(k, v)| ParamOverride::new(k, v)).collect();
            Stage::prepare(&s, 48000).unwrap().process(&mut x);
            x
        };
        let x = [0.25, -0.25];
        assert_eq!(run(&[("mix", 0.5)], x), x);
        let y = run(&[("mix", 0.5), ("equal_power", 1.)], x);
        assert!((y[0] - 0.25 * std::f32::consts::SQRT_2).abs() < 1e-6);
        let mut params = vec![("compensated", 1.), ("input", 4.), ("equal_power", 1.)];
        assert_eq!(run(&params, [0.125, -1.]), [0.25, -0.5]);
        params.push(("mode", 3.));
        let y = run(&params, [0.25, -2.]);
        assert!((y[0] - 1. / 3.).abs() < 1e-6 && y[1] == -y[0]);
        params.push(("mix", 0.));
        assert_eq!(run(&params, x), x);
    }

    #[test]
    fn strip_polarity_balance_and_bypass() {
        let mut s = slot("balance");
        s.overrides[0].value = -0.5;
        let mut x = [1., -1.];
        Stage::prepare(&s, 48000).unwrap().process(&mut x);
        assert!((x[0] + 0.5).abs() < 1e-6 && (x[1] - 0.5).abs() < 1e-6);
        s.bypass = true;
        assert!(Stage::prepare(&s, 48000).is_none());
    }
}
