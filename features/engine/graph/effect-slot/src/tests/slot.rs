//! A slot by hand: `process` called block by block, frames compared with
//! what the test works out. And no allocation while another thread bypasses
//! and changes the wet as fast as it can.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use crate::{EffectSlot, Unavailable};
use audio::Audio;
use midi::Midi;
use processor::{Format, Inputs, Outputs, Port, Processor, Rig};
use time::{Block, SampleRate};

architect::rt::count_allocations!();

pub(super) const RATE: SampleRate = SampleRate::constant(48_000);
pub(super) const FORMAT: Format = Format {
    max_frames: 256,
    channels: 2,
    events: 16,
};
/// 10 ms at 48 kHz.
const FADE: usize = 480;

/// An effect with 64 frames of latency: its sound in, 64 frames later,
/// upside down.
struct Inverting {
    line: Vec<[f32; 2]>,
    at: usize,
}

impl Inverting {
    fn new() -> Inverting {
        Inverting {
            line: vec![[0.0; 2]; 64],
            at: 0,
        }
    }
}

pub(super) const THROUGH: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for Inverting {
    fn batch(&self) -> Option<processor::Batch> {
        Some(processor::Batch::new::<Self>(|_, _| false))
    }
    fn batch_state(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(self)
    }
    fn name(&self) -> &'static str {
        "inverting"
    }
    fn ports(&self) -> &[Port] {
        THROUGH
    }
    fn latency(&self) -> u32 {
        64
    }
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(input), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for k in 0..block.frames as usize {
            for c in 0..2 {
                let old = self.line[self.at][c];
                self.line[self.at][c] = input.channel(c)[k];
                out.channel_mut(c)[k] = -old;
            }
            self.at = (self.at + 1) % 64;
        }
    }
}

/// An instrument: a constant 0.5 on both channels, whatever its MIDI.
struct Drone;
const INSTRUMENT: &[Port] = &[
    Port::input::<Midi>("midi"),
    Port::output::<Audio>("out"),
    Port::output::<Audio>("main16"),
];
impl Processor for Drone {
    fn name(&self) -> &'static str {
        "drone"
    }
    fn ports(&self) -> &[Port] {
        INSTRUMENT
    }
    fn process(&mut self, _: &Block, _: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        for pair in 0..2 {
            let out = outputs.get_mut::<Audio>(pair).unwrap();
            for channel in out.channels_mut() {
                channel.fill(0.5);
            }
        }
    }
}

/// Input frame `n`: a ramp that says where it's from, different per side.
fn input(n: usize, channel: usize) -> f32 {
    ((n * 7 + channel * 3) % 101) as f32 / 101.0 + 0.1
}

/// Run `blocks` blocks through `slot`; the left channel. `between` is called
/// before each block with its number.
fn run(slot: &mut EffectSlot, blocks: usize, mut between: impl FnMut(usize)) -> Vec<f32> {
    let mut rig = Rig::new(slot, &FORMAT);
    let mut block = Block::new(0, 256, RATE);
    let mut left = Vec::new();
    for n in 0..blocks {
        between(n);
        rig.clear_inputs(256);
        if let Some(sound) = rig.input::<Audio>(0) {
            for c in 0..2 {
                for (k, sample) in sound.channel_mut(c).iter_mut().enumerate() {
                    *sample = input(n * 256 + k, c);
                }
            }
        }
        rig.run(slot, &block);
        left.extend_from_slice(rig.output::<Audio>(0).expect("a sound out").channel(0));
        block = block.next();
    }
    left
}

#[test]
fn a_slot_is_its_effect_by_name_ports_and_latency_and_at_full_share_exactly_it() {
    let (_, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 1.0);
    assert_eq!((slot.name(), slot.latency()), ("inverting", 64));
    // Its effect's ports, then the `timeline` its automation plays by.
    assert_eq!(&slot.ports()[..THROUGH.len()], THROUGH);
    assert_eq!(
        slot.ports()[THROUGH.len()],
        processor::Port::input::<transport::Timeline>("timeline")
    );
    let left = run(&mut slot, 4, |_| {});
    for (n, sample) in left.iter().enumerate() {
        let expected = if n < 64 { 0.0 } else { -input(n - 64, 0) };
        assert_eq!(*sample, expected, "frame {n}");
    }
}

#[test]
fn the_dry_sound_is_delayed_by_the_effects_latency_so_half_wet_lines_up() {
    // Half of the effect (the input 64 frames late, upside down) and half of
    // the dry sound delayed 64 frames: they cancel exactly.
    let (_, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 0.5);
    let left = run(&mut slot, 8, |_| {});
    assert!(left.iter().all(|sample| *sample == 0.0), "{:?}", left.iter().find(|s| **s != 0.0));
}

