//! Duration mode as a person plays it: each key written into the chart's
//! text and read again before the next.

use super::super::commit::written_bars;
use super::super::music::Value::{Eighth, Half, Quarter, Sixteenth, Whole};
use super::*;

/// A chart being written, and each text it had. With no notes yet it is in
/// the bass clef, so its staff's middle is D3.
struct Page {
    texts: Vec<String>,
    states: Vec<InputState>,
}

impl Page {
    /// `bars` empty bars in `key`, in duration mode for `kind`.
    fn new(key: &str, bars: usize, kind: Kind) -> Page {
        let empty = vec!["r1"; bars].join(" | ");
        let mut page = Page {
            texts: vec![format!("Song\n120bpm 4/4 #{key}\n\nvs {bars}\n| {empty} |\n")],
            states: vec![InputState::default()],
        };
        page.press(Op::ByDegree(kind));
        page
    }

    fn text(&self) -> &str {
        self.texts.last().expect("a text")
    }

    fn state(&self) -> &InputState {
        self.states.last().expect("a state")
    }

    fn chart(&self) -> std::sync::Arc<Chart> {
        crate::text::chart::read_document(self.text()).expect("what's written reads")
    }

    fn score(&self) -> Score {
        Score::from_text(self.text(), &self.chart())
    }

    fn press(&mut self, op: Op) -> Outcome {
        let (chart, mut score) = (self.chart(), self.score());
        let mut state = self.state().clone();
        let out = state.apply(&mut score, op);
        let text = if out.changed.is_empty() {
            self.text().to_owned()
        } else {
            written_bars(self.text(), &chart, &score, &out.changed).expect("it is written").0
        };
        self.texts.push(text);
        self.states.push(state);
        out
    }

    /// The chord in hand typed over with `symbol`.
    fn retype(&mut self, symbol: &str) {
        let (chart, mut score) = (self.chart(), self.score());
        let mut state = self.state().clone();
        let out = state.set_chord(&mut score, symbol);
        assert_eq!(out.refused, None);
        self.texts
            .push(written_bars(self.text(), &chart, &score, &out.changed).expect("it is written").0);
        self.states.push(state);
    }

    /// Each pressed, and none refused.
    fn play(&mut self, ops: &[Op]) -> &mut Page {
        for op in ops {
            let out = self.press(*op);
            assert_eq!(out.refused, None, "{op:?}: {}", self.text());
        }
        self
    }

    /// The bar's melody: each note with its length in 32nds.
    fn melody(&self, bar: usize) -> String {
        let score = self.score();
        let said = score.bars[bar].events.iter().map(|event| {
            let length = event.duration.ticks() / (TICKS_PER_WHOLE / 32);
            let tie = if event.tie { "~" } else { "" };
            match event.kind {
                EventKind::Note(p) => format!("{}:{length}{tie}", p.name()),
                EventKind::Rest => format!("r:{length}"),
                EventKind::Slash => format!("/:{length}{tie}"),
            }
        });
        said.collect::<Vec<_>>().join(" ")
    }

    /// The bar's chords, each with its length in quarters.
    fn chords(&self, bar: usize) -> String {
        let folded = self.score().chords[bar].folded();
        let said = folded.iter().map(|(slot, ticks)| {
            let beats = f64::from(*ticks) / f64::from(TICKS_PER_WHOLE / 4);
            match slot {
                Slot::Chord(symbol) => format!("{symbol}:{beats}"),
                _ => format!("-:{beats}"),
            }
        });
        said.collect::<Vec<_>>().join(" ")
    }
}

const fn degree(degree: u8) -> Op {
    Op::Degree { degree, octave: 0 }
}

fn names(page: &Page, bars: usize) -> Vec<String> {
    let score = page.score();
    let notes = (0..bars).flat_map(|bar| score.bars[bar].events.clone());
    notes.filter_map(|event| event.pitch()).map(|p| p.name()).collect()
}

