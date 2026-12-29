//! A kit of layered sounds in a layer of Signal's own rig, on a pack made
//! here.

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use midi::MidiEvent;
use signal::{Block, Chain, Patches};
use sound_layers::{Action, Cut, Hit, Instrument, LayerChange, LayerId, LayerSettings, Part, PartId, Source};

use crate::{effects::Assets, rig::WebRig};

const RATE: u32 = 48_000;
const BLOCK: usize = 512;

/// A second of 220 Hz under every key, as a pack in a folder of its own.
struct Pack {
    _dir: tempfile::TempDir,
    file: PathBuf,
}

impl Pack {
    fn new() -> Pack {
        let dir = tempfile::tempdir().expect("a temp dir");
        let [sound, library, file] = ["sine.wav", "library.styx", "sine.signalpack"].map(|name| dir.path().join(name));
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut writer = hound::WavWriter::create(&sound, spec).expect("a file");
        for frame in 0..RATE {
            let turns = f64::from(frame) * 220.0 / f64::from(RATE);
            writer
                .write_sample((turns * std::f64::consts::TAU).sin() as f32 * 0.5)
                .expect("room");
        }
        writer.finalize().expect("the file");
        let zones = "name Sine\narticulations (\n    { id Sus, label Sustain, kind @Sustain, rr 1 }\n)\nzones (\n    { file sine.wav, key_min 0, key_max 127, root_key 60, articulation Sus }\n)\n";
        std::fs::write(&library, zones).expect("the library");
        sample_stream::cache::create_signal_pack(&file, &library, dir.path(), [sound.as_path()].into_iter()).expect("a pack");
        Pack { _dir: dir, file }
    }

    /// One part under all the keys, playing this pack.
    fn kit(&self) -> Instrument {
        let hit = Hit {
            name: "Key".into(),
            low_key: 0,
            high_key: 127,
            cut: Cut::Nothing,
        };
        let part = Part {
            name: "All".into(),
            hits: vec![hit],
            ..Part::default()
        };
        let layer = Action::AddLayer {
            part: PartId(0),
            at: 0,
            source: Source {
                pack: self.file.display().to_string(),
                ..Source::default()
            },
            settings: LayerSettings::default(),
        };
        let kit = Instrument::default().apply(&Action::AddPart { at: 0, part }).expect("a part");
        kit.apply(&layer).expect("a layer")
    }
}

fn holding(kit: &Instrument) -> Chain {
    let mut block = Block::signal("kit", "layers");
    block.state = Some(sound_layers_engine::written(kit).expect("an instrument"));
    Chain::serial("patch", vec![block])
}

fn rig(patches: Vec<(String, Chain)>) -> WebRig {
    let playing = patches[0].0.clone();
    let patches = Patches { patches, playing };
    WebRig::load(&patches, Arc::new(Assets::default()), RATE, BLOCK as u32).expect("a rig")
}

/// The loudest sample of a block with `keys` in it.
fn block(rig: &mut WebRig, keys: &[MidiEvent]) -> f32 {
    let (mut left, mut right) = ([0.0; BLOCK], [0.0; BLOCK]);
    rig.play(&[0.0; BLOCK], keys, &mut left, &mut right);
    left.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

/// Middle C struck again and again until it's heard: a pack is read beside
/// the music.
fn until_heard(rig: &mut WebRig) -> f32 {
    let began = Instant::now();
    loop {
        block(rig, &[MidiEvent::note_on(0, 0, 60, 127)]);
        let heard = block(rig, &[]);
        if heard > 0.01 {
            return heard;
        }
        assert!(began.elapsed() < Duration::from_secs(20), "its pack was never loaded");
        block(rig, &[MidiEvent::note_off(0, 0, 60)]);
        rig.control().take_peak();
        std::thread::yield_now();
    }
}

#[test]
fn a_kit_in_a_layer_plays_the_keys_and_an_edit_is_heard_in_the_note_that_rings() {
    let pack = Pack::new();
    let mut rig = rig(vec![("a".into(), holding(&pack.kit()))]);
    let loud = until_heard(&mut rig);
    let change = LayerChange::LevelDb(-12.0);
    let quieter = pack.kit().apply(&Action::SetLayer { layer: LayerId(1), change }).expect("a level");
    assert_eq!(rig.control().replace_patch("a", &holding(&quieter)), Ok(()));
    let began = Instant::now();
    let mut heard = loud;
    // Struck once: a sound of a second, whose level glides.
    while heard > loud * 0.3 && began.elapsed() < Duration::from_secs(20) {
        heard = block(&mut rig, &[]);
        std::thread::yield_now();
    }
    assert!(heard > loud * 0.2, "12 dB quieter, not gone: {heard} of {loud}");
}

/// The fourth patch is made without its sounds, and has them once the third
/// is played.
#[test]
fn a_kit_far_away_is_loaded_when_its_patch_comes_near() {
    let pack = Pack::new();
    let silent = || Chain::serial("patch", vec![Block::signal("gain", "gain")]);
    let mut patches: Vec<_> = ["a", "b", "c"].map(|id| (id.to_owned(), silent())).into();
    patches.push(("d".into(), holding(&pack.kit())));
    let mut rig = rig(patches);
    assert!(rig.control().play("c"));
    block(&mut rig, &[]);
    assert!(rig.control().play("d"));
    until_heard(&mut rig);
}

#[test]
fn a_kit_with_no_instrument_yet_and_one_whose_pack_is_gone_are_silent_and_the_rig_plays() {
    let mut kit = Pack::new().kit();
    kit.parts[0].layers[0].source.pack = "/no/such.signalpack".into();
    for chain in [Chain::serial("patch", vec![Block::signal("kit", "layers")]), holding(&kit)] {
        let mut rig = rig(vec![("a".into(), chain)]);
        assert_eq!(block(&mut rig, &[MidiEvent::note_on(0, 0, 60, 127)]), 0.0);
    }
}
