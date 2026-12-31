//! At 120 bpm: a quarter note is half a second.

use effect_chains::{EffectsAction, Owner};
use item::{Item, ItemAction, ItemId};
use item_editing::{ArrangeError, ArrangeRequest, On};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER as Q};
use project::{ProjectAction, ProjectState};
use signal::{Block, BlockKind, ChainAction, MAIN};
use track::{Track, TrackId};

use super::print_effects;

const KEYS: TrackId = TrackId(1);
/// A sixteenth, in ticks.
const S: i64 = Q / 4;

fn midi(id: u64, position: f64, length: f64, notes: &[(i64, i64, u8)]) -> Item {
    let mut content = MidiItem::new();
    for (n, (start, length, key)) in notes.iter().enumerate() {
        content.notes.insert(NoteId(n as u64 + 1), Note::new(*start, *length, *key, 100));
    }
    content.item(ItemId(id), KEYS, position, length)
}

fn block(id: &str, kind: &str, params: &[(&str, f64)]) -> Block {
    let mut block = Block::new(id, BlockKind::Signal(kind.into()));
    block.params = params.iter().map(|(key, value)| ((*key).to_owned(), *value)).collect();
    block
}

fn song(items: impl IntoIterator<Item = Item>, blocks: impl IntoIterator<Item = Block>) -> ProjectState {
    let song = ProjectState::from_parts([Track::new(KEYS, "Keys")], items);
    blocks.into_iter().fold(song, |song, block| {
        let add = ChainAction::AddBlock {
            layer: MAIN.into(),
            block,
            at: None,
        };
        song.apply(&effects(add)).expect("a block added")
    })
}

fn effects(action: ChainAction) -> ProjectAction {
    EffectsAction {
        owner: Owner::Track(KEYS),
        action,
    }
    .into()
}

fn arp() -> Block {
    // Sixteenths, up.
    block("10", "arpeggiator", &[("rate", 9.0), ("gate", 1.0)])
}

fn on(items: &[u64]) -> On {
    On::items(items.iter().copied().map(ItemId).collect())
}

fn printed(song: &ProjectState, items: &[u64]) -> ProjectState {
    let outcome = print_effects(song, &on(items)).expect("printed");
    let items = outcome.items.into_iter().map(ProjectAction::Item);
    song.apply_all(&items.chain(outcome.carried).collect::<Vec<_>>()).expect("applies")
}

/// The item's notes in the order they start: (start, length, key).
fn notes(song: &ProjectState, id: u64) -> Vec<(i64, i64, u8)> {
    let content = MidiItem::of(song.items.get(ItemId(id)).expect("there")).expect("MIDI");
    let mut notes: Vec<_> = content.notes.values().map(|note| (note.start, note.length, note.pitch)).collect();
    notes.sort_unstable();
    notes
}

fn why(song: &ProjectState) -> String {
    match print_effects(song, &on(&[1])) {
        Err(ArrangeError::NothingToDo { why }) => why,
        other => panic!("refused, not {other:?}"),
    }
}

#[test]
fn a_held_chord_is_printed_as_its_arpeggio_and_the_effect_is_turned_off() {
    let song = song([midi(1, 0.0, 1.0, &[(0, Q, 60), (0, Q, 64), (0, Q, 67)])], [arp()]);
    let after = printed(&song, &[1]);
    assert_eq!(notes(&after, 1), [(0, S, 60), (S, S, 64), (2 * S, S, 67), (3 * S, S, 60)]);
    let (_, _, block) = after.effects.block(10).expect("still there");
    assert!(block.bypass, "it isn't heard twice");
    assert_eq!(after.items.get(ItemId(1)).map(|item| item.length), Some(1.0));
    assert!(why(&after).contains("no MIDI effect"), "printed again there is nothing to print");
}

#[test]
fn the_effects_run_in_order_and_one_that_is_off_is_left_out() {
    let chord = block("11", "note-chord", &[("voice_1", 4.0), ("voice_2", 7.0)]);
    let up = block("12", "note-transpose", &[("semitones", 12.0)]);
    let held = [midi(1, 0.0, 1.0, &[(0, Q, 48)])];
    let both = song(held.clone(), [up.clone(), chord.clone(), arp()]);
    assert_eq!(
        notes(&printed(&both, &[1]), 1).iter().map(|note| note.2).collect::<Vec<_>>(),
        [60, 64, 67, 60]
    );
    let off = Block { bypass: true, ..up };
    let without = song(held, [off, chord, arp()]);
    assert_eq!(
        notes(&printed(&without, &[1]), 1).iter().map(|note| note.2).collect::<Vec<_>>(),
        [48, 52, 55, 48]
    );
}

