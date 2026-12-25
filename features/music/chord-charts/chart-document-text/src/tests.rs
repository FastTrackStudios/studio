use chart_document::{ChartDocument, Event, Length, Push};
use marker::MarkId;
use tempo_map::{TempoMap, TimeSignature};

use crate::{Read, counted, read, reread, write};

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
fn a_recall_is_a_link_and_x2_becomes_bars() {
    let steady = bound(&chart(CHARTS[2]));
    let document = &steady.document;
    let events = |bars: &[chart_document::Bar]| bars.iter().map(crate::bar_line).collect::<Vec<_>>();
    // `VS 16` with no body: linked to the first verse, which is the content.
    let verse = &document.sections[0];
    let again = &document.sections[2];
    let content = verse.link.as_ref().expect("the verse is its content's home").content;
    assert_eq!(document.home_of(content), Some(verse.id));
    assert!(verse.bars.is_empty() && again.bars.is_empty());
    assert_eq!(again.link.as_ref().map(|link| link.content), Some(content));
    assert_eq!(document.bars_of(again).len(), 16);
    // `INST 4 = VS` plays four of the verse's sixteen: its own copies.
    let inst = &document.sections[3];
    assert!(inst.link.is_none());
    assert_eq!(events(&inst.bars), events(&document.bars_of(verse)[..4]));
    // The chorus's last line `… A7 x2`: 16 bars, the last four its copy.
    let chorus = &bound(&chart(CHARTS[0])).document.sections[3];
    assert_eq!(chorus.bars.len(), 16);
    assert_eq!(events(&chorus.bars[12..]), events(&chorus.bars[8..12]));
    let ids: std::collections::BTreeSet<u64> = chords(document).iter().map(|chord| chord.id.0).collect();
    assert_eq!(ids.len(), chords(document).len(), "a copied chord has an id of its own");
}

/// A chorus, a verse, a bare recall and a numbered one with an override.
const LINKED: &str = "Linked - Band\n#C 100bpm 4/4\n\nCH 2\nA\nB\n\nVS 1\nC\n\nCH 2\nD\nE\n\nCH 2\n\nCH 2 = CH 1\nbar 2: F\n";

/// The document with every id taken out: what a round trip keeps.
fn without_ids(document: &ChartDocument) -> ChartDocument {
    let mut out = document.clone();
    let bar = |bar: &mut chart_document::Bar| {
        bar.id = chart_document::BarId(0);
        for event in &mut bar.events {
            if let Event::Chord(chord) = event {
                chord.id = chart_document::ChordId(0);
            }
        }
    };
    let homes: Vec<chart_document::ContentId> = out.contents.iter().map(|content| content.id).collect();
    let plain = |id: chart_document::ContentId| chart_document::ContentId(homes.iter().position(|h| *h == id).unwrap_or(usize::MAX) as u64);
    for section in &mut out.sections {
        section.id = chart_document::SectionId(0);
        section.bars.iter_mut().for_each(bar);
        if let Some(link) = &mut section.link {
            link.content = plain(link.content);
            link.overrides.iter_mut().for_each(|over| bar(&mut over.with));
        }
    }
    for content in &mut out.contents {
        content.id = plain(content.id);
        content.bars.iter_mut().for_each(bar);
    }
    out
}

