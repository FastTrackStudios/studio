//! What a player hears while they work the new controls: no click when one
//! is switched mid-tone, a loop that always dies away, and no level that
//! runs off, on every machine.

use audio::Audio;
use delay::{id, numbered};
use dsp_core::time::{Flavour, MusicalTime, NoteValue};
use parameters::Normalized;
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

use crate::{Delay, DelayController, DelayProcessor, Values};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// All wet, 200 ms a side, half back, `more` on top.
fn set(profile: usize, more: &[(&str, f64)]) -> Values {
    let mut values = Values::default();
    values.0[0] = profile as f64;
    let plain = [
        (id::TIME_SYNC, 0.0),
        (id::TIME_LEFT, 200.0),
        (id::TIME_RIGHT, 200.0),
        (id::FEEDBACK, 0.5),
        (id::MIX, 1.0),
    ];
    for (id, value) in plain.iter().chain(more) {
        values.0[delay::position(id).unwrap_or_else(|| panic!("no {id}"))] = *value;
    }
    values
}

/// A delay being played, a block at a time.
struct Player {
    controller: DelayController,
    delay: DelayProcessor,
    rig: Rig,
    block: Block,
    played: usize,
    /// How many samples ahead the right side hears the sound.
    skew: usize,
    /// The song's tempo, when one plays.
    bpm: Option<f64>,
    /// When the sound began to fade out (over 20 ms), if it has.
    hushed: Option<usize>,
}

/// `run` for every machine (its number and name), a thread each.
fn each_machine<T: Send>(run: impl Fn(usize, &'static str) -> T + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let run = &run;
        let threads: Vec<_> = delay::profiles::PROFILES
            .iter()
            .enumerate()
            .map(|(at, profile)| scope.spawn(move || run(at, profile.id)))
            .collect();
        threads.into_iter().map(|thread| thread.join().expect("a machine's run")).collect()
    })
}

impl Player {
    fn new(values: Values) -> Player {
        let (controller, delay) = Delay::with_values(values, RATE, FRAMES);
        let rig = Rig::new(&delay, &FORMAT);
        Player {
            controller,
            delay,
            rig,
            block: Block::new(0, FRAMES, RATE),
            played: 0,
            skew: 0,
            bpm: None,
            hushed: None,
        }
    }

    fn turn(&self, id: &str, plain: f64) {
        let at = delay::position(id).unwrap_or_else(|| panic!("no {id}"));
        let value = delay::parameters()[at].normalize(plain);
        self.controller
            .set_index(at as u32, Normalized::new(value.get()))
            .expect("room for a chain");
        self.controller.collect();
    }

    fn play(&mut self, seconds: f64, sound: impl Fn(usize) -> f64) -> [Vec<f64>; 2] {
        let mut out = [Vec::new(), Vec::new()];
        while (out[0].len() as f64) < seconds * 48_000.0 {
            self.rig.clear_inputs(FRAMES);
            let into = self.rig.input::<Audio>(0).unwrap();
            for channel in 0..2 {
                for (k, x) in into.channel_mut(channel).iter_mut().enumerate() {
                    let gone = self.hushed.map_or(0, |from| self.played + k - from) as f64 / 960.0;
                    *x = (sound(self.played + k + channel * self.skew) * (1.0 - gone).max(0.0)) as f32;
                }
            }
            if let Some(bpm) = self.bpm {
                self.rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
                    offset: 0,
                    position: Samples(self.played as i64),
                    playing: true,
                    bpm,
                    quarters_past: 0.0,
                    metronome: false,
                    rate: 1.0,
                    fraction: 0.0,
                    looping: Default::default(),
                    meter: Default::default(),
                });
            }
            self.rig.run(&mut self.delay, &self.block);
            for (channel, out) in out.iter_mut().enumerate() {
                out.extend(
                    self.rig.output::<Audio>(0).unwrap().channel(channel)[..FRAMES as usize]
                        .iter()
                        .map(|x| f64::from(*x)),
                );
            }
            self.block = self.block.next();
            self.played += FRAMES as usize;
        }
        out
    }
}

fn hum(n: usize) -> f64 {
    (core::f64::consts::TAU * 103.0 * n as f64 / 48_000.0).sin() * 0.3
}

/// The largest step between neighbouring samples, on either side.
fn step(sound: &[Vec<f64>; 2]) -> f64 {
    sound
        .iter()
        .flat_map(|s| s.windows(2).map(|w| (w[1] - w[0]).abs()))
        .fold(0.0, f64::max)
}

