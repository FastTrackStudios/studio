//! Selected notes changed, each through the whole way an edit takes: read
//! from a chart's text, changed, written back, and read again.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::edit::commit::write_bars;
use crate::edit::notes::{
    beside, between, change, common, copy, describe, in_bars, mend_after_bars, paste, repeat, settle, toggle, within,
};
use crate::edit::{Bar, Change, Pick, Pos, Score, TICKS_PER_WHOLE, Value};
use crate::text::chart::parse_chart;

/// A chart of `bars` in `key`, 4/4.
fn chart(key: &str, bars: &[&str]) -> String {
    format!("Test\n120bpm 4/4 #{key}\n\nvs {}\n| {} |\n", bars.len(), bars.join(" | "))
}

fn score(text: &str) -> Score {
    Score::from_text(text, &parse_chart(text).unwrap())
}

/// A 96th of a quarter.
const TICK: u32 = TICKS_PER_WHOLE / 384;

/// The note `tick` 96ths of a quarter into bar `bar`.
fn pick(bar: usize, tick: u32) -> Pick {
    Pick {
        bar,
        tick: tick * TICK,
        voice: 0,
        head: None,
    }
}

fn head(bar: usize, tick: u32, head: u8) -> Pick {
    Pick {
        head: Some(head),
        ..pick(bar, tick)
    }
}

fn shown(bar: &Bar) -> String {
    let melody = bar.to_melody();
    melody.trim_start_matches("m{ ").trim_end_matches(" }").to_owned()
}

/// `change` done to `picks` in `text`: the text after, and the picks.
fn done(text: &str, picks: &[Pick], what: Change) -> Result<(String, Vec<Pick>), String> {
    let mut score = score(text);
    let mut picks = picks.to_vec();
    let out = change(&mut score, &mut picks, what);
    if let Some(why) = out.refused {
        return Err(why);
    }
    let text = write_bars(text, &parse_chart(text).unwrap(), &score, &out.changed)?;
    Ok((text, picks))
}

/// The bars of voice 1 after `change` to `picks` in a chart of `bars`.
fn after(bars: &[&str], picks: &[Pick], what: Change) -> Vec<String> {
    let (text, _) = done(&chart("C", bars), picks, what).unwrap();
    score(&text).bars.iter().map(shown).collect()
}

const LINE: &str = "<< C ; m{ C:44 D:44 E:44 F:44 } >>";
const CHORDS: &str = "<< C ; m{ <C:4 E:4 G:4>4 r4 <D:4 F:4>2 } >>";

#[test]
fn one_note_moves_and_the_others_stay() {
    assert_eq!(after(&[LINE], &[pick(0, 96)], Change::Steps(2)), ["C:44 F:44 E:44 F:44"]);
    assert_eq!(after(&[LINE], &[pick(0, 96)], Change::Octave(false)), ["C:44 D:34 E:44 F:44"]);
    assert_eq!(
        after(&[LINE], &[pick(0, 0), pick(0, 288)], Change::Semitone(true)),
        ["C#:44 D:44 E:44 F#:44"]
    );
}

#[test]
fn a_step_is_spelled_as_the_key_has_it() {
    let (text, _) = done(&chart("D", &[LINE]), &[pick(0, 192)], Change::Steps(1)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "C:44 D:44 F#:44 F:44");
    let (text, _) = done(&chart("Eb", &["<< Eb ; m{ A:44 r4 r2 } >>"]), &[pick(0, 0)], Change::Semitone(true)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "Bb:44 r4 r2");
}

#[test]
fn one_notehead_of_a_chord_moves_past_another_and_is_still_picked() {
    let (text, picks) = done(&chart("C", &[CHORDS]), &[head(0, 0, 0)], Change::Steps(3)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "<E:4 F:4 G:4>4 r4 <D:4 F:4>2");
    assert_eq!(picks, [head(0, 0, 1)]);
    let (text, picks) = done(&text, &picks, Change::Accidental(1)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "<E:4 F#:4 G:4>4 r4 <D:4 F:4>2");
    assert_eq!(picks, [head(0, 0, 1)]);
}

#[test]
fn notes_of_a_chord_moved_onto_each_other_are_one() {
    let (text, picks) = done(&chart("C", &[CHORDS]), &[head(0, 192, 0)], Change::Steps(2)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "<C:4 E:4 G:4>4 r4 F:42");
    assert_eq!(picks, [pick(0, 192)]);
}

#[test]
fn a_note_of_a_chord_steps_over_the_ones_that_stay() {
    let bar = "<< C ; m{ <C:4 E:4 F:4>4 r4 r2 } >>";
    let (text, picks) = done(&chart("C", &[bar]), &[head(0, 0, 1)], Change::Semitone(true)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "<C:4 F:4 F#:4>4 r4 r2");
    assert_eq!(picks, [head(0, 0, 2)]);
    let (text, picks) = done(&text, &picks, Change::Semitone(false)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "<C:4 E:4 F:4>4 r4 r2");
    assert_eq!(picks, [head(0, 0, 1)]);
}