#[test]
fn a_linked_chart_round_trips_as_links() {
    let first = bound(LINKED);
    let document = &first.document;
    let symbols = |bars: &[chart_document::Bar]| bars.iter().map(crate::bar_line).collect::<Vec<_>>();
    // `CH 2` bare recalls the latest chorus written, `= CH 1` the first.
    let (first_chorus, second, bare, numbered) = (
        &document.sections[0],
        &document.sections[2],
        &document.sections[3],
        &document.sections[4],
    );
    assert!(first_chorus.link.is_some() && second.link.is_some() && bare.link.is_some() && numbered.link.is_some());
    assert_eq!(document.contents.len(), 2, "both written choruses are recalled");
    assert_eq!(document.home_of(bare.link.as_ref().expect("linked").content), Some(second.id));
    assert_eq!(
        document.home_of(numbered.link.as_ref().expect("linked").content),
        Some(first_chorus.id)
    );
    assert_eq!(symbols(&document.bars_of(bare)), ["D", "E"]);
    let overrides = &numbered.link.as_ref().expect("linked").overrides;
    assert_eq!(overrides.len(), 1);
    assert_eq!((overrides[0].bar, crate::bar_line(&overrides[0].with)), (1, String::from("F")));
    assert_eq!(symbols(&document.bars_of(numbered)), ["A", "F"]);

    let out = written(&first);
    assert!(out.contains("\nCH 2 = CH\n"), "{out}");
    assert!(out.contains("\nCH 2 = CH 1\nbar 2: F\n"), "{out}");
    let again = bound(&out);
    assert_eq!(without_ids(&again.document), without_ids(document), "{out}");
    assert_eq!(page(&out), page(LINKED), "{out}");
    assert_eq!(written(&again), out, "a fixed point");
}

#[test]
fn one_chorus_recalled_twice_is_one_content() {
    let text = "Song\n4/4\n\nCH 2\nA\nB\n\nVS 1\nC\n\nCH 2\n\nCH 2 = CH 1\nbar 2: F\n";
    let first = bound(text);
    let document = &first.document;
    assert_eq!(document.contents.len(), 1);
    let content = document.contents[0].id;
    let linked: Vec<usize> = (0..document.sections.len())
        .filter(|&i| document.sections[i].link.as_ref().is_some_and(|link| link.content == content))
        .collect();
    assert_eq!(linked, [0, 2, 3], "the chorus is its content, both recalls linked to it");
    let overrides: usize = document
        .sections
        .iter()
        .filter_map(|s| s.link.as_ref())
        .map(|link| link.overrides.len())
        .sum();
    assert_eq!(overrides, 1);
    // The one chorus is the latest written: `= CH`, both times.
    let out = written(&first);
    assert!(out.contains("\nCH 2 = CH\n\nCH 2 = CH\nbar 2: F\n"), "{out}");
    assert_eq!(without_ids(&bound(&out).document), without_ids(document), "{out}");
    assert_eq!(page(&out), page(text), "{out}");
}

#[test]
fn rereading_a_linked_chart_keeps_content_and_override_ids() {
    let first = read(LINKED, &mut counter()).expect("reads").document;
    let changed = LINKED.replace("bar 2: F", "bar 2: F7");
    let mut fresh = {
        let mut next = 10_000;
        move || {
            next += 1;
            next
        }
    };
    let again = reread(&changed, &first, &mut fresh).expect("reads").document;
    assert_eq!(again.largest_id(), first.largest_id(), "no new id");
    let contents = |document: &ChartDocument| document.contents.iter().map(|content| content.id).collect::<Vec<_>>();
    assert_eq!(contents(&again), contents(&first));
    let bars = |document: &ChartDocument| document.bars().map(|(section, bar)| (section.id, bar.id)).collect::<Vec<_>>();
    assert_eq!(bars(&again), bars(&first));
    let over = |document: &ChartDocument| document.sections[4].link.clone().expect("linked").overrides[0].clone();
    assert_eq!(over(&again).with.id, over(&first).with.id);
    assert_eq!(crate::bar_line(&over(&again).with), "F7");
}