/// A window reads the levels off the slot: nothing is measured before it
/// does, a group of slots runs apart only while it does, and a bypassed
/// effect's sound comes out as it went in.
#[test]
fn a_slots_levels_are_measured_while_they_are_read() {
    let (controller, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 0.5);
    let _ = run(&mut slot, 2, |_| {});
    assert_eq!(controller.levels(), [[-120.0; 2]; 2]);
    // Half wet it cancels: silence out, the ramp's top in.
    let _ = run(&mut slot, 2, |_| {});
    let [into, out] = controller.levels();
    let top = 20.0 * (100.0_f32 / 101.0 + 0.1).log10();
    assert!((into[0] - top).abs() < 0.01 && (into[1] - top).abs() < 0.01, "{into:?}");
    assert_eq!(out, [-120.0; 2]);

    let (controller, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 1.0);
    let _ = run(&mut slot, 1, |_| {});
    assert!(slot.batch_state().is_some());
    let _ = controller.levels();
    assert!(slot.batch_state().is_none(), "its output is only seen in `process`");
    controller.follow(false, 1.0);
    let _ = run(&mut slot, 4, |_| {});
    let [into, out] = controller.levels();
    assert!((into[0] - out[0]).abs() < 0.01 && into[0] > -1.0, "{into:?} {out:?}");
    // Nobody reads any more: it goes back to its group.
    let _ = run(&mut slot, 1 + dsp_core::levels::WATCH_FRAMES as usize / 256, |_| {});
    controller.follow(true, 1.0);
    let _ = run(&mut slot, 4, |_| {});
    assert!(slot.batch_state().is_some());
}

#[test]
fn wet_and_bypass_sent_before_the_first_block_are_immediate() {
    for (enabled, wet) in [(true, 0.5), (false, 1.0)] {
        let (control, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 1.0);
        control.follow(enabled, wet);
        let (_, mut reference) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, enabled, wet);
        assert_eq!(run(&mut slot, 1, |_| {}), run(&mut reference, 1, |_| {}));
    }
}

#[test]
fn bypassing_fades_to_the_delayed_dry_sound_over_ten_milliseconds_with_no_step() {
    let (controller, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 1.0);
    let left = run(&mut slot, 12, |n| {
        if n == 4 {
            controller.follow(false, 1.0);
        }
    });
    let from = 4 * 256;
    for (k, sample) in left.iter().enumerate().skip(64) {
        let (wet, dry) = (-input(k - 64, 0), input(k - 64, 0));
        // The share on frame `k`: 1 until the bypass, then down a step a frame.
        let share = if k < from {
            1.0
        } else {
            (1.0 - (k - from + 1) as f32 / FADE as f32).max(0.0)
        };
        let expected = if share == 1.0 {
            wet
        } else if share == 0.0 {
            dry
        } else {
            wet * share + dry * (1.0 - share)
        };
        assert!((sample - expected).abs() < 1e-4, "frame {k}: {sample} against {expected}");
    }
    assert_eq!(
        left[from + FADE..],
        (from + FADE..12 * 256).map(|k| input(k - 64, 0)).collect::<Vec<_>>()[..],
        "then exactly dry"
    );
    // No click: every frame above is the mix at a share that moved 1/480
    // from the frame before, never a jump from effect to dry.
}

#[test]
fn a_bypassed_instrument_fades_out_and_back_in_and_allocates_nothing() {
    let (controller, mut slot) = EffectSlot::new(Box::new(Drone), RATE, 2, true, 1.0);
    let mut rig = Rig::new(&slot, &FORMAT);
    let mut block = Block::new(0, 256, RATE);
    let mut left = Vec::new();
    for n in 0..8 {
        if n == 2 {
            controller.follow(false, 1.0);
        }
        if n == 5 {
            controller.follow(true, 1.0);
        }
        rig.clear_inputs(256);
        architect::rt::assert_no_alloc(|| rig.run(&mut slot, &block));
        assert_eq!(
            rig.output::<Audio>(0).unwrap().channel(0),
            rig.output::<Audio>(1).unwrap().channel(1)
        );
        left.extend_from_slice(rig.output::<Audio>(0).unwrap().channel(0));
        block = block.next();
    }
    assert_eq!(left[511], 0.5);
    assert_eq!(left[512], 0.5 * (1.0 - 1.0 / FADE as f32));
    assert_eq!(left[512 + FADE], 0.0, "silent once faded");
    assert_eq!(left[5 * 256 + FADE + 10], 0.5, "back on");
}

#[test]
fn an_unavailable_effect_passes_its_sound_through_exactly() {
    // Not put in a slot (the assembly doesn't: it's dry already, and a mix
    // of a sound with itself isn't the sound to the bit).
    let mut node = Unavailable::default();
    let mut rig = Rig::new(&node, &FORMAT);
    rig.clear_inputs(256);
    let sound = rig.input::<Audio>(0).unwrap();
    for (k, sample) in sound.channel_mut(0).iter_mut().enumerate() {
        *sample = input(k, 0);
    }
    rig.run(&mut node, &Block::new(0, 256, RATE));
    assert_eq!(node.name(), "unavailable");
    assert_eq!(
        rig.output::<Audio>(0).unwrap().channel(0),
        (0..256).map(|n| input(n, 0)).collect::<Vec<_>>()
    );
}