#[test]
fn one_three_five_seven_one_climbs_and_two_an_octave_down_lands_below() {
    let mut page = Page::new("C", 2, Kind::Notes);
    page.play(&[1, 3, 5, 7, 1].map(degree));
    assert_eq!(names(&page, 2), ["C3", "E3", "G3", "B3", "C4"]);
    let mut by_flick = Page::new("C", 2, Kind::Notes);
    by_flick.play(&[1, 3, 5, 7, 1].map(degree));
    page.play(&[degree(2), Op::Octave(false)]);
    assert_eq!(names(&page, 2).last().unwrap(), "D3");
    by_flick.play(&[Op::Degree { degree: 2, octave: -1 }]);
    assert_eq!(page.melody(1), by_flick.melody(1), "one gesture, the same note");
    // The next is close to where it ended.
    page.play(&[degree(3)]);
    assert_eq!(names(&page, 2).last().unwrap(), "E3");
}

#[test]
fn a_half_and_two_quarters_fill_the_bar() {
    let mut page = Page::new("C", 2, Kind::Notes);
    page.play(&[Op::Duration(Half), degree(1), Op::Duration(Quarter), degree(2), degree(3)]);
    assert_eq!(page.melody(0), "C3:16 D3:8 E3:8");
    assert_eq!(page.state().cursor, Pos { bar: 1, tick: 0 });
}

#[test]
fn the_closest_is_counted_in_staff_steps_and_a_fourth_never_ties() {
    let c = Scale::default();
    let near = |letter: char, octave: i8| Pitch::new(letter, 0, octave);
    assert_eq!(c.closest(4, near('C', 4)).name(), "F4", "three up");
    assert_eq!(c.closest(5, near('C', 4)).name(), "G3", "three down");
    // The accidental on the note before says nothing.
    assert_eq!(c.closest(4, Pitch::new('C', -1, 4)).name(), "F4");
    assert_eq!(c.closest(1, near('C', 4)).name(), "C4");
}

#[test]
fn a_minor_key_and_d_major_have_their_own_seven() {
    let mut minor = Page::new("Cm", 1, Kind::Notes);
    minor.play(&[Op::Duration(Eighth)]).play(&[1, 2, 3, 4, 5, 6, 7, 1].map(degree));
    assert_eq!(names(&minor, 1), ["C3", "D3", "E♭3", "F3", "G3", "A♭3", "B♭3", "C4"]);
    let mut d = Page::new("D", 1, Kind::Notes);
    d.play(&[Op::Duration(Eighth)]).play(&[1, 2, 3, 4, 5, 6, 7].map(degree));
    assert_eq!(names(&d, 1), ["D3", "E3", "F♯3", "G3", "A3", "B3", "C♯4"]);
    let mut chords = Page::new("Am", 2, Kind::Chords);
    chords.play(&[1, 2, 3, 4, 5, 6, 7].map(degree));
    assert_eq!(chords.chords(0), "Am:1 Bdim:1 C:1 Dm:1");
    assert_eq!(chords.chords(1), "Em:1 F:1 G:1 -:1");
}

#[test]
fn after_a_key_change_the_seven_are_the_new_key_s() {
    let mut page = Page::new("C", 2, Kind::Notes);
    let text = page.text().replacen("| r1 |\n", "| #D r1 |\n", 1);
    page.texts.push(text);
    page.states.push(page.state().clone());
    assert_eq!(page.score().scale_at(1).note(1).letter, 'D', "{}", page.text());
    page.play(&[Op::Duration(Whole), degree(3), degree(3)]);
    assert_eq!(names(&page, 2), ["E3", "F♯3"]);
    page.play(&[Op::ByDegree(Kind::Chords), Op::MoveTo(Pos { bar: 0, tick: 0 }), degree(2)]);
    assert_eq!(page.chords(0), "Dm:4", "{}", page.text());
    assert_eq!(page.state().cursor, Pos { bar: 1, tick: 0 });
    page.play(&[degree(2)]);
    assert_eq!((page.chords(0), page.chords(1)), ("Dm:4".into(), "Em:4".into()), "{}", page.text());
}

