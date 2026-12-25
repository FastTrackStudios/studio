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

/// Each bar of `text`, sung in voices 1 and 2, with its repeat signs, its
/// ending and whether it is a pickup.
fn read(text: &str) -> Vec<String> {
    let parsed = parse_chart(text).unwrap();
    let score = Score::from_text(text, &parsed);
    crate::edit::bars(&parsed)
        .iter()
        .enumerate()
        .map(|(n, bar)| {
            let sung = [0, 1].map(|voice| score.voice_bars(voice)[n].to_melody());
            let ending = bar.volta_start.as_ref().map(|volta| volta.label.clone()).unwrap_or_default();
            let signs = format!("{:?} {:?} x{}", bar.start_repeat, bar.end_repeat, bar.repeat_count);
            let pickup = if bar.pickup.is_some() { " pickup" } else { "" };
            format!("{} {} {signs} {ending}{pickup}", sung[0], sung[1])
        })
        .collect()
}

#[test]
fn a_repeat_s_bars_keep_every_voice_and_the_repeat_its_signs() {
    let sung = read(&format!(
        "{HEAD}vs 5\n\"Segno\" |: E | << A ; m{{ A:42 r2 }} ; m{{ r2 C:52 }} >> | [1] << m{{ E:41 }} ; m{{ A:31 }} >> :|x3 [2] << A ; m{{ A:41 }} >> | \"Out\" << B ; m{{ B:41 }} >>\n"
    ));
    assert_eq!(
        sung,
        [
            "m{ r1 } m{ r1 } Forward None x1 ",
            "m{ A:42 r2 } m{ r2 C:52 } None None x1 ",
            "m{ E:41 } m{ A:31 } None Backward x3 1.",
            "m{ A:41 } m{ r1 } None None x1 2.",
            "m{ B:41 } m{ r1 } None None x1 ",
        ]
    );
    // Blocks run together with a chord, no barline between, read as before.
    let sung = read(&format!("{HEAD}vs 3\n|: << A ; m{{ A:41 }} >> E << F ; m{{ F:41 }} >> :|\n"));
    assert_eq!(sung.len(), 3);
    assert!(sung[0].starts_with("m{ A:41 }") && sung[2].starts_with("m{ F:41 }"), "{sung:?}");
}

#[test]
fn a_repeat_closes_after_the_last_bar_of_a_block_or_after_a_barline() {
    let signs = |line: &str| -> Vec<bool> {
        let bars = read(&format!("{HEAD}vs 2\n{line}\n"));
        bars.iter().map(|bar| bar.contains("Backward x3")).collect()
    };
    assert_eq!(signs("|: << C ; m{ A:41 B:41 } >> :|x3"), [false, true]);
    assert_eq!(signs("|: C | << C ; m{ A:41 } ; m{ E:41 } >> | :|x3"), [false, true]);
}

#[test]
fn a_block_not_closed_yet_is_said_and_not_left_out() {
    let text = format!("{HEAD}vs 2\n\"In\" << C ; m{{ A:41 }} >> << D ; m{{ B:41 }}\n");
    assert!(parse_chart(&text).is_err());
}

#[test]
fn a_pickup_of_two_voices_is_still_a_pickup() {
    let sung = read(&format!(
        "{HEAD}vs 2\n<< !T1/4 pickup m{{ G:44 }} ; m{{ E:44 }} >>\nC | F // G //\n"
    ));
    assert_eq!(sung.len(), 3);
    assert!(
        sung[0].starts_with("m{ G:44 } m{ E:44 }") && sung[0].ends_with("pickup"),
        "{sung:?}"
    );
}

#[test]
fn notes_go_in_a_bar_that_two_chords_share() {
    let text = chart("D E | G");
    let parsed = parse_chart(&text).unwrap();
    let mut score = Score::from_text(&text, &parsed);
    let mut input = InputState {
        mode: Mode::NoteName,
        target: Target::Notes,
        ..InputState::default()
    };
    let out = input.apply(&mut score, Op::Letter('A'));
    let written = write_bars(&text, &parsed, &score, &out.changed).unwrap();
    assert_eq!(bars(&written), "<< D_2 E_2 ; m{ A:44 r4 r2 } >> | G");
}

#[test]
fn a_pushed_chord_leaves_the_one_before_a_bar_of_notes_its_length() {
    let lasts = |line: &str| {
        let parsed = parse_chart(&chart(line)).unwrap();
        crate::edit::bars(&parsed)[0].chords[0].duration
    };
    assert_eq!(lasts("C // m{ C:42 } | m{ D:41 } | 'G"), lasts("C // m{ C:42 } | m{ D:41 } | G"));
}

#[test]
fn a_bar_two_chords_share_is_editable_beside_a_block() {
    // (`Dm %` is two bars in one cell, so each bar's place is its own reading's.)
    let text = chart("C F | << G ; m{ D:51 } >> | Dm % | F").replace("vs 4", "vs 5");
    let score = Score::from_text(&text, &parse_chart(&text).unwrap());
    assert!(score.read_only.iter().all(Option::is_none), "{:?}", score.read_only);
}

#[test]
fn a_note_is_not_shortened_past_what_the_rest_after_it_can_be() {
    let text = chart("m{ C:432 r32 r16 r8 r4 r2 }");
    let parsed = parse_chart(&text).unwrap();
    let mut score = Score::from_text(&text, &parsed);
    let out = change(&mut score, &mut vec![pick(0, 0)], Change::ByDot(false));
    let why = out.refused.or_else(|| write_bars(&text, &parsed, &score, &out.changed).err());
    assert!(why.is_some_and(|why| why.contains("sixty-fourth")), "a bar left short");
}

#[test]
fn a_bar_written_short_of_its_time_is_edited_as_it_is() {
    assert!(note_up("m{ C:48t D:4 }", 0).contains("C#:48t"));
}
