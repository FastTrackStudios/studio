use chart_document::{ChartDocument, Event, Length, Push};
use marker::MarkId;
use tempo_map::{TempoMap, TimeSignature};

use crate::{Read, read, reread, write};

/// Every chart the round trip is held to, from this crate's folder.
const CHARTS: &[&str] = &[
    "../../keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf",
    "../../keyflow/keyflow-lang/fixtures/charts/paper-boats.kf",
    "../../keyflow/keyflow-lang/fixtures/charts/steady-ground.kf",
    "../../keyflow/keyflow-lang/fixtures/charts/two-roads.kf",
    "../../engraving/engraver/tests/data/in_my_room.kf",
    "../../../../reference/6985ad98f/sessions/chart-repeats/chart-repeats.kf",
];

fn chart(path: &str) -> String {
    let at = format!("{}/{path}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&at).unwrap_or_else(|why| panic!("{at}: {why}"))
}

fn counter() -> impl FnMut() -> u64 {
    let mut next = 0;
    move || {
        next += 1;
        next
    }
}

/// `text` read, each section bound to region `i + 1`.
fn bound(text: &str) -> Read {
    let mut read = read(text, &mut counter()).expect("the chart reads");
    for (i, section) in read.document.sections.iter_mut().enumerate() {
        section.region = MarkId(i as u64 + 1);
    }
    read
}

/// `read` written back, its sections named as headed.
fn written(read: &Read) -> String {
    let names = read.names.clone();
    write(&read.document, &move |region: MarkId| {
        names.get(usize::try_from(region.0).ok()?.checked_sub(1)?).cloned()
    })
}

/// The page `text` reads as (as Keyflow's open chart makes it), what a bar
/// is locked for left out: a bar `x2` or a recall made is explicit once
/// written.
fn page(text: &str) -> chart::ChartPage {
    let opening = chart_editing::page_of(text, &TempoMap::default(), "Untitled").expect("the chart reads as a page");
    let bpm = opening.tempo.map_or(120.0, f64::from);
    let (numerator, denominator) = opening.meter;
    let tempo = TempoMap::constant(
        bpm,
        TimeSignature {
            numerator: numerator.into(),
            denominator: denominator.into(),
        },
    );
    let mut page = chart_editing::page_of(text, &tempo, "Untitled").expect("the chart reads as a page");
    for bar in page.sections.iter_mut().flat_map(|section| section.bars.iter_mut()) {
        bar.locked = None;
    }
    page
}

#[test]
fn every_chart_reads_as_the_same_page_once_written() {
    for path in CHARTS {
        let text = chart(path);
        let out = written(&bound(&text));
        assert_eq!(page(&out), page(&text), "{path}, written as:\n{out}");
    }
}

#[test]
fn write_is_a_fixed_point() {
    for path in CHARTS {
        let once = written(&bound(&chart(path)));
        let twice = written(&bound(&once));
        assert_eq!(twice, once, "{path}");
    }
}

#[test]
fn nothing_in_a_bar_is_dropped() {
    // What isn't typed (cues, dynamics, hairpins, ties, melodies, lyric
    // lanes) is written back as it was.
    let text = chart(CHARTS[0]);
    let out = written(&bound(&text));
    for word in [
        "@keys",
        "\"Keys",
        "hairpin",
        "\\marcato",
        "\\stop",
        "->84bpm",
        "\"Big\"",
        "~",
        "@drums",
        "@guitar",
        "dyn",
        "%",
    ] {
        assert!(out.contains(word), "{word} lost:\n{out}");
    }
    let boats = written(&bound(&chart(CHARTS[1])));
    assert!(boats.contains("[lyrics lrc]") && boats.contains("@3 let @3:2 it"), "{boats}");
    assert!(boats.contains("<< G ; m{ D:44 E:48 F:48 G:42~ } >>"), "{boats}");
}

fn chords(document: &ChartDocument) -> Vec<&chart_document::Chord> {
    document.chords().map(|(_, chord)| chord).collect()
}

#[test]
fn a_chords_push_marks_and_length_are_typed() {
    let text = "Song - Band\n#C 120bpm 4/4\n\nVS 4\n>'C_2 \\fermata r2\nG'_4\n'tF\n.D // E7 //\n";
    let read = read(text, &mut counter()).expect("reads");
    let chords = chords(&read.document);
    let c = chords[0];
    assert_eq!(c.symbol, "C");
    assert!(c.marks.accent && c.marks.fermata);
    assert_eq!(c.push, Some(Push::eighth()));
    assert_eq!(c.length, Length(String::from("_2")));
    let g = chords[1];
    assert_eq!(
        g.push,
        Some(Push {
            early: false,
            amount: String::from("_4")
        })
    );
    assert_eq!(chords[2].push.as_ref().map(|p| p.amount.as_str()), Some("t"));
    assert!(chords[3].marks.staccato);
    assert_eq!(chords[3].length, Length(String::from("//")));
    let bar = &read.document.sections[0].bars[0];
    assert!(
        matches!(&bar.events[1], Event::Rest { length } if length.0 == "_2"),
        "{:?}",
        bar.events
    );
    assert!(
        !bar.events.iter().any(|event| matches!(event, Event::Raw { .. })),
        "{:?}",
        bar.events
    );
    // And back.
    let names = read.names.clone();
    let out = write(&read.document, &move |_| names.first().cloned());
    assert!(out.contains(">'C_2 \\fermata r2\nG'_4\n'tF\n.D // E7 //\n"), "{out}");
}

#[test]
fn a_rest_is_a_rest() {
    let read = read("Song\n\nVS 1\nC_2 r2\n", &mut counter()).expect("reads");
    let events = &read.document.sections[0].bars[0].events;
    assert!(matches!(&events[1], Event::Rest { length } if length.0 == "_2"), "{events:?}");
}

#[test]
fn a_symbol_is_kept_as_written() {
    let read = read("Song\n\nVS 3\nF#m7 // D/F# //\n6m\n''5/7\n", &mut counter()).expect("reads");
    let symbols: Vec<&str> = chords(&read.document).iter().map(|chord| chord.symbol.as_str()).collect();
    assert_eq!(symbols, ["F#m7", "D/F#", "6m", "5/7"]);
}

#[test]
fn the_header_is_typed() {
    let header = bound(&chart(CHARTS[0])).document.header;
    assert_eq!(header.title, "Harbor Lights");
    assert_eq!(header.subtitle.as_deref(), Some("Band Version"));
    assert_eq!(header.artist.as_deref(), Some("The Tidewater Band"));
    assert_eq!(header.transcriber.as_deref(), Some("Studio Fixtures"));
    assert_eq!(header.key.as_deref(), Some("D"));
    assert_eq!(header.tempo, Some(92.0));
    assert_eq!(header.meter, (4, 4));
    assert_eq!(header.count_in, 2);
    assert_eq!(header.settings, [(String::from("repeat_chord_symbols"), String::from("clusters"))]);
    let flat = bound(&chart(CHARTS[2])).document.header;
    assert_eq!((flat.key.as_deref(), flat.meter), (Some("Ab"), (6, 8)));
}

#[test]
fn a_section_keeps_its_name_note_and_key() {
    let read = bound(&chart(CHARTS[0]));
    assert_eq!(read.names, ["IN", "VS", "PRE", "CH", "VS", "BR", "[Last Chorus]", "OUT"]);
    let sections = &read.document.sections;
    assert_eq!(sections[0].note.as_deref(), Some("keys only"));
    assert_eq!(sections[5].key.as_deref(), Some("F"));
    assert_eq!(
        (sections[6].note.as_deref(), sections[6].key.as_deref()),
        (Some("half time"), Some("E"))
    );
    let unbound = crate::read(&chart(CHARTS[0]), &mut counter()).expect("reads").document;
    assert!(unbound.sections.iter().all(|section| section.region == MarkId(0)));
}

#[test]
fn recalls_and_x2_become_bars() {
    let steady = bound(&chart(CHARTS[2]));
    // `VS 16` with no body and `INST 4 = VS`: the first verse's bars again.
    let verse = &steady.document.sections[0];
    let again = &steady.document.sections[2];
    let inst = &steady.document.sections[3];
    assert_eq!(again.bars.len(), 16);
    assert_eq!(inst.bars.len(), 4);
    let events = |bars: &[chart_document::Bar]| bars.iter().map(crate::bar_line).collect::<Vec<_>>();
    assert_eq!(events(&again.bars), events(&verse.bars));
    assert_eq!(events(&inst.bars), events(&verse.bars[..4]));
    // The chorus's last line `… A7 x2`: 16 bars, the last four its copy.
    let chorus = &bound(&chart(CHARTS[0])).document.sections[3];
    assert_eq!(chorus.bars.len(), 16);
    assert_eq!(events(&chorus.bars[12..]), events(&chorus.bars[8..12]));
    let ids: std::collections::BTreeSet<u64> = chords(&steady.document).iter().map(|chord| chord.id.0).collect();
    assert_eq!(ids.len(), chords(&steady.document).len(), "a copied chord has an id of its own");
}

#[test]
fn rereading_after_one_chord_changes_keeps_every_other_id() {
    let text = chart(CHARTS[0]);
    let first = read(&text, &mut counter()).expect("reads").document;
    let changed = text.replacen("Bm7 // A //\nG_2 r2", "Bm7 // A //\nG7_2 r2", 1);
    assert_ne!(changed, text);
    let mut fresh = {
        let mut next = 10_000;
        move || {
            next += 1;
            next
        }
    };
    let again = reread(&changed, &first, &mut fresh).expect("reads").document;
    assert_eq!(again.largest_id(), first.largest_id(), "no new id");
    let before = chords(&first);
    let after = chords(&again);
    assert_eq!(before.len(), after.len());
    let mut differ = 0;
    for (was, now) in before.iter().zip(&after) {
        assert_eq!(was.id, now.id);
        if was.symbol != now.symbol {
            differ += 1;
            assert_eq!((was.symbol.as_str(), now.symbol.as_str()), ("G", "G7"));
        }
    }
    assert_eq!(differ, 1);
    let bars = |document: &ChartDocument| document.bars().map(|(section, bar)| (section.id, bar.id)).collect::<Vec<_>>();
    assert_eq!(bars(&again), bars(&first));
}

#[test]
fn a_new_bar_takes_a_fresh_id() {
    let first = read("Song\n\nVS 1\nC\n", &mut counter()).expect("reads").document;
    let mut fresh = || 100;
    let again = reread("Song\n\nVS 2\nC\nG\n", &first, &mut fresh).expect("reads").document;
    let bars = &again.sections[0].bars;
    assert_eq!(bars[0].id, first.sections[0].bars[0].id);
    assert_eq!(bars[1].id.0, 100);
}

#[test]
fn text_that_does_not_read_is_refused() {
    assert!(read("Song\n\nVS 2\nC G A D E\n", &mut counter()).is_err());
}

#[test]
fn every_bar_chord_and_section_is_placed_where_it_is_written() {
    use crate::{Placed, places};
    let text = "Steady - Keyflow\n#G 92bpm 4/4\n\nCount 1\n\nVS 3\nG\n'C // D //\nEm\n\nCH 1\n>C_2 D_2\n";
    let placed = places(text).expect("reads");
    let at = |what: Placed| placed.iter().find(|p| p.what == what).map(|p| &text[p.start..p.end]);
    assert_eq!(at(Placed::Section { section: 1 }), Some("VS 3"));
    assert_eq!(at(Placed::Section { section: 2 }), Some("CH 1"));
    assert_eq!(at(Placed::Bar { bar: 1 }), Some("G"), "the count-in isn't a bar");
    assert_eq!(at(Placed::Bar { bar: 2 }), Some("'C // D //"));
    assert_eq!(at(Placed::Chord { bar: 2, chord: 0 }), Some("'C"), "a push is the chord's");
    assert_eq!(at(Placed::Chord { bar: 2, chord: 1 }), Some("D"));
    assert_eq!(at(Placed::Chord { bar: 4, chord: 0 }), Some(">C_2"), "an accent and a length too");
    assert_eq!(at(Placed::Chord { bar: 4, chord: 1 }), Some("D_2"));
    assert_eq!(at(Placed::Bar { bar: 5 }), None, "no bar 5");
}