#[test]
fn a_length_that_does_not_fit_is_tied_over_the_barline() {
    let mut page = Page::new("C", 3, Kind::Notes);
    page.play(&[Op::Duration(Half), Op::Dot, degree(1), Op::Duration(Half), degree(2)]);
    assert_eq!(page.melody(0), "C3:24 D3:8~");
    assert!(page.melody(1).starts_with("D3:8 "), "{}", page.melody(1));
    // Twice as long: all of it, and the next note after it.
    page.play(&[Op::Double, Op::Duration(Quarter), degree(3)]);
    assert_eq!(page.melody(1), "D3:24 E3:8");
    let mut chords = Page::new("C", 3, Kind::Chords);
    chords.play(&[Op::Duration(Half), Op::Dot, degree(1), Op::Duration(Half), degree(2)]);
    assert_eq!(chords.chords(0), "C:3 Dm:1");
    assert_eq!(chords.chords(1), "Dm:1 -:3");
    assert!(chords.text().contains('~'), "{}", chords.text());
    chords.play(&[Op::Double]);
    assert_eq!(chords.chords(1), "Dm:3 -:1");
    chords.play(&[Op::Halve, Op::Halve]);
    assert_eq!(
        (chords.chords(0), chords.state().cursor),
        ("C:3 Dm:1".into(), Pos { bar: 1, tick: 0 })
    );
}

#[test]
fn the_last_bar_full_says_where_the_next_one_begins() {
    let mut page = Page::new("C", 1, Kind::Notes);
    page.play(&[Op::Duration(Whole), degree(1)]);
    let line = page.state().status(&page.score());
    assert!(line.contains("2.1.00"), "{line}");
    assert!(line.contains("1–7 enter"), "{line}");
    page.play(&[Op::ByDegree(Kind::Rhythms)]);
    let line = page.state().status(&page.score());
    assert!(line.contains("a length enters"), "its degrees do nothing: {line}");
}

#[test]
fn a_chord_tied_over_the_bar_line_changes_and_goes_whole() {
    let mut page = Page::new("C", 3, Kind::Chords);
    page.play(&[
        Op::Duration(Half),
        Op::Dot,
        degree(1),
        Op::Duration(Half),
        degree(7),
        Op::Semitone(false),
    ]);
    assert_eq!(
        (page.chords(0), page.chords(1)),
        ("C:3 Bbdim:1".into(), "Bbdim:1 -:3".into()),
        "{}",
        page.text()
    );
    assert!(page.text().contains('~'), "still one chord: {}", page.text());
    page.retype("Bbmaj7");
    assert_eq!((page.chords(0), page.chords(1)), ("C:3 Bbmaj7:1".into(), "Bbmaj7:1 -:3".into()));
    assert!(page.text().contains('~'), "still one chord: {}", page.text());
    page.play(&[Op::Delete]);
    assert_eq!(
        (page.chords(0), page.chords(1)),
        ("C:3 -:1".into(), "-:4".into()),
        "{}",
        page.text()
    );
    assert!(!page.text().contains('~'), "{}", page.text());
}

#[test]
fn a_tied_chord_after_rests_and_beside_notes_keeps_its_tie_as_its_kind_changes() {
    let mut page = Page::new("C", 3, Kind::Notes);
    page.play(&[Op::Duration(Quarter), degree(1), degree(3), degree(5)]);
    page.play(&[Op::ByDegree(Kind::Chords), Op::Duration(Half), degree(5)]);
    assert_eq!((page.chords(0), page.chords(1)), ("-:3 G:1".into(), "G:1 -:3".into()));
    assert!(page.text().contains('~'), "{}", page.text());
    page.retype("G7");
    assert_eq!((page.chords(0), page.chords(1)), ("-:3 G7:1".into(), "G7:1 -:3".into()));
    assert!(page.text().contains('~'), "{}", page.text());
    page.play(&[Op::Semitone(true)]);
    assert_eq!((page.chords(0), page.chords(1)), ("-:3 G#7:1".into(), "G#7:1 -:3".into()));
    assert!(page.text().contains('~'), "{}", page.text());
}

