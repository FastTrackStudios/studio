//! The edits that write lines of their own: cues, a new section, the
//! header; and a chord's accent and staccato.

use chart::{Articulation, BarMark, ChartAction, ChartRefusal, HeaderField};

use crate::edit_text;

const CHART: &str = "Song\n#C 120bpm 4/4\n\nVS 2\nC\nF\n\nCH 2\nG\nC // 'G / F /\n";

fn edited(text: &str, action: ChartAction) -> String {
    edit_text(text, &action).unwrap_or_else(|why| panic!("{action:?}: {why}"))
}

#[test]
fn a_text_cue_goes_before_the_bars_chords_and_an_instruments_on_the_line_above() {
    let cued = edited(
        CHART,
        ChartAction::SetCue {
            bar: 1,
            cue: "Tracks only".into(),
        },
    );
    assert!(cued.contains("\nVS 2\n\"Tracks only\" C\n"), "{cued}");
    let drums = edited(
        CHART,
        ChartAction::SetCue {
            bar: 3,
            cue: "@drums Fill".into(),
        },
    );
    assert!(drums.contains("\nCH 2\n@drums \"Fill\"\nG\n"), "{drums}");
    // Again: the cue replaced, never stacked; blank: gone.
    let again = edited(
        &drums,
        ChartAction::SetCue {
            bar: 3,
            cue: "@drums Build".into(),
        },
    );
    assert!(again.contains("@drums \"Build\"\nG\n") && !again.contains("Fill"), "{again}");
    assert_eq!(
        edited(
            &again,
            ChartAction::SetCue {
                bar: 3,
                cue: String::new()
            }
        ),
        CHART
    );
    assert_eq!(
        edited(
            &cued,
            ChartAction::SetCue {
                bar: 1,
                cue: String::new()
            }
        ),
        CHART
    );
}

#[test]
fn a_bar_keeps_a_cue_for_each_instrument_and_words_over_and_under_it() {
    let cue = |text: &str, bar: u32, cue: &str| edited(text, ChartAction::SetCue { bar, cue: cue.into() });
    let both = cue(&cue(CHART, 3, "@drums Fill"), 3, "@keys Pad");
    assert!(both.contains("\nCH 2\n@drums \"Fill\"\n@keys \"Pad\"\nG\n"), "{both}");
    let again = cue(&both, 3, "@Drum Build");
    assert!(
        again.contains("\n@Drum \"Build\"\n@keys \"Pad\"\nG\n"),
        "the drums' own replaced, by any of their names: {again}"
    );
    let on_three = cue(&both, 3, "@drums:3 Crash");
    assert!(
        on_three.contains("@drums \"Fill\"\n@keys \"Pad\"\n@drums:3 \"Crash\"\nG\n"),
        "{on_three}"
    );
    assert!(!cue(&both, 3, "@drums").contains("drums"), "theirs alone taken off");
    let words = cue(&cue(&both, 3, "Quietly"), 3, "^Lift");
    assert!(words.contains("@keys \"Pad\"\n\"Quietly\" ^\"Lift\" G\n"), "{words}");
    let words = cue(&words, 3, "Loudly");
    assert!(words.contains("\n^\"Lift\" \"Loudly\" G\n"), "one under it: {words}");
    assert_eq!(cue(&words, 3, ""), CHART);
}

#[test]
fn a_cue_goes_after_the_marks_a_bar_opens_with() {
    let cue = |text: &str, bar: u32, cue: &str| edited(text, ChartAction::SetCue { bar, cue: cue.into() });
    let chart = "Song\n#C 120bpm 4/4\n\nVS 3\n->84bpm ^\"D.S.\" \"Big\" C\nF | G\n";
    let small = cue(chart, 1, "Small");
    assert!(small.contains("\n->84bpm ^\"D.S.\" \"Small\" C\n"), "{small}");
    assert!(
        cue(chart, 1, "^Lift").contains("->84bpm ^\"D.S.\" \"Big\" ^\"Lift\" C\n"),
        "a road sign isn't a cue"
    );
    assert_eq!(cue(&small, 1, ""), chart.replace("\"Big\" ", ""));
    // A bar after another on its line: words in it, an instrument's on a line of its own.
    assert!(cue(chart, 3, "Tag").contains("\nF | \"Tag\" G\n"), "{}", cue(chart, 3, "Tag"));
    assert!(
        cue(chart, 3, "@bass Walk").contains("\nF\n@bass \"Walk\"\nG\n"),
        "{}",
        cue(chart, 3, "@bass Walk")
    );
}