#[test]
fn ctrl_click_takes_one_note_out_of_a_chord_picked_whole() {
    let read = score(&chart("C", &[CHORDS]));
    let mut picks = vec![pick(0, 0), pick(0, 192)];
    toggle(&read, &mut picks, head(0, 0, 1));
    assert_eq!(picks, [head(0, 0, 0), head(0, 0, 2), pick(0, 192)]);
}

#[test]
fn a_chord_keeps_its_notes_marks_and_slur_when_its_length_changes() {
    let bar = "<< C ; m{ <C:4 E:4 G:4>4->( D:44) r2 } >>";
    assert_eq!(
        after(&[bar], &[head(0, 0, 1)], Change::Length(Value::Eighth)),
        ["<C:4 E:4 G:4>8->( r8 D:44) r2"]
    );
    assert_eq!(
        after(&[CHORDS], &[pick(0, 0)], Change::Length(Value::Half)),
        ["<C:4 E:4 G:4>2 <D:4 F:4>2"]
    );
}

#[test]
fn a_drum_note_s_marks_are_written_back_as_they_were() {
    let line = "C:44->-x-trem2 <C:4 E:4 G:4>8-x-ghost( D:48-ghost) E:416t-trem1 F:416t-trem3 G:416t-x r8 r4";
    assert_eq!(shown(&score(&chart("C", &[&format!("<< C ; m{{ {line} }} >>")])).bars[0]), line);
}

#[test]
fn grace_notes_are_written_back_as_they_were() {
    let line = "C:44-x-flam <C:4 E:4 G:4>8.-grace:B3( D:416-drag) E:44-grace:F#4.D4 r8 /8-flam";
    assert_eq!(shown(&score(&chart("C", &[&format!("<< C ; m{{ {line} }} >>")])).bars[0]), line);
}

#[test]
fn a_grace_note_goes_on_a_step_below_and_off() {
    let bar = |notes: &str| format!("<< C ; m{{ {notes} r2 }} >>");
    let two = [pick(0, 0), pick(0, 96)];
    let on = "C:44-x-grace:B3 G:44-grace:F#4 r2";
    assert_eq!(
        after_in("G", &bar("C:44-x G:44-flam"), &two, Change::Grace),
        on,
        "in the key, in a flam's place"
    );
    assert_eq!(
        after_in("G", &bar("C:44-x-grace:B3 G:44-grace:F#4"), &two, Change::Grace),
        "C:44-x G:44 r2"
    );
    let mixed = bar("C:44-grace:A3 G:44");
    assert_eq!(
        after_in("G", &mixed, &two, Change::Grace),
        "C:44-grace:A3 G:44-grace:F#4 r2",
        "one there stays"
    );
    let flam = crate::edit::music::MARKS.iter().position(|mark| *mark == "flam").unwrap();
    let flam = Change::Mark(u8::try_from(flam).unwrap());
    assert_eq!(
        after_in("G", &mixed, &two, flam),
        "C:44-flam G:44-flam r2",
        "a flam in a grace note's place"
    );
}

#[test]
fn a_note_s_grace_notes_move_and_are_copied_with_it() {
    let bar = "<< C ; m{ D:44-grace:C4.C#4 r4 r2 } >>";
    let one = [pick(0, 0)];
    assert_eq!(
        after_in("C", bar, &one, Change::Steps(1)),
        "E:44-grace:D4.D4 r4 r2",
        "a step, in the key"
    );
    assert_eq!(after_in("C", bar, &one, Change::Octave(true)), "D:54-grace:C5.C#5 r4 r2");
    let up = after_in("C", "<< C ; m{ D:44-grace:C4 r4 r2 } >>", &one, Change::Semitone(true));
    assert_eq!(up, "D#:44-grace:C#4 r4 r2");
    let mut score = score(&chart("C", &[bar]));
    let copied = copy(&score, &one).unwrap();
    let out = paste(&mut score, &mut one.to_vec(), 0, pick(0, 192).pos(), &copied);
    assert_eq!(out.refused, None);
    assert_eq!(shown(&score.bars[0]), "D:44-grace:C4.C#4 r4 D:44-grace:C4.C#4 r4");
}

/// The first bar after `change` to `picks` in a chart of `bar` in `key`.
fn after_in(key: &str, bar: &str, picks: &[Pick], what: Change) -> String {
    let (text, _) = done(&chart(key, &[bar]), picks, what).unwrap();
    shown(&score(&text).bars[0])
}