#[test]
fn the_shaping_keys_change_the_note_in_hand_and_the_next_is_close_to_it() {
    let mut page = Page::new("C", 2, Kind::Notes);
    page.play(&[degree(1), Op::Diatonic(true), Op::Semitone(true)]);
    assert_eq!(names(&page, 1), ["D♯3"]);
    page.play(&[Op::Semitone(false), Op::Octave(false), degree(3)]);
    assert_eq!(names(&page, 1), ["D2", "E2"]);
    page.play(&[Op::Semitone(false)]);
    assert_eq!(names(&page, 1), ["D2", "E♭2"]);
    // Its length too; the length chosen stays.
    page.play(&[Op::Double, degree(5)]);
    assert_eq!(page.melody(0), "D2:8 E♭2:16 G2:8");
    page.play(&[Op::Halve, degree(1)]);
    assert_eq!(page.melody(0), "D2:8 E♭2:16 G2:4 C3:4~", "the length chosen, tied on");
    // With nothing in hand, the next one's length.
    let mut empty = Page::new("C", 1, Kind::Notes);
    empty.play(&[Op::Double, degree(1)]);
    assert_eq!(empty.melody(0), "C3:16 r:16");
}

#[test]
fn a_chord_s_root_moves_and_the_key_s_own_stay_its_own() {
    let mut page = Page::new("C", 2, Kind::Chords);
    page.play(&[degree(7), Op::Semitone(false)]);
    assert_eq!(page.chords(0), "Bbdim:1 -:3", "a sign keeps the kind");
    page.play(&[Op::Semitone(true)]);
    assert_eq!(page.chords(0), "Bdim:1 -:3");
    page.play(&[Op::Diatonic(false), Op::Diatonic(false)]);
    assert_eq!(page.chords(0), "G:1 -:3");
    page.play(&[Op::Semitone(true), Op::Semitone(false)]);
    assert_eq!(page.chords(0), "G:1 -:3");
    assert_eq!(
        page.press(Op::Octave(true)).refused.as_deref(),
        Some("A chord symbol has no octave")
    );
    // A chord taken back, the cursor on its place; then the one before it.
    page.play(&[degree(4), Op::Delete]);
    assert_eq!((page.chords(0), page.state().cursor.tick), ("G:1 -:3".into(), TICKS_PER_WHOLE / 4));
    page.play(&[Op::Delete]);
    assert_eq!((page.chords(0), page.state().cursor.tick), ("-:4".into(), 0));
}

#[test]
fn a_chart_in_numbers_has_its_chords_in_numbers() {
    let mut page = Page::new("D", 2, Kind::Chords);
    let text = page.text().replacen("r1 |\n", "4 |\n", 1);
    page.texts.push(text);
    page.states.push(page.state().clone());
    page.play(&[Op::Duration(Half), degree(6), degree(7), Op::Semitone(false)]);
    assert_eq!(page.chords(0), "6m:2 b7dim:2", "{}", page.text());
    page.play(&[Op::Semitone(true)]);
    assert_eq!(page.chords(0), "6m:2 7dim:2");
}

#[test]
fn for_rhythms_a_length_is_written_and_shaped() {
    let mut page = Page::new("C", 2, Kind::Rhythms);
    page.play(&[
        Op::Duration(Quarter),
        Op::Dot,
        Op::Duration(Eighth),
        Op::Rest,
        Op::Duration(Quarter),
    ]);
    assert_eq!(page.melody(0), "/:12 /:4 r:4 /:8 r:4");
    page.play(&[Op::Halve, Op::Duration(Half)]);
    assert_eq!(page.melody(0), "/:12 /:4 r:4 /:4 /:8~", "{}", page.text());
    assert!(page.melody(1).starts_with("/:8 "), "{}", page.melody(1));
    assert!(page.press(degree(1)).refused.is_some());
    assert!(page.press(Op::Semitone(true)).refused.is_some());
}