#[test]
fn an_accent_and_a_staccato_go_on_and_come_off_a_chord_its_push_kept() {
    let accented = edited(
        CHART,
        ChartAction::SetArticulation {
            bar: 4,
            beat: 3,
            articulation: Articulation::Accent,
            on: true,
        },
    );
    assert!(accented.contains(">'G"), "{accented}");
    let both = edited(
        &accented,
        ChartAction::SetArticulation {
            bar: 4,
            beat: 3,
            articulation: Articulation::Staccato,
            on: true,
        },
    );
    assert!(both.contains(">.'G"), "{both}");
    let back = edited(
        &both,
        ChartAction::SetArticulation {
            bar: 4,
            beat: 3,
            articulation: Articulation::Accent,
            on: false,
        },
    );
    let back = edited(
        &back,
        ChartAction::SetArticulation {
            bar: 4,
            beat: 3,
            articulation: Articulation::Staccato,
            on: false,
        },
    );
    assert_eq!(back, CHART);
}

#[test]
fn a_new_section_is_its_header_and_empty_bars_where_asked() {
    let added = edited(
        CHART,
        ChartAction::AddSection {
            after: 1,
            name: "Chorus (down)".into(),
            bars: 3,
        },
    );
    let page = crate::page_of(
        &added,
        &tempo_map::TempoMap::constant(
            120.0,
            tempo_map::TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        ),
        "x",
    )
    .expect("a page");
    assert_eq!(page.sections.len(), 3, "{added}");
    assert!(added.contains("\n\nCH 3 (down)\n"), "{added}");
    assert_eq!(page.bars().count(), 7);
    let custom = edited(
        CHART,
        ChartAction::AddSection {
            after: 2,
            name: "Break".into(),
            bars: 2,
        },
    );
    assert!(custom.contains("\n\n[Break] 2\n"), "{custom}");
    let first = edited(
        CHART,
        ChartAction::AddSection {
            after: 0,
            name: "Intro".into(),
            bars: 1,
        },
    );
    assert!(first.contains("4/4\n\nIN 1\n"), "{first}");
}

#[test]
fn the_header_lines_are_written_replaced_and_taken_off() {
    let titled = edited(
        CHART,
        ChartAction::SetHeader {
            field: HeaderField::Title,
            value: "Drive To LA".into(),
        },
    );
    assert!(titled.starts_with("Drive To LA\n#C"), "{titled}");
    let credited = edited(
        &titled,
        ChartAction::SetHeader {
            field: HeaderField::Credit,
            value: "Cody Wright".into(),
        },
    );
    assert!(credited.starts_with("Drive To LA\nTranscribed By Cody Wright\n#C"), "{credited}");
    let counted = edited(
        &credited,
        ChartAction::SetHeader {
            field: HeaderField::CountIn,
            value: "2".into(),
        },
    );
    assert!(counted.contains("4/4\n\nCount 2\n\nVS 2"), "{counted}");
    let recounted = edited(
        &counted,
        ChartAction::SetHeader {
            field: HeaderField::CountIn,
            value: "1".into(),
        },
    );
    assert!(recounted.contains("Count 1\n") && !recounted.contains("Count 2"), "{recounted}");
    let uncounted = edited(
        &recounted,
        ChartAction::SetHeader {
            field: HeaderField::CountIn,
            value: "0".into(),
        },
    );
    assert_eq!(uncounted, credited);
    let uncredited = edited(
        &credited,
        ChartAction::SetHeader {
            field: HeaderField::Credit,
            value: String::new(),
        },
    );
    assert_eq!(uncredited, titled);
}

