//! Modulation summed at the slot, against what the test works out frame by
//! frame, with the allocator counting.

use std::sync::{Arc, Mutex};

use audio::Audio;
use curve::{Point, Wave};
use parameter_modulation::{Listen, Place, Rate, Route, Source, depth_key, heard};
use processor::{Direction, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, Samples};
use transport::{Timeline, TimelineEvent};

use super::slot::{FORMAT, RATE, THROUGH};
use crate::{EffectSlot, EffectSlotController, Lanes, Routed, depth_lane};

const HZ: f64 = 48_000.0;
/// The parameter the tests swing.
const CUTOFF: u32 = 5;

type Told = Arc<Mutex<Vec<(u64, u32, f64)>>>;

/// A gain whose one parameter is what it's told on each frame; it keeps
/// what it was told.
struct Gain {
    told: Told,
    gains: Vec<f64>,
    now: f64,
}

fn gain() -> (Gain, Told) {
    let told: Told = Arc::new(Mutex::new(Vec::with_capacity(100_000)));
    let gain = Gain {
        told: told.clone(),
        gains: vec![f64::NAN; FORMAT.max_frames as usize],
        now: 1.0,
    };
    (gain, told)
}

impl Processor for Gain {
    fn name(&self) -> &'static str {
        "gain"
    }
    fn ports(&self) -> &[Port] {
        THROUGH
    }
    fn automate(&mut self, at: u64, index: u32, value: f64) {
        self.told.lock().unwrap().push((at, index, value));
        self.gains[at as usize % FORMAT.max_frames as usize] = value;
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for k in 0..block.frames as usize {
            let told = std::mem::replace(&mut self.gains[k], f64::NAN);
            if !told.is_nan() {
                self.now = told;
            }
            for c in 0..2 {
                out.channel_mut(c)[k] = input.channel(c)[k] * self.now as f32;
            }
        }
    }
}

/// A slot being played by hand.
struct Playing {
    controller: EffectSlotController,
    slot: EffectSlot,
    rig: Rig,
    block: Block,
    played: i64,
    told: Told,
}

impl Playing {
    fn new(listens: bool) -> Playing {
        let (gain, told) = gain();
        // On a Mac a mutex allocates the first time it's locked.
        drop(told.lock().unwrap());
        let (controller, slot) = EffectSlot::new(Box::new(gain), RATE, 2, true, 1.0);
        let slot = if listens { slot.with_a_key() } else { slot };
        Playing {
            controller,
            rig: Rig::new(&slot, &FORMAT),
            slot,
            block: Block::new(0, FORMAT.max_frames, RATE),
            played: 0,
            told,
        }
    }

    fn port(&self, name: &str) -> usize {
        let mut inputs = self.slot.ports().iter().filter(|port| port.direction == Direction::Input);
        inputs.position(|port| port.name == name).expect(name)
    }

    /// One block at 120 bpm, 0.5 in and `key` in its sidechain, allocating
    /// nothing: the left of what comes out.
    fn step(&mut self, playing: bool, key: Option<&[f32]>) -> Vec<f32> {
        let (timeline, frames) = (self.port("timeline"), self.block.frames);
        self.rig.clear_inputs(frames);
        self.rig.input::<Timeline>(timeline).unwrap().push(TimelineEvent {
            position: Samples(self.played),
            playing,
            bpm: 120.0,
            ..TimelineEvent::default()
        });
        for c in 0..2 {
            self.rig.input::<Audio>(0).unwrap().channel_mut(c).fill(0.5);
        }
        if let Some(key) = key {
            let port = self.port("key");
            self.rig.input::<Audio>(port).unwrap().channel_mut(1)[..key.len()].copy_from_slice(key);
        }
        architect::rt::assert_no_alloc(|| self.rig.run(&mut self.slot, &self.block));
        if playing {
            self.played += i64::from(frames);
        }
        self.block = self.block.next();
        self.rig.output::<Audio>(0).unwrap().channel(0)[..frames as usize].to_vec()
    }

    fn told(&self) -> Vec<(u64, u32, f64)> {
        self.told.lock().unwrap().clone()
    }
}