#[test]
fn each_switch_keeps_the_place_and_the_length() {
    let mut page = Page::new("C", 2, Kind::Notes);
    page.play(&[Op::Duration(Half), degree(1)]);
    let at = page.state().cursor;
    for kind in [Kind::Chords, Kind::Rhythms, Kind::Notes] {
        page.play(&[Op::ByDegree(kind)]);
        let state = page.state();
        assert_eq!(
            (state.cursor, state.duration, state.by_degree),
            (at, Duration::new(Half), Some(kind))
        );
        assert_eq!(state.target, kind.target());
    }
    // Y is the switch between the first two, and the mode keys leave it.
    page.play(&[Op::Target(Target::Chords)]);
    assert_eq!(page.state().by_degree, Some(Kind::Chords));
    page.play(&[Op::Escape]);
    assert_eq!((page.state().by_degree, page.state().mode), (None, Mode::Normal));
}

#[test]
fn the_keys_say_the_scale_in_order_in_each_of_the_names() {
    let on = |letter: char, steps: [i8; 7]| Scale::on(Pitch::new(letter, 0, 4), steps);
    let d = on('D', NATURAL);
    let said = |scale: &Scale, kind, names| (1..=7).map(|n| scale.says(n, kind, names)).collect::<Vec<_>>().join(" ");
    assert_eq!(said(&d, Kind::Notes, Names::Letters), "D E F♯ G A B C♯");
    assert_eq!(said(&d, Kind::Chords, Names::Letters), "D Em F♯m G A Bm C♯°");
    assert_eq!(said(&d, Kind::Notes, Names::Numbers), "1 2 3 4 5 6 7");
    assert_eq!(said(&d, Kind::Chords, Names::Roman), "I ii iii IV V vi vii°");
    let a_minor = on('A', [0, 2, 3, 5, 7, 8, 10]);
    assert_eq!(said(&a_minor, Kind::Chords, Names::Roman), "i ii° III iv v VI VII");
    let f_sharp = Scale::on(Pitch::new('F', 1, 4), NATURAL);
    assert_eq!(said(&f_sharp, Kind::Notes, Names::Letters), "F♯ G♯ A♯ B C♯ D♯ E♯");
}

#[test]
fn a_sixteenth_is_the_shortest_that_halves_to_a_32nd() {
    let mut page = Page::new("C", 1, Kind::Notes);
    page.play(&[Op::Duration(Sixteenth), degree(1), Op::Halve]);
    assert!(page.melody(0).starts_with("C3:1 "), "{}", page.melody(0));
}

#[test]
fn a_position_counts_no_pickup_and_goes_by_the_bars_own_meter() {
    let at = |text: &str, bar, tick| {
        let chart = crate::text::chart::parse_chart(text).expect("reads");
        Score::from_chart(&chart).written_at(Pos { bar, tick })
    };
    let (sixteenth, eighth) = (TICKS_PER_WHOLE / 16, TICKS_PER_WHOLE / 8);
    let pickup = "S\n120bpm 4/4\n\nVS 2\n!T1/4 pickup G_4\nC\nF\n";
    assert_eq!(at(pickup, 0, 0), "0.1.00");
    assert_eq!(at(pickup, 1, 0), "1.1.00");
    assert_eq!(at(pickup, 2, 4 * sixteenth + sixteenth), "2.2.25");
    let seven = "S\n120bpm 7/8\n\nVS 2\nC\nF\n";
    assert_eq!(at(seven, 1, 6 * eighth), "2.7.00");
    assert_eq!(at(seven, 1, 6 * eighth + sixteenth), "2.7.50");
}

#[test]
fn a_degree_is_entered_with_a_shape_and_a_sign() {
    let shaped = |degree, quality, sign| Op::Shape { degree, quality, sign };
    let mut page = Page::new("C", 3, Kind::Chords);
    page.play(&[
        Op::Duration(Whole),
        shaped(5, Some("7"), 0),
        shaped(7, None, -1),
        shaped(2, Some("m7"), 0),
    ]);
    assert_eq!([0, 1, 2].map(|bar| page.chords(bar)), ["G7:4", "Bbdim:4", "Dm7:4"]);
    assert!(page.press(shaped(8, None, 0)).changed.is_empty(), "there is no eighth");
}