#[test]
fn a_subtitle_is_written_as_its_own_directive_with_the_title() {
    let chart = "Fire (Nights Out)\nTranscribed By Cody Wright\n#D 120bpm 4/4\n\nVS 1\nG\n";
    let header = crate::header_of(chart);
    assert_eq!((header.title.as_str(), header.subtitle.as_str()), ("Fire", "Nights Out"));
    let subtitled = edited(
        chart,
        ChartAction::SetHeader {
            field: HeaderField::Subtitle,
            value: "Nights Out".into(),
        },
    );
    assert!(
        subtitled.starts_with("Fire\nTranscribed By Cody Wright\n\\title \"Fire\"\n\\subtitle \"Nights Out\"\n#D 120bpm 4/4\n"),
        "{subtitled}"
    );
    assert_eq!(crate::header_of(&subtitled), header, "read back the same");
    let retitled = edited(
        &subtitled,
        ChartAction::SetHeader {
            field: HeaderField::Title,
            value: "Blaze".into(),
        },
    );
    assert!(
        retitled.starts_with("Blaze\nTranscribed By Cody Wright\n\\title \"Blaze\"\n\\subtitle \"Nights Out\"\n"),
        "{retitled}"
    );
    let unsubtitled = edited(
        &retitled,
        ChartAction::SetHeader {
            field: HeaderField::Subtitle,
            value: String::new(),
        },
    );
    assert_eq!(crate::header_of(&unsubtitled).subtitle, "");
    assert!(!unsubtitled.contains("subtitle"), "{unsubtitled}");
    // A title typed over one with its subtitle on the line keeps it.
    let kept = edited(
        chart,
        ChartAction::SetHeader {
            field: HeaderField::Title,
            value: "Blaze - The Band".into(),
        },
    );
    assert!(kept.starts_with("Blaze (Nights Out) - The Band\n"), "{kept}");
}

#[test]
fn a_chart_retitled_keeps_its_subtitle_its_artist_and_its_bars() {
    let chart = "; mine\nFire (Nights Out) - The Band\n#D 120bpm 4/4\n\nVS 1\nG\n";
    assert_eq!(
        crate::retitled(chart, "Fire copy").expect("retitled"),
        chart.replace("Fire (", "Fire copy (")
    );
    assert_eq!(crate::retitled(CHART, " "), Err(ChartRefusal::NoName));
}

#[test]
fn a_section_renamed_with_a_note_keeps_its_kind_and_count() {
    let noted = edited(
        CHART,
        ChartAction::NameSection {
            section: 2,
            name: "Chorus (band in)".into(),
        },
    );
    assert!(noted.contains("\nCH 2 (band in)\n"), "{noted}");
    let again = edited(
        &noted,
        ChartAction::NameSection {
            section: 2,
            name: "Chorus (down)".into(),
        },
    );
    assert!(again.contains("\nCH 2 (down)\n"), "{again}");
    let renamed = edited(
        &again,
        ChartAction::NameSection {
            section: 2,
            name: "Tag".into(),
        },
    );
    assert!(renamed.contains("\n[Tag] 2 (down)\n"), "{renamed}");
}

#[test]
fn words_typed_with_a_place_are_stamped_there() {
    let sung = edited(
        CHART,
        ChartAction::SetLyric {
            bar: 1,
            words: ":2 I know it's been some time".into(),
        },
    );
    assert!(sung.contains("[lyrics lrc]\n@1:2 I know it's been some time\n"), "{sung}");
    let more = edited(
        &sung,
        ChartAction::SetLyric {
            bar: 2,
            words: ":1.5 and more".into(),
        },
    );
    assert!(more.contains("@1:2 I know it's been some time\n@2:1.5 and more\n"), "{more}");
}

#[test]
fn a_section_added_to_a_chart_with_nothing_written_starts_it() {
    let started = edited(
        "",
        ChartAction::AddSection {
            after: 0,
            name: "Intro".into(),
            bars: 2,
        },
    );
    assert_eq!(started, "Untitled\n#C 120bpm 4/4\n\nIN 2\nr1\nr1\n");
    // Whitespace alone is nothing written too.
    assert_eq!(
        edited(
            "\n  \n",
            ChartAction::AddSection {
                after: 0,
                name: "Verse".into(),
                bars: 1
            }
        ),
        "Untitled\n#C 120bpm 4/4\n\nVS 1\nr1\n"
    );
}

