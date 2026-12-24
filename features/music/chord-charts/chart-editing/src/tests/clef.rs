use chart::ChartRefusal;

use crate::{part_of, section_clef};

const RIFF: &str = "Made Up - Nobody\n#C 100bpm 4/4 treble\n\nVS 2\nC\nF\n\nCH 1 \"Riff\"\nm{ C:34 D:34 E:34 F:34 }\n\nVS\n";

fn clefs(text: &str) -> Vec<&'static str> {
    let chart = keyflow_lang::text::chart::parse_chart(text).unwrap();
    let own = chart.clef();
    assert_eq!(
        chart.sections.iter().map(|section| section.measures().len()).collect::<Vec<_>>(),
        [2, 1, 2],
        "{text}"
    );
    chart.sections.iter().map(|section| section.clef.unwrap_or(own).word()).collect()
}

#[test]
fn one_section_is_written_in_a_clef_of_its_own() {
    let bass = section_clef(RIFF, 2, "bass").unwrap();
    assert!(bass.contains("CH 1 \"Riff\"\n\\clef bass\nm{"), "{bass}");
    assert_eq!(clefs(&bass), ["treble", "bass", "treble"]);
    let alto = section_clef(&bass, 2, "alto").unwrap();
    assert_eq!(clefs(&alto), ["treble", "alto", "treble"]);
    assert_eq!(
        section_clef(&alto, 2, "treble").unwrap(),
        RIFF,
        "the chart's own clef takes the section's away"
    );
    // The last section, said by its header alone: still the verse again.
    assert_eq!(clefs(&section_clef(RIFF, 3, "bass").unwrap()), ["treble", "treble", "bass"]);
}

#[test]
fn a_clef_or_a_section_there_is_none_of_is_refused() {
    assert_eq!(section_clef(RIFF, 4, "bass"), Err(ChartRefusal::NoSuchSection { section: 4 }));
    assert!(section_clef(RIFF, 1, "soprano").is_err());
    assert!(section_clef("Made Up\n#C\n\nC F G C\n", 1, "bass").is_err());
}

#[test]
fn a_part_that_reads_treble_is_in_it_all_through() {
    let bass = section_clef(RIFF, 2, "bass").unwrap();
    assert_eq!(clefs(&part_of(&bass, &[2], "B♭ part", true).unwrap().text), ["treble"; 3]);
    assert_eq!(
        clefs(&part_of(&bass, &[2], "Capo 2", false).unwrap().text),
        ["treble", "bass", "treble"]
    );
}