#[test]
fn x_turns_a_stem_from_how_it_is_drawn_and_back() {
    let bar = |notes: &str| format!("<< C ; m{{ {notes} r2 }} >>");
    for (from, to) in [("C:44 C:54", "C:44-down C:54-up"), ("C:44-down C:54-up", "C:44 C:54")] {
        assert_eq!(
            after_in("C", &bar(from), &[pick(0, 0), pick(0, 96)], Change::FlipStem),
            format!("{to} r2")
        );
    }
    assert!(
        done(&chart("C", &[&bar("C:44 r4")]), &[pick(0, 96)], Change::FlipStem).is_err(),
        "a rest has none"
    );
}

#[test]
fn x_turns_the_stems_under_one_beam_together() {
    let bar = |notes: &str| format!("<< C ; m{{ {notes} r2 }} >>");
    let flipped = |notes: &str, picks: &[Pick]| after_in("C", &bar(notes), picks, Change::FlipStem);
    let all: Vec<Pick> = (0..4).map(|n| pick(0, 48 * n)).collect();
    assert_eq!(
        flipped("C:48 D:48 E:48 F:48", &all),
        "C:48-down D:48 E:48 F:48 r2",
        "one mark for the beam"
    );
    assert_eq!(flipped("C:48-down D:48 E:48 F:48", &all[2..3]), "C:48 D:48 E:48 F:48 r2");
    // A C alone goes up, but the beam it is under goes down.
    assert_eq!(flipped("C:48 A:58 A:58 A:58", &all[..1]), "C:48-up A:58 A:58 A:58 r2");
    assert_eq!(
        flipped("C:48[ D:48] C:58[ D:58]", &all),
        "C:48-down[ D:48] C:58-up[ D:58] r2",
        "beams written by hand"
    );
}

#[test]
fn a_tremolo_takes_a_stroke_more_each_time_then_none() {
    let bar = |mark: &str| format!("<< C ; m{{ C:44-x{mark} D:44 r2 }} >>");
    for (from, to) in [("", "-trem1"), ("-trem1", "-trem2"), ("-trem2", "-trem3"), ("-trem3", "")] {
        assert_eq!(
            after(&[&bar(from)], &[pick(0, 0)], Change::Tremolo),
            [format!("C:44-x{to} D:44 r2")]
        );
    }
    assert_eq!(
        after(&[&bar("-trem2")], &[pick(0, 0), pick(0, 96)], Change::Tremolo),
        ["C:44-x-trem1 D:44-trem1 r2"],
        "two that differ begin together"
    );
}

#[test]
fn lengths_chosen_for_several_go_first_to_last() {
    let all = [pick(0, 0), pick(0, 96), pick(0, 192), pick(0, 288)];
    assert_eq!(
        after(&[LINE], &all, Change::Length(Value::Eighth)),
        ["C:48 r8 D:48 r8 E:48 r8 F:48 r8"]
    );
    let (text, picks) = done(&chart("C", &[LINE]), &all, Change::Length(Value::Half)).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "C:42 E:42");
    assert_eq!(picks, [pick(0, 0), pick(0, 192)]);
}

#[test]
fn a_note_made_longer_than_its_bar_is_tied_over_the_barline() {
    let two = [LINE, LINE];
    assert_eq!(
        after(&two, &[pick(0, 288)], Change::Length(Value::Half)),
        ["C:44 D:44 E:44 F:44~", "F:44 D:44 E:44 F:44"]
    );
    // Its two values move as one note.
    let (text, _) = done(&chart("C", &two), &[pick(0, 288)], Change::Length(Value::Half)).unwrap();
    let (text, _) = done(&text, &[pick(1, 0)], Change::Steps(1)).unwrap();
    let score = score(&text);
    assert_eq!(
        [shown(&score.bars[0]), shown(&score.bars[1])],
        ["C:44 D:44 E:44 G:44~", "G:44 D:44 E:44 F:44"]
    );
}

#[test]
fn a_dot_goes_on_all_then_off_all() {
    let bar = "<< C ; m{ C:44 r4 E:44 r4 } >>";
    let picks = [pick(0, 0), pick(0, 192)];
    let (text, picks) = done(&chart("C", &[bar]), &picks, Change::Dot).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "C:44. r8 E:44. r8");
    let (text, _) = done(&text, &picks, Change::Dot).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "C:44 r4 E:44 r4");
}