#[test]
fn the_first_bars_key_is_the_charts_on_its_header_line() {
    let chart = "Hey!\n#C 120bpm 4/4\n\nCount 1\n\nIN 2\nr1\nr1\n";
    let keyed = edited(chart, ChartAction::SetKey { bar: 1, key: "E".into() });
    assert_eq!(keyed, "Hey!\n#E 120bpm 4/4\n\nCount 1\n\nIN 2\nr1\nr1\n");
    // A key change once written on the first section is taken off.
    let changed = "Hey!\n#C 120bpm 4/4\n\nIN 2 #E\nr1\nr1\n";
    assert_eq!(
        edited(changed, ChartAction::SetKey { bar: 1, key: "Ab".into() }),
        "Hey!\nbAb 120bpm 4/4\n\nIN 2\nr1\nr1\n"
    );
}

#[test]
fn a_split_sections_number_and_letter_are_kept() {
    let chart = "Song\n#E 87bpm 4/4\n\nCH 2\nr1\n\nCH 1\nr1\n";
    assert_eq!(
        edited(
            chart,
            ChartAction::NameSection {
                section: 1,
                name: "Chorus 2A".into()
            }
        ),
        "Song\n#E 87bpm 4/4\n\nCH 2A 2\nr1\n\nCH 1\nr1\n"
    );
    assert_eq!(
        edited(
            chart,
            ChartAction::NameSection {
                section: 2,
                name: "CH 2b".into()
            }
        ),
        "Song\n#E 87bpm 4/4\n\nCH 2\nr1\n\nCH 2B 1\nr1\n"
    );
    // A plain number is the chart's own count; a short kind is its kind.
    assert_eq!(
        edited(
            chart,
            ChartAction::NameSection {
                section: 1,
                name: "Verse 3".into()
            }
        ),
        "Song\n#E 87bpm 4/4\n\nVS 2\nr1\n\nCH 1\nr1\n"
    );
    assert_eq!(
        edited(
            chart,
            ChartAction::NameSection {
                section: 1,
                name: "vs".into()
            }
        ),
        "Song\n#E 87bpm 4/4\n\nVS 2\nr1\n\nCH 1\nr1\n"
    );
}

#[test]
fn rests_put_on_a_bar_with_a_pushed_chord_stay_rests() {
    let chart = "Song\n#E 87bpm 4/4\n\nCH 2\n6m\n1 // '37 //\n";
    let first = edited(chart, ChartAction::SetRest { bar: 2, beat: 1 });
    let second = edited(&first, ChartAction::SetRest { bar: 2, beat: 3 });
    assert_eq!((first.lines().last(), second.lines().last()), (Some("r2 '37 //"), Some("r1")));
}

#[test]
fn a_chord_taken_out_lets_the_one_before_carry_on() {
    let chart = "Song\n#E 87bpm 4/4\n\nCH 2\n6m\n1 / 1 / 1 / '37 /\n";
    let carried = edited(chart, ChartAction::CarryOver { bar: 2, beat: 3 });
    assert_eq!(carried.lines().last(), Some("1 / 1 // '37 /"));
    assert_eq!(
        edit_text(&carried, &ChartAction::CarryOver { bar: 2, beat: 1 }),
        Err(ChartRefusal::NothingToCarry { bar: 2, beat: 1 })
    );
}

#[test]
fn a_section_named_pre_and_its_kind_is_the_charts_own() {
    let chart = "Song\n#D 120bpm 4/4\n\nPRE 1\nG\n";
    let named = |name: &str| {
        edited(
            chart,
            ChartAction::NameSection {
                section: 1,
                name: name.into(),
            },
        )
        .lines()
        .nth(3)
        .map(str::to_owned)
    };
    assert_eq!(named("PRE-CH").as_deref(), Some("PRE-CH 1"));
    assert_eq!(named("Pre-Verse").as_deref(), Some("PRE-VS 1"));
    assert_eq!(named("Pre-chorus").as_deref(), Some("PRE 1"));
}

