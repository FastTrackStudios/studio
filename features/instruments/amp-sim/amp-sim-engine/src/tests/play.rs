//! `process`, called by hand: the amp simulator on the engine plays exactly
//! what amp-sim-dsp's capture then convolver play called directly, through
//! trim changes and a new rig; it passes its sound through before it has
//! one; its declared latency is what an impulse measures; a parameter it
//! doesn't have is refused; a slot's list of values is the whole truth; and
//! a rig is loaded from its files.

use super::support;

use crate::{AmpSim, AmpSimError, Values};
use amp_sim::id;
use audio::Audio;
use parameters::{Normalized, ParameterId};
use plugin_instance::{PluginEvents, PluginInstance as _};
use processor::{Format, Processor, Rig};
use support::{RATE, input, models};
use time::{Block, SampleRate};

const FRAMES: u32 = 256;
const BLOCKS: usize = 80;
const FORMAT: Format = Format {
    max_frames: FRAMES,
    channels: 2,
    events: 8,
};

/// Trim changes before their block; on block 40 the second amp, without a cabinet.
const CHANGES: &[(usize, &str, f64)] = &[
    (10, id::INPUT, 0.8),
    (20, id::OUTPUT, 0.3),
    (50, id::INPUT, 0.1),
    (60, id::OUTPUT, 0.9),
];
const SWAP: usize = 40;

fn rate() -> SampleRate {
    SampleRate::constant(RATE)
}

fn fill(rig: &mut Rig, n: usize) {
    rig.clear_inputs(FRAMES);
    let sound = rig.input::<Audio>(0).expect("a sound in");
    for channel in 0..2 {
        for (k, sample) in sound.channel_mut(channel).iter_mut().enumerate() {
            *sample = input(n * FRAMES as usize + k, channel);
        }
    }
}

fn through_the_engine(changes: &[(usize, &str, f64)]) -> [Vec<f32>; 2] {
    through(changes, false)
}

/// The same, a panel that looks at it now and then or none.
fn through(changes: &[(usize, &str, f64)], look: bool) -> [Vec<f32>; 2] {
    let (controller, mut amp) = AmpSim::new(rate(), FRAMES);
    controller.play(models(0, true, FRAMES)).expect("room for a rig");
    let mut rig = Rig::new(&amp, &FORMAT);
    let mut out = [Vec::new(), Vec::new()];
    let mut block = Block::new(0, FRAMES, rate());
    for n in 0..BLOCKS {
        for (_, name, value) in changes.iter().filter(|(at, ..)| *at == n) {
            controller
                .set(&ParameterId::name(*name), Normalized::new(*value))
                .expect("an amp-sim parameter");
        }
        if n == SWAP {
            controller.play(models(1, false, FRAMES)).expect("room for a rig");
        }
        fill(&mut rig, n);
        if look && n % 5 == 2 {
            drop(controller.reader().feeds());
        }
        architect::rt::assert_no_alloc(|| rig.run(&mut amp, &block));
        let played = rig.output::<Audio>(0).expect("a sound out");
        for (channel, out) in out.iter_mut().enumerate() {
            out.extend_from_slice(played.channel(channel));
        }
        block = block.next();
        controller.collect();
    }
    if look {
        let feeds = controller.reader().feeds();
        for name in ["spectrum_input", "spectrum"] {
            let (_, levels) = feeds.iter().find(|(feed, _)| feed == name).expect("a side");
            assert!(levels.iter().any(|db| *db > -40.0), "{name}: it was heard");
        }
    }
    out
}

