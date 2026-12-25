//! Bars copied and pasted: over themselves they change nothing, and put in
//! as new bars beside themselves they are the bars copied.

use std::collections::BTreeMap;

use chart::ChartAction;

use super::every_edit::seen;
use super::throws::CHARTS;
use crate::{bars_text, edit_text, snippet_of};

/// Each bar's chords and notes, whatever comes before it: not how much of a
/// chord a push beside it takes, nor a tie to a bar that isn't there.
fn sounds(text: &str) -> Vec<Vec<String>> {
    let chart = keyflow_lang::text::chart::read_chart(text).expect("it reads");
    let bar = |bar: &&chord_chart::Measure| {
        let chords = bar
            .chords
            .iter()
            .map(|chord| chord.full_symbol.clone())
            .filter(|chord| chord != "s");
        let notes = bar.melodies.iter().flat_map(|melody| &melody.notes);
        chords.chain(notes.map(|note| note.to_string().replace('~', ""))).collect()
    };
    crate::page::drawn_bars(&chart).iter().map(bar).collect()
}

#[test]
fn copied_bars_pasted_are_those_bars() {
    let mut found: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut tried = 0;
    for text in CHARTS {
        let name = text.lines().next().unwrap_or_default();
        let was = seen(text).expect("it reads");
        for from in 0..was.len() {
            for to in from..was.len().min(from + 3) {
                tried += 1;
                let (first, last) = (from as u32 + 1, to as u32 + 1);
                let mut keep = |what: &str, how: String| {
                    let one = found
                        .entry(format!("{name}: {what}"))
                        .or_insert_with(|| (0, format!("{first}-{last} {how}")));
                    one.0 += 1;
                };
                let bars = match snippet_of(text, first, last, "Copied").and_then(|snippet| bars_text(&snippet)) {
                    Ok(bars) => bars,
                    Err(why) => {
                        keep("not copied", why.to_string());
                        continue;
                    }
                };
                let recalled = |why: &chart::ChartRefusal| why.to_string().contains("it plays an earlier section's bars again");
                match edit_text(
                    text,
                    &ChartAction::WriteBars {
                        bar: first,
                        bars: bars.clone(),
                    },
                ) {
                    Ok(over) => match seen(&over) {
                        Ok(now) => {
                            if now.len() != was.len() {
                                keep("over: another count", format!("{bars}\n{over}"));
                            } else if let Some(at) = (0..was.len()).find(|&at| !was[at].plays_as(&now[at])) {
                                let part = if (from..=to).contains(&at) { "those bars" } else { "others" };
                                keep(
                                    &format!("over: {part} change"),
                                    format!("bar {} {bars}\n{}\n{}\n{over}", at + 1, was[at].played(), now[at].played()),
                                );
                            }
                        }
                        Err(why) => keep("over: doesn't read", format!("{why}\n{bars}\n{over}")),
                    },
                    Err(why) if recalled(&why) => {}
                    Err(why) => keep("over: refused", format!("{why}\n{bars}")),
                }
                match edit_text(
                    text,
                    &ChartAction::InsertBars {
                        before: first,
                        bars: bars.clone(),
                    },
                ) {
                    Ok(over) => match seen(&over) {
                        Ok(now) => {
                            let more = to + 1 - from;
                            if now.len() != was.len() + more {
                                keep("new: another count", format!("{bars}\n{over}"));
                            } else if let Some(at) = (from..=to).find(|&at| sounds(text)[at] != sounds(&over)[at]) {
                                keep(
                                    "new: not those bars",
                                    format!("bar {} {bars}\n{}\n{}\n{over}", at + 1, was[at].played(), now[at].played()),
                                );
                            }
                        }
                        Err(why) => keep("new: doesn't read", format!("{why}\n{bars}\n{over}")),
                    },
                    Err(why) => keep("new: refused", format!("{why}\n{bars}")),
                }
            }
        }
    }
    let said: Vec<String> = found
        .iter()
        .map(|(what, (times, how))| format!("### {what} ({times})\n{how}"))
        .collect();
    assert!(said.is_empty(), "{} kinds in {tried}\n{}", said.len(), said.join("\n"));
}

/// `A B` is one bar between barlines and two on a line of its own: typed over
/// a bar, or put in, it's the one bar it was typed as.
#[test]
fn two_chords_typed_for_a_bar_are_one_bar() {
    let bars = |action: &ChartAction| {
        let text = edit_text(CHARTS[0], action).expect("it's done");
        text.lines().skip(4).take(5).map(str::to_owned).collect::<Vec<_>>()
    };
    let over = ChartAction::WriteBars {
        bar: 2,
        bars: "A B".into(),
    };
    assert_eq!(bars(&over), ["G", "A_2 B_2", "Em", "C", ""]);
    let new = ChartAction::InsertBars {
        before: 2,
        bars: "A B".into(),
    };
    assert_eq!(bars(&new), ["G", "A_2 B_2", "D", "Em", "C"]);
}