#[test]
fn a_fermata_and_a_stop_are_written_after_the_chord_and_taken_off_again() {
    let chart = "Song\n#D 120bpm 4/4\n\nCH 2\n6m7\n4maj7_8 4maj7_8 4maj7_2.\n";
    let stopped = edited(
        chart,
        ChartAction::SetArticulation {
            bar: 1,
            beat: 1,
            articulation: Articulation::Stop,
            on: true,
        },
    );
    assert_eq!(stopped.lines().nth(4), Some("6m7 !STOP"));
    assert_eq!(crate::articulations_at(&stopped, 1, 1), vec![Articulation::Stop]);
    let held = edited(
        chart,
        ChartAction::SetArticulation {
            bar: 2,
            beat: 2,
            articulation: Articulation::Fermata,
            on: true,
        },
    );
    assert_eq!(held.lines().last(), Some("4maj7_8 4maj7_8 4maj7_2. \\fermata"), "{held}");
    let hit = edited(
        &held,
        ChartAction::SetArticulation {
            bar: 2,
            beat: 1,
            articulation: Articulation::Marcato,
            on: true,
        },
    );
    assert_eq!(hit.lines().last(), Some("4maj7_8 \\marcato 4maj7_8 4maj7_2. \\fermata"), "{hit}");
    assert_eq!(crate::articulations_at(&hit, 2, 1), vec![Articulation::Marcato]);
    let back = edited(
        &stopped,
        ChartAction::SetArticulation {
            bar: 1,
            beat: 1,
            articulation: Articulation::Stop,
            on: false,
        },
    );
    assert_eq!(back.lines().nth(4), Some("6m7"));
}

#[test]
fn a_second_verse_is_a_lane_of_its_own_under_the_first() {
    let sing = |text: &str, bar: u32, words: &str| edited(text, ChartAction::SetLyric { bar, words: words.into() });
    let first = sing(&sing(CHART, 1, "First I went"), 2, "to the sea");
    let both = sing(&sing(&first, 1, "2. Then I came"), 2, "2. :3 with the rain");
    let lanes = "F\n[lyrics lrc]\n@1 First I went\n@2 to the sea\n[lyrics 2]\n@1 Then I came\n@2:3 with the rain\n\nCH 2\n";
    assert!(both.contains(lanes), "{both}");
    let page = crate::page_of(
        &both,
        &tempo_map::TempoMap::constant(
            120.0,
            tempo_map::TimeSignature {
                numerator: 4,
                denominator: 4,
            },
        ),
        "x",
    )
    .expect("a page");
    let bar = page.bar(2).unwrap();
    assert_eq!(
        (bar.lyric.as_deref(), bar.verses.as_slice()),
        (Some("to the sea"), &[(2, "with the rain".to_owned())][..])
    );

    // Typed with a beat selected, the place is there before the verse is.
    assert_eq!(sing(&sing(&first, 1, "2. Then I came"), 2, ":3 2. with the rain"), both);

    // Retyping one verse leaves the other.
    let retyped = sing(&both, 1, "Once I went");
    assert!(
        retyped.contains("@1 Once I went\n@2 to the sea\n[lyrics 2]\n@1 Then I came\n"),
        "{retyped}"
    );
    // A bar put in or taken out moves the words of both.
    let longer = edited(&both, ChartAction::AddBar { after: 1 });
    assert!(
        longer.contains("@3 to the sea\n[lyrics 2]\n@1 Then I came\n@3:3 with the rain\n"),
        "{longer}"
    );
    let shorter = edited(&both, ChartAction::RemoveBar { bar: 1 });
    assert!(
        shorter.contains("[lyrics lrc]\n@1 to the sea\n[lyrics 2]\n@1:3 with the rain\n\nCH 2\n"),
        "{shorter}"
    );
    // Its words taken off one by one, the verse goes.
    let gone = sing(&sing(&both, 1, "2. -"), 2, "2.");
    assert_eq!(gone, first);

    // No verse 3 without a second.
    let refused = edit_text(
        &first,
        &ChartAction::SetLyric {
            bar: 1,
            words: "3. Last".into(),
        },
    );
    assert_eq!(
        refused,
        Err(ChartRefusal::CannotEdit {
            bar: 1,
            why: "its section has no verse 2 yet".into()
        })
    );
}

#[test]
fn a_bar_of_seven_with_one_chord_takes_another() {
    let chart = "Song\n#G 97bpm 7/8\n\nVS 2\nG\nC // D /////\n";
    let split = edited(
        chart,
        ChartAction::SetChord {
            bar: 1,
            beat: 5,
            chord: "Em".into(),
        },
    );
    assert!(split.contains("\nG //// Em ///\n"), "{split}");
    let tempo = tempo_map::TempoMap::constant(
        97.0,
        tempo_map::TimeSignature {
            numerator: 7,
            denominator: 8,
        },
    );
    let page = crate::page_of(&split, &tempo, "x").expect("a page");
    let starts = |bar: u32| {
        page.bar(bar).map(|bar| {
            bar.slots
                .iter()
                .filter(|slot| matches!(slot.kind, chart::SlotKind::Chord { .. }))
                .map(|slot| slot.at / bar.beat_ticks() + 1)
                .collect::<Vec<_>>()
        })
    };
    assert_eq!((starts(1), starts(2)), (Some(vec![1, 5]), Some(vec![1, 3])));
}