/// The same through amp-sim-dsp's models called directly: the capture, then
/// the convolver on what it played.
fn by_hand() -> [Vec<f32>; 2] {
    let parameters = amp_sim::parameters();
    let mut values = Values::default();
    let mut now = models(0, true, FRAMES);
    let mut out = [Vec::new(), Vec::new()];
    for n in 0..BLOCKS {
        for (_, name, value) in CHANGES.iter().filter(|(at, ..)| *at == n) {
            let at = amp_sim::position(name).expect("an amp-sim parameter");
            values.0[at] = parameters[at].plain(Normalized::new(*value));
        }
        if n == SWAP {
            now = models(1, false, FRAMES);
        }
        crate::sync(&mut now, &values);
        let range = n * FRAMES as usize..(n + 1) * FRAMES as usize;
        let left: Vec<f32> = range.clone().map(|k| input(k, 0)).collect();
        let right: Vec<f32> = range.map(|k| input(k, 1)).collect();
        let (mut amp_left, mut amp_right) = (vec![0.0; FRAMES as usize], vec![0.0; FRAMES as usize]);
        now.amp
            .process_block(&left, &right, &mut amp_left, &mut amp_right, &PluginEvents::EMPTY)
            .expect("the amp plays");
        let (mut out_left, mut out_right) = (amp_left.clone(), amp_right.clone());
        if let Some(cab) = now.cab.as_mut() {
            cab.process_block(&amp_left, &amp_right, &mut out_left, &mut out_right, &PluginEvents::EMPTY)
                .expect("the cabinet plays");
        }
        out[0].extend(out_left);
        out[1].extend(out_right);
    }
    out
}

/// Looking at it changes no sample of the sound, and allocates nothing on
/// the audio thread.
#[test]
fn a_panel_that_looks_changes_no_sample_and_allocates_nothing() {
    let bits = |look: bool| through(CHANGES, look).map(|side| side.iter().map(|s| s.to_bits()).collect::<Vec<_>>());
    assert!(bits(false) == bits(true));
}

#[test]
fn it_plays_what_the_amp_then_the_cabinet_play_called_directly_through_trim_changes_and_a_new_rig() {
    let engine = through_the_engine(CHANGES);
    let direct = by_hand();
    assert!(engine[0].iter().any(|s| s.abs() > 1e-3), "it played");
    for channel in 0..2 {
        if let Some(k) = engine[channel]
            .iter()
            .zip(&direct[channel])
            .position(|(a, b)| a.to_bits() != b.to_bits())
        {
            panic!(
                "channel {channel}: first difference at frame {k}: {} against {}",
                engine[channel][k], direct[channel][k]
            );
        }
    }
    let plain = through_the_engine(&[]);
    for (block, ..) in CHANGES {
        let from = block * FRAMES as usize;
        assert_ne!(
            engine[0][from..from + FRAMES as usize],
            plain[0][from..from + FRAMES as usize],
            "block {block}: heard"
        );
    }
}

#[test]
fn before_it_has_a_rig_its_sound_passes_through() {
    let (_controller, mut amp) = AmpSim::new(rate(), FRAMES);
    let mut rig = Rig::new(&amp, &FORMAT);
    fill(&mut rig, 0);
    rig.run(&mut amp, &Block::new(0, FRAMES, rate()));
    let out = rig.output::<Audio>(0).expect("a sound out");
    for channel in 0..2 {
        assert!(
            out.channel(channel).iter().enumerate().all(|(k, s)| *s == input(k, channel)),
            "channel {channel}"
        );
    }
}

#[test]
fn its_declared_latency_is_what_an_impulse_measures() {
    // The amp plays something even on silence (its bias): the impulse is
    // where the sound first differs from silence's, cabinet and all.
    let run = |impulse: bool| {
        let (controller, mut amp) = AmpSim::new(rate(), FRAMES);
        controller.play(models(0, true, FRAMES)).expect("room");
        let mut rig = Rig::new(&amp, &FORMAT);
        let mut heard = Vec::new();
        let mut block = Block::new(0, FRAMES, rate());
        for n in 0..4 {
            rig.clear_inputs(FRAMES);
            if impulse && n == 1 {
                for channel in 0..2 {
                    rig.input::<Audio>(0).expect("in").channel_mut(channel)[100] = 1.0;
                }
            }
            rig.run(&mut amp, &block);
            heard.extend_from_slice(rig.output::<Audio>(0).expect("out").channel(0));
            block = block.next();
        }
        (heard, amp.latency())
    };
    let ((heard, latency), (silent, _)) = (run(true), run(false));
    let at = heard.iter().zip(&silent).position(|(a, b)| a != b).expect("the impulse was heard");
    assert_eq!(at as u32 - (FRAMES + 100), latency);
    assert_eq!(latency, 0);
}