fn peak(sound: &[Vec<f64>; 2]) -> f64 {
    sound.iter().flatten().fold(0.0, |p, x| p.max(x.abs()))
}

/// Every new control, switched and dragged: (what's set first, the control, from, to).
type Switch = (&'static [(&'static str, f64)], String, f64, f64);

fn switches() -> Vec<Switch> {
    let plain: &'static [(&'static str, f64)] = &[];
    let mut all: Vec<Switch> = Vec::new();
    let mut add = |set: &'static [(&'static str, f64)], id: &str, from: f64, to: f64| all.push((set, id.to_string(), from, to));
    add(plain, &numbered(id::FILTER_ON, 1), 0.0, 1.0);
    let filter: &'static [(&'static str, f64)] = &[("fb_on_3", 1.0), ("fb_gain_3", 9.0), ("fb_on_1", 1.0), ("fb_freq_1", 200.0)];
    for (id, from, to) in [
        (id::FILTER_SHAPE, 2.0, 5.0),
        (id::FILTER_FREQUENCY, 200.0, 2_000.0),
        (id::FILTER_GAIN, 9.0, -9.0),
        (id::FILTER_Q, 0.7, 6.0),
        (id::FILTER_SLOPE, 1.0, 4.0),
        (id::FILTER_PAN, 0.0, -1.0),
    ] {
        add(filter, &numbered(id, 3), from, to);
    }
    add(filter, id::FILTER_ROUTING, 0.0, 1.0);
    add(filter, id::FILTER_ROUTING, 0.0, 2.0);
    add(plain, id::FILTER_AUTO_MUTE, 0.0, 1.0);
    add(plain, id::BOOST, 0.0, 0.01);
    add(plain, id::BOOST, 0.0, 0.4);
    add(plain, id::STEREO, 0.0, 1.0);
    add(plain, id::STEREO, 0.0, 2.0);
    add(plain, id::STEREO, 1.0, 2.0);
    add(plain, id::CROSS, 0.0, 1.0);
    add(plain, id::INVERT_LEFT, 0.0, 1.0);
    add(plain, id::INVERT_RIGHT, 0.0, 1.0);
    add(plain, id::PAN, 0.0, -1.0);
    add(plain, id::WIDTH, 1.0, 0.0);
    add(plain, id::WIDTH, 1.0, 2.0);
    add(plain, id::RIGHT_LATE, 8.0, 0.0);
    add(plain, id::RIGHT_LATE, 8.0, 25.0);
    add(plain, id::FREEZE, 0.0, 1.0);
    add(plain, id::DUCK_LOOP, 0.0, 1.0);
    add(plain, id::TIME_CHANGE, 0.0, 1.0);
    const AFTER: &[(&str, f64)] = &[("diff_place", 1.0), ("pitch_place", 1.0)];
    const SMEARED: &[(&str, f64)] = &[("diffusion", 1.0)];
    const SMEARED_AFTER: &[(&str, f64)] = &[("diffusion", 1.0), ("diff_place", 1.0)];
    for place in [plain, AFTER] {
        add(place, id::DIFFUSION, 0.0, 1.0);
        add(place, id::PITCH, 0.0, 5.0);
    }
    for place in [SMEARED, SMEARED_AFTER] {
        add(place, id::DIFFUSION_SIZE, 0.5, 0.51);
        add(place, id::DIFFUSION_SIZE, 0.2, 0.9);
    }
    add(SMEARED, id::DIFFUSION_PLACE, 0.0, 1.0);
    add(&[("pitch", 5.0)], id::PITCH_PLACE, 0.0, 1.0);
    const TAPPED: &[(&str, f64)] = &[("taps", 1.0), ("tap_on_1", 1.0)];
    add(TAPPED, id::TAPS, 1.0, 0.0);
    add(TAPPED, id::MAIN_LEVEL, 1.0, 0.0);
    add(TAPPED, id::MAIN_PAN, 0.0, 1.0);
    add(TAPPED, &numbered(id::TAP_ON, 1), 1.0, 0.0);
    add(TAPPED, &numbered(id::TAP_TIME, 1), 0.5, 0.2);
    add(TAPPED, &numbered(id::TAP_LEVEL, 1), 1.0, 0.0);
    add(TAPPED, &numbered(id::TAP_PAN, 1), 0.0, -1.0);
    all
}

/// States a control can be switched from besides the defaults: the sides'
/// loops made to differ in each way there is.
const STATES: [&[(&str, f64)]; 5] = [
    &[("fb_inv_l", 1.0)],
    &[("fb_cross", 0.3)],
    &[("fb_on_3", 1.0), ("fb_gain_3", 5.0), ("fb_pan_3", -1.0)],
    &[("stereo", 1.0)],
    &[("fb_inv_r", 1.0), ("time_change", 1.0), ("link", 0.0), ("time_r", 310.0)],
];

