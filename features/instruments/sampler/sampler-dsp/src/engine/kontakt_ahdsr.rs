//! Kontakt 8.7.1's AHDSR at its control rate, ported from KONTRA
//! (`crates/engine/voice/src/envelope.rs`, `Kontakt`), which decoded it from
//! the macOS arm64 `Kontakt 8` binary (addresses in it).
//!
//! `BEnvelopeAHDSR::Generate` (0x66f6e8) makes one value per 32-frame
//! control step: every stage is `(state − 0.075)·scale + offset`, then
//! `state *= coef`; a stage of N steps outputs N values before the next
//! stage's first, and a stage of no steps is skipped. The attack curve `c`
//! (−1..=1) picks the attack's ratio (`c > 0` starts slowly); decay and
//! release fall by `(3/43)^(1/N)` a step, from 1.075 to 0.075 over the stage.
//! `ProcessVoice` ramps the values linearly over each step, one step late:
//! frames 0..32 hold the first value, frames 32k..32k+32 go from value k−1
//! to value k, the phase counted from the voice's first frame. A key-up
//! enters the release at the next step, from the last value; the voice ends
//! once the release has run out and its ramp reached 0.
//!
//! Plain arithmetic on inline state: no allocation.

/// Frames per control step.
const STEP: u32 = 32;

/// An AHDSR's settings, in control steps (`trunc(ms·0.001·rate/32)`, in
/// f32 as `SetValues` forms it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub attack: u32,
    pub hold: u32,
    pub decay: u32,
    pub sustain: f32,
    pub release: u32,
    /// The attack curve, −1..=1 (0 linear-ish, positive starts slowly).
    pub curve: f32,
    /// The key-up is ignored and the decay falls to silence, ending it.
    pub ahd_only: bool,
}

impl Settings {
    /// From times in ms at `rate` Hz.
    #[must_use]
    pub fn from_ms([attack, hold, decay, release]: [f32; 4], sustain: f32, curve: f32, ahd_only: bool, rate: u32) -> Self {
        // `SetValues` (0x66fdcc): `(ms·0.001)·(rate/32)` in f32, truncated, so
        // 290 ms at 48 kHz is 435 steps where f64 gives 434 (KONTRA
        // bd46b014d runs the routed round trip the same way)
        let per_step = rate as f32 / STEP as f32;
        let steps = |ms: f32| ((ms.max(0.0) * 0.001) * per_step) as u32;
        Self {
            attack: steps(attack),
            hold: steps(hold),
            decay: steps(decay),
            sustain: sustain.clamp(0.0, 1.0),
            release: steps(release),
            curve: curve.clamp(-1.0, 1.0),
            ahd_only,
        }
    }
}

/// `BEnvelopeAHDSR::Modulate`'s knob law for the attack and hold: a stage
/// time is `2·e^(C·u) − 2` ms of its knob `u` (Kontakt 8.7.1 arm64,
/// 0x410ec3c2 = 8.922792).
pub const ATTACK_KNOB: f32 = f32::from_bits(0x410e_c3c2);
/// The same for the decay and release (0x4116efe2 = 9.433565).
pub const RELEASE_KNOB: f32 = f32::from_bits(0x4116_efe2);
/// The knob law's floor: `ms = e^(C·u + ln 2) − 2`.
const KNOB_FLOOR_MS: f32 = 2.0;

