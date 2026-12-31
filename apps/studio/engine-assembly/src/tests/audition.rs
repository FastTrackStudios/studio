//! Notes heard while they're edited (#850), offline: on their track's own
//! instrument, with the song stopped, gone when they're left out; an
//! editor's items heard alone; nothing of either in the project.

use super::instruments::{Sine, engine_with, left, play};
use item::{ItemAction, ItemId};
use midi_audition::{HeardNote, MidiAuditionAction, MidiAuditionError};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::Project as _;
use track::TrackId;
use transport::Transport as _;

const ITEM: ItemId = ItemId(1);

fn hear(notes: &[u8], ms: Option<u32>) -> MidiAuditionAction {
    let note = |pitch: &u8| HeardNote {
        pitch: *pitch,
        velocity: 100,
        channel: 0,
    };
    MidiAuditionAction::HearNotes {
        item: ITEM,
        notes: notes.iter().map(note).collect(),
        ms,
    }
}

fn loudest(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0, |most, sample| most.max(sample.abs()))
}

fn rendered(engine: &crate::Engine, frames: u64) -> f32 {
    loudest(&left(engine.render_wav(frames).unwrap()))
}

#[test]
fn a_note_is_heard_on_its_tracks_instrument_while_stopped_until_its_let_go() {
    let sine = Sine::new();
    let engine = engine_with("fts:sampler", Some(sine.spec.display().to_string()));
    let before = engine.project.state();
    assert_eq!(rendered(&engine, 4_800), 0.0, "stopped, nothing sounds");
    engine.audition(&hear(&[60], None)).unwrap();
    assert!(rendered(&engine, 9_600) > 0.01, "held, it sounds");
    engine.audition(&hear(&[], None)).unwrap();
    // Its release, then nothing.
    rendered(&engine, 48_000);
    assert_eq!(rendered(&engine, 9_600), 0.0, "let go, it ends");
    // For a moment, with nobody to let go of it.
    engine.audition(&hear(&[60, 64], Some(100))).unwrap();
    assert!(rendered(&engine, 9_600) > 0.01);
    rendered(&engine, 48_000);
    assert_eq!(rendered(&engine, 9_600), 0.0, "it ends by itself");
    assert_eq!(engine.project.state(), before, "nothing of it is in the project");
}

#[test]
fn what_cant_be_heard_is_refused_and_silence_never_is() {
    let engine = engine_with("fts:synth", None);
    let gone = |notes: Vec<HeardNote>| MidiAuditionAction::HearNotes {
        item: ItemId(9),
        notes,
        ms: None,
    };
    let note = HeardNote {
        pitch: 60,
        velocity: 100,
        channel: 0,
    };
    assert_eq!(
        engine.audition(&gone(vec![note])),
        Err(MidiAuditionError::NoSuchItem { item: ItemId(9) })
    );
    assert_eq!(engine.audition(&gone(vec![])), Ok(()), "its item gone, it's let go all the same");
    let loud = HeardNote { velocity: 200, ..note };
    assert!(matches!(engine.audition(&gone(vec![loud])), Err(MidiAuditionError::BadNote { .. })));
}

#[test]
fn items_heard_alone_leave_the_rest_silent_and_the_project_as_it_is() {
    let engine = engine_with("fts:synth", None);
    // A second item, sounding where the first is silent (beat 2).
    let mut other = MidiItem::new();
    other.notes.insert(NoteId(1), Note::new(Q / 2, Q / 4, 72, 100));
    let item = other.item(ItemId(2), TrackId(1), 0.0, 2.0);
    engine.project.execute(ItemAction::AddItem { item }.into()).unwrap();
    let before = engine.project.state();
    let first = |engine: &crate::Engine| {
        play(engine);
        let heard = left(engine.render_wav(24_000).unwrap());
        engine.transport.execute(transport::TransportAction::Stop).unwrap();
        loudest(&heard[12_000..])
    };
    assert!(first(&engine) > 0.01, "both");
    let solo = |items: Vec<ItemId>| engine.audition(&MidiAuditionAction::SoloItems { items }).unwrap();
    solo(vec![ITEM]);
    engine.render_wav(96_000).unwrap();
    assert!(first(&engine) < 1e-4, "the other isn't heard");
    solo(vec![ItemId(9)]);
    assert!(first(&engine) > 0.01, "items of another song silence nothing here");
    solo(vec![]);
    assert!(first(&engine) > 0.01, "everything again");
    assert_eq!(engine.project.state(), before);
}