/// In place of a plug-in with a sidechain that a send keys: it has the
/// `key` input the graph wires the send into (without it the project's
/// whole graph can't be built), hears nothing on it, and passes its sound
/// through as any stand-in does.
#[test]
fn a_keyed_stand_in_takes_its_key_and_passes_its_sound_through() {
    for midi_in in [false, true] {
        let mut node = Unavailable::keyed(midi_in);
        let names: Vec<(&str, bool)> = node
            .ports()
            .iter()
            .map(|port| (port.name, port.direction == processor::Direction::Input))
            .collect();
        assert!(names.contains(&("key", true)) && names.contains(&("in", true)), "{names:?}");
        let mut rig = Rig::new(&node, &FORMAT);
        rig.clear_inputs(256);
        let key = node
            .ports()
            .iter()
            .filter(|port| port.direction == processor::Direction::Input)
            .position(|port| port.name == "key")
            .unwrap();
        for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
            *sample = input(k, 0);
        }
        rig.input::<Audio>(key).unwrap().channel_mut(0).fill(0.9);
        rig.run(&mut node, &Block::new(0, 256, RATE));
        assert_eq!(
            rig.output::<Audio>(0).unwrap().channel(0),
            (0..256).map(|n| input(n, 0)).collect::<Vec<_>>(),
            "midi in: {midi_in}"
        );
    }
}

#[test]
fn processing_allocates_nothing_while_another_thread_bypasses_and_sets_the_wet() {
    let (controller, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 1.0);
    let done = Arc::new(AtomicBool::new(false));
    let toggler = {
        let done = done.clone();
        thread::spawn(move || {
            let mut n = 0_u32;
            while !done.load(Ordering::Relaxed) {
                controller.follow(!n.is_multiple_of(3), f64::from(n % 10) / 10.0);
                n += 1;
            }
            n
        })
    };
    let mut rig = Rig::new(&slot, &FORMAT);
    architect::rt::assert_no_alloc(|| {
        let mut block = Block::new(0, 256, RATE);
        for _ in 0..20_000 {
            rig.clear_inputs(256);
            rig.run(&mut slot, &block);
            block = block.next();
        }
    });
    done.store(true, Ordering::Relaxed);
    assert!(toggler.join().unwrap() > 0);
}

/// A slot says what its effect says about being rendered ahead
/// (`Processor::never_ahead`): the graph sees the slot, not the effect.
#[test]
fn a_slot_never_goes_ahead_when_its_effect_never_may() {
    struct Outside(bool);
    impl Processor for Outside {
        fn name(&self) -> &'static str {
            "outside"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];
            PORTS
        }
        fn never_ahead(&self) -> bool {
            self.0
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
    }
    for never in [true, false] {
        let (_, slot) = EffectSlot::new(Box::new(Outside(never)), SampleRate::constant(48_000), 2, true, 1.0);
        assert_eq!(slot.never_ahead(), never);
    }
}

// ── automation: told on the frame, or in steps (automation 05, #1098) ────

mod automation {
    use std::sync::{Arc, Mutex};

    use audio::Audio;
    use midi::Midi;

    use crate::{EffectSlot, HOSTED_STEP, Lanes};
    use curve::{Point, Shape};
    use processor::{Automation, Inputs, Outputs, PART_STEP, Port, Processor, Rig};
    use time::{Block, Samples};
    use transport::{Timeline, TimelineEvent};

    use super::{FORMAT, RATE, THROUGH};

    /// Every value it's told: (frame, parameter, value).
    type Told = Arc<Mutex<Vec<(u64, u32, f64)>>>;

    /// An effect that passes nothing and keeps what it's told.
    struct Listening(Told);

    impl Processor for Listening {
        fn name(&self) -> &'static str {
            "listening"
        }
        fn ports(&self) -> &[Port] {
            THROUGH
        }
        fn automate(&mut self, at: u64, index: u32, value: f64) {
            self.0.lock().unwrap().push((at, index, value));
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
    }

