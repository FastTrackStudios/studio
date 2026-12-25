//! No press, however fast and in whatever order, makes more flashes on the
//! wire than the ceiling: the outlet, its source and its target as the
//! forwarding thread runs them, a hand gone mad on all of it.

use crate::{DmxOutlet, Source, Target};
use dmx::{Dmx, DmxEvent};
use light_safety::OnStop;
use light_safety_engine::strobe::{Shutter, Speed};
use light_safety_engine::wire::{Lamp, Level, Strobe};
use processor::{Format, Rig};
use time::{Block, SampleRate, Samples};
use transport::{Timeline, TimelineEvent};

const HZ: u32 = 40;
const FRAMES: u32 = 48_000 / HZ;
const CEILING: usize = 3;

/// A head at `at`: a dimmer, a red, a shutter open at 255 that strobes from 1
/// to 20 Hz over 16 to 131, closed at 0.
fn head(at: u16) -> Lamp {
    let level = |channel| Level {
        channel,
        dark: 0,
        full: 255,
    };
    let steps: Vec<(f32, f32)> = (16..=131u8).map(|byte| (f32::from(byte) / 255.0, hz(byte))).collect();
    Lamp {
        universe: 1,
        dimmers: vec![level(at)],
        emitters: vec![level(at + 1)],
        strobe: Some(Strobe {
            channels: vec![at + 2],
            closed: 0,
            shutter: Shutter {
                open: 1.0,
                speeds: vec![Speed::known(&steps).unwrap()],
                dims: true,
            },
        }),
        least: 0.0,
        rests: Vec::new(),
    }
}

fn hz(byte: u8) -> f32 {
    if (16..=131).contains(&byte) {
        1.0 + 19.0 * f32::from(byte - 16) / 115.0
    } else {
        0.0
    }
}

/// The most flashes in any second of what a head was sent: its light coming
/// up, and its shutter's own while it's lit.
fn most(sent: &[[u8; 3]]) -> usize {
    let (mut lit, mut turned) = (false, 0.0f32);
    let flashes: Vec<usize> = sent
        .iter()
        .map(|[dimmer, red, shutter]| {
            let light = f32::from(*dimmer) * f32::from(*red) / 65_025.0 * f32::from(u8::from(*shutter != 0));
            let rise = !lit && light >= 0.5;
            lit = if lit { light >= 0.25 } else { rise };
            turned = if hz(*shutter) == 0.0 {
                0.0
            } else {
                turned + hz(*shutter) / HZ as f32
            };
            let own = turned >= 1.0;
            turned = turned.fract();
            usize::from(rise) + usize::from(own && lit)
        })
        .collect();
    flashes.windows(HZ as usize).map(|second| second.iter().sum()).max().unwrap()
}

