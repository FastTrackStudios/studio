//! What a window reads while it plays: the light where the engine is in its
//! movement, each line's height now, and what a wah has just done. Nothing is
//! noted while nobody reads, and nothing is allocated while somebody does.

use crate::{Modulation, ModulationProcessor, Reader, Readings, Values};
use audio::Audio;
use modulation::id;
use processor::{Format, Rig};
use std::sync::Arc;
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const RATE: SampleRate = SampleRate::constant(48_000);
const FRAMES: u32 = 480;
/// Blocks enough for a look at the readings to have run out, and one more
/// with nobody looking.
const PAST_A_LOOK: u32 = dsp_core::audio::watched::look_frames(48_000.0) / FRAMES + 2;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

struct Played {
    values: Values,
    reader: Reader,
    modulation: ModulationProcessor,
    rig: Rig,
    block: Block,
}

impl Played {
    /// The profile `name`, with `set` on it.
    fn of(name: &str, set: &[(&str, f64)]) -> Played {
        let mut values = Values::default();
        let at = |name: &str| modulation::position(name).expect("a modulation parameter");
        let circuit = modulation::profiles::circuit_index(name).expect("a circuit");
        let (of_the_list, added) = modulation::profiles::picking(circuit);
        values.0[at(id::PROFILE)] = of_the_list.unwrap_or_default();
        values.0[at(id::ADDED)] = added;
        for (name, value) in set {
            values.0[at(name)] = *value;
        }
        let (controller, modulation) = Modulation::with_values(values, RATE, FRAMES);
        Played {
            values,
            reader: Reader::new(&Arc::new(controller)),
            rig: Rig::new(&modulation, &FORMAT),
            modulation,
            block: Block::new(0, FRAMES, RATE),
        }
    }

    /// One block of a steady `level`, the song playing or stopped at its
    /// frame at 120 bpm; the level that comes out last, left and right.
    fn play(&mut self, level: f32, playing: bool) -> [f32; 2] {
        self.play_sound(|_| level, playing)
    }

    /// The same of any sound.
    fn play_sound(&mut self, sound: impl Fn(usize) -> f32, playing: bool) -> [f32; 2] {
        self.rig.clear_inputs(FRAMES);
        for channel in 0..2 {
            for (at, sample) in self.rig.input::<Audio>(0).unwrap().channel_mut(channel).iter_mut().enumerate() {
                *sample = sound(at);
            }
        }
        self.rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
            offset: 0,
            position: Samples(if playing { self.block.start as i64 } else { 36_000 }),
            playing,
            bpm: 120.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        });
        let (rig, modulation, block) = (&mut self.rig, &mut self.modulation, self.block);
        rig.run(modulation, &block);
        self.block = self.block.next();
        let out = self.rig.output::<Audio>(0).unwrap();
        [0, 1].map(|channel| out.channel(channel)[FRAMES as usize - 1])
    }

    /// The first look, and a block for it to be about.
    fn looked(mut self) -> Played {
        assert_eq!(self.reader.read(), Readings::default(), "nothing is known before anybody looked");
        self.play(0.5, true);
        self
    }
}

#[test]
fn nothing_is_noted_while_nobody_looks() {
    let mut played = Played::of("trem_opto", &[]);
    for _ in 0..20 {
        played.play(0.5, true);
    }
    assert!(!played.modulation.live.is_watched());
    let mut played = played.looked();
    assert!(played.reader.read().loud[0] > 0.0);
    // Nobody looks for longer than a look lasts.
    for _ in 0..PAST_A_LOOK {
        played.play(0.5, true);
    }
    assert!(!played.modulation.live.is_watched());
    assert_eq!(played.reader.read(), Readings::default(), "old news isn't told");
}

#[test]
fn a_look_costs_the_audio_thread_no_allocation() {
    for name in ["tri", "trem_stereo", "wah_auto", "phaser"] {
        let mut played = Played::of(name, &[]).looked();
        let (modulation, rig, block) = (&mut played.modulation, &mut played.rig, played.block);
        architect::rt::assert_no_alloc(|| rig.run(modulation, &block));
        assert!(played.modulation.live.is_watched());
    }
}

/// The height told for each line is the gain that comes out.
#[test]
fn a_tremolos_lines_stand_where_its_gain_is() {
    for sync in [0.0, 1.0] {
        let mut played = Played::of("trem_stereo", &[(id::MIX, 1.0), (id::DEPTH, 0.8), (id::RATE_SYNC, sync)]).looked();
        for n in 0..200 {
            let out = played.play(0.5, true);
            let now = played.reader.read();
            for (line, out) in [(0, out[0]), (4, out[1])] {
                let gain = f64::from(out / 0.5);
                // At a free rate the block's first frame turns the pattern too.
                assert!(
                    n < 8 || (now.now[line] - gain).abs() < 0.02,
                    "line {line}: told {:.3}, heard {gain:.3}",
                    now.now[line]
                );
            }
        }
    }
}