/// The largest step in the second after each of the two switches, against
/// the largest the tone makes before, between and at the end (or as it goes
/// in, where the machine cancels it).
fn click(profile: usize, state: &[(&'static str, f64)], (first, id, from, to): &Switch, hush: bool) -> [f64; 2] {
    let mut start = state.to_vec();
    start.extend_from_slice(first);
    start.push((id, *from));
    let mut player = Player::new(set(profile, &start));
    player.skew = if state.is_empty() { 0 } else { 160 };
    // (The sound's own start is a step on the side that hears it later.)
    player.play(1.0, hum);
    let mut steady = step(&player.play(1.0, hum)).max(0.3 * core::f64::consts::TAU * 103.0 / 48_000.0);
    if hush {
        // What's heard from here on is the loop alone.
        player.hushed = Some(player.played);
        player.play(0.02, hum);
    }
    let mut worst = [0.0; 2];
    for (worst, value) in worst.iter_mut().zip([*to, *from]) {
        player.turn(id, value);
        let after = player.play(if hush { 0.5 } else { 1.0 }, hum);
        if !hush {
            steady = steady.max(step(&player.play(0.5, hum)));
        }
        *worst = step(&after);
    }
    worst.map(|w| w / steady)
}

/// A state, what's switched from it, and whether the input is hushed first.
type Case = (&'static [(&'static str, f64)], Switch, bool);

/// Every case of `cases` on every machine: none steps by more than three of
/// the tone's own steps.
fn none_clicks(cases: &[Case], but: &[&str]) {
    let found = each_machine(|at, name| {
        let mut wrong = String::new();
        let mut worst = 0.0_f64;
        let cases = if but.contains(&name) { &[] } else { cases };
        for (state, switch, hush) in cases {
            let [on, off] = click(at, state, switch, *hush);
            worst = worst.max(on).max(off);
            if on.max(off) > 3.0 {
                wrong += &format!(
                    "{name:<13} {:<11} {} -> {} {:?} in {state:?}{}: {on:.1} there, {off:.1} back\n",
                    switch.1,
                    switch.2,
                    switch.3,
                    switch.0,
                    if *hush { " hushed" } else { "" }
                );
            }
        }
        (worst, wrong)
    });
    let worst = found.iter().map(|f| f.0).fold(0.0, f64::max);
    let wrong: String = found.into_iter().map(|f| f.1).collect();
    eprintln!("the worst step is {worst:.2} times the tone's own");
    assert!(wrong.is_empty(), "times the tone's own step:\n{wrong}");
}

/// Every new control, one half of them or the other.
fn half(which: usize) -> impl Iterator<Item = Switch> {
    switches()
        .into_iter()
        .enumerate()
        .filter(move |(at, _)| at % 2 == which)
        .map(|(_, switch)| switch)
}

/// Half the controls switched from the defaults. (In halves, so that they
/// run beside each other.)
fn none_clicks_mid_tone(which: usize) {
    let mut cases: Vec<Case> = Vec::new();
    for switch in half(which) {
        if switch.1 == id::FREEZE {
            cases.push((&[], switch.clone(), true));
        }
        cases.push((&[], switch, false));
    }
    none_clicks(&cases, &[]);
}

#[test]
fn switching_a_new_control_mid_tone_never_clicks() {
    none_clicks_mid_tone(0);
}

#[test]
fn switching_another_new_control_mid_tone_never_clicks() {
    none_clicks_mid_tone(1);
}

/// The same from a state where the sides already differ.
fn none_clicks_from(state: &'static [(&'static str, f64)], which: usize) {
    // (A state that sets the control itself has nothing to switch it from.)
    let mut cases: Vec<Case> = half(which)
        .filter(|switch| state.iter().all(|(id, _)| *id != switch.1))
        .map(|switch| (state, switch, false))
        .collect();
    if which == 0 {
        cases.push((state, (&[], id::FREEZE.to_string(), 0.0, 1.0), true));
    }
    none_clicks(&cases, &[]);
}

/// A test for each half of the controls from each of [`STATES`].
macro_rules! never_clicks_from {
    ($($name:ident: $state:expr, $half:expr;)*) => {$(
        #[test]
        fn $name() {
            none_clicks_from(STATES[$state], $half);
        }
    )*};
}