    /// An envelope taken off, the effect lets go of what it held: once the
    /// lanes are replaced, before it's told of those there are.
    #[test]
    fn replaced_lanes_let_go_of_what_the_old_ones_held() {
        struct Holding(Told);
        impl Processor for Holding {
            fn name(&self) -> &'static str {
                "holding"
            }
            fn ports(&self) -> &[Port] {
                THROUGH
            }
            fn release_automation(&mut self) {
                self.0.lock().unwrap().clear();
            }
            fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {}
        }
        let held: Told = Arc::new(Mutex::new(vec![(0, 3, 1.0)]));
        let (controller, mut slot) = EffectSlot::new(Box::new(Holding(held.clone())), RATE, 2, true, 1.0);
        let mut rig = Rig::new(&slot, &FORMAT);
        let block = Block::new(0, FORMAT.max_frames, RATE);
        rig.run(&mut slot, &block);
        assert_eq!(held.lock().unwrap().len(), 1, "nothing replaced");
        controller.play(Lanes::default());
        rig.run(&mut slot, &block.next());
        assert_eq!(held.lock().unwrap().len(), 0);
    }

    /// An effect that reads its values as a block starts and plays number 0
    /// as sound, one frame late as every sound through it is, and says each
    /// note it hears by its frame on the clock.
    struct AtTheStart {
        value: f64,
        last: f32,
        notes: Arc<Mutex<Vec<u64>>>,
        blocks: Arc<Mutex<Vec<u32>>>,
    }

    impl Processor for AtTheStart {
        fn name(&self) -> &'static str {
            "at the start"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[
                Port::input::<Audio>("in"),
                Port::input::<Midi>("midi"),
                Port::output::<Audio>("out"),
            ];
            PORTS
        }
        fn automation(&self, _: u32) -> Automation {
            Automation::BlockStart
        }
        fn automate(&mut self, _: u64, index: u32, value: f64) {
            if index == 0 {
                self.value = value;
            }
        }
        fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            let input = inputs.get::<Audio>(0).unwrap().channel(0);
            let notes = inputs
                .get::<Midi>(1)
                .unwrap()
                .iter()
                .map(|note| block.start + u64::from(note.offset));
            self.notes.lock().unwrap().extend(notes);
            self.blocks.lock().unwrap().push(block.frames);
            let out = outputs.get_mut::<Audio>(0).unwrap();
            for k in 0..block.frames as usize {
                let late = core::mem::replace(&mut self.last, input[k]);
                out.channel_mut(0)[k] = late + self.value as f32;
                out.channel_mut(1)[k] = late;
            }
        }
    }

    /// Two blocks played with `lanes` through [`AtTheStart`], a note on
    /// frame 200: its sound, the notes' frames, the blocks it ran.
    fn at_the_start(lanes: Lanes) -> (Vec<[f32; 2]>, Vec<u64>, Vec<u32>) {
        let notes = Arc::new(Mutex::new(Vec::with_capacity(8)));
        let blocks = Arc::new(Mutex::new(Vec::with_capacity(8)));
        // On a Mac a mutex allocates the first time it's locked.
        drop((notes.lock().unwrap(), blocks.lock().unwrap()));
        let effect = AtTheStart {
            value: 0.0,
            last: 0.0,
            notes: Arc::clone(&notes),
            blocks: Arc::clone(&blocks),
        };
        let (controller, mut slot) = EffectSlot::new(Box::new(effect), RATE, 2, true, 1.0);
        controller.play(lanes);
        let mut rig = Rig::new(&slot, &FORMAT);
        let mut sound = Vec::new();
        for n in 0..2_u32 {
            let block = Block::new(u64::from(n * 256), 256, RATE);
            rig.clear_inputs(256);
            for (k, sample) in rig.input::<Audio>(0).unwrap().channel_mut(0).iter_mut().enumerate() {
                *sample = super::input(n as usize * 256 + k, 0);
            }
            if n == 0 {
                rig.input::<Midi>(1).unwrap().push(midi::MidiEvent::note_on(200, 0, 60, 100));
            }
            rig.input::<Timeline>(2).unwrap().push(TimelineEvent {
                position: Samples(i64::from(n) * 256),
                playing: true,
                ..TimelineEvent::default()
            });
            architect::rt::assert_no_alloc(|| rig.run(&mut slot, &block));
            let out = rig.output::<Audio>(0).unwrap();
            sound.extend((0..256).map(|k| [out.channel(0)[k], out.channel(1)[k]]));
        }
        drop(slot);
        let notes = notes.lock().unwrap().clone();
        let blocks = blocks.lock().unwrap().clone();
        (sound, notes, blocks)
    }

    /// A value an effect only reads at a block's start is heard from its own
    /// frame, and all that passes through it is as it was.
    #[test]
    fn an_effect_that_looks_at_the_start_of_a_block_hears_a_jump_on_its_frame() {
        let mut jump = Point::new(0.0, 0.25);
        jump.shape = Shape::Square;
        let (sound, notes, blocks) = at_the_start(Lanes::new([(0, vec![jump, Point::new(100.0 / 48_000.0, 0.75)])]));
        assert_eq!(blocks, [100, 156, 256]);
        assert_eq!(notes, [200]);
        for (k, [with, through]) in sound.iter().enumerate() {
            let late = k.checked_sub(1).map_or(0.0, |k| super::input(k, 0));
            let value = if k < 100 { 0.25 } else { 0.75 };
            assert_eq!((*with, *through), (late + value, late), "frame {k}");
        }
    }

    /// A ramp is told it a step at a time, each on its frame.
    #[test]
    fn an_effect_that_looks_at_the_start_of_a_block_hears_a_ramp_in_steps() {
        let (sound, _, blocks) = at_the_start(Lanes::new([(0, ramp())]));
        assert_eq!(blocks, [PART_STEP; 4]);
        for (k, [with, through]) in sound.iter().enumerate() {
            let step = (k as u32 / PART_STEP * PART_STEP) as f32 / 4_800.0;
            assert!((with - through - step).abs() < 1e-6, "frame {k}");
        }
    }

    /// `blocks` blocks played from 0 with `lanes`: what the effect was told.
    fn told(lanes: Lanes, blocks: usize) -> Vec<(u64, u32, f64)> {
        told_after_stopped(lanes, 0, blocks)
    }

    /// `stopped` blocks stopped at 0, then `blocks` played from 0, with
    /// `lanes`: what the effect was told.
    fn told_after_stopped(lanes: Lanes, stopped: usize, blocks: usize) -> Vec<(u64, u32, f64)> {
        told_in(lanes, FORMAT.max_frames, stopped, blocks)
    }

    /// The same in blocks of `size` frames.
    fn told_in(lanes: Lanes, size: u32, stopped: usize, blocks: usize) -> Vec<(u64, u32, f64)> {
        let heard: Told = Arc::default();
        let (controller, mut slot) = EffectSlot::new(Box::new(Listening(heard.clone())), RATE, 2, true, 1.0);
        controller.play(lanes);
        let mut rig = Rig::new(&slot, &FORMAT);
        let timeline = slot
            .ports()
            .iter()
            .filter(|port| port.direction == processor::Direction::Input)
            .position(|port| port.name == "timeline")
            .expect("a timeline");
        let mut block = Block::new(0, size, RATE);
        let mut played = 0_i64;
        for n in 0..stopped + blocks {
            let playing = n >= stopped;
            rig.clear_inputs(block.frames);
            rig.input::<Timeline>(timeline).unwrap().push(TimelineEvent {
                offset: 0,
                position: Samples(played),
                playing,
                bpm: 120.0,
                quarters_past: 0.0,
                metronome: false,
                rate: 1.0,
                fraction: 0.0,
                looping: Default::default(),
                meter: Default::default(),
            });
            rig.run(&mut slot, &block);
            if playing {
                played += i64::from(block.frames);
            }
            block = block.next();
        }
        heard.lock().unwrap().clone()
    }

    /// A ramp from 0 to 1 over 0.1 s (4,800 frames), flat after.
    fn ramp() -> Vec<Point> {
        vec![Point::new(0.0, 0.0), Point::new(0.1, 1.0)]
    }

    #[test]
    fn per_frame_a_ramp_is_told_on_every_frame_it_moves_and_a_flat_stretch_never() {
        let told = told(Lanes::new([(3, ramp())]), 40);
        assert_eq!(told.len(), 4_801, "every frame of the ramp, its end included, then nothing");
        for (frame, index, value) in &told {
            assert_eq!(*index, 3);
            assert_eq!(*value, curve::value_at(&ramp(), *frame as f64 / 48_000.0).unwrap(), "frame {frame}");
        }
    }

    #[test]
    fn stepped_a_ramp_is_told_once_per_step_on_the_grid_and_on_its_points_valued_on_those_frames() {
        let told = told(Lanes::new([(3, ramp())]).stepped(HOSTED_STEP), 40);
        // 4,800 frames of ramp, a step every 512 frames: frames 0, 512, … 4,608, then 4,800
        // (its last point's frame), then nothing on the flat stretch.
        let frames: Vec<u64> = told.iter().map(|(frame, _, _)| *frame).collect();
        let expected: Vec<u64> = (0..=9).map(|k| k * u64::from(HOSTED_STEP)).chain([4_800]).collect();
        assert_eq!(frames, expected);
        for (frame, _, value) in &told {
            assert_eq!(
                *value,
                curve::value_at(&ramp(), *frame as f64 / 48_000.0).unwrap(),
                "frame {frame}: the envelope's value on the step's frame"
            );
        }
        assert_eq!(
            told.last().map(|(_, _, value)| *value),
            Some(1.0),
            "it ends on the last point's value"
        );
    }

    /// A jump is told on its point's frame, off the grid, as REAPER sends
    /// a VST3 one (Pro-Q 4's Output Level, square points off the grid:
    /// −175 dBFS from REAPER's render).
    #[test]
    fn stepped_a_jump_is_told_on_its_frame() {
        let step = vec![
            Point {
                shape: Shape::Square,
                ..Point::new(0.0, 0.2)
            },
            Point::new(0.01, 0.9),
        ];
        let told = told(Lanes::new([(1, step)]).stepped(HOSTED_STEP), 4);
        assert_eq!(
            told,
            [(0, 1, 0.2), (480, 1, 0.9)],
            "the first value, then the jump on its frame (480)"
        );
    }

    /// The old Studio's promise: the same ride tells the same values on the
    /// same frames whatever the block size, in steps and frame by frame.
    #[test]
    fn where_values_are_told_does_not_depend_on_the_block_size() {
        fn ride() -> Lanes {
            let points = [(0.0, 0.1), (0.0123, 0.7), (0.0311, 0.7), (0.0311, 0.2), (0.0702, 0.55)];
            Lanes::new([(0, points.map(|(at, value)| Point::new(at, value)).to_vec())])
        }
        for lanes in [ride as fn() -> Lanes, || ride().stepped(HOSTED_STEP)] {
            let whole = told_in(lanes(), 256, 0, 16);
            assert!(whole.len() > 5, "{whole:?}");
            for size in [1, 32, 64, 128] {
                assert_eq!(told_in(lanes(), size, 0, (4_096 / size) as usize), whole, "blocks of {size}");
            }
        }
    }

    /// A point between frames is told on the first frame after it.
    #[test]
    fn stepped_a_point_between_frames_is_told_on_the_frame_after_it() {
        let step = vec![
            Point {
                shape: Shape::Square,
                ..Point::new(0.0, 0.2)
            },
            Point::new(700.4 / 48_000.0, 0.9),
        ];
        let told = told(Lanes::new([(1, step)]).stepped(HOSTED_STEP), 4);
        assert_eq!(told, [(0, 1, 0.2), (701, 1, 0.9)]);
    }

    /// A value told while stopped may never reach what the plug-in plays
    /// (its processing starts with playback): playing starts by telling it
    /// again, on the first frame played, whatever the step.
    #[test]
    fn stepped_playing_starts_by_telling_the_value_again() {
        let block = u64::from(FORMAT.max_frames);
        let told = told_after_stopped(Lanes::new([(3, ramp())]).stepped(HOSTED_STEP), 3, 2);
        let first_played = 3 * block;
        assert_eq!(
            told.first().map(|(frame, _, value)| (*frame, *value)),
            Some((0, 0.0)),
            "told while stopped: {told:?}"
        );
        assert!(
            told.iter().any(|(frame, _, value)| *frame == first_played && *value == 0.0),
            "told again on the first frame played ({first_played}): {told:?}"
        );
    }
}

