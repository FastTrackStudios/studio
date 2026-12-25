//! Bars taken out and put in, as the text they leave (made-up charts).

use chart::{ChartAction, ChartRefusal};
use tempo_map::{TempoMap, TimeSignature};

use crate::{edit_text, page_of};

const HEAD: &str = "Paper Kites - Studio\n#G 100bpm 4/4\n\n";

fn tempo() -> TempoMap {
    TempoMap::constant(
        100.0,
        TimeSignature {
            numerator: 4,
            denominator: 4,
        },
    )
}

fn done(body: &str, action: &ChartAction) -> Result<String, ChartRefusal> {
    let text = edit_text(&format!("{HEAD}{body}"), action)?;
    assert!(page_of(&text, &tempo(), "Paper Kites").is_ok(), "{text}");
    Ok(text.replacen(HEAD, "", 1))
}

/// `body` without bars `from` to `to`.
fn without(body: &str, from: u32, to: u32) -> String {
    done(body, &ChartAction::RemoveBars { from, to }).unwrap_or_else(|why| panic!("{from} to {to} of {body}: {why}"))
}

/// `body` with `bars` put in before bar `before`.
fn with(body: &str, before: u32, bars: &str) -> String {
    done(body, &ChartAction::InsertBars { before, bars: bars.into() })
        .unwrap_or_else(|why| panic!("{bars} before {before} of {body}: {why}"))
}

fn why_not(body: &str, action: &ChartAction) -> String {
    done(body, action).expect_err("refused").to_string()
}

#[test]
fn bars_go_with_their_lines_or_their_part_of_one() {
    let lines = "VS 5\nG\nC\nEm\nD\nAm\n";
    assert_eq!(without(lines, 2, 3), "VS 3\nG\nD\nAm\n");
    assert_eq!(without(lines, 4, 5), "VS 3\nG\nC\nEm\n");
    let shared = "VS 4\n| G | C | Em | D |\n";
    assert_eq!(without(shared, 1, 1), "VS 3\n| C | Em | D |\n");
    assert_eq!(without(shared, 2, 3), "VS 2\n| G | D |\n");
    assert_eq!(without(shared, 4, 4), "VS 3\n| G | C | Em |\n");
    assert_eq!(without("VS 4\nG | C\nEm | D\n", 2, 3), "VS 2\nG\nD\n");
    // A line told apart by its bars alone.
    let spaced = without("VS 4\nG C Em D\n", 2, 2);
    assert_eq!(spaced, "VS 3\nG\nEm D\n");
    // One bar out of a shared line, as Ctrl+Delete does.
    assert_eq!(
        done(shared, &ChartAction::RemoveBar { bar: 2 }).as_deref(),
        Ok("VS 3\n| G | Em | D |\n")
    );
}

#[test]
fn bars_across_sections_take_a_section_with_them_when_none_of_it_is_left() {
    let song = "VS 2\nG\nC\n\nBR 2\nEm\nD\n\n; the big one\nCH 2\nAm\nD\n";
    assert_eq!(without(song, 3, 4), "VS 2\nG\nC\n\n; the big one\nCH 2\nAm\nD\n");
    assert_eq!(without(song, 2, 5), "VS 1\nG\n\n; the big one\nCH 1\nD\n");
    assert_eq!(without(song, 1, 2), "BR 2\nEm\nD\n\n; the big one\nCH 2\nAm\nD\n");
    assert!(why_not(song, &ChartAction::RemoveBars { from: 1, to: 6 }).contains("at least one bar"));
    assert_eq!(
        done("VS 1\nG\n\nCH 1\nC\n", &ChartAction::RemoveBar { bar: 1 }),
        Err(ChartRefusal::OnlyBar { bar: 1 })
    );
}

