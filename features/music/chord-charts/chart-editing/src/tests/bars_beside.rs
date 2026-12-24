//! Bars put in, taken out and their chords copied: what is written around
//! them stays right.

use chart::{ChartAction, ChartRefusal};

use crate::{chords_in, chords_over, edit_text};

const HEAD: &str = "Lantern Bars - Studio\n#G 100bpm 4/4\n\n";

/// `body` under a header, after `action`: its body.
fn after(body: &str, action: &ChartAction) -> String {
    let edited = edit_text(&format!("{HEAD}{body}"), action).unwrap_or_else(|why| panic!("{action:?} on\n{body}: {why}"));
    edited.strip_prefix(HEAD).unwrap_or(&edited).to_owned()
}

fn without(body: &str, bar: u32) -> String {
    after(body, &ChartAction::RemoveBar { bar })
}

fn with_one(body: &str, after_bar: u32) -> String {
    after(body, &ChartAction::AddBar { after: after_bar })
}

#[test]
fn a_bar_taken_out_takes_its_own_marks_and_no_others() {
    let marks = "@drums \"Fill\"\ndyn f\nhairpin < 1..+1\n\"Band in\"\n";
    assert_eq!(
        without(&format!("VS 3\ndyn p\nG\n{marks}C\ndyn mf\nD\n"), 2),
        "VS 2\ndyn p\nG\ndyn mf\nD\n"
    );
    assert_eq!(
        without(&format!("VS 2\nG\n{marks}C\n\nCH 1\nD\n"), 2),
        "VS 1\nG\n\nCH 1\nD\n",
        "its section's last bar"
    );
}

#[test]
fn a_bar_put_before_the_first_leaves_it_its_marks() {
    assert_eq!(with_one("VS 1\ndyn f\nG\n", 0), "VS 2\nr1\ndyn f\nG\n");
}

#[test]
fn what_a_bar_says_for_those_after_it_stays_on_the_next() {
    for (mark, want) in [
        ("#A", "#A D"),
        ("->120", "->120 D"),
        ("T3/4", "T3/4 D"),
        ("\\break", "\\break D"),
        ("!T3/4", "D"),
        ("\"Quiet\"", "D"),
    ] {
        assert_eq!(
            without(&format!("VS 3\nG\n{mark} C\nD\n"), 2),
            format!("VS 2\nG\n{want}\n"),
            "{mark}"
        );
    }
    assert_eq!(
        without("VS 3\nG\n->120 C\n->90 D\n", 2),
        "VS 2\nG\n->90 D\n",
        "the next bar's own is its own"
    );
    assert_eq!(
        without("VS 2\nG\n#A ->120 C\n\nCH 1\nD\n", 2),
        "VS 1\nG\n\nCH 1 #A\n->120 D\n",
        "over the section's end"
    );
}

#[test]
fn a_repeat_and_an_ending_close_up_round_a_bar_taken_out() {
    let repeat = "VS 4\n|: G\nC\n[1:2] D\nEm :|x3\n";
    assert_eq!(without(repeat, 1), "VS 3\n|: C\n[1:2] D\nEm :|x3\n");
    assert_eq!(without(repeat, 3), "VS 3\n|: G\nC\n[1] Em :|x3\n");
    assert_eq!(without(repeat, 4), "VS 3\n|: G\nC\n[1] D :|x3\n");
    assert_eq!(with_one(repeat, 3), "VS 5\n|: G\nC\n[1:3] D\nr1\nEm :|x3\n");
    assert_eq!(
        without("VS 3\nG\n|: C :|\nD\n", 2),
        "VS 2\nG\nD\n",
        "a bar repeated alone goes with its signs"
    );
}

#[test]
fn a_hairpin_ends_on_the_bar_it_ended_on() {
    let hairpin = "VS 5\nG\nhairpin < 2..+2:3\nC\nD\nEm\nG\n";
    let ending = |bars: u32, end: &str, rest: &str| format!("VS {bars}\nG\nhairpin < 2..{end}\nC\n{rest}");
    assert_eq!(with_one(hairpin, 2), ending(6, "+3:3", "r1\nD\nEm\nG\n"));
    assert_eq!(with_one(hairpin, 4), ending(6, "+2:3", "D\nEm\nr1\nG\n"), "past its end");
    assert_eq!(without(hairpin, 3), ending(4, "+1:3", "Em\nG\n"));
    assert_eq!(
        without(hairpin, 4),
        ending(4, "+1", "D\nG\n"),
        "its last bar: to the end of the one before"
    );
    assert_eq!(without(hairpin, 5), ending(4, "+2:3", "D\nEm\n"));
}

#[test]
fn a_bar_put_after_a_sections_last_keeps_its_words() {
    assert_eq!(
        with_one("VS 2\nG\nC\n[lyrics lrc]\n@1 Light @2 the lamp\n", 2),
        "VS 3\nG\nC\nr1\n[lyrics lrc]\n@1 Light @2 the lamp\n"
    );
}

#[test]
fn a_tie_into_a_bar_taken_out_goes() {
    let tied = "VS 3\n<< G ; m{ C:42 D:42~ } >>\n<< G ; m{ D:41 } >>\n<< C ; m{ E:41 } >>\n";
    let left = without(tied, 2);
    assert!(!left.contains('~'), "{left}");
    assert!(left.ends_with("<< C ; m{ E:41 } >>\n"), "{left}");
}

#[test]
fn chords_copied_go_over_chords_and_leave_the_melodies() {
    let song = format!("{HEAD}VS 4\nAm // D //\nEm\n<< G ; m{{ G:42 B:42 }} >>\n<< C ; m{{ E:41 }} >>\n");
    let chords = chords_in(&song, 1, 2).expect("two bars of chords");
    let pasted = chords_over(&song, 3, &chords).expect("over the last two");
    assert!(pasted.contains("G:42 B:42") && pasted.contains("E:41"), "{pasted}");
    let lines: Vec<&str> = pasted.lines().skip(6).collect();
    assert!(
        lines[0].contains("Am") && lines[0].contains('D') && !lines[0].contains("G ;"),
        "{pasted}"
    );
    assert!(lines[1].contains("Em") && !lines[1].contains("C ;"), "{pasted}");

    // The other way: a bar of notes' chords, not its notes.
    let chords = chords_in(&song, 3, 3).expect("its chord");
    let pasted = chords_over(&song, 1, &chords).expect("over the first");
    let lines: Vec<&str> = pasted.lines().collect();
    assert!(lines[4].starts_with('G') && !lines[4].contains("m{"), "{pasted}");
    assert!(lines[5..].iter().copied().eq(song.lines().skip(5)), "{pasted}");
}

#[test]
fn chords_past_the_last_bar_are_bars_added_and_of_another_meter_refused() {
    let song = format!("{HEAD}VS 3\nAm\nD\nT3/4 G\n");
    let chords = chords_in(&format!("{HEAD}VS 2\nAm\nD\n"), 1, 2).expect("two bars");
    let two = format!("{HEAD}VS 2\nG\nC\n");
    let pasted = chords_over(&two, 2, &chords).expect("one over, one added");
    let bars = keyflow_lang::text::chart::read_chart(&pasted)
        .expect("reads")
        .sections
        .iter()
        .map(|section| section.measures().len())
        .sum::<usize>();
    assert_eq!(bars, 3, "{pasted}");
    assert!(matches!(
        chords_over(&song, 3, &chords),
        Err(ChartRefusal::CannotEdit { bar: 3, .. })
    ));
}