#[test]
fn a_missing_mic_uses_the_front_capsule_at_unity_unless_bypassed_and_allocates_nothing() {
    for enabled in [true, false] {
        let (_, mut slot) = EffectSlot::new(Box::new(crate::FrontCapsule), RATE, 2, enabled, 1.0);
        let mut rig = Rig::new(&slot, &FORMAT);
        rig.clear_inputs(256);
        let audio = rig.input::<Audio>(0).unwrap();
        for k in 0..256 {
            audio.channel_mut(0)[k] = input(k, 0);
            audio.channel_mut(1)[k] = -0.25 * input(k, 0);
        }
        architect::rt::assert_no_alloc(|| {
            rig.run(&mut slot, &Block::new(0, 256, RATE));
        });
        let heard = rig.output::<Audio>(0).unwrap();
        for k in 0..256 {
            let front = input(k, 0);
            assert_eq!(heard.channel(0)[k], front);
            assert_eq!(heard.channel(1)[k], if enabled { front } else { -0.25 * front });
        }
    }
}

#[test]
fn bypass_rest_waits_for_the_fade_and_primes_before_waking() {
    struct Restart(Inverting);
    impl Processor for Restart {
        fn name(&self) -> &'static str {
            "restart"
        }
        fn ports(&self) -> &[Port] {
            THROUGH
        }
        fn latency(&self) -> u32 {
            64
        }
        fn skip_bypassed(&mut self, entering: bool) -> bool {
            if entering {
                self.0.line.fill([0.; 2]);
            }
            true
        }
        fn process(&mut self, b: &Block, i: &Inputs<'_>, o: &mut Outputs<'_>) {
            self.0.process(b, i, o);
        }
    }
    let (control, mut slot) = EffectSlot::new(Box::new(Restart(Inverting::new())), RATE, 2, true, 1.);
    slot.sleeps = true;
    let left = run(&mut slot, 14, |n| match n {
        2 => control.follow(false, 1.),
        8 => control.follow(true, 1.),
        _ => {}
    });
    assert_eq!(control.slept(), 4);
    for (n, &sample) in left.iter().enumerate().skip(64) {
        let dry = input(n - 64, 0);
        let step = |start: usize| ((n + 1).saturating_sub(start) as f32 / FADE as f32).min(1.);
        let wet = 1. - step(2 * 256) + step(8 * 256 + 64);
        let expected = dry * (1. - 2. * wet);
        assert!((sample - expected).abs() < 1e-4, "frame {n}: {sample} vs {expected}");
    }
}