#[test]
fn accidentals_go_on_and_off() {
    for (alter, name) in [(2, "D##:44"), (1, "D#:44"), (-1, "Db:44"), (-2, "Dbb:44"), (0, "Dn:44")] {
        let (text, picks) = done(&chart("C", &[LINE]), &[pick(0, 96)], Change::Accidental(alter)).unwrap();
        assert_eq!(shown(&score(&text).bars[0]), format!("C:44 {name} E:44 F:44"));
        let (text, _) = done(&text, &picks, Change::Accidental(alter)).unwrap();
        assert_eq!(shown(&score(&text).bars[0]), "C:44 D:44 E:44 F:44", "{name} again takes it off");
    }
    let (text, picks) = done(&chart("C", &[LINE]), &[pick(0, 0)], Change::Accidental(1)).unwrap();
    let (text, _) = done(&text, &picks, Change::Respell).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "Db:44 D:44 E:44 F:44");
}

#[test]
fn deleted_notes_are_rests_and_a_chord_loses_only_the_note_picked() {
    assert_eq!(after(&[LINE], &[pick(0, 192), pick(0, 288)], Change::Delete), ["C:44 D:44 r2"]);
    assert_eq!(after(&[CHORDS], &[head(0, 0, 1)], Change::Delete), ["<C:4 G:4>4 r4 <D:4 F:4>2"]);
    assert_eq!(after(&[CHORDS], &[pick(0, 192)], Change::Delete), ["<C:4 E:4 G:4>4 r4 r2"]);
    let tied = "<< C ; m{ C:42~ C:42 } >>";
    assert_eq!(after(&[tied], &[pick(0, 192)], Change::Delete), ["C:42 r2"]);
}

#[test]
fn ties_join_notes_of_one_pitch() {
    let same = "<< C ; m{ C:42 C:44 D:44 } >>";
    let (text, _) = done(&chart("C", &[same]), &[pick(0, 0)], Change::Tie).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "C:42~ C:44 D:44");
    let (text, _) = done(&text, &[pick(0, 0)], Change::Tie).unwrap();
    assert_eq!(shown(&score(&text).bars[0]), "C:42 C:44 D:44");
    assert!(done(&text, &[pick(0, 192)], Change::Tie).is_err());
}

#[test]
fn a_triplet_keeps_to_its_group() {
    let bar = "<< C ; m{ C:48t D:48t E:48t r4 r2 } >>";
    assert_eq!(after(&[bar], &[pick(0, 32)], Change::Steps(1)), ["C:48t E:48t E:48t r4 r2"]);
    assert_eq!(after(&[bar], &[pick(0, 0)], Change::Length(Value::Quarter)), ["C:44t E:48t r4 r2"]);
    assert_eq!(
        after(&[bar], &[pick(0, 64)], Change::Length(Value::Quarter)),
        ["C:48t D:48t E:48t~ E:48 r8 r2"],
        "past its end, tied on in plain values"
    );
}

#[test]
fn every_melody_of_a_bar_is_its_line() {
    let bar = "C_2 m{ C:44 D:44 } G_2 m{ E:44 F:44 }";
    let read = score(&chart("C", &[bar]));
    assert_eq!(shown(&read.bars[0]), "C:44 D:44 E:44 F:44");
    assert_eq!(after(&[bar], &[pick(0, 192)], Change::Steps(1)), ["C:44 D:44 F:44 F:44"]);
}

#[test]
fn a_change_that_cannot_be_done_changes_nothing() {
    let text = chart("C", &[LINE]);
    let mut read = score(&text);
    let was = read.clone();
    let mut picks = vec![pick(0, 0), pick(0, 96)];
    let out = change(&mut read, &mut picks, Change::Steps(-60));
    assert!(out.refused.is_some() && out.changed.is_empty());
    assert_eq!(read, was);
    assert_eq!(picks.len(), 2);
}

#[test]
fn selections_are_ranges_bars_and_single_things() {
    let read = score(&chart("C", &[LINE, CHORDS]));
    assert_eq!(between(&read, pick(1, 96), pick(0, 288)), [pick(0, 288), pick(1, 0), pick(1, 96)]);
    assert_eq!(in_bars(&read, 1, 1), [pick(1, 0), pick(1, 96), pick(1, 192)]);
    assert_eq!(beside(&read, pick(0, 288), true), Some(pick(1, 0)));
    assert_eq!(beside(&read, pick(1, 0), false), Some(pick(0, 288)));
    assert_eq!(beside(&read, pick(0, 0), false), None);
    assert_eq!(within(&read, pick(1, 0), true), Some(head(1, 0, 2)));
    assert_eq!(within(&read, head(1, 0, 2), false), Some(head(1, 0, 1)));
    let mut picks = vec![pick(0, 0)];
    toggle(&read, &mut picks, head(1, 0, 1));
    // A single note's only head is the note.
    toggle(&read, &mut picks, head(0, 96, 0));
    assert_eq!(picks, [pick(0, 0), pick(0, 96), head(1, 0, 1)]);
    toggle(&read, &mut picks, pick(0, 0));
    assert_eq!(picks, [pick(0, 96), head(1, 0, 1)]);
    picks.extend([pick(1, 0), pick(9, 0), pick(0, 5)]);
    settle(&read, &mut picks);
    assert_eq!(picks, [pick(0, 96), pick(1, 0)]);
    assert_eq!(
        describe(&read, &[head(1, 0, 1)]).unwrap(),
        "Note E4 of a chord · quarter · voice 1 · bar 2, beat 1"
    );
    assert_eq!(describe(&read, &in_bars(&read, 0, 1)).unwrap(), "6 notes and 1 rest · bars 1–2");
    assert_eq!(head(1, 0, 1).pos(), Pos { bar: 1, tick: 0 });
}