#[test]
fn what_is_written_over_a_bar_goes_with_it_and_what_is_over_the_next_stays() {
    let marked = "VS 4\ndyn mf\n@drums \"Fill\"\nG\n\"Easy\" C\ndyn f\nEm\nD\n";
    assert_eq!(without(marked, 1, 2), "VS 2\ndyn f\nEm\nD\n");
    assert_eq!(without(marked, 3, 3), "VS 3\ndyn mf\n@drums \"Fill\"\nG\n\"Easy\" C\nD\n");
    assert_eq!(without("VS 3\ndyn p\nG | C\nEm\n", 1, 1), "VS 2\nC\nEm\n");
    assert_eq!(
        with(marked, 3, "Am | Bm"),
        "VS 6\ndyn mf\n@drums \"Fill\"\nG\n\"Easy\" C\nAm\nBm\ndyn f\nEm\nD\n"
    );
}

#[test]
fn a_key_a_meter_or_a_tempo_begun_in_bars_taken_out_begins_after_them() {
    let changes = "VS 5\nG\n#A A\nT3/4 E\n->80 D\nE\n";
    assert_eq!(without(changes, 2, 4), "VS 2\nG\n->80 #A T3/4 E\n");
    assert_eq!(
        without("VS 2\nG\nC\n\nBR 2 #A\nA\nE\n\nCH 2\nD\nA\n", 3, 4),
        "VS 2\nG\nC\n\nCH 2 #A\nD\nA\n"
    );
    // Bars put in with their own meter leave the next one its own.
    let waltz = with("VS 2\nG\nC\n", 2, "T3/4 D | Em");
    let page = page_of(&format!("{HEAD}{waltz}"), &tempo(), "").expect("reads");
    assert_eq!(page.bars().map(|bar| bar.meter.0).collect::<Vec<_>>(), [4, 3, 3, 4], "{waltz}");
}

#[test]
fn swing_begun_in_bars_taken_out_begins_after_them() {
    let swings = "VS 4\nG\n^\"Swing\" A\nE\n^\"Straight\" D\n";
    assert_eq!(without(swings, 2, 2), "VS 3\nG\n^\"Swing\" E\n^\"Straight\" D\n");
    assert_eq!(without(swings, 2, 3), "VS 2\nG\n^\"Straight\" D\n");
    // A bar put in with its own leaves the next one as it was.
    assert_eq!(with("VS 2\nG\nC\n", 2, "^\"Swing\" D"), "VS 3\nG\n^\"Swing\" D\n^\"Straight\" C\n");
}

#[test]
fn words_go_with_their_bars_and_the_others_move() {
    let sung = "VS 4\nG\nC\nEm\nD\n[lyrics lrc]\n@1 Paper @2 kites\n@3 over @4 town\n";
    assert_eq!(without(sung, 2, 3), "VS 2\nG\nD\n[lyrics lrc]\n@1 Paper\n@2 town\n");
    assert_eq!(
        with(sung, 1, "Am | Am"),
        "VS 6\nAm\nAm\nG\nC\nEm\nD\n[lyrics lrc]\n@3 Paper @4 kites\n@5 over @6 town\n"
    );
}

#[test]
fn a_repeat_closes_up_round_the_bars_left_in_it() {
    let round = "VS 5\nG |: C | Em | D :|x3 Am\n";
    assert_eq!(without(round, 4, 4), "VS 4\nG |: C | Em :|x3 Am\n");
    assert_eq!(without(round, 2, 2), "VS 4\nG |: Em | D :|x3 Am\n");
    assert_eq!(without(round, 2, 4), "VS 2\nG | Am\n");
    assert_eq!(without(round, 5, 5), "VS 4\nG |: C | Em | D :|x3\n");
    assert_eq!(with(round, 2, "F"), "VS 6\nG | F |: C | Em | D :|x3 Am\n");
    assert_eq!(with(round, 4, "F"), "VS 6\nG |: C | Em | F | D :|x3 Am\n");
    assert_eq!(with(round, 5, "F"), "VS 6\nG |: C | Em | D :|x3 F | Am\n");
}

