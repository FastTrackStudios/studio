//! How a chord may be typed, and the one way each is printed.

use crate::text::chart::parse_chart;

/// `(typed, printed)`.
const SPELLINGS: &[(&str, &str)] = &[
    ("C", "C"),
    ("Cmaj", "C"),
    ("Cm", "Cm"),
    ("Cmin", "Cm"),
    ("C-", "Cm"),
    ("Cdim", "Cdim"),
    ("C+", "C+"),
    ("Caug", "C+"),
    ("C5", "C5"),
    ("Csus", "Csus4"),
    ("Csus2", "Csus2"),
    ("C6", "C6"),
    ("Cm6", "Cm6"),
    ("Cmin6", "Cm6"),
    ("C6/9", "C6/9"),
    ("C69", "C6/9"),
    ("Cm69", "Cm6/9"),
    ("C69/G", "C6/9/G"),
    ("C7+", "C7#5"),
    ("C(no3)", "Cno3"),
    ("C7(no5)", "C7no5"),
    ("Cmaj9(no3)", "Cmaj9no3"),
    ("C7(b9)(#11)", "C7b9#11"),
    ("Cm6/9", "Cm6/9"),
    ("C6/9/G", "C6/9/G"),
    ("Cadd9", "Cadd9"),
    ("Cmadd9", "Cmadd9"),
    ("C7", "C7"),
    ("Cm7", "Cm7"),
    ("Cmin7", "Cm7"),
    ("C-7", "Cm7"),
    ("Cdim7", "Cdim7"),
    ("Cm7b5", "Cm7b5"),
    ("Cø7", "Cm7b5"),
    ("Caug7", "C+7"),
    ("C9", "C9"),
    ("C11", "C11"),
    ("C13", "C13"),
    ("Cm9", "Cm9"),
    ("Cm11", "Cm11"),
    ("Cm13", "Cm13"),
    ("C7sus", "C7sus4"),
    ("C7sus4", "C7sus4"),
    ("C9sus", "C9sus4"),
    ("C13sus", "C13sus4"),
    ("Cmaj7", "Cmaj7"),
    ("CMaj7", "Cmaj7"),
    ("CM7", "Cmaj7"),
    ("C△7", "Cmaj7"),
    ("CΔ7", "Cmaj7"),
    ("C△", "Cmaj7"),
    ("Cmaj9", "Cmaj9"),
    ("CM9", "Cmaj9"),
    ("Cmaj11", "Cmaj11"),
    ("Cmaj13", "Cmaj13"),
    ("Cmaj7#11", "Cmaj7#11"),
    ("CM7#11", "Cmaj7#11"),
    ("C△7#11", "Cmaj7#11"),
    ("Cmaj7(#11)", "Cmaj7#11"),
    ("Cmaj#11", "Cmaj7#11"),
    ("Cmaj9#11", "Cmaj9#11"),
    ("Cmaj13#11", "Cmaj13#11"),
    ("Cmaj7b5", "Cmaj7b5"),
    ("Cmaj7#5", "Cmaj7#5"),
    ("Cmaj7#11/G", "Cmaj7#11/G"),
    ("Cmaj9/E", "Cmaj9/E"),
    ("CmMaj7", "CmMaj7"),
    ("CmM7", "CmMaj7"),
    ("Cm(maj7)", "CmMaj7"),
    ("Cmmaj7", "CmMaj7"),
    ("CminMaj7", "CmMaj7"),
    ("CmMaj9", "CmMaj9"),
    ("Cm(maj9)", "CmMaj9"),
    ("Cm/maj7", "CmMaj7"),
    ("Cma7", "Cmaj7"),
    ("Cmi7", "Cm7"),
    ("CmMaj7/Eb", "CmMaj7/Eb"),
    ("C7b5", "C7b5"),
    ("C7#5", "C7#5"),
    ("C7b9", "C7b9"),
    ("C7#9", "C7#9"),
    ("C7(#9)", "C7#9"),
    ("C7#11", "C7#11"),
    ("C7b13", "C7b13"),
    ("C7b9b13", "C7b9b13"),
    ("C7#5#9", "C7#5#9"),
    ("C7b5b9", "C7b5b9"),
    ("C9#11", "C9#11"),
    ("C13b9", "C13b9"),
    ("C13#11", "C13#11"),
    ("C13(#11)", "C13#11"),
    ("C7alt", "C7alt"),
    ("Calt", "C7alt"),
    ("C/E", "C/E"),
    ("Cm7/Bb", "Cm7/Bb"),
    ("F#m7b5/C", "F#m7b5/C"),
    ("Bbmaj7#11", "Bbmaj7#11"),
];

/// Whatever a chord is typed as, the chart prints it whole and one way, and
/// what it prints reads back as the same chord.
#[test]
fn every_spelling_prints_the_whole_chord() {
    let printed = |chord: &str| {
        let chart = parse_chart(&format!("Lantern Song - Test\n#C 96bpm 4/4\n\nVS 1\n{chord}\n")).map_err(|why| why.to_string())?;
        let measure = &chart.sections[0].measures()[0];
        Ok::<_, String>(measure.chords.iter().map(|c| c.full_symbol.clone()).collect::<Vec<_>>().join(" "))
    };
    let mut wrong = Vec::new();
    for (typed, wanted) in SPELLINGS {
        for typed in [typed, wanted] {
            match printed(typed) {
                Ok(got) if got == *wanted => {}
                got => wrong.push(format!("{typed}: {got:?}, not {wanted}")),
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong\n{}", wrong.len(), wrong.join("\n"));
}
