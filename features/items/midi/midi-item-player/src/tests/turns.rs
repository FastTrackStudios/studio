//! Whose turn it is among a drum's alternates: from the notes around a hit
//! alone, whatever is asked of the song.

use super::play::{Player, constant};
use crate::{Schedule, Span, schedule};
use item::{Item, ItemId, Song};
use midi::Turn;
use midi_item::{MidiItem, Note, NoteId};
use tempo_map::{TempoMap, TimeSignature};
use time::SampleRate;
use timebase::Timebases;
use track::TrackId;

/// A sixteenth note at 120: 6,000 frames.
const STEP: i64 = 240;
const DRUM: u8 = 38;

/// One hit: its id, where (in ticks), how hard.
type Hit = (u64, i64, u8);

fn item(id: u64, position: f64, length: f64, hits: &[Hit]) -> Item {
    let mut content = MidiItem::new();
    for (note, at, velocity) in hits {
        content.notes.insert(NoteId(*note), Note::new(*at, STEP / 2, DRUM, *velocity));
    }
    content.item(ItemId(id), TrackId(1), position, length)
}

fn of(items: &[Item]) -> Schedule {
    at(items, &constant(), 48_000)
}

fn at(items: &[Item], tempo: &TempoMap, rate: u32) -> Schedule {
    let timebases = Timebases::default();
    let items: Vec<&Item> = items.iter().collect();
    schedule(&items, &Song::new(tempo, &timebases), SampleRate::constant(rate))
}

fn notes(hits: &[Hit]) -> Vec<Span> {
    of(&[item(1, 0.0, 600.0, hits)]).notes
}

/// Sixteenths for minutes, some hard and most soft, never the same bar.
fn steady(count: u64) -> Vec<Hit> {
    (0..count)
        .map(|n| (n, n as i64 * STEP, if n * n % 7 < 2 { 120 } else { 50 }))
        .collect()
}

fn hard(velocity: u8) -> bool {
    velocity > 64
}

/// What each hit plays on a drum with `of` alternates for each strength.
fn alternates(notes: &[Span], of: usize) -> Vec<usize> {
    let play = |note: &Span| note.turn.alternate(of, |other| hard(other) == hard(note.velocity));
    notes.iter().map(play).collect()
}

/// The hits of `notes` that play what the last of their strength did, each
/// with that one.
fn repeats(notes: &[Span], of: usize) -> Vec<(usize, usize)> {
    let played = alternates(notes, of);
    let strength = |loud: bool| {
        let these: Vec<usize> = (0..notes.len()).filter(|&n| hard(notes[n].velocity) == loud).collect();
        let pairs: Vec<(usize, usize)> = these.windows(2).map(|pair| (pair[0], pair[1])).collect();
        pairs.into_iter().filter(|(last, this)| played[*last] == played[*this])
    };
    strength(true).chain(strength(false)).collect()
}

/// Where turns begin again, the first hit left out.
fn begins(notes: &[Span]) -> Vec<usize> {
    let goes_on = |n: usize| notes[n - 1].turn.next(notes[n - 1].velocity) == Some(notes[n].turn);
    (1..notes.len()).filter(|&n| !goes_on(n)).collect()
}

#[test]
fn no_alternate_is_played_twice_in_a_row() {
    let notes = notes(&steady(2_000));
    for of in 3..=8 {
        assert_eq!(repeats(&notes, of), [], "{of} alternates");
    }
    // Two can't always be told apart where turns begin again, and only there.
    let begins = begins(&notes);
    assert!(begins.len() < 2_000 / 12);
    for (last, this) in repeats(&notes, 2) {
        assert!(begins.iter().any(|n| (last + 1..=this).contains(n)), "hits {last} and {this}");
    }
}

/// The hits `edit` changed, taken away or put in at the song's beginning.
#[test]
fn an_edit_is_heard_nearby_only() {
    let hits = steady(2_000);
    let whole = notes(&hits);
    let edits: [(&str, fn(&mut Vec<Hit>)); 5] = [
        ("deleted", |hits| {
            hits.remove(40);
        }),
        ("moved", |hits| hits[40].1 += STEP / 3),
        ("a flam", |hits| hits.push((9_000, 40 * STEP - 30, 60))),
        ("struck harder", |hits| hits[40].2 = 127),
        ("one at the start", |hits| hits.push((9_001, 0, 90))),
    ];
    for (name, edit) in edits {
        let mut hits = hits.clone();
        edit(&mut hits);
        let edited = notes(&hits);
        let turn = |note: u64| edited.iter().find(|span| span.source.note == note).map(|span| span.turn);
        let changed = whole.iter().filter(|span| turn(span.source.note) != Some(span.turn));
        let last = changed.map(|span| span.source.note).max().unwrap_or(0);
        assert!(last < 200, "{name}: hit {last} plays another");
    }
}

/// A beat rippled in at the front: everything is later, and sounds the same.
#[test]
fn a_song_moved_along_keeps_its_turns() {
    let hits = steady(300);
    let later: Vec<Hit> = hits.iter().map(|(id, at, velocity)| (*id, at + 7 * STEP, *velocity)).collect();
    let turns = |hits: &[Hit]| -> Vec<Turn> { notes(hits).iter().map(|note| note.turn).collect() };
    assert_eq!(turns(&hits), turns(&later));
}