/// Free, the light crosses the window at the rate's own pace, a window's
/// cycles after each other, and never leaves it dark.
#[test]
fn the_light_runs_at_the_rate() {
    let rate = f64::from(modulation_dsp::profiles::rate_knob_from(2.0));
    let mut played = Played::of("ce2", &[(id::RATE, rate)]).looked();
    let values = played.values;
    let window = modulation_dsp::picture::Picture::of(values.profile(), &values.controls(), 120.0).window;
    let (mut before, mut gone) = (played.reader.read().light, 0.0);
    for _ in 0..200 {
        played.play(0.1, true);
        let light = played.reader.read().light;
        let step = light[0] - before[0];
        // At its end it goes back to where the next one already was.
        gone += if step < 0.0 {
            step + window.cycles.floor() / window.cycles
        } else {
            step
        };
        assert!(light[1] + light[3] > 0.5, "dark at {light:?}");
        before = light;
    }
    let cycles = gone * window.cycles;
    assert!((cycles - 4.0).abs() < 0.05, "two seconds at 2 Hz: {cycles} cycles");
}

/// Synced, the light is at the song's place in the bars, and stands with it.
#[test]
fn a_synced_light_is_where_the_song_is() {
    let mut played = Played::of("trem_opto", &[(id::RATE_SYNC, 1.0)]).looked();
    for n in 2..500 {
        played.play(0.5, true);
        // Two bars of a quarter note, 24,000 frames a beat.
        let beat = f64::from(n * FRAMES) / 24_000.0;
        let light = played.reader.read().light;
        let off = (light[0] - (beat / 8.0).fract()).abs();
        assert!(off.min(1.0 - off) < 0.001 && light[1] == 1.0, "beat {beat}: {light:?}");
    }
    let stands = |played: &mut Played| {
        played.play(0.5, false);
        played.reader.read().light
    };
    assert_eq!(stands(&mut played), stands(&mut played));
    // A chorus goes on turning when the song stops.
    let mut played = Played::of("ce2", &[(id::RATE_SYNC, 1.0)]).looked();
    assert_ne!(stands(&mut played), stands(&mut played));
}

#[test]
fn a_wah_that_follows_the_playing_tells_what_it_did() {
    let mut played = Played::of("wah_auto", &[(id::DEPTH, 1.0)]).looked();
    let rest = played.reader.read().now[0];
    // A second at a look every other block, then a second of playing.
    for n in 0..200 {
        let level = if n < 100 { 0.0 } else { 0.9 };
        played.play_sound(|at| level * (at as f32 * 0.13).sin(), true);
        if n % 2 == 0 {
            let _ = played.reader.read();
        }
    }
    let now = played.reader.read();
    assert_eq!(now.light, [0.0; 4], "it has no cycle to run along");
    assert!(
        (110..=130).contains(&now.heard.len()),
        "two seconds at 60 a second: {}",
        now.heard.len()
    );
    assert!((now.heard[30] - rest).abs() < 0.001, "it waited");
    assert!(now.heard.iter().any(|at| *at > rest + 0.05), "it opened");
    // The rhythmic one has a line to run along instead.
    let mut played = Played::of("wah_pattern", &[]).looked();
    played.play(0.0, true);
    let now = played.reader.read();
    assert!(now.heard.is_empty() && now.light[1] + now.light[3] > 0.0);
}

/// The height told for a phaser's line is where the sound has its notch: a
/// tone there is gone, and one beside it isn't.
#[test]
fn a_phasers_lines_stand_where_its_notches_are() {
    let slow = [(id::RATE, 0.0), (id::MIX, 1.0), (id::DEPTH, 0.0)];
    let mut played = Played::of("phaser", &slow).looked();
    let now = played.reader.read();
    let picture = modulation_dsp::picture::Picture::of(played.values.profile(), &played.values.controls(), 120.0);
    for line in [0, 1] {
        assert_eq!(now.loud[line], 1.0);
        let hz = picture.scale.at(now.now[line]);
        let mut loudest = |hz: f64| {
            let mut most = 0.0f32;
            for block in 0..60 {
                let from = block * FRAMES as usize;
                let tone = |n: usize| (((from + n) as f64 * hz / 48_000.0).fract() * std::f64::consts::TAU).sin() as f32 * 0.5;
                played.play_sound(tone, true);
                if block > 30 {
                    let out = played.rig.output::<Audio>(0).unwrap();
                    most = out.channel(0).iter().fold(most, |most, x| most.max(x.abs()));
                }
            }
            most
        };
        assert!(loudest(hz) < 0.002, "a tone at {hz:.0} Hz, on line {line}");
        assert!(loudest(hz * 1.5) > 0.1, "and one beside it");
    }
}

/// By these names a window finds them (`effect-schemas`' `MOTION_FEEDS`).
#[test]
fn the_readings_go_by_their_names() {
    let feeds = Readings::default().feeds();
    let names: Vec<&str> = feeds.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "motion_light",
            "motion_now",
            "motion_place",
            "motion_loud",
            "motion_moment",
            "motion_slow",
            "motion_heard"
        ]
    );
}