#[test]
fn bypass_keeps_an_unwilling_insert_running() {
    let (control, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, false, 1.);
    slot.sleeps = true;
    let left = run(&mut slot, 8, |n| {
        if n == 4 {
            control.follow(true, 1.)
        }
    });
    assert_eq!(control.slept(), 0);
    for (n, &sample) in left.iter().enumerate().skip(4 * 256).take(64) {
        let wet = (n - 4 * 256 + 1) as f32 / FADE as f32;
        assert!((sample - input(n - 64, 0) * (1. - 2. * wet)).abs() < 1e-5);
    }
}

#[test]
fn bypass_rest_preserves_wrapped_history_for_every_delay() {
    for capacity in [0, 1, 7, 1025] {
        let mut line = vec![0.; capacity];
        let mut history = vec![0.; capacity];
        let mut at = 0;
        for frames in [3, 19, 128, 1024, 1, 0, 255] {
            let source: Vec<_> = (0..frames).map(|n| (history.len() + n) as f32).collect();
            let mut out = vec![0.; frames];
            history.extend_from_slice(&source);
            for delay in 0..=capacity {
                crate::aligned_dry(&line, at, delay, &source, &mut out);
                let end = history.len() - delay;
                assert_eq!(out, history[end - frames..end]);
            }
            crate::remember_dry(&mut line, at, &source);
            if capacity > 0 {
                at = (at + frames) % capacity;
            }
        }
    }
}

#[test]
fn processor_group_keeps_delayed_dry_audio_for_the_next_bypass_and_allocates_nothing() {
    use processor::PortBuffer;
    let (control, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, true, 1.0);
    assert!(slot.batch().is_some());
    let mut buffer = [PortBuffer::new(THROUGH[0].kind, &FORMAT)];
    for pass in 0..4 {
        buffer[0].clear(93);
        let dry = buffer[0].get_mut::<Audio>().unwrap();
        for ch in 0..2 {
            for (i, x) in dry.channel_mut(ch).iter_mut().enumerate() {
                *x = input(pass * 93 + i, ch);
            }
        }
        let block = Block::new((pass * 93) as u64, 93, RATE);
        architect::rt::assert_no_alloc(|| {
            assert!(slot.batch_state().is_some());
            slot.batch_finished(&block, &Inputs::new(&buffer));
        });
        for ch in 0..2 {
            for i in 0..64 {
                assert_eq!(slot.lines[ch][(slot.at + i) % 64], input((pass + 1) * 93 - 64 + i, ch));
            }
        }
    }
    control.follow(false, 1.0);
    assert!(slot.batch().is_none());
    assert!(slot.batch_state().is_none());
    control.follow(true, 0.5);
    assert!(slot.batch_state().is_none());
    run(&mut slot, 1, |_| {});
    control.follow(true, 1.0);
    assert!(slot.batch_state().is_none());
    run(&mut slot, 3, |_| {});
    assert!(slot.batch_state().is_some());
}

