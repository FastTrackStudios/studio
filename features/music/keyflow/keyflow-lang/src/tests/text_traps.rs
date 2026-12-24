//! Places where a chart said one thing and was read as another, with no word
//! of it.

use crate::text::chart::parse_chart;

/// Each section's name and its bars' chords, as read.
fn read(body: &str) -> Vec<(String, Vec<String>)> {
    let chart = parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\n{body}\n")).unwrap();
    chart
        .sections
        .iter()
        .filter(|section| !section.measures().is_empty())
        .map(|section| {
            let bars = section.measures().iter().map(|bar| {
                bar.chords
                    .iter()
                    .map(|chord| {
                        format!("{}={}", chord.full_symbol, {
                            use chord_chart::time::MusicalPositionExt as _;
                            chord.duration.to_beats(chord_chart::time::TimeSignature::new(
                                u32::from(bar.time_signature.0),
                                u32::from(bar.time_signature.1),
                            ))
                        })
                    })
                    .collect::<Vec<_>>()
                    .join(" ")
            });
            (section.section.display_name(), bars.collect())
        })
        .collect()
}

fn sections(all: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
    all.iter()
        .map(|(name, bars)| ((*name).to_owned(), bars.iter().map(|bar| (*bar).to_owned()).collect()))
        .collect()
}

/// `[Chords]` alone names a track; with a bar count it names a section.
#[test]
fn a_section_named_for_its_chords_is_a_section() {
    assert_eq!(
        read("[Chords In] 2\nC | F\n\nVS 2\nG | C"),
        sections(&[("Chords In", &["C=4", "F=4"]), ("Verse", &["G=4", "C=4"])])
    );
    assert_eq!(
        read("VS 2\nC | F\n\n[Rhythm Break] 1\nG"),
        sections(&[("Verse", &["C=4", "F=4"]), ("Rhythm Break", &["G=4"])])
    );
    assert_eq!(read("VS 2\n[chords]\nC | F"), sections(&[("Verse", &["C=4", "F=4"])]));
}

#[test]
fn a_semicolon_in_a_cue_is_the_cues() {
    let chart = parse_chart("Song - Nobody\n120bpm 4/4 #C\n\nVS 2\n\"Vox; drums in\" C | r1 ; stops here\n").unwrap();
    let bars = chart.sections[0].measures();
    assert_eq!(bars.len(), 2);
    let said = |bar: &crate::text::chart::types::Measure| {
        bar.staff_text
            .iter()
            .map(|text| text.text.clone())
            .chain(bar.text_cues.iter().map(|cue| cue.text.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&bars[0]), ["Vox; drums in"]);
    // In a bar of layers too, where the same sign sets them apart.
    let chart = parse_chart("Song - Nobody\n120bpm 4/4 #C\n\nVS 1\n<< \"In; out\" C ; m{ C:4 D:4 E:2 } >>\n").unwrap();
    let bar = &chart.sections[0].measures()[0];
    assert_eq!((said(bar), bar.melodies.len()), (vec!["In; out".to_owned()], 1));
}

#[test]
fn a_comment_is_one_whatever_it_ends_with() {
    let two = sections(&[("Verse", &["C=4", "F=4"])]);
    for body in [
        "; a note; and more;\nVS 2\nC | F",
        "VS 2\nC | F ; four bars; or so;",
        "; m{ C:4 } goes here\nVS 2\nC | F",
    ] {
        assert_eq!(read(body), two, "{body}");
    }
    // The layers of a bar over several lines are still set apart by it.
    let chart = parse_chart("Song - Nobody\n120bpm 4/4 #C\n\nVS 1\n<<\nC ;\nm{ C:4 D:4 E:2 }\n>>\n").unwrap();
    assert_eq!(chart.sections[0].measures()[0].melodies.len(), 1);
}

#[test]
fn one_bar_of_five_holds_five_beats_of_slashes() {
    assert_eq!(
        read("VS 2\n!T5/4 C#m / B / A / G#m / D /\nE"),
        sections(&[("Verse", &["C#m=1 B=1 A=1 G#m=1 D=1", "E=4"])])
    );
    assert_eq!(
        read("VS 2\n!T5/4 C#m // B / A / D /\nE"),
        sections(&[("Verse", &["C#m=2 B=1 A=1 D=1", "E=4"])])
    );
    // Over in one bar, on the same line as what follows it.
    assert_eq!(
        read("VS 3\nE !T2/4 C / D / E // F //"),
        sections(&[("Verse", &["E=4", "C=1 D=1", "E=2 F=2"])])
    );
}

/// The `~` before a barline took a share of the bar, and was no tie.
#[test]
fn a_tie_before_a_barline_is_one() {
    let bars = |text: &str| {
        parse_chart(&format!("Song - Nobody\n120bpm 4/4 #C\n\nVS 2\n{text}\n"))
            .unwrap()
            .sections[0]
            .measures()
            .iter()
            .map(|bar| {
                bar.chords
                    .iter()
                    .map(|chord| (chord.full_symbol.clone(), chord.rhythm.clone()))
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(bars("F_2. C_4 ~ | C_8 G_4. F_2"), bars("F_2. C_4 ~ C_8 G_4. F_2"));
    assert_ne!(bars("F_2. C_4 ~ | C_8 G_4. F_2"), bars("F_2. C_4 | C_8 G_4. F_2"));
}

/// `PRE` and `POST` alone are the chorus's, and their headers say all that
/// any section's does: a note, a key, another section's bars.
#[test]
fn a_pre_is_a_section_like_any_other() {
    let header = |line: &str| {
        let chart = parse_chart(&format!(
            "Song - Nobody\n120bpm 4/4 #C\n\nCH 2\nC | F\n\n{line}\nG | Am\n\nVS 1\nC\n"
        ))
        .unwrap();
        let section = &chart.sections[1];
        (
            section.section.section_type.abbreviation(),
            section.section.comment.clone(),
            section.measures().len(),
        )
    };
    let is = |name: &str, note: Option<&str>| (name.to_owned(), note.map(str::to_owned), 2);
    assert_eq!(header("PRE 2"), is("PRE-CH", None));
    assert_eq!(header("PRE 2 (build)"), is("PRE-CH", Some("build")));
    assert_eq!(header("Pre Chorus 2 (build)"), is("PRE-CH", Some("build")));
    assert_eq!(header("PRE VS 2"), is("PRE-VS", None));
    assert_eq!(header("POST 2 (half time)"), is("POST-CH", Some("half time")));
    let keyed = parse_chart("Song - Nobody\n120bpm 4/4 #C\n\nCH 2\nC | F\n\nPRE 2 #D\nD | G\n\nPOST 2 = CH\n").unwrap();
    assert_eq!(keyed.key_changes.len(), 1);
    assert_eq!(keyed.sections[2].measures().len(), 2);
}