/// A stage length in control steps as a time route sets it, from the
/// stage's own whole `steps`, its knob law `knob` ([`ATTACK_KNOB`] or
/// [`RELEASE_KNOB`]), the route's source `x` (0..=1) and `intensity`.
///
/// Kontakt's generated modulation script scales the stage's *knob*, not its
/// time: `$out = $in·(1 − (1 − x)·i)` (a negative intensity mirrors the
/// source: `1 − x` at `|i|`). `$in` is rebuilt from the stage's whole steps,
/// and the round trip runs in f32: knob from steps, `$in·m`, back to ms, and
/// truncated to steps again. CSSS Violin I's 10 s release with CC81 at 85
/// is 596 ms, not the 6.69 s a time scale gives.
///
/// Ported from KONTRA (FastTrackStudios/kontra,
/// `crates/engine/engine/src/voice_gain.rs` `time_route_frames` @ c81bc2111,
/// 980aebf7e, bd46b014d; Apache-2.0, © DerpcatMusic and contributors);
/// changed: steps in and out rather than frames, the knob form only (a
/// Kontakt 2 compatibility time scale is not ported).
#[must_use]
pub fn routed_steps(steps: u32, x: f32, intensity: f32, knob: f32, rate: u32) -> u32 {
    let steps_per_ms = rate as f32 / STEP as f32 * 0.001;
    let ms = steps as f32 / steps_per_ms;
    let ln_floor = KNOB_FLOOR_MS.ln();
    let u = (((ms + KNOB_FLOOR_MS).ln() - ln_floor) / knob).clamp(0.0, 1.0);
    let x = if intensity < 0.0 { 1.0 - x } else { x };
    let m = 1.0 - (1.0 - x.clamp(0.0, 1.0)) * intensity.abs();
    let u = (u * m).clamp(0.0, 1.0);
    let ms = u.mul_add(knob, ln_floor).exp() - KNOB_FLOOR_MS;
    (ms * steps_per_ms) as u32
}

/// Most release routes a voice reads again at its key-up.
pub const MAX_RELEASE_ROUTES: usize = 2;

/// What a release route reads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimeSource {
    /// The note's velocity as the source, 0..=1, fixed at the note's start.
    Velocity(f32),
    /// A controller, read when the route is.
    Cc(u8),
}

/// An envelope's release routes, kept to read again at the key-up: Kontakt
/// re-reads only the release input at the release event
/// (`BEnvelopeAHDSR::Generate` 0x66f6e8 calls `Modulate(4)`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReleaseRoutes {
    routes: [Option<(TimeSource, f32)>; MAX_RELEASE_ROUTES],
    /// The release's own length, in steps, before any route.
    base: u32,
    rate: u32,
}

impl ReleaseRoutes {
    /// The routes `(source, intensity)` (beyond [`MAX_RELEASE_ROUTES`]
    /// dropped) on a release of `base` steps at `rate` Hz; `None` for none.
    #[must_use]
    pub fn new(routes: impl IntoIterator<Item = (TimeSource, f32)>, base: u32, rate: u32) -> Option<Self> {
        let mut slots = [None; MAX_RELEASE_ROUTES];
        for (slot, route) in slots.iter_mut().zip(routes) {
            *slot = Some(route);
        }
        slots[0].map(|_| Self { routes: slots, base, rate })
    }