fn sine(id: u32, rate: Rate, depth: f64) -> Route {
    Route {
        id,
        source: Source::Wave {
            wave: Wave::Sine,
            rate,
            phase: 0.0,
        },
        parameter: "cutoff".into(),
        depth,
        bipolar: true,
        enabled: true,
    }
}

fn on(lane: u32, route: Route) -> Routed {
    Routed { route, lane }
}

/// A ramp from 0.2 to 0.8 over 0.1 s, then flat.
fn ramp() -> Vec<Point> {
    vec![Point::new(0.0, 0.2), Point::new(0.1, 0.8)]
}

fn held(value: f64) -> Vec<Point> {
    vec![Point::new(0.0, value)]
}

#[test]
fn an_lfo_rides_on_top_of_an_automated_cutoff_and_allocates_nothing() {
    let route = sine(1, Rate::Quarters(0.25), 0.3);
    let mut playing = Playing::new(false);
    playing
        .controller
        .play(Lanes::new([(CUTOFF, ramp())]).swung(vec![on(CUTOFF, route.clone())]));
    for _ in 0..40 {
        playing.step(true, None);
    }
    // Held at the top it isn't told the same value again, so what it last
    // heard is checked on every frame.
    let mut told = playing.told().into_iter().peekable();
    let mut now = f64::NAN;
    for frame in 0..40 * u64::from(FORMAT.max_frames) {
        while let Some((_, index, value)) = told.next_if(|(at, ..)| *at == frame) {
            assert_eq!(index, CUTOFF);
            now = value;
        }
        let seconds = frame as f64 / HZ;
        let place = Place {
            seconds,
            quarters: seconds * 2.0,
        };
        let base = curve::value_at(&ramp(), seconds).unwrap();
        let wave = route.source.at(place).unwrap();
        let expected = heard(base, 0.3 * (2.0 * wave - 1.0));
        assert!((now - expected).abs() < 1e-9, "frame {frame}: {now}, not {expected}");
    }
    assert!(told.next().is_none(), "nothing told after the last frame, or out of order");
}

#[test]
fn a_sidechain_follower_ducks_a_gain() {
    let (attack, release) = (0.001, 0.02);
    let duck = Route {
        source: Source::Follower {
            of: Listen::Key,
            attack,
            release,
        },
        depth: -0.8,
        bipolar: false,
        ..sine(1, Rate::Hertz(1.0), 0.0)
    };
    let mut playing = Playing::new(true);
    playing.controller.play(Lanes::new([(0, held(1.0))]).swung(vec![on(0, duck)]));
    // A kick 1,000 frames long, on the third block's middle.
    let kick = |frame: usize| if (640..1_640).contains(&frame) { 0.9_f32 } else { 0.0 };
    let share = |seconds: f64| 1.0 - (-1.0 / (seconds * HZ)).exp();
    let mut level = 0.0_f64;
    let mut lowest = 1.0_f32;
    for n in 0..30 {
        let key: Vec<f32> = (0..256).map(|k| kick(n * 256 + k)).collect();
        for (k, sample) in playing.step(true, Some(&key)).into_iter().enumerate() {
            let now = f64::from(key[k]);
            level += (now - level) * share(if now > level { attack } else { release });
            let expected = 0.5 * (1.0 - 0.8 * level) as f32;
            assert!((sample - expected).abs() < 1e-6, "frame {}: {sample}, not {expected}", n * 256 + k);
            lowest = lowest.min(sample);
        }
    }
    assert!(lowest < 0.15, "down by 0.72 under the kick: {lowest}");
}

#[test]
fn a_follower_goes_on_from_where_it_was_when_what_it_swings_around_is_moved() {
    let follow = Route {
        source: Source::Follower {
            of: Listen::Input,
            attack: 0.05,
            release: 0.05,
        },
        depth: 0.5,
        bipolar: false,
        ..sine(4, Rate::Hertz(1.0), 0.0)
    };
    let mut playing = Playing::new(false);
    let around = |base: f64| Lanes::new([(0, held(base))]).swung(vec![on(0, follow.clone())]);
    playing.controller.play(around(0.0));
    for _ in 0..10 {
        playing.step(true, None);
    }
    let before = playing.told().last().unwrap().2;
    assert!(before > 0.1, "risen some way: {before}");
    playing.controller.play(around(0.25));
    playing.step(true, None);
    let after = playing.told()[..].iter().find(|(frame, ..)| *frame == 2_560).unwrap().2;
    assert!((after - before - 0.25).abs() < 0.001, "{before} then {after}: no start over");
}