/// A run of numbers, the same every time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// Two heads for `seconds` with any of `presses` made every few frames; what
/// the first was sent.
fn hammered(on_stop: OnStop, presses: &[u64], seed: u64, ceiling: f32, seconds: u32) -> Vec<[u8; 3]> {
    let (controller, mut processor) = DmxOutlet::pair();
    let (source, target) = (Source::default(), Target::default());
    source.set_on_stop(on_stop);
    source.set(Some(controller.clone()));
    source.set_ceiling(vec![head(0), head(3)], ceiling, vec![(1, 2), (1, 5)]);
    source.set_dark(vec![(1, 0, 0), (1, 1, 0), (1, 3, 0), (1, 4, 0)]);
    let format = Format {
        max_frames: FRAMES,
        channels: 1,
        events: 64,
    };
    let mut rig = Rig::new(&processor, &format);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(48_000));
    let mut dice = Dice(seed);
    let (mut playing, mut panic, mut over, mut blind, mut frozen, mut dimmed) = (true, false, false, false, false, false);
    let mut show = [255u8, 255, 255];
    let mut out = Vec::new();
    for k in 0..seconds * HZ {
        if dice.roll(3) != 0 {
            let press = presses[usize::try_from(dice.roll(presses.len() as u64)).unwrap()];
            match press {
                0 => playing = !playing,
                1 => {
                    panic = !panic;
                    source.set_safety(panic, true);
                }
                2 => {
                    over = !over;
                    source.set_hands(over, 0);
                }
                3 => source.set_hands(over, dice.roll(3)),
                4 => {
                    blind = !blind;
                    target.blind(blind.then(|| source.lights().unwrap_or_default()));
                }
                5 => {
                    frozen = !frozen;
                    let bytes = if frozen {
                        vec![(1, 0, 255), (1, 1, 255), (1, 2, 255)]
                    } else {
                        Vec::new()
                    };
                    source.hold(bytes, Vec::new());
                }
                6 => {
                    dimmed = !dimmed;
                    source.set_master(if dimmed { 0.0 } else { 1.0 }, vec![(1, 0), (1, 3)]);
                }
                // The show itself, its clamp gone wrong: any of its bytes.
                7 => show[0] = if show[0] == 0 { 255 } else { 0 },
                8 => show[1] = if show[1] == 0 { 255 } else { 0 },
                9 => show[2] = [0, 40, 131, 200, 255][usize::try_from(dice.roll(5)).unwrap()],
                // The rig patched again.
                _ => {
                    let mut lamps = vec![head(0), head(3)];
                    if dice.roll(2) == 0 {
                        lamps.reverse();
                    }
                    source.set_ceiling(lamps, ceiling, vec![(1, 2), (1, 5)]);
                }
            }
        }
        rig.clear_inputs(FRAMES);
        assert!(rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
            offset: 0,
            position: Samples(i64::try_from(block.start).unwrap()),
            playing,
            bpm: 120.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            looping: Default::default(),
            meter: Default::default(),
        }));
        for (channel, level) in (0..).zip(show.into_iter().chain([255, 255, 255])) {
            assert!(rig.input::<Dmx>(0).unwrap().push(DmxEvent {
                offset: 0,
                universe: 1,
                channel,
                level
            }));
        }
        rig.run(&mut processor, &block);
        block = block.next();
        // As the processor left them: the pump that hands them over is a
        // thread's.
        assert!(controller.wait_for_lights(processor.lights(), std::time::Duration::from_secs(5)));
        let wire = target.kept(&source, source.lights(), f64::from(k) / f64::from(HZ)).unwrap();
        out.push(wire.universe(1).unwrap()[..3].try_into().unwrap());
    }
    out
}

const STOPS: [OnStop; 3] = [OnStop::Hold, OnStop::Black, OnStop::FadeToBlack { seconds: 0.2 }];

#[test]
fn no_press_alone_strobes_past_the_ceiling() {
    let mut past_it_without = Vec::new();
    for press in 0..=10 {
        for on_stop in STOPS {
            let sent = hammered(on_stop, &[press], 0x9E37_79B9 + press, CEILING as f32, 20);
            assert!(most(&sent) <= CEILING, "press {press}, {on_stop:?}: {}", most(&sent));
        }
        let free = hammered(OnStop::Black, &[press], 0x9E37_79B9 + press, 22.0, 20);
        if most(&free) > CEILING {
            past_it_without.push(press);
        }
    }
    // Each of these is a strobe where nobody set a ceiling.
    assert_eq!(past_it_without, [0, 1, 6, 7, 8, 9]);
}

#[test]
fn no_presses_together_strobe_past_the_ceiling() {
    let all: Vec<u64> = (0..=10).collect();
    for seed in 1..=8 {
        for on_stop in STOPS {
            let sent = hammered(on_stop, &all, seed * 0x1234_5679, CEILING as f32, 60);
            assert!(most(&sent) <= CEILING, "seed {seed}, {on_stop:?}: {}", most(&sent));
        }
    }
}