#[test]
fn what_the_selection_has_in_common_is_told() {
    let text = chart("D", &["<< D ; m{ F#:44. F:48 r2 } >>", "<< D ; m{ G#:44 A:44~ A:42 } >>"]);
    let score = score(&text);
    let of = |picks: &[Pick]| common(&score, picks);
    assert_eq!(of(&[]), None);
    let first = of(&[pick(0, 0)]).unwrap();
    assert_eq!(
        (first.value, first.dotted, first.accidental),
        (Some(Value::Quarter), true, None),
        "the key's own sharp is no accidental"
    );
    let two = of(&[pick(0, 0), pick(0, 144)]).unwrap();
    assert_eq!((two.value, two.dotted), (None, false), "a quarter and an eighth");
    assert_eq!(of(&[pick(0, 144)]).unwrap().accidental, Some(0), "F natural in D");
    assert_eq!(of(&[pick(1, 0)]).unwrap().accidental, Some(1));
    assert!(of(&[pick(1, 96)]).unwrap().tied);
    let rest = of(&[pick(0, 192)]).unwrap();
    assert!(rest.rests && !rest.tied && rest.marks == 0);
}

#[test]
fn rests_left_are_grouped_by_the_meter() {
    // `bar` in `meter`, the note at `tick` made a rest or an eighth.
    let after = |meter: &str, bar: &str, tick: u32, what: Change| {
        let text = format!("Test\n120bpm {meter} #C\n\nvs 1\n| << C ; m{{ {bar} }} >> |\n");
        let (text, _) = done(&text, &[pick(0, tick)], what).unwrap();
        shown(&score(&text).bars[0])
    };
    assert_eq!(after("6/8", "C:44. D:44.", 144, Change::Delete), "C:44. r4.");
    assert_eq!(after("6/8", "C:42.", 0, Change::Length(Value::Eighth)), "C:48 r4 r4.");
    assert_eq!(after("6/8", "C:42.", 0, Change::Delete), "r2.");
    assert_eq!(after("3/4", "C:42.", 0, Change::Length(Value::Quarter)), "C:44 r2");
    assert_eq!(after("3/4", "C:42.", 0, Change::Length(Value::Eighth)), "C:48 r8 r2");
    assert_eq!(after("4/4", "C:44 D:42.", 96, Change::Delete), "C:44 r4 r2");
    assert_eq!(after("5/4", "C:44 D:41", 96, Change::Delete), "C:44 r2 r2");
}

/// `picks` of `bars` pasted at `at`: the bars after, and what is selected.
fn pasted(bars: &[&str], picks: &[Pick], at: Pos) -> (Vec<String>, Vec<Pick>) {
    let text = chart("C", bars);
    let mut score = score(&text);
    let phrase = copy(&score, picks).unwrap();
    let mut picks = picks.to_vec();
    let out = paste(&mut score, &mut picks, 0, at, &phrase);
    assert_eq!(out.refused, None);
    let text = write_bars(&text, &parse_chart(&text).unwrap(), &score, &out.changed).unwrap();
    (self::score(&text).bars.iter().map(shown).collect(), picks)
}

const EMPTY: &str = "<< G ; m{ r1 } >>";

#[test]
fn notes_are_pasted_where_they_are_put_and_selected_there() {
    let (bars, picks) = pasted(&[LINE, EMPTY], &[pick(0, 0), pick(0, 96)], Pos { bar: 1, tick: 96 * TICK });
    assert_eq!(bars[1], "r4 C:44 D:44 r4");
    assert_eq!(picks, [pick(1, 96), pick(1, 192)]);
    // What was not selected between them is silent.
    let (bars, picks) = pasted(&[LINE, EMPTY], &[pick(0, 0), pick(0, 192)], Pos { bar: 1, tick: 0 });
    assert_eq!(bars[1], "C:44 r4 E:44 r4");
    assert_eq!(picks, [pick(1, 0), pick(1, 96), pick(1, 192)], "the rest between them too");
}