#[test]
fn pending_insert_silences_the_first_block_and_passes_bypass() {
    let enabled = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut node = Unavailable::default().waiting(enabled.clone());
    let mut rig = Rig::new(&node, &FORMAT);
    rig.clear_inputs(256);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(0.5);
    rig.run(&mut node, &Block::new(0, 256, RATE));
    assert!(rig.output::<Audio>(0).unwrap().channel(0).iter().all(|n| *n == 0.0));
    enabled.store(false, std::sync::atomic::Ordering::Relaxed);
    rig.run(&mut node, &Block::new(256, 256, RATE));
    assert!(rig.output::<Audio>(0).unwrap().channel(0).iter().all(|n| *n == 0.5));
}

#[test]
fn playback_learns_only_in_the_current_passage_and_monitors_keep_learning() {
    use transport::{Timeline, TimelineEvent};

    struct Learner(u32, &'static str);
    impl Processor for Learner {
        fn name(&self) -> &'static str {
            self.1
        }
        fn ports(&self) -> &[Port] {
            THROUGH
        }
        fn restart_dynamics(&mut self, _rolling: bool) {
            self.0 = 0;
        }
        fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            self.0 += 1;
            let audio = inputs.get::<Audio>(0).unwrap();
            if audio.channel(0)[0] != 0. || self.0 == 5 {
                outputs.get_mut::<Audio>(0).unwrap().channel_mut(0)[0] = self.0 as f32;
            }
        }
    }
    for name in ["learner", "pitch", "reverb"] {
        let (control, mut slot) = EffectSlot::new(Box::new(Learner(0, name)), RATE, 2, true, 1.);
        control.playback_learning(true);
        let mut rig = Rig::new(&slot, &FORMAT);
        let mut block = Block::new(0, 128, RATE);
        let mut tick = |position, playing, input| {
            rig.clear_inputs(128);
            let mut event = TimelineEvent {
                playing,
                ..Default::default()
            };
            event.position.0 = position;
            assert!(rig.input::<Timeline>(1).unwrap().push(event));
            rig.input::<Audio>(0).unwrap().channel_mut(0)[0] = input;
            architect::rt::assert_no_alloc(|| rig.run(&mut slot, &block));
            block = block.next();
            rig.output::<Audio>(0).unwrap().channel(0)[0]
        };
        for _ in 0..20 {
            assert_eq!(tick(10, false, 0.), 0.);
        }
        assert_eq!(tick(10, true, 1.), 1.);
        assert_eq!(tick(138, true, 1.), 2.);
        if name == "learner" {
            assert_eq!(tick(10, true, 1.), 1.);
            tick(10, false, 0.);
        } else {
            // A locate continues the tail. The delayed reflection lands
            // after a completely silent block following Stop.
            assert_eq!(tick(10, true, 1.), 3.);
            assert_eq!(tick(10, false, 0.), 0.);
            assert_eq!(tick(10, false, 0.), 5.);
        }
        assert_eq!(tick(10, true, 1.), 1.);
        control.playback_learning(false);
        tick(10, false, 0.);
        assert_eq!(tick(10, false, 1.), 3.);
        assert_eq!(tick(10, true, 1.), 4.);
    }
}

#[test]
fn a_loop_keeps_the_detector_across_and_inside_callbacks() {
    use time::Samples;
    use transport::{LoopRange, TimelineEvent};
    for delayed in [false, true] {
        for end in [128, 192, 30] {
            let mut learning = crate::Learning::default();
            let mut events = processor::Events::with_capacity(2);
            for start in (0..512).step_by(128) {
                events.clear();
                assert!(events.push(TimelineEvent {
                    position: Samples(start % end),
                    playing: true,
                    looping: Some(LoopRange {
                        start: Samples(0),
                        end: Samples(end)
                    }),
                    ..Default::default()
                }));
                if delayed {
                    events.remember_start();
                }
                assert_eq!(learning.passage(&events, 128), (true, false));
                learning.ran = true;
            }
        }
    }
}

#[test]
fn retiring_a_dry_delay_before_start_keeps_frame_zero() {
    let (_, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, false, 1.0);
    slot.compensate(0);
    for (frame, sample) in run(&mut slot, 2, |_| {}).into_iter().enumerate() {
        assert_eq!(sample, input(frame, 0));
    }
}

#[test]
fn an_enable_waits_for_the_schedule_that_restores_the_delay() {
    let (control, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, false, 1.0);
    slot.compensate(0);
    control.follow_compensated(true, 1., 64);
    for (frame, sample) in run(&mut slot, 3, |_| {}).into_iter().enumerate() {
        assert_eq!(sample, input(frame, 0));
    }
    slot.compensate(64);
    let wet = run(&mut slot, 3, |_| {});
    for frame in FADE + 64 + 1..wet.len() {
        assert_eq!(wet[frame], -input(frame - 64, 0));
    }
}