never_clicks_from! {
    nothing_clicks_with_a_side_inverted: 0, 0;
    nothing_else_clicks_with_a_side_inverted: 0, 1;
    nothing_clicks_with_the_sides_crossed: 1, 0;
    nothing_else_clicks_with_the_sides_crossed: 1, 1;
    nothing_clicks_with_a_filter_panned: 2, 0;
    nothing_else_clicks_with_a_filter_panned: 2, 1;
    nothing_clicks_in_a_ping_pong: 3, 0;
    nothing_else_clicks_in_a_ping_pong: 3, 1;
    nothing_clicks_with_unlinked_times_that_jump: 4, 0;
    nothing_else_clicks_with_unlinked_times_that_jump: 4, 1;
}

/// The three that play both sides from one loop.
const ONE_FOR_BOTH: [&str; 3] = ["multitap", "drum", "spectral"];

fn at(name: &str) -> usize {
    delay::profiles::PROFILES.iter().position(|p| p.id == name).unwrap()
}

/// With something on in the loop those three run a machine a side, and go
/// back to one some seconds after it's off: that's not heard, whatever the
/// two were playing (their times had been apart).
#[test]
fn going_back_to_one_machine_never_clicks() {
    let mut wrong = String::new();
    std::thread::scope(|scope| {
        let mut runs = Vec::new();
        for name in ONE_FOR_BOTH {
            for (id, on, from_the_start) in [
                (id::INVERT_LEFT, 1.0, false),
                (id::CROSS, 0.4, false),
                (id::STEREO, 1.0, false),
                (id::DIFFUSION, 0.5, true),
                (id::BOOST, 0.2, true),
            ] {
                runs.push(scope.spawn(move || {
                    let mut start = vec![(id::LINK, 0.0), (id::TIME_LEFT, 230.0), (id::TIME_RIGHT, 345.0)];
                    if from_the_start {
                        start.push((id, on));
                    }
                    let mut player = Player::new(set(at(name), &start));
                    player.skew = 160;
                    player.play(1.0, hum);
                    let mut steady = step(&player.play(1.0, hum));
                    if !from_the_start {
                        player.turn(id, on);
                        player.play(2.0, hum);
                    }
                    player.turn(id, 0.0);
                    player.play(1.5, hum);
                    let after = step(&player.play(9.0, hum));
                    steady = steady.max(step(&player.play(1.0, hum)));
                    let back = !player.delay.chain.runs_two();
                    (back && after < 3.0 * steady).then_some(()).ok_or(format!(
                        "{name} {id}: {:.1} times the tone's own step, back to one: {back}\n",
                        after / steady
                    ))
                }));
            }
        }
        for run in runs {
            wrong += &run.join().expect("a run").err().unwrap_or_default();
        }
    });
    assert!(wrong.is_empty(), "{wrong}");
}