#[test]
fn a_phrase_keeps_its_ties_marks_and_accidentals_over_a_barline() {
    let from = "<< C ; m{ C#:44->~ C#:42 F:44-. } >>";
    let (bars, _) = pasted(
        &[from, EMPTY, EMPTY],
        &[pick(0, 0), pick(0, 96), pick(0, 288)],
        Pos { bar: 1, tick: 192 * TICK },
    );
    assert_eq!(bars[1], "r2 C#:44~-> C#:44~");
    assert_eq!(bars[2], "C#:44 F:44-. r2");
}

#[test]
fn one_note_of_a_chord_is_copied_alone() {
    let (bars, _) = pasted(&[CHORDS, EMPTY], &[head(0, 0, 1)], Pos { bar: 1, tick: 0 });
    assert_eq!(bars[1], "E:44 r4 r2");
}

#[test]
fn a_triplet_is_copied_whole_or_not_at_all() {
    let text = chart("C", &["<< C ; m{ C:48t D:48t E:48t r4 r2 } >>", EMPTY]);
    let score = score(&text);
    assert!(copy(&score, &[pick(0, 0)]).is_err());
    assert!(copy(&score, &[pick(0, 0), pick(0, 32), pick(0, 64)]).is_ok());
}

#[test]
fn nothing_is_pasted_inside_a_tuplet_but_at_its_start() {
    let mut read = score(&chart("C", &["<< C ; m{ C:48t D:48t E:48t F:44 r2 } >>"]));
    let was = read.clone();
    let mut picks = vec![pick(0, 96)];
    let phrase = copy(&read, &picks).unwrap();
    let out = paste(&mut read, &mut picks, 0, pick(0, 32).pos(), &phrase);
    assert_eq!(out.refused.as_deref(), Some("That place is inside a tuplet"));
    assert_eq!(read, was);
    assert_eq!(paste(&mut read, &mut picks, 0, Pos::default(), &phrase).refused, None);
    assert_eq!(shown(&read.bars[0]), "F:44 F:44 r2");
}

#[test]
fn a_phrase_ending_in_rest_repeats_at_its_own_length() {
    let mut read = score(&chart("C", &["<< C ; m{ C:48 r8 D:44 r2 } >>", EMPTY]));
    let mut picks = vec![pick(0, 0), pick(0, 48)];
    for at in [96, 192, 288] {
        assert_eq!(repeat(&mut read, &mut picks).refused, None);
        assert_eq!(picks, [pick(0, at), pick(0, at + 48)]);
    }
    assert_eq!(shown(&read.bars[0]), "C:48 r8 C:48 r8 C:48 r8 C:48 r8");
    // Off the beat, where the meter groups its last rest with the next.
    let mut read = score(&chart("C", &["<< C ; m{ C:44 r4 r2 } >>"]));
    let phrase = copy(&read, &[pick(0, 0), pick(0, 96)]).unwrap();
    assert_eq!(paste(&mut read, &mut picks, 0, pick(0, 96).pos(), &phrase).refused, None);
    assert_eq!(shown(&read.bars[0]), "C:44 C:44 r4 r4");
    assert_eq!(picks, [pick(0, 96), pick(0, 192)]);
}

#[test]
fn repeated_notes_go_on_after_themselves() {
    let mut score = score(&chart("C", &["<< C ; m{ C:44 D:44 r2 } >>"]));
    let mut picks = vec![pick(0, 0), pick(0, 96)];
    assert_eq!(repeat(&mut score, &mut picks).refused, None);
    assert_eq!(shown(&score.bars[0]), "C:44 D:44 C:44 D:44");
    assert_eq!(picks, [pick(0, 192), pick(0, 288)]);
    assert!(repeat(&mut score, &mut picks).short, "the bar after it is to be added");
}

#[test]
fn a_slur_goes_on_and_off_and_never_keeps_one_end() {
    let on = after(&[LINE], &[pick(0, 0), pick(0, 192)], Change::Slur);
    assert_eq!(on, ["C:44( D:44 E:44) F:44"]);
    let slurred = "<< C ; m{ C:44( D:44 E:44) F:44 } >>";
    assert_eq!(
        after(&[slurred], &[pick(0, 0), pick(0, 96), pick(0, 192)], Change::Slur),
        ["C:44 D:44 E:44 F:44"]
    );
    assert_eq!(
        after(&[LINE], &[pick(0, 96)], Change::Slur),
        ["C:44 D:44( E:44) F:44"],
        "one note, to the next"
    );
    assert_eq!(
        after(&[slurred], &[pick(0, 192)], Change::Delete),
        ["C:44 D:44 r4 F:44"],
        "its other end goes with it"
    );
    assert_eq!(after(&[slurred], &[pick(0, 96)], Change::Delete), ["C:44( r4 E:44) F:44"]);
}

