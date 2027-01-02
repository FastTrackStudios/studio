//! Another kit for a sampler that plays: the one before sounds until it's in.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use audio::Audio;
use effect_making::{BuiltIns as _, Made, Making, Rendering};
use midi::{Midi, MidiEvent};
use processor::{Format, Rig};
use time::{Block, SampleRate};

use crate::effects::StudioEffects;

const FRAMES: u32 = 256;

/// A kit whose one drum holds `level` for a second.
fn kit(folder: &Path, name: &str, level: f32) -> PathBuf {
    let file = |kind: &str| folder.join(format!("{name}.{kind}"));
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(file("wav"), spec).expect("a file");
    (0..48_000).for_each(|_| writer.write_sample(level).expect("written"));
    writer.finalize().expect("closed");
    let library = format!(
        "name {name}\narticulations ( {{ id Hit, label Hit, kind @OneShot, rr 1 }} )\nzones ( {{ file {name}.wav, key_min 36, key_max 36, root_key 36, articulation Hit }} )\n"
    );
    std::fs::write(file("styx"), library).expect("written");
    let waves = std::iter::once(file("wav"));
    sample_stream::cache::create_signal_pack(
        &file("signalpack"),
        &file("styx"),
        folder,
        waves.collect::<Vec<_>>().iter().map(PathBuf::as_path),
    )
    .expect("a pack");
    std::fs::write(file("signalengine"), format!("name {name}\nblock {{ pack {name}.signalpack }}\n")).expect("written");
    let preset = format!(
        "name {name}\nengines ( {{ id drum, engine {name}.signalengine }} )\nnote_routing ( {{ note 36, targets (drum) }} )\nrouting ( {{ from drum, to master }} )\n"
    );
    std::fs::write(file("signalpreset"), preset).expect("written");
    file("signalpreset")
}

/// A strike, and the level it holds a little later.
fn struck(made: &mut Made, rig: &mut Rig, block: &mut Block) -> f32 {
    let mut level = 0.0;
    for n in 0..8 {
        rig.clear_inputs(FRAMES);
        if n == 0 {
            rig.input::<Midi>(0).expect("midi").push(MidiEvent::note_on(0, 9, 36, 127));
        }
        rig.run(&mut *made.processor, block);
        *block = block.next();
        level = rig.output::<Audio>(0).expect("audio").channel(0)[FRAMES as usize - 1];
    }
    (made.collect)();
    level
}

#[test]
fn another_kit_is_loaded_while_the_one_before_plays_and_the_last_asked_for_wins() {
    let folder = tempfile::tempdir().expect("a folder");
    let [up, down, last] = [("Up", 0.5), ("Down", -0.5), ("Last", -0.1)].map(|(name, level)| kit(folder.path(), name, level));
    let making = Making {
        rate: SampleRate::constant(48_000),
        max_frames: FRAMES,
        channels: 2,
        rendering: Rendering::Live,
    };
    let mut slot = signal::Block::signal("1", "sampler");
    slot.state = Some(up.display().to_string());
    let Ok(mut made) = StudioEffects::<false>::default().make("sampler", &slot, making) else {
        panic!("the sampler is made");
    };
    let format = Format {
        max_frames: FRAMES,
        channels: 2,
        events: 16,
    };
    let mut rig = Rig::new(&*made.processor, &format);
    let mut block = Block::new(0, FRAMES, SampleRate::constant(48_000));
    let before = struck(&mut made, &mut rig, &mut block);
    assert!(before > 0.1, "{before}");

    let take = made.state.take().expect("it takes another kit");
    assert!(
        !take(None) && !take(Some("/no/such/kit.signalpreset")),
        "made again, which says why"
    );
    assert!(take(Some(&down.display().to_string())) && take(Some(&last.display().to_string())));
    let mut heard = before;
    for _ in 0..2_000 {
        heard = struck(&mut made, &mut rig, &mut block);
        assert!(heard.abs() > 0.01, "silent between two kits");
        if (-0.2..0.0).contains(&heard) {
            break;
        }
        std::thread::park_timeout(Duration::from_millis(5));
    }
    assert!((-0.2..0.0).contains(&heard), "the last one plays: {heard}");
}