#[test]
fn a_route_s_depth_is_automated_and_swung_like_any_parameter() {
    let slow = sine(1, Rate::Hertz(5.0), 0.0);
    let depth = depth_lane(&depth_key(1)).unwrap();
    // Its depth ridden from 0 to 0.4 (0.5 to 0.7 of −1 to 1), and swung by another.
    let ride = vec![Point::new(0.0, 0.5), Point::new(0.1, 0.7)];
    let other = Route {
        parameter: depth_key(1),
        ..sine(2, Rate::Hertz(3.0), 0.1)
    };
    let mut playing = Playing::new(false);
    playing
        .controller
        .play(Lanes::new([(CUTOFF, held(0.5)), (depth, ride.clone())]).swung(vec![on(CUTOFF, slow), on(depth, other)]));
    for _ in 0..30 {
        playing.step(true, None);
    }
    let turn = |hertz: f64, seconds: f64| (std::f64::consts::TAU * hertz * seconds).sin();
    for (frame, index, value) in playing.told() {
        assert_eq!(index, CUTOFF, "the effect is never told of a depth");
        let seconds = frame as f64 / HZ;
        let set = curve::value_at(&ride, seconds).unwrap() + 0.1 * turn(3.0, seconds);
        let expected = 0.5 + (2.0 * set - 1.0) * turn(5.0, seconds);
        assert!((value - expected).abs() < 1e-6, "frame {frame}: {value}, not {expected}");
    }
}

#[test]
fn stopped_a_wave_goes_on_and_the_rings_say_how_far_it_swings() {
    let mut playing = Playing::new(false);
    // A whole cycle a block (256 frames).
    let route = sine(1, Rate::Hertz(HZ / 256.0), 0.25);
    playing
        .controller
        .play(Lanes::new([(CUTOFF, held(0.5))]).swung(vec![on(CUTOFF, route.clone())]));
    assert_eq!(playing.controller.rings(), []);
    playing.step(false, None);
    assert!(playing.told().len() > 200, "with nothing rolling");
    let rings = playing.controller.rings();
    let [ring] = rings[..] else { panic!("one swung: {rings:?}") };
    assert_eq!((ring.place, ring.base), (CUTOFF, 0.5));
    assert!((ring.low - 0.25).abs() < 1e-4 && (ring.high - 0.75).abs() < 1e-4, "{ring:?}");
    // Switched off, it's at its base and has no ring.
    let off = Route { enabled: false, ..route };
    playing
        .controller
        .play(Lanes::new([(CUTOFF, held(0.5))]).swung(vec![on(CUTOFF, off)]));
    playing.step(false, None);
    assert_eq!(playing.told().last().unwrap().2, 0.5);
    assert_eq!(playing.controller.rings(), []);
}

/// What a route costs: `cargo test --release -p effect-slot --lib --
/// --ignored what_a_route_costs --nocapture` (PERF.md).
#[test]
#[ignore = "integration: a measurement"]
fn what_a_route_costs() {
    let time = |routes: u32| {
        let mut playing = Playing::new(false);
        let swung = (0..routes).map(|n| on(CUTOFF, sine(n, Rate::Quarters(1.0), 0.01))).collect();
        playing.controller.play(Lanes::new([(CUTOFF, ramp())]).swung(swung));
        let from = std::time::Instant::now();
        for _ in 0..2_000 {
            playing.told.lock().unwrap().clear();
            playing.step(true, None);
        }
        from.elapsed().as_nanos() as f64 / (2_000.0 * f64::from(FORMAT.max_frames))
    };
    let (none, one, sixteen) = (time(0), time(1), time(16));
    println!("a frame: {none:.1} ns with no route, {one:.1} with one, {sixteen:.1} with sixteen");
    assert!((sixteen - one) / 15.0 < 200.0, "a route a frame, in a debug build too");
}