/// At 150 and a hair a sixteenth is a hair less than 100 ms: now a frame
/// more, now one less, and never another turn for it. Nor at another rate.
#[test]
fn a_frames_rounding_changes_no_turn() {
    let turns = |later: i64, tempo: f64, rate: u32| -> Vec<Turn> {
        let hits: Vec<Hit> = steady(300)
            .into_iter()
            .map(|(id, at, velocity)| (id, at + later * STEP, velocity))
            .collect();
        let tempo = TempoMap::constant(tempo, TimeSignature::COMMON);
        let notes = at(&[item(1, 0.0, 600.0, &hits)], &tempo, rate).notes;
        notes.iter().map(|note| note.turn).collect()
    };
    for tempo in [150.01, 150.002, 125.003, 93.7] {
        let here = turns(0, tempo, 48_000);
        assert_eq!(turns(7, tempo, 48_000), here, "{tempo}, later");
        assert_eq!(turns(0, tempo, 44_100), here, "{tempo}, at 44.1 kHz");
    }
}

/// A part played by hand: one pause of its hits is a frame's fraction from
/// counting as longer than the rest, and at 44.1 kHz it would.
#[test]
fn another_rate_changes_no_turn_of_a_part_played_by_hand() {
    let tempo = TempoMap::constant(131.0, TimeSignature::COMMON);
    let hits: Vec<Hit> = (0..80_u64)
        .map(|n| (n, n as i64 * 180 + if n > 21 { 23 } else { 0 }, 100))
        .collect();
    let turns = |rate: u32| -> Vec<Turn> {
        let notes = at(&[item(1, 0.0, 600.0, &hits)], &tempo, rate).notes;
        notes.iter().map(|note| note.turn).collect()
    };
    for rate in [44_100, 88_200, 96_000] {
        assert_eq!(turns(rate), turns(48_000), "at {rate}");
    }
}

#[test]
fn turns_begin_again_after_the_longest_pause() {
    // Fills of eight, a bar's pause between them, played by hand: a few
    // milliseconds early or late.
    let hits: Vec<Hit> = (0..80_u64)
        .map(|n| (n, (n + n / 8 * 16) as i64 * STEP + [0, 7, -5, 3][n as usize % 4], 100))
        .collect();
    let notes = notes(&hits);
    let begins = begins(&notes);
    assert!(!begins.is_empty());
    assert!(begins.iter().all(|n| n % 8 == 0), "{begins:?}");
}

/// One take, and the same cut in two: comped, or split for an edit.
#[test]
fn a_cut_changes_nothing() {
    let hits = steady(200);
    let whole = of(&[item(1, 0.0, 25.0, &hits)]);
    let mut late = item(2, 10.0, 15.0, &hits);
    late.offset = 10.0;
    let cut = of(&[item(1, 0.0, 10.0, &hits), late]);
    let turns = |schedule: &Schedule| -> Vec<(i64, Turn)> { schedule.notes.iter().map(|note| (note.start, note.turn)).collect() };
    assert_eq!(turns(&whole), turns(&cut));
}

/// Two hits at one moment, from two items: whichever is given first.
#[test]
fn hits_on_one_tick_have_an_order_of_their_own() {
    let (one, other) = (
        item(1, 0.0, 30.0, &[(1, 0, 100), (2, 960, 100)]),
        item(2, 0.0, 30.0, &[(5, 0, 90), (6, 960, 90)]),
    );
    let turns = |items: &[Item]| {
        let mut turns: Vec<_> = of(items).notes.iter().map(|note| (note.source, note.turn)).collect();
        turns.sort_by_key(|(source, _)| *source);
        turns
    };
    let both = turns(&[one.clone(), other.clone()]);
    assert_eq!(both, turns(&[other, one]));
    assert_ne!(both[0].1, both[2].1);
}

/// A bar repeated, as a loop or as copies: they aren't all the same bar.
#[test]
fn laps_differ_and_stay() {
    let mut looped = item(1, 0.0, 60.0, &steady(16));
    looped.loop_source = true;
    let notes = of(&[looped.clone()]).notes;
    assert!(notes.len() > 100);
    assert_eq!(repeats(&notes, 4), []);
    assert_eq!(of(&[looped]).notes, notes);
}

/// What the player sends, from the start and from the middle, where it
/// starts inside a note: every note-on has its schedule's turn.
#[test]
fn playing_from_anywhere_sends_the_same_turns() {
    let items = [item(1, 0.0, 30.0, &steady(100))];
    let whole = of(&items).notes;
    for from in [0_i64, 6_000 * 13 + 500, 6_000 * 50] {
        let mut player = Player::new(512);
        player.follow(&items, &constant());
        let sent = player.turns_from(from, 200);
        let expected = whole.iter().filter(|note| note.end > from).map(|note| Some(note.turn));
        let expected: Vec<_> = expected.take(sent.len()).collect();
        assert!(sent.len() > 10, "{} from {from}", sent.len());
        assert_eq!(sent, expected, "from {from}");
    }
}

/// However the pauses fall: played later and later, at random, or a song's
/// single hit.
#[test]
fn runs_are_neither_short_nor_long() {
    let slowing = |n: u64| n * n * 20;
    let steps = |n: u64| (0..n).map(|k| 100 + k * k * 31 % 977).sum::<u64>();
    for (name, at) in [("slowing", &slowing as &dyn Fn(u64) -> u64), ("uneven", &steps)] {
        let hits: Vec<Hit> = (0..200).map(|n| (n, at(n) as i64, 100)).collect();
        let notes = notes(&hits);
        let begins: Vec<usize> = [0].into_iter().chain(begins(&notes)).collect();
        let lengths: Vec<usize> = begins.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(begins.len() > 5, "{name}: {begins:?}");
        assert!(lengths.iter().all(|length| (12..=24).contains(length)), "{name}: {lengths:?}");
    }
    assert_eq!(notes(&[(1, 0, 100)]).len(), 1);
}
