//! What a player hears while they work the new controls: no click when one
//! is switched mid-tone, a loop that always dies away, and no level that
//! runs off, on every machine.

use audio::Audio;
use delay::{id, numbered};
use parameters::Normalized;
use processor::{Format, Rig};
use time::{Block, SampleRate};

use crate::{Delay, DelayController, DelayProcessor, Values};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 256;
const FORMAT: Format = Format { max_frames: FRAMES, channels: 2, events: 8 };

/// All wet, 200 ms a side, half back, `more` on top.
fn set(profile: usize, more: &[(&str, f64)]) -> Values {
    let mut values = Values::default();
    values.0[0] = profile as f64;
    let plain = [(id::TIME_SYNC, 0.0), (id::TIME_LEFT, 200.0), (id::TIME_RIGHT, 200.0), (id::FEEDBACK, 0.5), (id::MIX, 1.0)];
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
    /// When the sound began to fade out (over 20 ms), if it has.
    hushed: Option<usize>,
}

/// `run` for every machine (its number and name), a thread each.
fn each_machine<T: Send>(run: impl Fn(usize, &'static str) -> T + Sync) -> Vec<T> {
    std::thread::scope(|scope| {
        let run = &run;
        let threads: Vec<_> = delay::profiles::PROFILES.iter().enumerate().map(|(at, profile)| scope.spawn(move || run(at, profile.id))).collect();
        threads.into_iter().map(|thread| thread.join().expect("a machine's run")).collect()
    })
}

impl Player {
    fn new(values: Values) -> Player {
        let (controller, delay) = Delay::with_values(values, RATE, FRAMES);
        let rig = Rig::new(&delay, &FORMAT);
        Player { controller, delay, rig, block: Block::new(0, FRAMES, RATE), played: 0, skew: 0, hushed: None }
    }

    fn turn(&self, id: &str, plain: f64) {
        let at = delay::position(id).unwrap_or_else(|| panic!("no {id}"));
        let value = delay::parameters()[at].normalize(plain);
        self.controller.set_index(at as u32, Normalized::new(value.get())).expect("room for a chain");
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
            self.rig.run(&mut self.delay, &self.block);
            for (channel, out) in out.iter_mut().enumerate() {
                out.extend(self.rig.output::<Audio>(0).unwrap().channel(channel)[..FRAMES as usize].iter().map(|x| f64::from(*x)));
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
    sound.iter().flat_map(|s| s.windows(2).map(|w| (w[1] - w[0]).abs())).fold(0.0, f64::max)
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
    for (id, from, to) in [(id::FILTER_SHAPE, 2.0, 5.0), (id::FILTER_FREQUENCY, 200.0, 2_000.0), (id::FILTER_GAIN, 9.0, -9.0), (id::FILTER_Q, 0.7, 6.0), (id::FILTER_SLOPE, 1.0, 4.0), (id::FILTER_PAN, 0.0, -1.0)] {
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
                wrong += &format!("{name:<13} {:<11} {} -> {} {:?} in {state:?}{}: {on:.1} there, {off:.1} back\n", switch.1, switch.2, switch.3, switch.0, if *hush { " hushed" } else { "" });
            }
        }
        (worst, wrong)
    });
    let worst = found.iter().map(|f| f.0).fold(0.0, f64::max);
    let wrong: String = found.into_iter().map(|f| f.1).collect();
    eprintln!("the worst step is {worst:.2} times the tone's own");
    assert!(wrong.is_empty(), "times the tone's own step:\n{wrong}");
}

#[test]
fn switching_a_new_control_mid_tone_never_clicks() {
    let mut cases: Vec<Case> = Vec::new();
    for switch in switches() {
        if switch.1 == id::FREEZE {
            cases.push((&[], switch.clone(), true));
        }
        cases.push((&[], switch, false));
    }
    none_clicks(&cases, &[]);
}

