//! The pickup a chart opens with, put in, changed and taken out.

use chart::{ChartAction, ChartRefusal};

use crate::{edit_text, page_of};

const HEAD: &str = "Song - Studio\n#G 100bpm 4/4\n\n";

fn set(body: &str, length: (u8, u8)) -> Result<String, ChartRefusal> {
    let action = ChartAction::SetPickup {
        numerator: length.0,
        denominator: length.1,
    };
    let edited = edit_text(&format!("{HEAD}{body}"), &action)?;
    Ok(edited.strip_prefix(HEAD).unwrap_or(&edited).to_owned())
}

#[test]
fn it_goes_in_before_bar_one_and_comes_out_again() {
    let plain = "VS 2\ndyn f\nG\nC\n";
    let with = set(plain, (1, 4)).unwrap();
    assert_eq!(with, "VS 2\n!T1/4 pickup r4\ndyn f\nG\nC\n");
    assert_eq!(set(&with, (0, 4)).unwrap(), plain);
    assert_eq!(set(plain, (0, 4)), Err(ChartRefusal::NoPickup));
    // As any bar is taken out.
    let out = edit_text(&format!("{HEAD}{with}"), &ChartAction::RemoveBar { bar: 1 }).unwrap();
    assert_eq!(out, format!("{HEAD}{plain}"));
}

#[test]
fn made_longer_it_rests_first_and_made_shorter_it_loses_only_rests() {
    let long = set("VS 1\n!T1/4 pickup G_4\nC\n", (2, 4)).unwrap();
    let read = keyflow_lang::text::chart::parse_chart(&format!("{HEAD}{long}")).unwrap();
    let pickup = &read.sections[0].measures()[0];
    assert_eq!((pickup.time_signature, pickup.pickup), ((2, 4), Some((4, 4))), "{long}");
    assert_eq!(pickup.chords.len(), 1, "{long}");
    let short = set(&long, (1, 4)).unwrap();
    assert_eq!(set(&short, (2, 4)).unwrap(), long, "there and back");
    assert!(set("VS 1\n!T2/4 pickup G_4 D_4\nC\n", (1, 4)).is_err(), "its chords stay");
    assert!(set("VS 1\nC\n", (4, 4)).is_err(), "a whole bar is no pickup");
}

#[test]
fn its_notes_keep_their_place_before_bar_one() {
    let notes = "VS 1\n<< !T1/4 pickup C ; m{ G:44 } >>\nC\n";
    let long = set(notes, (2, 4)).unwrap();
    assert_eq!(long, "VS 1\n<< !T2/4 pickup C ; m{ r4  G:44 } >>\nC\n");
    assert!(set(&long, (1, 4)).is_err());
}

#[test]
fn it_stays_one_when_its_chord_is_changed_and_the_bars_are_named_without_it() {
    let text = format!("{HEAD}VS 2\n!T1/4 pickup G_4\nC\nF\n");
    let action = ChartAction::SetChord {
        bar: 1,
        beat: 1,
        chord: "D7".to_owned(),
    };
    let edited = edit_text(&text, &action).unwrap();
    assert!(edited.contains("!T1/4 pickup D7"), "{edited}");
    let page = page_of(&edited, &tempo_map::TempoMap::default(), "Song").unwrap();
    let called: Vec<String> = (1..=3).map(|bar| page.called(bar)).collect();
    assert_eq!(called, ["Pickup", "Bar 1", "Bar 2"]);
    assert!(page.bars().all(|bar| !bar.meter_change), "the page shows 4/4 throughout");
}

#[test]
fn a_bar_put_in_after_it_is_a_whole_one() {
    let text = format!("{HEAD}VS 1\n!T1/4 pickup G_4\nC\n");
    let edited = edit_text(&text, &ChartAction::AddBar { after: 1 }).unwrap();
    assert_eq!(edited, format!("{HEAD}VS 2\n!T1/4 pickup G_4\nr1\nC\n"));
}