#[test]
fn a_note_no_effect_changed_stays_the_note_it_was() {
    let mut item = midi(1, 0.0, 2.0, &[(0, Q, 60), (Q, Q, 72)]);
    let mut content = MidiItem::of(&item).expect("MIDI");
    let muted = Note {
        muted: true,
        ..Note::new(0, Q, 30, 90)
    };
    content.notes.insert(NoteId(9), muted);
    item.data = content.write_into(&item.data);
    // Only what is above middle C passes.
    let song = song([item], [block("10", "note-filter", &[("low_key", 61.0)])]);
    let after = printed(&song, &[1]);
    let after = MidiItem::of(after.items.get(ItemId(1)).expect("there")).expect("MIDI");
    assert_eq!(after.notes.keys().copied().collect::<Vec<_>>(), [NoteId(2), NoteId(9)]);
    assert_eq!(after.notes[&NoteId(9)], muted, "a muted note isn't played, nor lost");
}

#[test]
fn a_looped_item_is_printed_as_often_as_it_is_heard() {
    let mut item = midi(1, 0.0, 2.0, &[(0, S, 60), (Q, S, 62)]);
    item.loop_source = true;
    let mut content = MidiItem::of(&item).expect("MIDI");
    content.length = 2 * Q;
    item.data = content.write_into(&item.data);
    let song = song([item], [block("10", "note-transpose", &[("semitones", 1.0)])]);
    let after = printed(&song, &[1]);
    assert_eq!(notes(&after, 1), [(0, S, 61), (Q, S, 63), (2 * Q, S, 61), (3 * Q, S, 63)]);
    assert!(!after.items.get(ItemId(1)).expect("there").loop_source);
}

#[test]
fn echoes_past_the_end_make_the_item_longer_and_go_to_the_item_begun_last() {
    let echo = block("10", "note-echo", &[("rate", 4.0), ("repeats", 2.0), ("fade", 0.0)]);
    let song = song([midi(1, 0.0, 0.5, &[(0, S, 60)]), midi(2, 1.0, 0.5, &[(0, S, 72)])], [echo]);
    // One item named: the effect is the track's, so both are printed.
    let after = printed(&song, &[1]);
    assert_eq!(notes(&after, 1), [(0, S, 60), (Q, S, 60)]);
    assert_eq!(notes(&after, 2), [(0, S, 60), (0, S, 72), (Q, S, 72), (2 * Q, S, 72)]);
    let ends = |id| after.items.get(ItemId(id)).map(Item::end).expect("there");
    assert!((ends(1) - 0.625).abs() < 1e-6 && (ends(2) - 2.125).abs() < 1e-6);
}

#[test]
fn a_change_of_tempo_is_printed_where_the_song_has_it() {
    let mut song = song([midi(1, 0.0, 4.0, &[(0, 2 * Q, 60)])], [arp()]);
    let half_speed = tempo_map::TempoAction::SetTempoAt { at: 0.3, bpm: 60.0 };
    song.tempo = song.tempo.apply(&half_speed).expect("a tempo change");
    let starts: Vec<i64> = notes(&printed(&song, &[1]), 1).iter().map(|note| note.0).collect();
    assert_eq!(starts, (0..8).map(|n| n * S).collect::<Vec<_>>());
}

#[test]
fn what_cannot_be_printed_says_why() {
    let plain = || midi(1, 0.0, 1.0, &[(0, Q, 60)]);
    assert!(why(&song([plain()], [])).contains("no MIDI effect"));
    assert!(why(&song([Item { reversed: true, ..plain() }], [arp()])).contains("backwards"));
    let beside = Item {
        locked: true,
        ..midi(2, 1.0, 1.0, &[(0, Q, 60)])
    };
    assert!(why(&song([plain(), beside], [arp()])).contains("locked"));
}

#[test]
fn it_is_one_edit_of_the_engine_like_any_other() {
    let song = song([midi(1, 0.0, 1.0, &[(0, Q, 60)])], [arp()]);
    let request = ArrangeRequest::PrintEffects { on: on(&[1]) };
    assert!(request.listens());
    assert_eq!(item_editing::plan(&song, &request), Err(ArrangeError::Listens));
    let engine = crate::EditingEngine::new(crate::tests::support::Memory::with([]));
    let outcome = engine.arrange(&song, &request).expect("printed");
    assert_eq!(outcome.carried.len(), 1);
    assert!(outcome.items.iter().all(|action| matches!(action, ItemAction::SetItemData { .. })));
}