#[test]
fn a_clef_goes_on_the_header_line_and_comes_off_it() {
    let clef = |value: &str| ChartAction::SetHeader {
        field: HeaderField::Clef,
        value: value.into(),
    };
    let treble = edited(CHART, clef("treble"));
    assert!(treble.starts_with("Song\n#C 120bpm 4/4 treble\n\nVS 2"), "{treble}");
    assert_eq!(crate::header_of(&treble).clef, "treble");
    let alto = edited(&treble, clef("alto"));
    assert!(alto.starts_with("Song\n#C 120bpm 4/4 alto\n"), "{alto}");
    assert_eq!(edited(&alto, clef("")), CHART);
    let drums = edited(&alto, clef("percussion"));
    assert!(drums.starts_with("Song\n#C 120bpm 4/4 percussion\n"), "{drums}");
    assert_eq!(crate::header_of(&drums.replace("percussion", "perc")).clef, "percussion");
    let bare = "Song\nTranscribed By Me\n\nVS 1\nG\n";
    let named = edited(bare, clef("treble"));
    assert!(named.starts_with("Song\nTranscribed By Me\n4/4 treble\n\nVS 1"), "{named}");
    assert_eq!(
        edit_text(CHART, &clef("soprano")),
        Err(ChartRefusal::NotAMark {
            why: "a chart's clef is bass, treble, alto, tenor or percussion".into()
        })
    );
    assert_eq!(crate::header_of("Song\n\nVS 1\nbass\n").clef, "", "a cue's word isn't the clef");
}

/// Chords typed under a title and nothing more: bars, words, a key and a
/// section's name go on them as on any other.
#[test]
fn bars_under_no_section_are_edited_like_any_others() {
    let bare = "Song\n#C 120bpm 4/4\n\nC\nF\nG\n\nAm\nF\n";
    assert_eq!(
        edited(
            bare,
            ChartAction::NameSection {
                section: 1,
                name: "Verse".into()
            }
        ),
        bare.replacen("C\nF\nG", "VS\nC\nF\nG", 1)
    );
    assert_eq!(
        edited(bare, ChartAction::SetKey { bar: 1, key: "D".into() }),
        bare.replace("#C", "#D")
    );
    let read = |text: &str| {
        keyflow_lang::text::chart::parse_chart(text)
            .expect("reads")
            .sections
            .iter()
            .map(|s| s.measures().len())
            .sum::<usize>()
    };
    let added = edited(bare, ChartAction::AddBar { after: 3 });
    assert_eq!(read(&added), read(bare) + 1, "{added}");
    assert_eq!(edited(&added, ChartAction::RemoveBar { bar: 4 }), bare);
    // A section before them would take them in: refused, with why.
    let before = edit_text(
        bare,
        &ChartAction::AddSection {
            after: 0,
            name: "Intro".into(),
            bars: 2,
        },
    );
    assert!(before.is_err(), "{before:?}");
}

#[test]
fn two_bars_become_one_sign_for_the_two_before_them_and_are_written_out_again() {
    let sign = |bar, on| ChartAction::SetBarMark {
        bar,
        mark: BarMark::RepeatBars { bars: 2 },
        on,
    };
    let chart = "Made Up\n#C 100bpm 4/4\n\nVS 4\nC | F | G | Am\n";
    let signed = edited(chart, sign(3, true));
    assert!(signed.ends_with("C | F | %%\n"), "{signed}");
    assert_eq!(crate::bar_marks(&signed, 3), [BarMark::RepeatBars { bars: 2 }]);
    // From either of its bars.
    for bar in [3, 4] {
        assert!(edited(&signed, sign(bar, false)).ends_with("C | F | C | F\n"));
    }
    // Written by beats, it stays so.
    let beats = "Made Up\n#C 100bpm 4/4\n\nVS 4\nC F G Am\n";
    let by_beats = edited(beats, sign(3, true));
    assert!(by_beats.ends_with("C F %%\n"), "{by_beats}");
    assert!(edited(&by_beats, sign(3, false)).ends_with("C F C F\n"));
    // It needs two bars before it, and two to stand for.
    for bar in [1, 2, 4] {
        assert!(crate::edit_text(chart, &sign(bar, true)).is_err(), "{bar}");
    }
}