/// Moving a section whose bars swing to after a line played again writes the
/// feel on that line, and moves.
#[test]
fn a_section_moves_past_a_line_played_again() {
    let text = "Six\nbGb 72bpm 6/8\n\nVS 3\n1maj7 | 5/7 | ^\"Swing\" 5/7\n\nCH 4\n4 | 1 x2\n\nVS 4\n1maj7 | 5/7 | 6m | 4\n";
    let moved = edit_text(text, &ChartAction::MoveSection { section: 1, to: 3 }).expect("it moves");
    let headings: Vec<&str> = moved.lines().filter(|line| line.starts_with(['V', 'C'])).collect();
    assert_eq!(headings, ["CH 4", "VS 4", "VS 3"]);
}

/// A section in one key played again in another, by its name alone, keeps its
/// chords when the first one's key is changed.
#[test]
fn a_key_set_on_a_section_leaves_the_ones_that_play_it_again() {
    let text = "Names\n#C 76bpm 4/4\n\nVS 2\nC | F\n\nCH 1\nG\n\nVS 2 #D\n";
    let had = sounds(text);
    let keyed = edit_text(text, &ChartAction::SetKey { bar: 1, key: "A".into() }).expect("it's set");
    assert_eq!(sounds(&keyed)[3..], had[3..], "{keyed}");
    let text = "Names\n#C 76bpm 4/4\n\nIN 1\nC\n\nVS 2\nC | F\n\nVS 2 #D\n";
    let had = sounds(text);
    let keyed = edit_text(text, &ChartAction::SetKey { bar: 2, key: "A".into() }).expect("it's set");
    assert_eq!(sounds(&keyed), had, "{keyed}");
}

/// A section added after a bar in a meter of its own is in the song's.
#[test]
fn a_section_added_after_a_bar_s_own_meter_is_in_the_song_s() {
    let text = "Lean\n#C 132bpm 4/4\n\nVS 2\nC | !T5/4 G\n";
    let action = ChartAction::AddSection {
        after: 1,
        name: "Chorus".into(),
        bars: 2,
    };
    let added = edit_text(text, &action).expect("it's added");
    assert!(added.ends_with("CH 2\nr1\nr1\n"), "{added}");
}

/// A `%` given a meter of its own is a bar of its own in it.
#[test]
fn a_meter_on_a_repeat_sign_is_set() {
    let mark = chart::BarMark::Meter {
        numerator: 3,
        denominator: 4,
        once: true,
    };
    let text = "Signs\n#C 132bpm 4/4\n\nVS 4\nC\n%\n%\nG\n";
    let set = edit_text(text, &ChartAction::SetBarMark { bar: 2, mark, on: true }).expect("it's set");
    assert!(set.ends_with("VS 4\nC\n!T3/4 C\nC\nG\n"), "{set}");
}

/// Words before a `|:` are its bar's: an edit of that bar has them in reach.
#[test]
fn words_before_a_repeat_are_edited_with_its_bar() {
    let text = "Signs\n#C 132bpm 4/4\n\nVS 2\n\"Segno\" |: C | G :|\n";
    let off = edit_text(
        text,
        &ChartAction::SetBarMark {
            bar: 1,
            mark: chart::BarMark::RepeatStart,
            on: false,
        },
    )
    .expect("it's off");
    assert!(off.contains("\"Segno\" C | G"), "{off}");
    let copied = snippet_of(text, 1, 1, "Copied").and_then(|snippet| bars_text(&snippet));
    assert_eq!(copied.as_deref(), Ok("\"Segno\" C"));
}

/// Two chords with words between them aren't written again without them.
#[test]
fn a_bar_s_words_are_never_dropped_to_put_it_in() {
    for bars in ["A \"Hit\" B", "@drums \"Brushes\" A B", "\"Hit\" A B", "A /G"] {
        let put = edit_text(CHARTS[0], &ChartAction::WriteBars { bar: 2, bars: bars.into() });
        for word in ["Hit", "Brushes", "/G"].into_iter().filter(|word| bars.contains(word)) {
            assert!(put.as_ref().map_or(true, |put| put.contains(word)), "{bars}: {put:?}");
        }
    }
}