#[test]
fn a_slur_goes_inside_another_and_neither_takes_the_other_s_ends() {
    let slurred = "<< C ; m{ C:44( D:44 E:44 F:44) } >>";
    let nested = "C:44( D:44( E:44) F:44)";
    assert_eq!(after(&[slurred], &[pick(0, 96), pick(0, 192)], Change::Slur), [nested]);
    let nested = format!("<< C ; m{{ {nested} }} >>");
    assert_eq!(
        after(&[&nested], &[pick(0, 96), pick(0, 192)], Change::Slur),
        ["C:44( D:44 E:44 F:44)"]
    );
    assert_eq!(
        after(&[&nested], &[pick(0, 0), pick(0, 288)], Change::Slur),
        ["C:44 D:44( E:44) F:44"]
    );
    assert_eq!(after(&[&nested], &[pick(0, 192)], Change::Delete), ["C:44( D:44 r4 F:44)"]);
    assert_eq!(after(&[&nested], &[pick(0, 96)], Change::Delete), ["C:44( r4 E:44 F:44)"]);
    assert_eq!(after(&[&nested], &[pick(0, 288)], Change::Delete), ["C:44 D:44( E:44) r4"]);
}

#[test]
fn slurs_the_text_cannot_write_are_refused() {
    let refused = |bar: &str, from: u32, to: u32| done(&chart("C", &[bar]), &[pick(0, from), pick(0, to)], Change::Slur).unwrap_err();
    let slurred = "<< C ; m{ C:44( D:44 E:44) F:44 } >>";
    assert!(refused(slurred, 96, 288).contains("cross"));
    assert!(refused(slurred, 0, 96).contains("start on one note"));
    assert!(refused(slurred, 96, 192).contains("end on one note"));
    // One may start where another ends.
    assert_eq!(
        after(&[slurred], &[pick(0, 192), pick(0, 288)], Change::Slur),
        ["C:44( D:44 E:44)( F:44)"]
    );
}

#[test]
fn a_phrase_pasted_under_a_slur_leaves_it_whole() {
    let slur = "<< C ; m{ C:44( D:44 E:44 F:44) } >>";
    let phrase = "<< C ; m{ G:44( A:44) r2 } >>";
    let (bars, _) = pasted(&[slur, phrase], &[pick(1, 0), pick(1, 96)], pick(0, 96).pos());
    assert_eq!(bars[0], "C:44( G:44( A:44) F:44)");
    // One end of a slur is not copied without the other.
    let (bars, _) = pasted(&[slur, phrase], &[pick(1, 96)], pick(0, 96).pos());
    assert_eq!(bars[0], "C:44( A:44 E:44 F:44)");
}

#[test]
fn the_first_half_of_a_tie_is_copied_without_it() {
    let tied = "<< C ; m{ C:44~ C:44 r2 } >>";
    let (bars, _) = pasted(&[tied, "<< C ; m{ r4 C:44 r2 } >>"], &[pick(0, 0)], pick(1, 0).pos());
    assert_eq!(bars, ["C:44~ C:44 r2", "C:44 C:44 r2"]);
}

#[test]
fn one_tied_note_is_slurred_to_the_note_after_its_tie() {
    let tied = "<< C ; m{ C:44~ C:44~ C:44 D:44 } >>";
    assert_eq!(after(&[tied], &[pick(0, 0)], Change::Slur), ["C:44~( C:44~ C:44 D:44)"]);
}

#[test]
fn bars_moved_leave_no_loose_tie_or_slur() {
    let mended = |bars: &[&str]| -> Vec<String> {
        let text = mend_after_bars(&chart("C", bars)).unwrap();
        score(&text).bars.iter().map(shown).collect()
    };
    let bars = mended(&[
        "<< C ; m{ C:42 D:42~( } >>",
        "<< C ; m{ E:44( F:44) G:44) A:44( } >>",
        "<< C ; m{ B:41) } >>",
    ]);
    assert_eq!(bars, ["C:42 D:42(", "E:44( F:44) G:44) A:44(", "B:41)"]);
    let bars = mended(&["<< C ; m{ C:42 D:42( } >>", "<< C ; m{ E:44 F:42.~ } >>", "G"]);
    assert_eq!(bars[..2], ["C:42 D:42", "E:44 F:42."]);
    // Voice 2's too.
    let two = chart("C", &["<< C ; m{ C:41 } ; m{ C:32 D:32~ } >>", "G"]);
    let text = mend_after_bars(&two).unwrap();
    assert_eq!(shown(&score(&text).voice_bars(1)[0]), "C:32 D:32");
    let whole = chart("C", &["<< C ; m{ (C:42 D:42~ } >>", "<< C ; m{ D:41) } >>"]);
    assert_eq!(mend_after_bars(&whole).unwrap(), whole, "nothing loose: the text as it was");
}