#[test]
fn editing_a_contents_chord_changes_every_linked_section() {
    use chart_document::ChartDocumentAction;
    let read = bound(LINKED);
    let content = read.document.sections[0].link.as_ref().expect("linked").content;
    let a = read
        .document
        .content(content)
        .and_then(|content| content.bars[0].events.first())
        .and_then(|event| match event {
            Event::Chord(chord) => Some(chord.id),
            Event::Rest { .. } | Event::Raw { .. } => None,
        })
        .expect("the first chorus's first chord");
    let document = read
        .document
        .apply(&ChartDocumentAction::SetChordSymbol {
            chord: a,
            symbol: String::from("Am"),
        })
        .expect("applies");
    let out = written(&Read {
        document,
        names: read.names.clone(),
    });
    let shown = page(&out);
    let first_chord = |section: usize| match &shown.sections[section].bars[0].slots[0].kind {
        chart::SlotKind::Chord { symbol, .. } => symbol.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!((first_chord(0), first_chord(4)), (String::from("Am"), String::from("Am")), "{out}");
    assert!(out.contains("\nCH 2 = CH 1\nbar 2: F\n"), "still linked:\n{out}");
}

#[test]
fn an_unlinked_section_is_written_as_its_own_bars() {
    use chart_document::ChartDocumentAction;
    let read = bound(LINKED);
    let numbered = read.document.sections[4].id;
    let document = read
        .document
        .apply(&ChartDocumentAction::Unlink {
            section: numbered,
            first_id: 1_000,
        })
        .expect("applies");
    let out = written(&Read {
        document,
        names: read.names.clone(),
    });
    assert!(out.ends_with("\nCH 2\nA\nF\n"), "{out}");
    assert_eq!(page(&out), page(LINKED), "{out}");
}

#[test]
fn a_linked_sections_bars_are_placed_only_where_it_overrides() {
    use crate::{Placed, places};
    let placed = places(LINKED).expect("reads");
    let at = |what: Placed| placed.iter().find(|p| p.what == what).map(|p| &LINKED[p.start..p.end]);
    assert_eq!(at(Placed::Section { section: 4 }), Some("CH 2"));
    assert_eq!(at(Placed::Section { section: 5 }), Some("CH 2 = CH 1"));
    assert_eq!(at(Placed::Bar { bar: 6 }), None, "a bare recall's bars are the content's");
    assert_eq!(at(Placed::Bar { bar: 8 }), None, "the content's bar, not overridden");
    assert_eq!(at(Placed::Bar { bar: 9 }), Some("bar 2: F"), "an override is its line");
    assert_eq!(at(Placed::Chord { bar: 9, chord: 0 }), Some("F"));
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

#[test]
fn a_bar_of_rest_is_written_in_its_place() {
    let mut read = bound("Song\n#G 120bpm 3/4\n\nVS 2\nG\nC\n");
    let bars = &mut read.document.sections[0].bars;
    let mut empty = bars[0].clone();
    empty.id = chart_document::BarId(99);
    // A bar added to a song's structure: a rest the length of the bar.
    empty.events = vec![Event::Rest { length: Length::default() }];
    bars.insert(1, empty);
    let text = written(&read);
    assert!(text.contains("VS 3\n"), "{text}");
    let page = page(&text);
    let first: Vec<chart::SlotKind> = page.sections[0].bars.iter().map(|bar| bar.slots[0].kind.clone()).collect();
    assert_eq!(page.sections[0].bars.len(), 3, "{text}");
    assert!(
        matches!(&first[0], chart::SlotKind::Chord { symbol, .. } if symbol == "G"),
        "{first:?}"
    );
    assert_eq!(first[1], chart::SlotKind::Rest, "the empty bar in its place: {text}");
    assert!(
        matches!(&first[2], chart::SlotKind::Chord { symbol, .. } if symbol == "C"),
        "{first:?}"
    );
}

#[test]
fn a_long_rest_is_one_line_of_its_first_bar() {
    let text = "Song - Band\n#C 100bpm 4/4\n\nVS 6\nC\n\"Drums\" R1*4\nG\n";
    let read = bound(text);
    let events: Vec<usize> = read.document.sections[0].bars.iter().map(|bar| bar.events.len()).collect();
    assert!(events.len() == 6 && events[1] > 0 && events[2..5] == [0, 0, 0], "{events:?}");
    let again = written(&read);
    assert!(again.ends_with("VS 6\nC\n\"Drums\" R1*4\nG\n"), "{again}");
}

#[test]
fn a_chart_nobody_has_named_begins_with_its_key_line() {
    let read = bound("#G 92bpm 3/4\n\nVS 1\nG\n");
    let header = &read.document.header;
    assert_eq!(
        (header.title.as_str(), header.key.as_deref(), header.tempo, header.meter),
        ("", Some("G"), Some(92.0), (3, 4))
    );
    assert!(written(&read).starts_with("#G 92bpm 3/4\n"), "{}", written(&read));
    // A letter alone is a song's name, and so is a fraction no meter is.
    for name in ["A", "24/7"] {
        let header = bound(&format!("{name}\n#G 92bpm 3/4\n\nVS 1\nG\n")).document.header;
        assert_eq!((header.title.as_str(), header.meter), (name, (3, 4)));
    }
}

/// What a chart says that its page doesn't: its header and its commands.
fn said(text: &str) -> String {
    let chart = keyflow_lang::text::chart::parse_chart(text).expect("reads");
    let meta = &chart.metadata;
    let commands: Vec<_> = chart
        .sections
        .iter()
        .flat_map(|section| section.measures())
        .flat_map(|bar| &bar.chords)
        .map(|chord| (&chord.full_symbol, &chord.commands))
        .collect();
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {commands:?}",
        meta.title,
        meta.subtitle,
        meta.part_name,
        meta.artist,
        chart.initial_key.as_ref().map(|key| key.short_name()),
        chart.settings.media,
    )
}

#[test]
fn a_chart_saved_is_the_chart_it_was() {
    for text in [
        "Song - Band\n#C 120bpm 4/4\n\nVS 2: Cm | Fm\n",
        "Song - Band\n#C 120bpm 4/4\n\nVS 2 ; slow\nCm\nFm\n",
        "Song - Band\nbEb 100 BPM 4/4\n\nVS 1\nEb\n",
        "Song - Band\n#Emin 100bpm 3/4 ; live\nAlto sax\n\nVS 1\nEm\n",
        "Song - Band\nA lullaby\n#G 120bpm 4/4\n\nVS 1\nG\n",
        "Song - Band\nA lullaby\nAlto sax\n#G 120bpm 4/4\n\nVS 1\nG\n",
        "Song - Band\n#C 120bpm 4/4\n\\media \"https://a.example/watch?v=b\"\n\nVS 1\nC\n",
        "Song - Band\n#C 120bpm 4/4\n\nVS 2 (soft: keys, pads)\nC\n'F \\accent\n",
    ] {
        let once = written(&bound(text));
        assert_eq!(said(&once), said(text), "{text}\nwritten as:\n{once}");
        assert_eq!(written(&bound(&once)), once, "written again");
        assert_eq!(page(&once), page(text), "{text}\nwritten as:\n{once}");
        assert_eq!(once.contains(';'), text.contains(';'), "its comment: {once}");
    }
}

#[test]
fn bars_on_a_heading_and_under_it_are_all_kept() {
    for text in ["VS 2: Cm | Fm | Gm | Ab\n", "VS 2: Cm | Fm\nGm | D\n"] {
        let once = written(&bound(&format!("Song - Band\n#C 120bpm 4/4\n\n{text}")));
        assert!(once.contains("VS 4\n"), "{once}");
        assert_eq!(page(&once).sections[0].bars.len(), 4, "{once}");
    }
}

/// Every bar's meter, and its chords with their lengths.
fn music(text: &str) -> Vec<((u8, u8), Vec<String>)> {
    let chart = keyflow_lang::text::chart::parse_chart(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let bars = chart.sections.iter().flat_map(|section| section.measures());
    bars.map(|bar| {
        let chords = bar.chords.iter().map(|chord| format!("{} {:?}", chord.full_symbol, chord.duration));
        (bar.time_signature, chords.collect())
    })
    .collect()
}

#[test]
fn a_chart_written_has_the_bars_it_had() {
    for (body, bars) in [
        ("VS 4\nC | F x2", 4),
        ("VS 1\n| C F |", 1),
        ("VS 2\n| C F | G |", 2),
        ("VS 3\nC | !T2/4 G | D", 3),
        ("VS 3\nC\n!T2/4 G\nD", 3),
        ("C | F\nG | A", 4),
        ("<< C ; m{ C:51 } >> | F G | A", 3),
        ("VS 1\n\"Softly\" C F |", 1),
        ("C | F\n\nG | A", 4),
        ("VS 1\n| r4 C |", 1),
        ("VS 1\n| C F | ; soft", 1),
        ("VS 1\n| C F | ; soft ; or | loud", 1),
        ("VS 4\nC | F x^", 4),
    ] {
        let text = format!("Song - Band\n#C 120bpm 4/4\n\n{body}\n");
        let once = written(&bound(&text));
        assert_eq!(music(&text).len(), bars, "{text}");
        assert_eq!(music(&once), music(&text), "{text}\nwritten as:\n{once}");
        assert_eq!(written(&bound(&once)), once, "written again");
    }
}

/// What two people's changes leave: `held` as the chart with its bars, `text`
/// headed with either one's count.
#[test]
fn a_joined_chart_is_headed_with_the_bars_it_has() {
    let held = |text: &str| read(text, &mut || 0).expect("it reads").document;
    let head = "#C 120bpm 4/4\n\n";
    for (joined, holds, headed) in [
        // Both put bars in; both took one away.
        ("VS 3\nC\nF\nG\nDm", "VS 4\nC\nF\nG\nDm", "VS 4\nC\nF\nG\nDm"),
        ("VS 3\nC\nF", "VS 3\nC\nF\nG", "VS 2\nC\nF"),
        // Bars not written yet stay, and slashes and rests are bars.
        ("VS 4\nC\nF\nDm", "VS 8\nC\nF", "VS 8\nC\nF\nDm"),
        ("VS 3\n/\nr1\nC\nC", "VS 4\n/\nr1\nC\nC", "VS 4\n/\nr1\nC\nC"),
        // A line above a bar isn't one; a name's own number isn't a count.
        ("[Tag 2] 1 (soft)\ndyn mf\nC\nF", "VS 2\nC\nF", "[Tag 2] 2 (soft)\ndyn mf\nC\nF"),
        // Played again: as many as what it plays.
        ("VS 1\nC\nF\n\nCH 1 = VS", "VS 2\nC\nF\n\nCH 2 = VS", "VS 2\nC\nF\n\nCH = VS"),
    ] {
        assert_eq!(
            counted(&format!("{head}{joined}\n"), &held(&format!("{head}{holds}\n"))),
            format!("{head}{headed}\n")
        );
    }
}

/// Two bars that came to one number (a song kept so once) are each given
/// one of their own the next time the chart is read, the first keeping its.
#[test]
fn two_bars_under_one_number_are_told_apart() {
    let text = "T\n#C 100bpm 4/4\n\nVS 2\nC\nF\n\nCH 2\nG\nAm\n";
    let mut had = read(text, &mut counter()).expect("reads").document;
    let twice = had.sections[0].bars[1].clone();
    had.sections[1].bars[0] = twice;
    let largest = had.largest_id();
    let mut next = largest;
    let again = reread(text, &had, &mut || {
        next += 1;
        next
    })
    .expect("reads")
    .document;
    let bars: Vec<u64> = again.bars().map(|(_, bar)| bar.id.0).collect();
    let was: Vec<u64> = had.bars().map(|(_, bar)| bar.id.0).collect();
    assert_eq!([bars[0], bars[1], bars[3]], [was[0], was[1], was[3]]);
    assert!(bars[2] > largest, "{bars:?}");
    let mut chords: Vec<u64> = again.chords().map(|(_, chord)| chord.id.0).collect();
    chords.sort_unstable();
    chords.dedup();
    assert_eq!(chords.len(), 4);
}