#[test]
fn bars_under_a_sign_keep_their_music_when_a_bar_they_repeat_changes() {
    let chart = "Made Up\n#C 100bpm 4/4\n\nVS 4\nC | F | %%\n";
    let changed = edited(
        chart,
        ChartAction::SetChord {
            bar: 1,
            beat: 1,
            chord: "Dm".into(),
        },
    );
    let page = crate::page_of(&changed, &tempo_map::TempoMap::default(), "Made Up").unwrap();
    let first = |bar: usize| match &page.sections[0].bars[bar].slots[0].kind {
        chart::SlotKind::Chord { symbol, .. } => symbol.clone(),
        other => format!("{other:?}"),
    };
    assert_eq!([first(0), first(1), first(2), first(3)], ["Dm", "F", "C", "F"], "{changed}");
}

#[test]
fn a_setting_of_the_page_is_one_line_of_the_header_written_changed_and_taken_off() {
    const SONG: &str = "Drive\n#C 120bpm 4/4\n\nVS 2\nC | F\n";
    let set = |text: &str, field, value: &str| {
        edited(
            text,
            ChartAction::SetHeader {
                field,
                value: value.into(),
            },
        )
    };
    for (field, value, line, shown) in [
        (HeaderField::Swing, "triplet", "\\swing = triplet\n", "triplet"),
        (HeaderField::StaffSize, "110", "\\staff_size = 110\n", "110"),
        (HeaderField::BarsPerLine, "6", "\\bars_per_line = 6\n", "6"),
        (HeaderField::Paper, "Letter", "\\paper = letter\n", "letter"),
        (HeaderField::Footer, "Second set", "\\footer = \"Second set\"\n", "Second set"),
        (HeaderField::CourtesySigns, "false", "\\courtesy_signs = false\n", "false"),
        (HeaderField::Fretboards, "guitar", "\\fretboards = guitar\n", "guitar"),
        (
            HeaderField::Frets,
            "C x32010, G/B x20033",
            "\\frets = \"C x32010, G/B x20033\"\n",
            "C x32010, G/B x20033",
        ),
        (HeaderField::Footer, "-", "\\footer = \"\"\n", "-"),
    ] {
        let on = set(SONG, field, value);
        assert_eq!(on, SONG.replace("4/4\n", &format!("4/4\n{line}")), "{field:?}");
        assert_eq!(crate::setting_of(&on, field), shown);
        assert_eq!(set(&on, field, ""), SONG, "{field:?} taken off");
    }
    // Written by hand another way: changed where it stands.
    let by_hand = SONG.replace("4/4\n", "4/4\n\\swing 0.6\n");
    assert_eq!(crate::setting_of(&by_hand, HeaderField::Swing), "0.6");
    assert_eq!(set(&by_hand, HeaderField::Swing, "straight"), SONG);
    let refused = edit_text(
        SONG,
        &ChartAction::SetHeader {
            field: HeaderField::StaffSize,
            value: "9000".into(),
        },
    );
    assert!(matches!(refused, Err(ChartRefusal::NotAMark { .. })), "{refused:?}");
}

#[test]
fn a_rest_is_held_by_a_fermata_and_by_nothing_else() {
    let chart = "Song\n#D 120bpm 4/4\n\nCH 2\nD_2 r4 r4\nG\n";
    let set = |on, articulation| ChartAction::SetArticulation {
        bar: 1,
        beat: 3,
        articulation,
        on,
    };
    let held = edited(chart, set(true, Articulation::Fermata));
    assert_eq!(held.lines().nth(4), Some("D_2 r4 \\fermata r4"));
    assert_eq!(crate::articulations_at(&held, 1, 3), vec![Articulation::Fermata]);
    assert_eq!(crate::articulations_at(&held, 1, 1), Vec::new(), "the chord before it isn't");
    // Another edit of the bar keeps it.
    let chord = ChartAction::SetChord {
        bar: 1,
        beat: 1,
        chord: "Em".into(),
    };
    assert_eq!(edited(&held, chord).lines().nth(4), Some("Em_2 r4 \\fermata r4"));
    let off = edited(&held, set(false, Articulation::Fermata));
    assert!(!off.contains("fermata"), "{off}");
    assert!(crate::edit_text(chart, &set(true, Articulation::Accent)).is_err());
}