#[test]
fn an_ending_goes_on_from_its_next_bar_and_never_loses_the_one_before_it() {
    let endings = "VS 6\n|: G\nC\n[1] Em\nD :|\n[2] Am\nD\n";
    assert_eq!(without(endings, 3, 3), "VS 5\n|: G\nC\n[1] D :|\n[2] Am\nD\n");
    assert_eq!(without(endings, 4, 4), "VS 5\n|: G\nC\n[1] Em :|\n[2] Am\nD\n");
    assert!(why_not(endings, &ChartAction::RemoveBars { from: 3, to: 4 }).contains("ending 2"));
    assert_eq!(without(endings, 3, 5), "VS 3\n|: G\nC :|\nD\n");
    let said = "VS 5\n|: G\n[1:3] Em\nC\nD :|\n[2] Am\n";
    assert_eq!(without(said, 3, 3), "VS 4\n|: G\n[1:2] Em\nD :|\n[2] Am\n");
    // An ending copied with its bar is a plain bar where it goes.
    assert_eq!(with("VS 2\nG\nC\n", 2, "[1] Em"), "VS 3\nG\nEm\nC\n");
}

#[test]
fn a_hairpin_stays_over_its_bars() {
    let swell = "VS 5\nhairpin < 1..+3:2\nG\nC\nEm\nD\nAm\n";
    assert_eq!(without(swell, 2, 3), "VS 3\nhairpin < 1..+1:2\nG\nD\nAm\n");
    assert_eq!(without(swell, 3, 5), "VS 2\nhairpin < 1..+1\nG\nC\n");
    assert_eq!(with(swell, 3, "F"), "VS 6\nhairpin < 1..+4:2\nG\nC\nF\nEm\nD\nAm\n");
    assert_eq!(with(swell, 1, "F"), "VS 6\nF\nhairpin < 1..+3:2\nG\nC\nEm\nD\nAm\n");
}

#[test]
fn a_sign_for_the_bar_before_is_written_out_when_that_goes() {
    assert_eq!(without("VS 4\nG\nC\n%\nD\n", 2, 2), "VS 3\nG\nC\nD\n");
    assert_eq!(without("VS 4\nG\nC\n%\n%\n", 3, 3), "VS 3\nG\nC\n%\n");
    assert_eq!(with("VS 3\nG\n%\nD\n", 2, "C"), "VS 4\nG\nC\nG\nD\n");
}

#[test]
fn a_dot_for_the_chord_before_is_that_chord_when_it_goes_or_moves_off() {
    assert_eq!(with("VS 3\nG . D\n", 2, "C"), "VS 4\nG\nC\nG D\n");
    assert_eq!(without("VS 4\nG . . D\n", 1, 1), "VS 3\nG . D\n");
}

#[test]
fn a_long_rest_is_as_long_as_the_bars_left_of_it() {
    let rests = "VS 8\nG\nR1*6\nC\n";
    assert_eq!(without(rests, 3, 4), "VS 6\nG\nR1*4\nC\n");
    assert_eq!(without(rests, 6, 8), "VS 5\nG\nR1*4\n");
    assert_eq!(without(rests, 1, 2), "VS 6\nR1*5\nC\n");
    assert_eq!(with(rests, 4, "D"), "VS 9\nG\nR1*2\nD\nR1*4\nC\n");
    assert_eq!(with("VS 2\nG\nC\n", 2, "R1*3 | D"), "VS 6\nG\nR1*3\nD\nC\n");
}

#[test]
fn a_line_played_again_is_written_out_when_one_of_its_bars_changes() {
    let twice = "VS 5\nG | C x2\nD\n";
    assert_eq!(without(twice, 2, 3), "VS 3\nG\nC\nD\n");
    assert_eq!(without(twice, 1, 4), "VS 1\nD\n");
    assert_eq!(without(twice, 5, 5), "VS 4\nG | C x2\n");
    assert_eq!(with(twice, 5, "Em"), "VS 6\nG | C x2\nEm\nD\n");
    assert_eq!(with(twice, 2, "Em"), "VS 6\nG | Em | C\nG | C\nD\n");
    assert_eq!(
        with("VS 4\n\"Tracks\" G C x2\n", 4, "D"),
        "VS 5\n\"Tracks\" G C\n\"Tracks\" G\nD\nC\n"
    );
}

