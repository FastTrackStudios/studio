//! An edit keeps what else its bar says: the marks on a chord, the cues in
//! it, the notes beside the one changed.

use crate::edit::commit::write_bars;
use crate::edit::notes::{Pick, change, copy, paste};
use crate::edit::{Change, InputState, Mode, Op, Pos, Score, TICKS_PER_WHOLE, Target};
use crate::text::chart::parse_chart;

const QUARTER: u32 = TICKS_PER_WHOLE / 4;
const HEAD: &str = "Test\n120bpm 4/4 #C\n\n";

fn chart(bars: &str) -> String {
    format!("{HEAD}vs {}\n{bars}\n", bars.split('|').count())
}

fn bars(text: &str) -> String {
    text.lines().skip(4).collect::<Vec<_>>().join("\n")
}

/// `text` after the chord at `tick` of bar 1 went up a semitone, or why not.
fn chord_up(line: &str, tick: u32) -> Result<String, String> {
    let text = chart(line);
    let parsed = parse_chart(&text).unwrap();
    let mut score = Score::from_text(&text, &parsed);
    let mut input = InputState {
        mode: Mode::Normal,
        target: Target::Chords,
        ..InputState::default()
    };
    input.apply(&mut score, Op::MoveTo(Pos { bar: 0, tick }));
    let out = input.apply(&mut score, Op::Semitone(true));
    match out.refused {
        Some(why) => Err(why),
        None => write_bars(&text, &parsed, &score, &out.changed).map(|text| bars(&text)),
    }
}

/// `line` after its first voice's note at `tick` went up a semitone.
fn note_up(line: &str, tick: u32) -> String {
    let text = chart(line);
    let parsed = parse_chart(&text).unwrap();
    let mut score = Score::from_text(&text, &parsed);
    let mut picks = vec![pick(tick, 0)];
    let out = change(&mut score, &mut picks, Change::Semitone(true));
    assert_eq!(out.refused, None);
    bars(&write_bars(&text, &parsed, &score, &out.changed).unwrap())
}

fn pick(tick: u32, voice: u8) -> Pick {
    Pick {
        bar: 0,
        tick,
        voice,
        head: None,
    }
}

#[test]
fn another_chord_in_its_place_keeps_what_is_written_on_it() {
    assert_eq!(chord_up("D_2 \\fermata G_2", 0).unwrap(), "D#_2 \\fermata G_2");
    assert_eq!(chord_up("!STOP D_2 G_2", 0).unwrap(), "!STOP D#_2 G_2");
}

#[test]
fn cues_and_tempos_inside_a_bar_stay_on_their_beat() {
    for tick in [0, 2 * QUARTER] {
        let after = chord_up("A // \"All in\" B //", tick).unwrap();
        let chords = if tick == 0 { ["A#", "B"] } else { ["A", "C"] };
        assert_eq!(after, format!("{} // \"All in\" {} //", chords[0], chords[1]));
    }
    assert_eq!(chord_up("A_2 ->90bpm B_2", 2 * QUARTER).unwrap(), "A_2 ->90bpm C_2");
}

#[test]
fn a_chord_under_a_cue_written_before_its_block_is_changed() {
    let after = chord_up("\"Build\" << C ; m{ E:41 } >>", 0).unwrap();
    assert!(
        after.contains("\"Build\"") && after.contains("C#") && after.contains("m{ E:41 }"),
        "{after}"
    );
}

#[test]
fn a_bass_goes_up_with_its_chord_and_a_degree_is_no_note() {
    assert_eq!(chord_up("C/E | F", 0).unwrap(), "C#/F | F");
    assert_eq!(chord_up("C6/9 | F", 0).unwrap(), "C#6/9 | F");
    assert!(chord_up("b7 | 1", 0).is_err(), "a flat seven isn't a B");
}

#[test]
fn the_notes_beside_the_one_changed_stay_as_written() {
    assert_eq!(note_up("<< C ; m{ C:44 s4 /4~ /4 } >>", 0), "<< C ; m{ C#:44 s4 /4~ /4 } >>");
    assert_eq!(
        note_up("<< C ; m{ 3:4_4 D:44 E:42 } >>", QUARTER),
        "<< C ; m{ 3:4_4 D#:44 E:42 } >>"
    );
}

#[test]
fn two_voices_copied_stay_as_far_apart() {
    let text = chart("<< C ; m{ C:44 D:44 E:42 } ; m{ A:32 B:32 } >> | << C ; m{ r1 } ; m{ r1 } >>");
    let parsed = parse_chart(&text).unwrap();
    let mut score = Score::from_text(&text, &parsed);
    let phrase = copy(&score, &[pick(QUARTER, 0), pick(2 * QUARTER, 1)]).unwrap();
    let out = paste(&mut score, &mut Vec::new(), 0, Pos { bar: 1, tick: 0 }, &phrase);
    assert_eq!(out.refused, None);
    let after = write_bars(&text, &parsed, &score, &out.changed).unwrap();
    assert!(after.contains("m{ D:44 r4 r4 r4 } ; m{ r4 B:32 r4 }"), "{after}");
}