/// A page setting goes in the header, over the count-in: under `Count 1` it
/// would be the count-in's.
#[test]
fn a_page_setting_goes_over_the_count_in() {
    let text = "Lantern Marks - Studio\n#G 100bpm 4/4\n\nCount 1\n\nVS 2\nG\nC\n";
    let chart = keyflow_lang::text::chart::read_chart(text).expect("it reads");
    let made = crate::lines::set_header(text, &chart, chart::HeaderField::Footer, "First draft").expect("a footer");
    assert_eq!(made, text.replace("4/4\n", "4/4\n\\footer = \"First draft\"\n"));
    let read = keyflow_lang::text::chart::read_chart(&made).expect("it reads");
    assert_eq!(read.settings.footer().as_deref(), Some("First draft"));
}

#[test]
fn a_chart_nobody_has_named_is_named_above_what_it_begins_with() {
    let chart = "#C 120bpm 4/4\n\nVS 4\nr1\nr1\nr1\nr1\n";
    assert_eq!(crate::header_of(chart).title, "", "its key line is no title");
    assert_eq!(crate::header_of("A\n#C 120bpm 4/4\n\nVS 1\nG\n").title, "A", "a letter alone is");
    let set = |text: &str, field, value: &str| {
        edited(
            text,
            ChartAction::SetHeader {
                field,
                value: value.into(),
            },
        )
    };
    assert_eq!(
        set(chart, HeaderField::Title, "Blaze - The Band"),
        format!("Blaze - The Band\n{chart}")
    );
    let bass = set(chart, HeaderField::Clef, "bass");
    assert_eq!(bass, chart.replace("4/4", "4/4 bass"));
    assert_eq!(crate::header_of(&bass).clef, "bass");
    // Named after, what was set is kept.
    let named = set(&bass, HeaderField::Title, "Blaze");
    assert_eq!(
        (named.as_str(), crate::header_of(&named).clef.as_str()),
        (format!("Blaze\n{bass}").as_str(), "bass")
    );
}

#[test]
fn a_chart_named_by_a_fraction_keeps_its_name() {
    let named = edited(
        "#C 120bpm 4/4\n\nVS 2\nC\nF\n",
        ChartAction::SetHeader {
            field: HeaderField::Title,
            value: "24/7".into(),
        },
    );
    assert_eq!(named, "24/7\n#C 120bpm 4/4\n\nVS 2\nC\nF\n");
    assert_eq!(crate::header_of(&named).title, "24/7");
}

#[test]
fn a_chart_named_as_music_is_written_has_its_name_in_quotes() {
    let set = |text: &str, field, value: &str| {
        edited(
            text,
            ChartAction::SetHeader {
                field,
                value: value.into(),
            },
        )
    };
    let chart = "Fire\n#C 120bpm 4/4\n\nVS 2\nC\nF\n";
    for name in ["Chorus", "7/8", "; Hush", "Intro 4"] {
        let named = set(chart, HeaderField::Title, name);
        assert_eq!(named, chart.replace("Fire", &format!("\"{name}\"")));
        assert_eq!(crate::header_of(&named).title, name);
        assert_eq!(
            crate::retitled(&named, "Blaze").as_deref(),
            Ok(chart.replace("Fire", "Blaze").as_str())
        );
        let subtitled = set(&named, HeaderField::Subtitle, "live");
        let read = crate::header_of(&subtitled);
        assert_eq!((read.title, read.subtitle), (name.to_owned(), "live".to_owned()));
    }
    let brackets = "(I Can't Get No) Satisfaction";
    assert_eq!(set(chart, HeaderField::Title, brackets), chart.replace("Fire", brackets));
    // One no line has named yet, too.
    let named = set("#C 4/4\n\nVS 1\nC\n", HeaderField::Title, "Bridge");
    assert_eq!(named, "\"Bridge\"\n#C 4/4\n\nVS 1\nC\n");
}