#[test]
fn a_section_that_plays_a_changed_one_again_gets_its_bars_and_keeps_its_music() {
    let recalled = "VS 2\nG\nC\n[lyrics lrc]\n@1 Oh\n\nCH 2\nD\nEm\n\nVS 2\n";
    assert_eq!(without(recalled, 1, 1), "VS 1\nC\n\nCH 2\nD\nEm\n\nVS 2\nG\nC\n");
    // The one that is a name alone: only it changes.
    assert_eq!(
        with(recalled, 6, "Am"),
        "VS 2\nG\nC\n[lyrics lrc]\n@1 Oh\n\nCH 2\nD\nEm\n\nVS 3\nG\nAm\nC\n"
    );
    // What it plays goes, or it does itself, or neither.
    assert_eq!(without("VS 2\nG\nC\n\nCH 1\nD\n\nVS 2\n", 1, 2), "CH 1\nD\n\nVS 2\nG\nC\n");
    assert_eq!(
        without("VS 2\nG\nC\n\nCH 2\nD\nEm\n\nVS 2\n", 4, 4),
        "VS 2\nG\nC\n\nCH 1\nD\n\nVS 2\n"
    );
    assert_eq!(
        without("VS 2\nG\nC\n\nCH 2\nD\nEm\n\nVS 2\n", 5, 6),
        "VS 2\nG\nC\n\nCH 2\nD\nEm\n\n"
    );
    // Another's first bars.
    assert_eq!(
        without("VS 3\nG\nC\nD\n\nINST 2 = VS\n\nCH 1\nEm\n", 1, 1),
        "VS 2\nC\nD\n\nINST 2\nG\nC\n\nCH 1\nEm\n"
    );
}

#[test]
fn a_jump_keeps_the_sign_it_goes_to() {
    let jumps = "VS 4\nG\n^\"Segno\" C\nEm\n^\"D.S.\" D\n";
    assert!(why_not(jumps, &ChartAction::RemoveBars { from: 2, to: 3 }).contains("Segno"));
    assert_eq!(without(jumps, 2, 4), "VS 1\nG\n");
}

#[test]
fn a_bar_goes_in_before_the_first_and_inside_a_shared_line() {
    assert_eq!(with("VS 2\ndyn mf\nG | C\n", 1, ""), "VS 3\nr1\ndyn mf\nG | C\n");
    assert_eq!(with("VS 2\n| G | C |\n", 2, ""), "VS 3\n| G | r1 | C |\n");
    assert_eq!(
        done("VS 3\n| G | C | D |\n", &ChartAction::AddBar { after: 2 }).as_deref(),
        Ok("VS 4\n| G | C | r1 | D |\n")
    );
    assert_eq!(with("VS 3\nG C D\n", 2, "Em"), "VS 4\nG\nEm\nC D\n");
    assert_eq!(
        done("VS 1\nG", &ChartAction::AddBar { after: 1 }).as_deref(),
        Ok("VS 2\nG\nr1"),
        "a text with no last newline"
    );
    // Before a section's first bar: that section's, not the one before.
    assert_eq!(with("VS 1\nG\n\nCH 1\nC\n", 2, ""), "VS 1\nG\n\nCH 2\nr1\nC\n");
}

#[test]
fn a_push_over_the_barline_stays_on_its_chord() {
    let pushed = "VS 4\nG\nC\n'Em\nD\n";
    assert_eq!(without(pushed, 2, 2), "VS 3\nG\n'Em\nD\n");
    assert_eq!(with(pushed, 3, "Am"), "VS 5\nG\nC\nAm\n'Em\nD\n");
}

/// A run of bars anywhere in a chart of everything at once, taken out and
/// put in: done with every other bar as it was, or refused with the text
/// untouched ([`edit_text`] checks; this finds a panic or a chart that
/// stops reading).
#[test]
fn anywhere_in_a_busy_chart_an_edit_holds_or_is_refused() {
    let busy = "IN 2\nG C\n\nVS 8\ndyn mf\n|: G // C // | Em | [1] D | % :|\n[2] 'Am7_2 D_2\nhairpin < 1..+1\n<< G ; m{ G:44 A:44 B:44 C:54 } >>\nR1*2\n[lyrics lrc]\n@1 One two @2 three @5 four\n\nBR 4 #A\nT3/4 A\nE | F#m\n->120 D\n\nCH 4\nA E x2\n\nOUT 2\n\"Slow\" D // A /\n>A\n";
    let count = page_of(&format!("{HEAD}{busy}"), &tempo(), "").expect("reads").bars().count() as u32;
    let mut made = 0;
    for from in 1..=count {
        for to in from..=count {
            if let Ok(text) = done(busy, &ChartAction::RemoveBars { from, to }) {
                made += 1;
                let left = page_of(&format!("{HEAD}{text}"), &tempo(), "").expect("reads").bars().count() as u32;
                assert_eq!(left, count - (to - from + 1), "{from} to {to}\n{text}");
            }
        }
        let _ = done(
            busy,
            &ChartAction::InsertBars {
                before: from,
                bars: "G | R1*2 | T5/4 C".into(),
            },
        );
    }
    assert!(made > 100, "{made} of {}", count * (count + 1) / 2);
}