#[test]
fn a_beam_by_hand_goes_on_and_off_and_moves_with_its_notes() {
    let eighths = "<< C ; m{ C:48 D:48 E:48 F:48 G:42 } >>";
    let four = [pick(0, 0), pick(0, 48), pick(0, 96), pick(0, 144)];
    let joined = after(&[eighths], &four, Change::Beam);
    assert_eq!(joined, ["C:48[ D:48 E:48 F:48] G:42"]);
    let written = format!("<< C ; m{{ {} }} >>", joined[0]);
    assert_eq!(after(&[&written], &four, Change::Beam), ["C:48 D:48 E:48 F:48 G:42"], "off again");
    assert_eq!(
        after(&[&written], &[pick(0, 48)], Change::Beam),
        ["C:48 D:48[] E:48 F:48 G:42"],
        "one by itself, in place of the four"
    );
    assert_eq!(after(&[&written], &four, Change::Steps(1)), ["D:48[ E:48 F:48 G:48] G:42"]);
    assert!(
        done(&chart("C", &[LINE]), &[pick(0, 0)], Change::Beam).is_err(),
        "a quarter has no beam"
    );
}

#[test]
fn a_note_is_divided_into_a_tuplet_of_any_size() {
    assert_eq!(after(&[LINE], &[pick(0, 96)], Change::Tuplet(3)), ["C:44 D:48t r8t r8t E:44 F:44"]);
    assert_eq!(
        after(&[LINE], &[pick(0, 0)], Change::Tuplet(5)),
        ["C:416t5 r16t5 r16t5 r16t5 r16t5 D:44 E:44 F:44"]
    );
    assert_eq!(
        after(&[LINE], &[pick(0, 0)], Change::Tuplet(7)),
        ["C:416t7 r16t7 r16t7 r16t7 r16t7 r16t7 r16t7 D:44 E:44 F:44"]
    );
    // Two notes at once, a chord whole, a tie to the next let go of.
    assert_eq!(
        after(&[LINE], &[pick(0, 0), pick(0, 288)], Change::Tuplet(3)),
        ["C:48t r8t r8t D:44 E:44 F:48t r8t r8t"]
    );
    assert_eq!(
        after(&[CHORDS], &[pick(0, 0)], Change::Tuplet(3)),
        ["<C:4 E:4 G:4>8t r8t r8t r4 <D:4 F:4>2"]
    );
    assert_eq!(
        after(&["<< C ; m{ C:44~ C:44 r2 } >>"], &[pick(0, 0)], Change::Tuplet(3)),
        ["C:48t r8t r8t C:44 r2"]
    );
    assert!(
        done(&chart("C", &[LINE]), &[pick(0, 0)], Change::Tuplet(4)).is_err(),
        "four in a quarter are sixteenths"
    );
}

#[test]
fn a_tuplet_keeps_its_time_and_is_deleted_as_one() {
    let five = "<< C ; m{ C:416t5 D:416t5 E:416t5 F:416t5 G:416t5 r4 r2 } >>";
    let at = |n: u32| Pick {
        tick: n * TICKS_PER_WHOLE / 20,
        ..pick(0, 0)
    };
    // A note of it: a rest there, the others stay; made longer, over the next.
    assert_eq!(
        after(&[five], &[at(1)], Change::Delete),
        ["C:416t5 r16t5 E:416t5 F:416t5 G:416t5 r4 r2"]
    );
    assert_eq!(
        after(&[five], &[at(1)], Change::Length(Value::Eighth)),
        ["C:416t5 D:48t5 F:416t5 G:416t5 r4 r2"]
    );
    assert_eq!(
        after(&[five], &[at(4)], Change::Length(Value::Eighth)),
        ["C:416t5 D:416t5 E:416t5 F:416t5 G:416t5~ G:416 r16 r8 r2"],
        "past its end"
    );
    // All of it, or a rest of one with nothing left in it: plain rest.
    assert_eq!(after(&[five], &[at(0), at(1), at(2), at(3), at(4)], Change::Delete), ["r1"]);
    assert_eq!(
        after(&["<< C ; m{ r8t r8t r8t C:44 r2 } >>"], &[pick(0, 32)], Change::Delete),
        ["r4 C:44 r2"]
    );
}

#[test]
fn a_selection_knows_the_beats_it_runs_over() {
    let read = score(&chart("C", &[LINE, "<< C ; m{ C:48 D:48 E:42. } >>"]));
    let over = |picks: &[Pick]| common(&read, picks).unwrap().over;
    assert_eq!(over(&[pick(0, 96)]), [(1, 2), (1, 2)]);
    assert_eq!(over(&[pick(0, 192), pick(0, 288), pick(1, 0), pick(1, 48)]), [(1, 3), (2, 1)]);
    assert_eq!(over(&[pick(1, 96)]), [(2, 2), (2, 4)], "to the end of a long one");
}