#[test]
fn a_parameter_it_doesnt_have_is_refused_by_name_and_number() {
    let (controller, _) = AmpSim::new(rate(), FRAMES);
    assert!(matches!(
        controller.set(&ParameterId::name("cab"), Normalized::new(0.5)),
        Err(AmpSimError::NoSuchParameter { .. })
    ));
    assert!(matches!(
        controller.set_index(amp_sim::PARAMETER_COUNT as u32, Normalized::new(0.5)),
        Err(AmpSimError::NoSuchParameter { .. })
    ));
    controller
        .set_index(amp_sim::number::INPUT, Normalized::new(0.75))
        .expect("an amp-sim parameter");
    assert_eq!(controller.values().get(id::INPUT), 12.0);
}

#[test]
fn a_slots_values_are_the_whole_truth_and_a_value_taken_off_goes_back_to_its_default() {
    let (controller, _) = AmpSim::new(rate(), FRAMES);
    let (input, output) = (amp_sim::number::INPUT, amp_sim::number::OUTPUT);
    controller.set_all([
        (input, Normalized::new(1.0)),
        (output, Normalized::new(0.0)),
        (9_999, Normalized::new(0.1)),
    ]);
    assert_eq!(
        (controller.values().get(id::INPUT), controller.values().get(id::OUTPUT)),
        (24.0, -24.0)
    );
    controller.set_all([(input, Normalized::new(1.0))]);
    assert_eq!(controller.values().get(id::OUTPUT), 0.0, "the contract's default output");
}

#[test]
fn a_rig_is_loaded_from_its_files_and_a_missing_one_is_refused() {
    let folder = std::env::temp_dir().join(format!("amp-sim-engine-test-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("a folder");
    let (amp, cab) = (folder.join("amp.nam"), folder.join("cab.wav"));
    std::fs::write(&amp, support::capture_bytes(0)).expect("write the capture");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&cab, spec).expect("create the IR");
    for sample in support::cabinet_ir(300) {
        writer.write_sample(sample).expect("write");
    }
    writer.finalize().expect("finalize the IR");
    let (controller, _) = AmpSim::new(rate(), FRAMES);
    let rig = |amp: &std::path::Path, cab: Option<&std::path::Path>| amp_sim::Rig {
        amp: amp.display().to_string(),
        cab: cab.map(|cab| cab.display().to_string()),
    };
    controller.load(&rig(&amp, Some(&cab))).expect("the amp and its cabinet");
    controller.load(&rig(&amp, None)).expect("the amp alone");
    assert!(matches!(
        controller.load(&rig(&folder.join("none.nam"), None)),
        Err(AmpSimError::NotAModel { .. })
    ));
    assert!(matches!(
        controller.load(&rig(&amp, Some(&folder.join("none.wav")))),
        Err(AmpSimError::NotAModel { .. })
    ));
    let _ = std::fs::remove_dir_all(&folder);
}

/// A capture's bias is still there when nothing comes in: not zero, but it
/// stops moving, which is what lets a stopped song rest.
#[test]
fn hearing_nothing_it_holds_one_value() {
    use processor::sleep::SILENCE;
    let (controller, mut amp) = AmpSim::new(rate(), FRAMES);
    controller.play(models(0, true, FRAMES)).expect("room for a rig");
    let mut rig = Rig::new(&amp, &FORMAT);
    let mut block = Block::new(0, FRAMES, rate());
    let mut spread = [0_f32; 2];
    for n in 0..2 * BLOCKS {
        if n < BLOCKS {
            fill(&mut rig, n);
        } else {
            rig.clear_inputs(FRAMES);
        }
        rig.run(&mut amp, &block);
        let played = rig.output::<Audio>(0).expect("a sound out").channel(0);
        assert!(n < BLOCKS || played[0].abs() > SILENCE, "a bias");
        spread[n / BLOCKS] = played.iter().map(|sample| (sample - played[0]).abs()).fold(0., f32::max);
        block = block.next();
    }
    assert!(spread[0] > SILENCE, "it plays what it hears");
    assert!(spread[1] <= SILENCE, "it still moves by {}", spread[1]);
}
