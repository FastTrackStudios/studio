use alloc::{boxed::Box, vec};

use audio::Audio;
use processor::{Format, Inputs, Kind, Outputs, Port, PortBuffer, Processor};
use time::{Block, SampleRate};

use super::*;

const RATE: u32 = 48_000;
const FRAMES: u32 = 480;

/// A plug-in that copies its sound in to its sound out, scaled by `gain`
/// (0: an unlicensed one, every block silence).
struct Scaled {
    gain: f32,
}

const PORTS: &[Port] = &[Port::input::<Audio>("in"), Port::output::<Audio>("out")];

impl Processor for Scaled {
    fn name(&self) -> &'static str {
        "scaled"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    fn latency(&self) -> u32 {
        64
    }

    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let frames = block.frames as usize;
        let (Some(heard), Some(out)) = (inputs.get::<Audio>(0), outputs.get_mut::<Audio>(0)) else {
            return;
        };
        for c in 0..heard.channels().min(out.channels()) {
            for (into, from) in out.channel_mut(c)[..frames].iter_mut().zip(&heard.channel(c)[..frames]) {
                *into = from * self.gain;
            }
        }
    }
}

fn format() -> Format {
    Format {
        max_frames: FRAMES,
        channels: 2,
        events: 16,
    }
}

/// Run `processor` for `blocks` blocks of sound at `level` (a sine's peak).
fn run(processor: &mut Watched, blocks: u32, level: f32) {
    let mut input = vec![PortBuffer::new(Kind::of::<Audio>(), &format())];
    let mut output = vec![PortBuffer::new(Kind::of::<Audio>(), &format())];
    for n in 0..blocks {
        {
            let audio = input[0].get_mut::<Audio>().expect("audio");
            for c in 0..2 {
                for (k, sample) in audio.channel_mut(c)[..FRAMES as usize].iter_mut().enumerate() {
                    *sample = level * libm_sin(k as f32 * 0.05);
                }
            }
        }
        output[0].clear(FRAMES);
        let block = Block::new(u64::from(n * FRAMES), FRAMES, rate());
        processor.process(&block, &Inputs::new(&input), &mut Outputs::new(&mut output));
    }
}

/// A sine without `std`: a few terms of its series, enough for a test signal.
fn libm_sin(x: f32) -> f32 {
    let x = x % core::f32::consts::TAU - core::f32::consts::PI;
    -(x - x * x * x / 6.0 + x * x * x * x * x / 120.0 - x * x * x * x * x * x * x / 5040.0)
}

fn watched(gain: f32) -> (Watched, SilenceWatch) {
    let watch = SilenceWatch::new();
    (Watched::new(Box::new(Scaled { gain }), watch.clone()), watch)
}

#[test]
fn a_plug_in_that_hears_sound_and_puts_out_none_is_said_once_after_two_seconds() {
    let (mut plug_in, watch) = watched(0.0);
    // 1.9 s: not yet.
    run(&mut plug_in, 190, 0.5);
    assert_eq!(watch.verdict(f64::from(RATE)), None);
    run(&mut plug_in, 20, 0.5);
    let said = watch.verdict(f64::from(RATE)).expect("said at 2 s");
    assert!((said.seconds - 2.1).abs() < 1e-9, "{said:?}");
    run(&mut plug_in, 500, 0.5);
    assert_eq!(watch.verdict(f64::from(RATE)), None, "said once");
}

#[test]
fn a_plug_in_that_sounds_is_never_said() {
    let (mut plug_in, watch) = watched(0.5);
    run(&mut plug_in, 500, 0.5);
    assert_eq!(watch.verdict(f64::from(RATE)), None);
    assert_eq!(watch.silent_seconds(f64::from(RATE)), 0.0);
}

#[test]
fn quiet_input_says_nothing_either_way() {
    // −80 dBFS in, silence out: a gate shut on bleed, not a muted plug-in.
    let (mut plug_in, watch) = watched(0.0);
    run(&mut plug_in, 500, 0.000_1);
    assert_eq!(watch.verdict(f64::from(RATE)), None);
}

#[test]
fn once_it_has_sounded_its_silence_isnt_said() {
    // A reverb's tail ends, a gate closes on a loud input: it sounded before.
    let watch = SilenceWatch::new();
    watch.record(u64::from(FRAMES), 0.5, 0.5);
    for _ in 0..1000 {
        watch.record(u64::from(FRAMES), 0.5, 0.0);
    }
    assert_eq!(watch.verdict(f64::from(RATE)), None);
}

#[test]
fn the_wrapped_processor_is_itself_in_every_way_but_the_watch() {
    let (mut plug_in, _) = watched(0.5);
    assert_eq!((plug_in.name(), plug_in.ports().len(), plug_in.latency()), ("scaled", 2, 64));
    // Its sound passes as the plug-in makes it.
    let mut input = vec![PortBuffer::new(Kind::of::<Audio>(), &format())];
    let mut output = vec![PortBuffer::new(Kind::of::<Audio>(), &format())];
    input[0].get_mut::<Audio>().expect("audio").channel_mut(0)[..4].copy_from_slice(&[1.0, -0.5, 0.25, 0.0]);
    plug_in.process(&Block::new(0, 4, rate()), &Inputs::new(&input), &mut Outputs::new(&mut output));
    assert_eq!(&output[0].get::<Audio>().expect("audio").channel(0)[..4], &[0.5, -0.25, 0.125, 0.0]);
}

fn rate() -> SampleRate {
    SampleRate::try_from(RATE).expect("a rate")
}

#[test]
fn sparse_hits_count_the_silence_between_them() {
    // A kick a beat: 10 ms heard every half second, silence out throughout.
    let watch = SilenceWatch::new();
    for _ in 0..6 {
        watch.record(480, 0.8, 0.0);
        for _ in 0..49 {
            watch.record(480, 0.0, 0.0);
        }
    }
    let said = watch.verdict(f64::from(RATE)).expect("3 s of it");
    assert!((said.seconds - 3.0).abs() < 1e-9, "{said:?}");
}

/// A drum trigger: sound in, MIDI out, its sound out silent by design.
struct Trigger;

const TRIGGER_PORTS: &[Port] = &[
    Port::input::<Audio>("in"),
    Port::output::<Audio>("out"),
    Port::output::<midi::Midi>("midi"),
];

impl Processor for Trigger {
    fn name(&self) -> &'static str {
        "trigger"
    }

    fn ports(&self) -> &[Port] {
        TRIGGER_PORTS
    }

    fn process(&mut self, _block: &Block, _inputs: &Inputs<'_>, _outputs: &mut Outputs<'_>) {}
}

#[test]
fn a_plug_in_that_puts_out_midi_isnt_watched() {
    let watch = SilenceWatch::new();
    let mut trigger = Watched::new(Box::new(Trigger), watch.clone());
    let mut input = vec![PortBuffer::new(Kind::of::<Audio>(), &format())];
    input[0].get_mut::<Audio>().expect("audio").channel_mut(0).fill(0.5);
    let mut output = vec![
        PortBuffer::new(Kind::of::<Audio>(), &format()),
        PortBuffer::new(Kind::of::<midi::Midi>(), &format()),
    ];
    for n in 0..500 {
        trigger.process(
            &Block::new(u64::from(n * FRAMES), FRAMES, rate()),
            &Inputs::new(&input),
            &mut Outputs::new(&mut output),
        );
    }
    assert_eq!(watch.verdict(f64::from(RATE)), None);
}

// The processor contract's promises, kept by a watched plug-in.
processor_conformance::suite!(|| Watched::new(Box::new(Scaled { gain: 0.5 }), SilenceWatch::new()));