#[test]
fn a_drained_playback_insert_resets_once_before_the_next_play() {
    use std::sync::atomic::AtomicUsize;
    use transport::{Timeline, TimelineEvent};

    struct Detector(Arc<AtomicUsize>, usize);
    impl Processor for Detector {
        fn name(&self) -> &'static str {
            "learner"
        }
        fn ports(&self) -> &[Port] {
            THROUGH
        }
        fn restart_dynamics(&mut self, _: bool) {
            self.0.fetch_add(1, Ordering::Relaxed);
            self.1 = 0;
        }
        fn process(&mut self, _: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
            self.1 += 1;
            outputs.get_mut::<Audio>(0).unwrap().channel_mut(0)[0] = inputs.get::<Audio>(0).unwrap().channel(0)[0] * self.1 as f32;
        }
    }
    let resets = Arc::new(AtomicUsize::new(0));
    let (control, mut slot) = EffectSlot::new(Box::new(Detector(resets.clone(), 0)), RATE, 2, true, 1.);
    control.playback_learning(true);
    slot.prepare_after_stop("5031");
    let mut rig = Rig::new(&slot, &FORMAT);
    let mut block = Block::new(0, 128, RATE);
    let mut tick = |playing, input| {
        rig.clear_inputs(128);
        assert!(rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
            playing,
            ..Default::default()
        }));
        rig.input::<Audio>(0).unwrap().channel_mut(0)[0] = input;
        architect::rt::assert_no_alloc(|| rig.run(&mut slot, &block));
        block = block.next();
        rig.output::<Audio>(0).unwrap().channel(0)[0]
    };
    assert_eq!(tick(true, 1.), 1.);
    for _ in 0..24 {
        tick(false, 0.);
    }
    assert_eq!(resets.load(Ordering::Relaxed), 1);
    assert_eq!(tick(true, 1.), 1.);
    assert_eq!(resets.load(Ordering::Relaxed), 1);
    tick(false, 1.);
    assert_eq!(tick(true, 1.), 1.);
    assert_eq!(resets.load(Ordering::Relaxed), 2);
}

#[test]
fn new_play_cannot_read_the_previous_dry_delay_even_across_short_blocks() {
    use transport::{Timeline, TimelineEvent};
    let (control, mut slot) = EffectSlot::new(Box::new(Inverting::new()), RATE, 2, false, 1.);
    control.playback_learning(true);
    let mut rig = Rig::new(&slot, &FORMAT);
    let mut tick = |position, playing, value| {
        rig.clear_inputs(32);
        assert!(rig.input::<Timeline>(1).unwrap().push(TimelineEvent {
            position: time::Samples(position),
            playing,
            ..Default::default()
        }));
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(value);
        rig.run(&mut slot, &Block::new(0, 32, RATE));
        rig.output::<Audio>(0).unwrap().channel(0)[0]
    };
    for n in 0..7 {
        tick(n * 32, true, 1.);
    }
    tick(224, false, 1.);
    assert_eq!(tick(0, true, 0.5), 0.);
    assert_eq!(tick(32, true, 0.5), 0.);
    assert_eq!(tick(64, true, 0.5), 0.5);
}

#[test]
fn phase_fade_reverses_without_a_step_or_an_allocation() {
    let (mut control, mut phase) = crate::phase::PhaseMix::new(RATE);
    let mut rig = Rig::new(&phase, &FORMAT);
    let mut block = Block::new(0, 128, RATE);
    let mut last = -1.0_f32;
    let mut peak = 0.0_f32;
    for on in [true, false, false, true, true, true, false, false, false, false] {
        control.follow(on, 0.0, Default::default());
        rig.clear_inputs(128);
        rig.input::<Audio>(0).unwrap().channel_mut(0).fill(-1.0);
        rig.input::<Audio>(1).unwrap().channel_mut(0).fill(1.0);
        architect::rt::assert_no_alloc(|| rig.run(&mut phase, &block));
        for &sample in &rig.output::<Audio>(0).unwrap().channel(0)[..128] {
            peak = peak.max((sample - last).abs());
            last = sample;
        }
        block = block.next();
    }
    eprintln!("phase full-scale polarity reversal, peak adjacent change {peak}");
    assert!((peak - 2.0 / FADE as f32).abs() < 1e-6);
    assert_eq!(last, 1.0);
}

#[test]
fn sleep_scans_match_scalar_samples_at_each_boundary() {
    use processor::sleep::SILENCE;
    for len in [0, 1, 15, 16, 17, 31, 32, 33, 127, 128, 129, 256] {
        let mut samples = vec![-0.0; len];
        assert!(crate::all_samples(&samples, |x| x == 0.0));
        for index in 0..len {
            for x in [
                0.,
                -0.,
                f32::from_bits(1),
                -SILENCE,
                SILENCE,
                SILENCE.next_up(),
                -1.,
                f32::INFINITY,
                f32::NAN,
            ] {
                samples[index] = x;
                assert_eq!(crate::all_samples(&samples, |sample| sample == 0.), x == 0.);
                assert_eq!(crate::all_samples(&samples, |sample| sample.abs() <= SILENCE), x.abs() <= SILENCE);
            }
            samples[index] = 0.;
        }
    }
}