    /// The release's length in steps with the routes read now, `cc` giving
    /// each controller's value; the routes apply in order.
    #[must_use]
    pub fn steps(&self, cc: impl Fn(u8) -> u8) -> u32 {
        self.routes.iter().flatten().fold(self.base, |steps, &(source, intensity)| {
            let x = match source {
                TimeSource::Velocity(x) => x,
                TimeSource::Cc(n) => f32::from(cc(n).min(127)) / 127.0,
            };
            routed_steps(steps, x, intensity, RELEASE_KNOB, self.rate)
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Attack,
    Hold,
    Decay,
    Sustain,
    Release,
    Off,
}

/// A running envelope.
#[derive(Clone, Copy, Debug)]
pub struct Ahdsr {
    s: Settings,
    stage: Stage,
    left: u32,
    state: f32,
    coef: f32,
    scale: f32,
    offset: f32,
    /// The last value made (a release starts from it).
    out: f32,
    /// The ramp's two ends, and the last two values made.
    prev: f32,
    cur: f32,
    raw: [f32; 2],
    phase: u32,
    started: bool,
    release_pending: bool,
}

impl Ahdsr {
    #[must_use]
    pub fn new(s: Settings) -> Self {
        Self {
            s,
            stage: Stage::Attack,
            left: 0,
            state: 0.0,
            coef: 1.0,
            scale: 0.0,
            offset: 0.0,
            out: 0.0,
            prev: 0.0,
            cur: 0.0,
            raw: [1.0; 2],
            phase: 0,
            started: false,
            release_pending: false,
        }
    }

    /// The key-up: the release starts at the next control step.
    pub fn release(&mut self) {
        self.release_pending = true;
    }

    /// The release's length in control steps, `steps`, while the release
    /// has yet to start (once it runs, its length is fixed).
    pub fn set_release_steps(&mut self, steps: u32) {
        if !matches!(self.stage, Stage::Release | Stage::Off) {
            self.s.release = steps;
        }
    }

    /// The settings it runs.
    #[must_use]
    pub fn settings(&self) -> Settings {
        self.s
    }

    /// The release has run out and the ramp reached 0.
    #[must_use]
    pub fn is_off(&self) -> bool {
        self.stage == Stage::Off && self.raw == [0.0, 0.0] && self.phase == 0
    }

    fn enter(&mut self, stage: Stage) {
        let s = self.s;
        match stage {
            Stage::Attack => {
                let n = s.attack;
                if n == 0 {
                    return self.enter(Stage::Hold);
                }
                let c = f64::from(s.curve);
                let (start, coef, scale, offset) = if c > 0.0 {
                    let x = (13.122_363 * (1.0 - c) - 9.903_488).exp();
                    (x + 1.0, (x / (x + 1.0)).powf(1.0 / f64::from(n)), -1.0, x + 1.0 - 0.075)
                } else {
                    let x = (13.122_363 * (1.0 + c) - 9.903_488).exp();
                    (x, ((x + 1.0) / x).powf(1.0 / f64::from(n)), 1.0, 0.075 - x)
                };
                self.set(Stage::Attack, n, start as f32, coef as f32, scale as f32, offset as f32);
            }
            Stage::Hold => {
                if s.hold == 0 {
                    return self.enter(Stage::Decay);
                }
                self.set(Stage::Hold, s.hold, 1.075, 1.0, 1.0, 0.0);
            }
            Stage::Decay => {
                let n = s.decay;
                let coef = || (3.0f64 / 43.0).powf(1.0 / f64::from(n)) as f32;
                if s.ahd_only {
                    if n == 0 {
                        return self.enter(Stage::Off);
                    }
                    return self.set(Stage::Decay, n, 1.075, coef(), 1.0, 0.0);
                }
                if n == 0 || s.sustain >= 1.0 {
                    return self.enter(Stage::Sustain);
                }
                self.set(Stage::Decay, n, 1.075, coef(), 1.0 - s.sustain, s.sustain);
            }
            Stage::Sustain => self.set(Stage::Sustain, 0, 1.075, 1.0, 0.0, s.sustain),
            Stage::Release => {
                let n = s.release;
                if n == 0 {
                    return self.enter(Stage::Off);
                }
                let coef = (3.0f64 / 43.0).powf(1.0 / f64::from(n)) as f32;
                self.set(Stage::Release, n, 1.075, coef, self.out, 0.0);
            }
            Stage::Off => self.set(Stage::Off, 0, 0.075, 1.0, 0.0, 0.0),
        }
    }

    fn set(&mut self, stage: Stage, left: u32, state: f32, coef: f32, scale: f32, offset: f32) {
        self.stage = stage;
        self.left = left;
        self.state = state;
        self.coef = coef;
        self.scale = scale;
        self.offset = offset;
    }

    /// The next control step's value.
    fn step(&mut self) -> f32 {
        if !self.started {
            self.enter(Stage::Attack);
        }
        if self.release_pending && self.s.ahd_only {
            self.release_pending = false;
        }
        if self.release_pending && self.stage != Stage::Release && self.stage != Stage::Off {
            self.release_pending = false;
            self.enter(Stage::Release);
        }
        let out = (self.state - 0.075).mul_add(self.scale, self.offset);
        self.out = out;
        self.state *= self.coef;
        if self.left > 0 {
            self.left -= 1;
            if self.left == 0 {
                let next = match self.stage {
                    Stage::Attack => Stage::Hold,
                    Stage::Hold => Stage::Decay,
                    Stage::Decay if self.s.ahd_only => Stage::Off,
                    Stage::Decay => Stage::Sustain,
                    _ => Stage::Off,
                };
                self.enter(next);
            }
        }
        out
    }

    /// The next frame's level (0..=1), the step values ramped one step late.
    pub fn tick(&mut self) -> f32 {
        self.tick_by(|| 1.0)
    }

    /// As [`Self::tick`], each step's value multiplied by `by()` (another
    /// volume modulator's value at that step, e.g. a flex envelope beside
    /// it) before the ramp: the product is ramped once.
    ///
    /// Ported from KONTRA (FastTrackStudios/kontra,
    /// `crates/engine/voice/src/envelope.rs` `Kontakt::tick_by` @ 7c3c77980;
    /// Apache-2.0, © DerpcatMusic and contributors).
    pub fn tick_by(&mut self, by: impl FnOnce() -> f32) -> f32 {
        if self.phase == 0 {
            let raw = self.step();
            self.raw = [self.raw[1], raw];
            let v = raw.max(0.0) * by().max(0.0);
            if self.started {
                self.prev = self.cur;
            } else {
                self.prev = v;
                self.started = true;
            }
            self.cur = v;
        }
        let level = self.prev + (self.phase as f32 * 0.031_25) * (self.cur - self.prev);
        self.phase = (self.phase + 1) % STEP;
        level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(attack: u32, release: u32) -> Settings {
        Settings {
            attack,
            hold: 0,
            decay: 0,
            sustain: 1.0,
            release,
            curve: 0.0,
            ahd_only: false,
        }
    }

    /// The first step's value holds over the first 32 frames; the ramp then
    /// reaches each value a step late, and full level after the attack.
    #[test]
    fn an_attack_ramps_one_step_late_to_full_level() {
        let mut e = Ahdsr::new(settings(4, 10));
        let first: Vec<f32> = (0..32).map(|_| e.tick()).collect();
        assert!(first.iter().all(|&x| x == first[0]));
        for _ in 0..32 * 6 {
            e.tick();
        }
        assert!((e.tick() - 1.0).abs() < 1e-5);
    }

    /// STRIKEFORCE Bomber 3 Solo: an attack routed by velocity at intensity
    /// −1 settles to the step counts Kontakt renders (KONTRA 980aebf7e: 25
    /// measured, the rest from the decoded law; null −39.4 → −77.9 dB).
    #[test]
    fn a_time_route_starts_from_whole_steps() {
        let steps = |ms: f32, v: f32| {
            let s = Settings::from_ms([ms, 0.0, 0.0, 0.0], 1.0, 0.0, false, 48_000);
            routed_steps(s.attack, v / 127.0, -1.0, ATTACK_KNOB, 48_000)
        };
        assert_eq!(steps(19.307_165, 4.0), 25);
        assert_eq!(steps(19.307_165, 86.0), 3);
        assert_eq!(steps(19.307_165, 127.0), 0);
        assert_eq!(steps(39.888_34, 4.0), 53);
        assert_eq!(steps(39.888_34, 86.0), 4);
        assert_eq!(steps(39.888_34, 127.0), 0);
        // STRIKEFORCE PitchDrum 5's close attack (4.906 ms, 7 steps) at
        // intensity 0: 7 in f32, where f64 algebra truncated 6.9999995 to 6
        // (KONTRA bd46b014d: null −40.4 → −112.1 dB).
        assert_eq!(routed_steps(7, 0.5, -0.0, ATTACK_KNOB, 48_000), 7);
    }

    /// CSSS Violin I's sustain release: 10 s on the knob, CC81 at 85, the
    /// route at intensity 1 scales the knob to 596 ms (KONTRA c81bc2111:
    /// probe −7.6 → −29.6 dB).
    #[test]
    fn a_release_route_scales_the_knob_not_the_time() {
        let s = Settings::from_ms([0.0, 0.0, 0.0, 10_000.0], 1.0, 0.0, false, 48_000);
        let steps = routed_steps(s.release, 85.0 / 127.0, 1.0, RELEASE_KNOB, 48_000);
        let ms = steps as f32 / 1.5;
        assert!((ms - 596.1).abs() < 1.0, "{ms}");
        // the knob's ends: the stage itself and nothing
        assert!(routed_steps(s.release, 1.0, 1.0, RELEASE_KNOB, 48_000).abs_diff(s.release) <= 1);
        assert_eq!(routed_steps(s.release, 0.0, 1.0, RELEASE_KNOB, 48_000), 0);
    }

    /// The key-up reads the release routes again: a controller that moved
    /// since the note's start sets the release; a velocity source keeps the
    /// note's velocity.
    #[test]
    fn release_routes_read_the_controllers_at_the_key_up() {
        let base = Settings::from_ms([0.0, 0.0, 0.0, 10_000.0], 1.0, 0.0, false, 48_000).release;
        let routes = ReleaseRoutes::new([(TimeSource::Cc(81), 1.0)], base, 48_000).unwrap();
        assert_eq!(routes.steps(|_| 85), routed_steps(base, 85.0 / 127.0, 1.0, RELEASE_KNOB, 48_000));
        assert!(routes.steps(|_| 20) < routes.steps(|_| 85));
        let by_velocity = ReleaseRoutes::new([(TimeSource::Velocity(0.5), 1.0)], base, 48_000).unwrap();
        assert_eq!(by_velocity.steps(|_| 0), by_velocity.steps(|_| 127));
        assert!(ReleaseRoutes::new([], base, 48_000).is_none());
    }

    /// A release length set before the key-up is the one it runs; set once
    /// the release runs, it changes nothing.
    #[test]
    fn a_release_length_set_before_the_key_up_is_used() {
        let mut e = Ahdsr::new(settings(0, 1000));
        for _ in 0..64 {
            e.tick();
        }
        e.set_release_steps(2);
        e.release();
        for _ in 0..32 {
            e.tick();
        }
        e.set_release_steps(1000);
        let mut frames = 32;
        while !e.is_off() {
            e.tick();
            frames += 1;
            assert!(frames < 2000);
        }
        assert_eq!(frames, 32 * 4);
    }

    /// A stage's step count is formed in f32: 290 ms at 48 kHz is 435
    /// steps (f64 truncates 434.99999 to 434).
    #[test]
    fn step_counts_are_formed_in_f32() {
        let s = Settings::from_ms([290.0, 578.0, 4.906, 10_000.0], 1.0, 0.0, false, 48_000);
        assert_eq!((s.attack, s.hold, s.decay, s.release), (435, 867, 7, 15_000));
    }

    /// The release runs its steps from the key-up's next step, then the voice
    /// is off once the ramp has reached 0.
    #[test]
    fn a_release_ends_on_its_step_count() {
        let mut e = Ahdsr::new(settings(0, 10));
        for _ in 0..320 {
            e.tick();
        }
        e.release();
        let mut frames = 0;
        while !e.is_off() {
            e.tick();
            frames += 1;
            assert!(frames < 2000);
        }
        // the step it was pending in, 10 release steps, the ramp's late step
        assert_eq!(frames, 32 * 12);
    }
}
