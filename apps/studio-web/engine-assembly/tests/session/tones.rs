//! A small sampled instrument: one key, two samples taken in turn; and a song
//! with a track that plays it.

use std::path::{Path, PathBuf};

use effect_chains::{EffectsAction, Owner};
use item::{ItemAction, ItemId};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::ProjectAction;
use sample_stream::cache::{PackCodec, PackSpecSource, create_signal_pack_with};
use signal::{Block, BlockKind, ChainAction};
use track::{Track, TrackAction, TrackId};

const RATE: u32 = 48_000;
pub const TRACK: TrackId = TrackId(800);
pub const KEY: u8 = 69;
const SPEC: &str = "name Tones
articulations (
    { id Sus, label Sustain, kind @Sustain, rr 2 }
)
zones (
    { file \"first.wav\", key_min 0, key_max 127, root_key 69, vel_min 0, vel_max 127, articulation Sus, rr_index 1 }
    { file \"second.wav\", key_min 0, key_max 127, root_key 69, vel_min 0, vel_max 127, articulation Sus, rr_index 2 }
)
";

/// A pack of two tones a second long, at `hz` and a fifth above, compressed.
pub fn tones(folder: &Path, name: &str, hz: f32) -> PathBuf {
    packed(folder, name, hz, PackCodec::FlacI24)
}

pub fn packed(folder: &Path, name: &str, hz: f32, codec: PackCodec) -> PathBuf {
    let wavs = folder.join(name);
    std::fs::create_dir_all(&wavs).unwrap();
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let paths = [("first.wav", hz), ("second.wav", hz * 1.5)].map(|(file, hz)| {
        let mut wav = hound::WavWriter::create(wavs.join(file), spec).unwrap();
        for n in 0..RATE {
            let at = n as f32 / RATE as f32;
            wav.write_sample((8_000.0 * (std::f32::consts::TAU * hz * at).sin()) as i16)
                .unwrap();
        }
        wav.finalize().unwrap();
        wavs.join(file)
    });
    let pack = folder.join(format!("{name}.signalpack"));
    let spec = PackSpecSource::Text {
        text: SPEC,
        format: "styx",
    };
    create_signal_pack_with(&pack, spec, &wavs, paths.iter().map(PathBuf::as_path), codec).expect("it packs");
    pack
}

/// The track, the instrument on it, and its key struck a second apart.
pub fn track_on(instrument: &str) -> Vec<ProjectAction> {
    let mut notes = MidiItem::new();
    for (id, beat) in [(1, 0), (2, 2)] {
        notes.notes.insert(NoteId(id), Note::new(Q * beat, 2 * Q, KEY, 100));
    }
    vec![
        TrackAction::AddTrack {
            track: Track::new(TRACK, "Tones"),
        }
        .into(),
        on(instrument),
        ItemAction::AddItem {
            item: notes.item(ItemId(800), TRACK, 0.0, 2.0),
        }
        .into(),
    ]
}

fn on(instrument: &str) -> ProjectAction {
    ProjectAction::Effects(EffectsAction {
        owner: Owner::Track(TRACK),
        action: ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block: Block {
                state: Some(instrument.into()),
                ..Block::new("800", BlockKind::Signal("sampler".into()))
            },
            at: None,
        },
    })
}