/// The charts the app opens with, line repeats, recalled sections and all:
/// a bar anywhere is added and taken out, whatever is written elsewhere.
#[test]
fn a_bar_is_added_and_removed_in_a_chart_with_repeats_elsewhere() {
    for chart in ["harbor-lights", "steady-ground", "paper-boats"] {
        let path = format!(
            "{}/../../keyflow/keyflow-lang/fixtures/charts/{chart}.kf",
            env!("CARGO_MANIFEST_DIR")
        );
        let Ok(text) = std::fs::read_to_string(&path) else {
            panic!("{path}")
        };
        let bars = |text: &str| page_of(text, &tempo(), "").expect("reads").bars().count() as u32;
        let count = bars(&text);
        for bar in 1..=count {
            for (action, now) in [
                (ChartAction::AddBar { after: bar }, count + 1),
                (
                    ChartAction::InsertBars {
                        before: bar,
                        bars: String::new(),
                    },
                    count + 1,
                ),
                (ChartAction::RemoveBar { bar }, count - 1),
            ] {
                match edit_text(&text, &action) {
                    Ok(made) => assert_eq!(bars(&made), now, "{chart} {action:?}\n{made}"),
                    // Notes on over the barline, or two bars written as one: said of the bar asked for.
                    Err(why) => assert!(
                        why.to_string().contains("put a barline between them first"),
                        "{chart} {action:?}: {why}"
                    ),
                }
            }
        }
    }
}

#[test]
fn a_section_is_written_again_after_itself() {
    let again = |body: &str, section| crate::section_again(&format!("{HEAD}{body}"), section).map(|text| text.replacen(HEAD, "", 1));
    let song = "VS 2\ndyn p\nG\nC\n\nCH 1 #A\nA\n[lyrics lrc]\n@1 Oh\n";
    assert_eq!(
        again(song, 1).as_deref(),
        Ok("VS 2\ndyn p\nG\nC\n\nVS 2\ndyn p\nG\nC\n\nCH 1 #A\nA\n[lyrics lrc]\n@1 Oh\n")
    );
    let last = again(song, 2).expect("again");
    assert_eq!(last.matches("CH 1 #A\nA\n[lyrics lrc]\n@1 Oh").count(), 2, "{last}");
    // One that changes key half way starts over in the key it started in.
    let turns = again("VS 2\nG\n#A A\n\nCH 1\nE\n", 1).expect("again");
    let page = page_of(&format!("{HEAD}{turns}"), &tempo(), "").expect("reads");
    assert_eq!(page.bars().count(), 5);
    assert!(turns.contains("VS 2 #G\nG\n#A A\n\nCH 1\nE"), "{turns}");
    assert_eq!(again(song, 3), Err(ChartRefusal::NoSuchSection { section: 3 }));
}

#[test]
fn two_chords_sharing_a_bar_still_do_when_it_is_the_last_left_on_its_line() {
    assert_eq!(
        done("CH 2\nD E | m{ D:44 E:44 F#:42 }\n", &ChartAction::RemoveBar { bar: 2 }).as_deref(),
        Ok("CH 1\nD_2 E_2\n")
    );
    assert_eq!(
        done("CH 2\n| D E | G |\n", &ChartAction::RemoveBar { bar: 2 }).as_deref(),
        Ok("CH 1\n| D E |\n")
    );
}