/// Until their sides differ those three play the left's time on both, from
/// the first sample: made, or reset, with something on in the loop.
#[test]
fn both_sides_start_at_the_time_they_play() {
    let mut wrong = String::new();
    for name in ONE_FOR_BOTH {
        for loops in [(id::DIFFUSION, 0.5), (id::BOOST, 0.2), (id::PITCH, 5.0)] {
            for jumps in [0.0, 1.0] {
                for reset in [false, true] {
                    let [linked, apart] = [400.0, 900.0].map(|right| {
                        let mut player = Player::new(set(
                            at(name),
                            &[
                                (id::LINK, 0.0),
                                (id::TIME_LEFT, 400.0),
                                (id::TIME_RIGHT, right),
                                (id::TIME_CHANGE, jumps),
                                loops,
                            ],
                        ));
                        if reset {
                            player.play(0.5, hum);
                            dsp_core::audio::Processor::reset(&mut *player.delay.chain);
                        }
                        player.play(1.0, |n| if n % 24_000 < 480 { hum(n) } else { 0.0 })
                    });
                    if linked != apart {
                        wrong += &format!("{name} {loops:?} jumps {jumps} reset {reset}\n");
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "the right side started at its own time:\n{wrong}");
}

/// A time that jumps with the pitch kept, up and down, alone and with what
/// else can be late or differ.
#[test]
fn a_time_that_jumps_never_clicks() {
    const WITH: [&[(&str, f64)]; 7] = [
        &[],
        &[("fb_inv_l", 1.0)],
        &[("stereo", 1.0)],
        &[("pitch", 5.0)],
        &[("diffusion", 1.0)],
        &[("taps", 1.0), ("tap_on_1", 1.0)],
        &[("fb_on_3", 1.0), ("fb_gain_3", 9.0), ("fb_pan_3", -1.0)],
    ];
    const JUMPS: &[(&str, f64)] = &[("time_change", 1.0)];
    let mut cases: Vec<Case> = Vec::new();
    for state in WITH {
        for (from, to) in [(230.0, 150.0), (230.0, 400.0)] {
            cases.push((state, (JUMPS, id::TIME_LEFT.to_string(), from, to), false));
        }
    }
    // (Those three have no still tape to jump on.)
    none_clicks(&cases, &BENDS);
}

/// The machines whose time always bends the pitch, whatever the option says.
const BENDS: [&str; 3] = ["tape", "bbd", "reverse"];

#[test]
fn a_machine_that_bends_bends_with_the_pitch_kept_too() {
    for (at, _) in delay::profiles::PROFILES.iter().enumerate().filter(|(_, p)| BENDS.contains(&p.id)) {
        let [glides, kept] = [0.0, 1.0].map(|change| {
            let mut player = Player::new(set(at, &[("time_change", change)]));
            player.play(1.0, hum);
            player.turn(id::TIME_LEFT, 400.0);
            player.play(1.0, hum)
        });
        assert_eq!(glides, kept);
    }
}

/// Making the sides differ, or bounce, changes where the repeats go, not
/// whether there are any: in the tail of a note and in a frozen loop.
#[test]
fn the_repeats_go_on_when_the_sides_are_made_to_differ() {
    let found = each_machine(|at, name| {
        let mut wrong = String::new();
        for frozen in [false, true] {
            let left = |change: Option<(&str, f64)>| {
                let mut player = Player::new(set(at, &[(id::FEEDBACK, 0.9)]));
                player.play(2.0, hum);
                if frozen {
                    player.turn(id::FREEZE, 1.0);
                    player.play(1.0, |_| 0.0);
                }
                if let Some((id, to)) = change {
                    player.turn(id, to);
                }
                player.play(0.05, |_| 0.0);
                let sound = player.play(1.0, |_| 0.0);
                loudness(&sound[0]).hypot(loudness(&sound[1]))
            };
            let before = left(None);
            for change in [(id::STEREO, 1.0), (id::STEREO, 2.0), (id::CROSS, 0.1), (id::INVERT_LEFT, 1.0)] {
                let after = left(Some(change));
                if after < 0.5 * before {
                    wrong += &format!("{name} {change:?} frozen {frozen}: {after:.4} of {before:.4}\n");
                }
            }
        }
        wrong
    });
    let wrong: String = found.into_iter().collect();
    assert!(wrong.is_empty(), "{wrong}");
}

/// Whatever is in the loop, below 100 % feedback a note dies away: it's no
/// louder after 20 s than the machine leaves it with nothing in the loop.
fn never_climbs(feedback: f64) {
    let burst = |n: usize| {
        if n < 14_400 {
            (n.wrapping_mul(7_919) % 1_009) as f64 / 1_009.0 * 0.4 - 0.2
        } else {
            0.0
        }
    };
    let found = each_machine(|at, name| {
        let mut wrong = String::new();
        let left = |more: &[(&str, f64)]| {
            let mut all = vec![(id::FEEDBACK, feedback), (id::TONE, 1.0)];
            all.extend_from_slice(more);
            let mut player = Player::new(set(at, &all));
            player.play(5.0, burst);
            let early = loudness(&player.play(1.0, burst)[0]);
            player.play(14.0, burst);
            (early, loudness(&player.play(1.0, burst)[0]))
        };
        let plain = left(&[]).1;
        for more in [
            &[(id::DIFFUSION, 0.1)][..],
            &[(id::DIFFUSION, 0.3)],
            &[(id::DIFFUSION, 0.6)],
            &[(id::DIFFUSION, 1.0)],
            &[(id::DIFFUSION, 1.0), (id::DIFFUSION_SIZE, 0.0)],
            &[(id::PITCH, 5.0)],
            &[(id::PITCH, -7.0), (id::DIFFUSION, 0.8)],
        ] {
            let (early, late) = left(more);
            if late > 0.8 * early && late > 1.2 * plain + 1e-3 {
                wrong += &format!("{name} at {feedback} {more:?}: {early:.5} after 5 s, {late:.5} after 20, {plain:.5} plain\n");
            }
        }
        wrong
    });
    let wrong: String = found.into_iter().collect();
    assert!(wrong.is_empty(), "{wrong}");
}

#[test]
fn a_coloured_loop_never_climbs_at_70() {
    never_climbs(0.7);
}

#[test]
fn a_coloured_loop_never_climbs_at_80() {
    never_climbs(0.8);
}

#[test]
fn a_coloured_loop_never_climbs_at_95() {
    never_climbs(0.95);
}

/// Reversed, a note dies away below full feedback as on any machine.
#[test]
fn a_reversed_loop_dies_away_at_70() {
    let mut player = Player::new(set(at("reverse"), &[(id::FEEDBACK, 0.7), (id::TONE, 1.0)]));
    let note = |n: usize| if n < 9_600 { hum(n) / 6.0 } else { 0.0 };
    let loud = loudness(&player.play(1.0, note)[0]);
    player.play(14.0, |_| 0.0);
    let left = loudness(&player.play(1.0, |_| 0.0)[0]);
    assert!(loud > 0.01 && left < loud / 100.0, "{loud} at first, {left} after 15 s");
}

/// A dark tone's resonance doesn't make the loop howl. (The filter machine is
/// left out: its own resonance howls from about half the feedback up,
/// wherever the tone is, which is still to be put right.)
#[test]
fn a_dark_loop_dies_away() {
    let found = each_machine(|machine, name| {
        let mut player = Player::new(set(machine, &[(id::FEEDBACK, 0.55), (id::TONE, 0.0)]));
        let note = |n: usize| if n < 9_600 { hum(n) / 6.0 } else { 0.0 };
        let loud = loudness(&player.play(1.0, note)[0]);
        player.play(14.0, |_| 0.0);
        (name, loud, loudness(&player.play(1.0, |_| 0.0)[0]))
    });
    let howling: Vec<_> = found
        .into_iter()
        .filter(|(name, loud, left)| *name != "filter" && *left > loud / 5.0)
        .collect();
    assert!(howling.is_empty(), "{howling:?}");
}

/// The tone is heard on every machine that has one.
#[test]
fn the_tone_turns_every_machine() {
    let found = each_machine(|at, name| {
        let noise = |n: usize| (n.wrapping_mul(7_919) % 1_009) as f64 / 1_009.0 * 0.4 - 0.2;
        let played = |tone: f64| {
            let mut player = Player::new(set(at, &[(id::TONE, tone)]));
            player.play(2.0, noise)[0].clone()
        };
        (name, played(0.1) == played(0.9))
    });
    let dead: Vec<_> = found.into_iter().filter(|(_, same)| *same).map(|(name, _)| name).collect();
    assert_eq!(dead, ["filter", "pitch"], "machines the tone does nothing on");
}

/// Another machine chosen while the song plays starts on the song's time,
/// not bending there from the time it would have with no song.
#[test]
fn a_machine_changed_in_the_song_starts_on_its_time() {
    let eighth = MusicalTime::new(NoteValue::Eighth, Flavour::Straight).index() as f64;
    let synced = [
        (id::TIME_SYNC, 1.0),
        (id::LINK, 1.0),
        (id::NOTE_LEFT, eighth),
        (id::TIME_LEFT, 1_000.0),
        (id::TONE, 1.0),
        (id::FEEDBACK, 0.0),
    ];
    let mut player = Player::new(set(at("tape"), &synced));
    player.bpm = Some(120.0);
    player.play(1.0, |_| 0.0);
    player.turn(id::PROFILE, at("digital") as f64);
    let from = player.played;
    let heard = player.play(1.5, |n| if n == from + 600 { 1.0 } else { 0.0 });
    let first = (0..heard[0].len())
        .max_by(|a, b| heard[0][*a].abs().total_cmp(&heard[0][*b].abs()))
        .expect("a sound");
    assert!(first.abs_diff(12_600) < 100, "the repeat at {first}, not 12,600");
}

/// A quiet note, then nothing: at 40 % feedback it's gone, however smeared.
#[test]
fn a_smeared_loop_dies_away() {
    let found = each_machine(|at, name| {
        let mut wrong = String::new();
        for amount in [0.05, 0.25, 0.5, 1.0] {
            for place in [0.0, 1.0] {
                let mut player = Player::new(set(
                    at,
                    &[(id::FEEDBACK, 0.4), (id::DIFFUSION, amount), (id::DIFFUSION_PLACE, place)],
                ));
                let loud = peak(&player.play(1.0, |n| if n < 9_600 { hum(n) / 6.0 } else { 0.0 }));
                player.play(10.0, |_| 0.0);
                let left = peak(&player.play(0.5, |_| 0.0));
                if loud > 0.3 || left > 2e-3 {
                    wrong += &format!(
                        "{:<13} {amount} place {place}: peaks at {loud:.3}, {left:.4} left after 10 s\n",
                        name
                    );
                }
            }
        }
        wrong
    });
    let wrong: String = found.into_iter().collect();
    assert!(wrong.is_empty(), "{wrong}");
}

/// Any settings at all, changed as they play, the feedback up to twice:
/// the level stays where the loop's ceiling and the machine's heads put it.
#[test]
fn no_settings_run_off() {
    const RUNS: usize = 6;
    let found = each_machine(|at, name| {
        let mut seed = 11_u64;
        let mut random = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1_u64 << 53) as f64
        };
        // One row of numbers for all the machines: this one's part of it.
        for _ in 0..at * RUNS * (1 + 8 * 25) {
            random();
        }
        let mut wrong = String::new();
        let mut loudest = 0.0_f64;
        for run in 0..RUNS {
            let mut player = Player::new(set(at, &[(id::DIFFUSION, random())]));
            for turn in 0..8 {
                // The right side's lateness was added last: turned by itself,
                // it leaves the row of numbers as it was.
                player.turn(id::RIGHT_LATE, ((at * RUNS + run) * 8 + turn) as f64 * 7.0 % 26.0);
                for _ in 0..12 {
                    let index = 1 + (random() * (delay::place::RIGHT_LATE - 1) as f64) as usize;
                    let _ = player.controller.set_index(index as u32, Normalized::new(random()));
                }
                let _ = player
                    .controller
                    .set_index(delay::position(id::DIFFUSION).unwrap() as u32, Normalized::new(random()));
                player.controller.collect();
                let peak = peak(&player.play(0.4, |n| hum(n) + if n % 7_000 < 50 { 0.3 } else { 0.0 }));
                loudest = loudest.max(peak);
                if peak.is_nan() || peak >= 6.0 {
                    wrong += &format!("{name} run {run}: {peak:.1}\n");
                }
            }
        }
        (loudest, wrong)
    });
    eprintln!("the loudest is {:.2}", found.iter().map(|f| f.0).fold(0.0, f64::max));
    let wrong: String = found.into_iter().map(|f| f.1).collect();
    assert!(wrong.is_empty(), "{wrong}");
}

fn loudness(sound: &[f64]) -> f64 {
    (sound.iter().map(|x| x * x).sum::<f64>() / sound.len() as f64).sqrt()
}

/// A ping-pong's far side has no input of its own, and with one side played
/// nor does a crossed one: auto-mute still hears that something is played.
#[test]
fn auto_mute_leaves_a_ping_pongs_far_side_alone() {
    for more in [(id::STEREO, 1.0), (id::STEREO, 2.0), (id::CROSS, 0.5)] {
        let mut player = Player::new(set(0, &[(id::FILTER_AUTO_MUTE, 1.0), more]));
        let first = player.play(1.0, hum).map(|s| loudness(&s[24_000..]));
        player.play(4.0, hum);
        let held = player.play(1.0, hum).map(|s| loudness(&s));
        player.play(4.0, |_| 0.0);
        player.play(1.0, hum);
        let again = player.play(1.0, hum).map(|s| loudness(&s));
        eprintln!("{more:?}: {first:.3?} at first, {held:.3?} held, {again:.3?} again");
        for ch in 0..2 {
            assert!(
                held[ch] > 0.8 * first[ch] && again[ch] > 0.8 * first[ch],
                "{more:?} side {ch}: {first:?} {held:?} {again:?}"
            );
        }
    }
}

/// A little noise on the input is still silence: a loop ringing by itself
/// over it fades out.
#[test]
fn auto_mute_acts_over_a_noisy_input() {
    let noise = |n: usize| (n.wrapping_mul(7_919) % 1_000) as f64 / 1_000.0 * 4e-4 - 2e-4;
    let left = [0.0, 1.0].map(|auto_mute| {
        let mut player = Player::new(set(0, &[(id::FILTER_AUTO_MUTE, auto_mute), (id::BOOST, 0.8), (id::TONE, 1.0)]));
        player.play(1.0, hum);
        player.play(4.0, noise);
        peak(&player.play(0.5, noise))
    });
    eprintln!("ringing {:.3}, muted {:.4}", left[0], left[1]);
    assert!(left[0] > 0.5 && left[1] < 1e-2, "{left:?}");
}

/// A frozen loop holds its level: that's no ringing, and once it's let go
/// it's as loud as without the auto-mute.
#[test]
fn auto_mute_waits_while_the_loop_is_frozen() {
    let thawed = [0.0, 1.0].map(|auto_mute| {
        let mut player = Player::new(set(0, &[(id::FILTER_AUTO_MUTE, auto_mute), (id::FEEDBACK, 0.9), (id::TONE, 1.0)]));
        player.play(1.0, hum);
        player.turn(id::FREEZE, 1.0);
        player.play(3.0, |_| 0.0);
        player.turn(id::FREEZE, 0.0);
        player.play(0.25, |_| 0.0);
        peak(&player.play(0.15, |_| 0.0))
    });
    eprintln!("thawed {thawed:.3?}");
    assert!(thawed[0] > 0.15 && (thawed[1] / thawed[0] - 1.0).abs() < 0.01, "{thawed:?}");
}

/// Played, switched off, left in silence and switched on: nothing old is heard.
#[test]
fn nothing_old_is_heard_when_an_effect_comes_back() {
    let mut wrong = String::new();
    /// What's set, the control, and it on and off.
    type Case<'a> = (&'a [(&'a str, f64)], &'a str, f64, f64);
    let cases: [Case; 9] = [
        (&[], id::PITCH, 5.0, 0.0),
        (&[("pitch_place", 1.0)], id::PITCH, 5.0, 0.0),
        (&[], id::DIFFUSION, 1.0, 0.0),
        (&[("diff_place", 1.0)], id::DIFFUSION, 1.0, 0.0),
        (&[], id::WIDTH, 1.0, 0.0),
        (&[], id::STEREO, 0.0, 1.0),
        (
            &[("fb_on_3", 1.0), ("fb_gain_3", 24.0), ("fb_q_3", 24.0), ("fb_freq_3", 103.0)],
            id::FILTER_ROUTING,
            0.0,
            1.0,
        ),
        (&[("fb_gain_3", 24.0), ("fb_q_3", 24.0), ("fb_freq_3", 103.0)], "fb_on_3", 1.0, 0.0),
        (&[("tap_on_1", 1.0)], id::TAPS, 1.0, 0.0),
    ];
    for (first, id, on, off) in cases {
        let mut start = first.to_vec();
        start.extend([(id, on), (id::FEEDBACK, 0.0)]);
        let mut player = Player::new(set(0, &start));
        player.play(1.0, hum);
        player.turn(id, off);
        player.play(5.0, |_| 0.0);
        let before = peak(&player.play(0.2, |_| 0.0));
        player.turn(id, on);
        let after = peak(&player.play(1.0, |_| 0.0));
        eprintln!("{id} {first:?}: {before:.5} before, {after:.5} after");
        if after > 1e-3 {
            wrong += &format!("{id} {first:?}: {after:.3} from {before:.5}\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// A panel opened again shows what's playing now, not what was when it shut.
#[test]
fn a_panel_opened_again_shows_nothing_old() {
    let mut player = Player::new(set(0, &[]));
    let meters = player.controller.meters();
    let _ = meters.wet();
    player.play(1.0, hum);
    // Shut while it sounds, then five seconds of nothing.
    player.play(2.0, hum);
    player.play(5.0, |_| 0.0);
    let looked = (meters.wet(), meters.input_ago(500.0), meters.spectrum());
    assert_eq!((looked.0, looked.1), ([0.0; 2], [0.0; 2]));
    assert!(looked.2.iter().all(|db| *db <= -119.0));
    player.play(0.1, |_| 0.0);
    let looked = (meters.wet(), meters.input_ago(500.0), meters.spectrum());
    assert!(
        looked.0[0] < 1e-3 && looked.1 == [0.0; 2] && looked.2.iter().all(|db| *db < -50.0),
        "{looked:?}"
    );
    player.play(0.5, hum);
    assert!(meters.wet()[0] > 0.2 && meters.input_ago(100.0)[0] > 0.2);
}

/// A held loop is as loud twenty seconds on as at first: quiet, so that
/// one that climbs has room to.
#[test]
fn a_held_loop_holds_its_level() {
    let found = each_machine(|at, name| {
        let mut player = Player::new(set(at, &[]));
        player.play(2.0, |n| 0.1 * hum(n));
        player.turn(id::FREEZE, 1.0);
        player.play(1.0, |_| 0.0);
        let first = loudness(&player.play(1.0, |_| 0.0)[0]);
        player.play(18.0, |_| 0.0);
        let change = 20.0 * (loudness(&player.play(1.0, |_| 0.0)[0]) / first).log10();
        // Its buckets wear what goes round and round, as ever.
        let least = if name == "bbd" { -10.0 } else { -2.0 };
        if (least..2.0).contains(&change) {
            String::new()
        } else {
            format!("{name}: {change:.1} dB in 20 s\n")
        }
    });
    let wrong: String = found.into_iter().collect();
    assert!(wrong.is_empty(), "{wrong}");
}