/// The same from states where the sides already differ.
#[test]
fn switching_a_new_control_never_clicks_when_the_sides_differ() {
    let mut cases: Vec<Case> = Vec::new();
    for state in STATES {
        for switch in switches() {
            // (A state that sets the control itself has nothing to switch it from.)
            if state.iter().all(|(id, _)| *id != switch.1) {
                cases.push((state, switch, false));
            }
        }
        cases.push((state, (&[], id::FREEZE.to_string(), 0.0, 1.0), true));
    }
    none_clicks(&cases, &[]);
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
#[test]
fn a_coloured_loop_never_climbs() {
    let burst = |n: usize| if n < 14_400 { (n.wrapping_mul(7_919) % 1_009) as f64 / 1_009.0 * 0.4 - 0.2 } else { 0.0 };
    let found = each_machine(|at, name| {
        let mut wrong = String::new();
        for feedback in [0.7, 0.8, 0.95] {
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
            for more in [&[(id::DIFFUSION, 0.1)][..], &[(id::DIFFUSION, 0.3)], &[(id::DIFFUSION, 0.6)], &[(id::DIFFUSION, 1.0)], &[(id::DIFFUSION, 1.0), (id::DIFFUSION_SIZE, 0.0)], &[(id::PITCH, 5.0)], &[(id::PITCH, -7.0), (id::DIFFUSION, 0.8)]] {
                let (early, late) = left(more);
                if late > 0.8 * early && late > 1.2 * plain + 1e-3 {
                    wrong += &format!("{name} at {feedback} {more:?}: {early:.5} after 5 s, {late:.5} after 20, {plain:.5} plain\n");
                }
            }
        }
        wrong
    });
    let wrong: String = found.into_iter().collect();
    assert!(wrong.is_empty(), "{wrong}");
}

/// A quiet note, then nothing: at 40 % feedback it's gone, however smeared.
#[test]
fn a_smeared_loop_dies_away() {
    let found = each_machine(|at, name| {
        let mut wrong = String::new();
        for amount in [0.05, 0.25, 0.5, 1.0] {
            for place in [0.0, 1.0] {
                let mut player = Player::new(set(at, &[(id::FEEDBACK, 0.4), (id::DIFFUSION, amount), (id::DIFFUSION_PLACE, place)]));
                let loud = peak(&player.play(1.0, |n| if n < 9_600 { hum(n) / 6.0 } else { 0.0 }));
                player.play(10.0, |_| 0.0);
                let left = peak(&player.play(0.5, |_| 0.0));
                if loud > 0.3 || left > 2e-3 {
                    wrong += &format!("{:<13} {amount} place {place}: peaks at {loud:.3}, {left:.4} left after 10 s\n", name);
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
    let mut seed = 11_u64;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1_u64 << 53) as f64
    };
    let parameters = delay::parameters();
    let mut wrong = String::new();
    let mut loudest = (0.0, "");
    for (at, profile) in delay::profiles::PROFILES.iter().enumerate() {
        for run in 0..6 {
            let mut player = Player::new(set(at, &[(id::DIFFUSION, random())]));
            for _ in 0..8 {
                for _ in 0..12 {
                    let index = 1 + (random() * (parameters.len() - 1) as f64) as usize;
                    let _ = player.controller.set_index(index as u32, Normalized::new(random()));
                }
                let _ = player.controller.set_index(delay::position(id::DIFFUSION).unwrap() as u32, Normalized::new(random()));
                player.controller.collect();
                let peak = peak(&player.play(0.4, |n| hum(n) + if n % 7_000 < 50 { 0.3 } else { 0.0 }));
                if peak > loudest.0 {
                    loudest = (peak, profile.id);
                }
                if peak.is_nan() || peak >= 6.0 {
                    wrong += &format!("{} run {run}: {peak:.1}\n", profile.id);
                }
            }
        }
    }
    eprintln!("the loudest is {:.2}, on {}", loudest.0, loudest.1);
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
            assert!(held[ch] > 0.8 * first[ch] && again[ch] > 0.8 * first[ch], "{more:?} side {ch}: {first:?} {held:?} {again:?}");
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
        (&[("fb_on_3", 1.0), ("fb_gain_3", 24.0), ("fb_q_3", 24.0), ("fb_freq_3", 103.0)], id::FILTER_ROUTING, 0.0, 1.0),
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
    assert!(looked.0[0] < 1e-3 && looked.1 == [0.0; 2] && looked.2.iter().all(|db| *db < -50.0), "{looked:?}");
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
        if (least..2.0).contains(&change) { String::new() } else { format!("{name}: {change:.1} dB in 20 s\n") }
    });
    let wrong: String = found.into_iter().collect();
    assert!(wrong.is_empty(), "{wrong}");
}
