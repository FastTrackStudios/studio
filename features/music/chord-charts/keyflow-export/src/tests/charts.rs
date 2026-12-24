//! The charts every test runs over: the four fixtures, and one made-up chart
//! for each kind of thing a chart can hold.

use chart_midi::shape::Feature;

/// A chart, and what a trip through MusicXML writes another way: the facts
/// that then differ, with why.
pub(super) struct Case {
    pub name: &'static str,
    pub text: &'static str,
    pub differs: &'static [Feature],
}

const fn same(name: &'static str, text: &'static str) -> Case {
    Case { name, text, differs: &[] }
}

pub(super) const CASES: &[Case] = &[
    Case {
        name: "harbor-lights",
        text: include_str!("../../../../keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf"),
        // A display setting, a space after a section's name, and a line's
        // `x2` written out twice.
        differs: &[Feature::Setting, Feature::Section, Feature::Repeat],
    },
    Case {
        name: "paper-boats",
        text: include_str!("../../../../keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"),
        // A tie's far side is said too: `G:42~ | ~G:41`.
        differs: &[Feature::Melody],
    },
    Case {
        name: "steady-ground",
        text: include_str!("../../../../keyflow/keyflow-lang/fixtures/charts/steady-ground.kf"),
        // Numbers come back as letters, pulls as the values they're written
        // with, and a held word's line on the word.
        differs: &[Feature::Chord, Feature::Rhythm, Feature::Push, Feature::Lyrics],
    },
    same(
        "two-roads",
        include_str!("../../../../keyflow/keyflow-lang/fixtures/charts/two-roads.kf"),
    ),
    same(
        "header",
        "Made Up (The Small Print) - Nobody Real, Some Writer\nTranscribed By A Bot\n#Eb 96bpm 3/4 bass\n\nVS\nEb Ab Bb7 Eb\n",
    ),
    same("swing", "Loose - Nobody\n#C 120bpm 4/4 treble\n\\swing 0.6667\n\nVS\nC F G C\n"),
    same(
        "feels",
        "Both - Nobody\n#C 120bpm 4/4 treble\n\\swing 0.6667\n\nVS\nC F\n^\"Straight\" G C\n\nCH\nF G\n^\"Swing\" C F\n",
    ),
    same("a-later-swing", "Late - Nobody\n#C 120bpm 4/4 treble\n\nVS\nC F\n^\"Swing\" G C\n"),
    same(
        "symbols",
        "Symbols - Nobody\n#C 100bpm 4/4 treble\n\nVS\nC Cm C7 Cmaj7\nCm7 Cm9 Cm7b5 Cdim\nCdim7 Caug Caug7 Csus4\nCsus2 C7sus4 C9sus4 C13sus4\n\
         Cadd9 Cmadd9 C6 Cm6\nC9 C11 C13 Cmaj9\nCmaj13 Cm11 CmMaj7 C7b5\nC7#5 C7b9 C7#9 C7#11\nC7b13 C7b9b13 Cmaj7#11 C5\nC9#11 C13b9 C/E Cm7/Bb\n\
         F#m7b5 Bbmaj7/D Cadd4 Cadd11\nCmaj7sus4 Cm9b5 C7(b9,#9) Gb/Bb\n",
    ),
    same(
        "rhythm",
        "Rhythm - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG_2. r4\nG_8 r8 C_4 D_2\nr2 G_16 C_16 D_8 G_4\nC_4t D_4t G_4t C_8t D_8t G_8t D_4\nG_4 C_2 ~ C_4\nG_4. C_8 ~ C_2\n\
         G / C /// \nG // ~ G_4 D_4\n",
    ),
    same(
        "pushes",
        "Pushes - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG // 'C //\nG / 'C / 'D //\nG 'C\nG // ''D //\nG_2. r4 'C D\n",
    ),
    Case {
        name: "pulls",
        text: "Pulls - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG C'\nG // D' //\n",
        // A pull is heard late: written as the values that make it.
        differs: &[Feature::Chord, Feature::Rhythm, Feature::Push],
    },
    same(
        "marks",
        "Marks - Nobody\n#G 100bpm 4/4 treble\n\nVS\n>G_4 .C_4 D_2 \\marcato\n>G // C //\nG_1 \\fermata\n!STOP G C // D // !STOP\n",
    ),
    same(
        "dynamics",
        "Loud - Nobody\n#G 100bpm 4/4 treble\n\nVS\ndyn p\nhairpin < 1..4\nG C\ndyn f@3\nD G\ndyn mf above\nhairpin > 2..+1:3\nC D\nhairpin < 1..+2\nG C D\ndyn sfz\nG\n",
    ),
    same(
        "cues",
        "Words - Nobody\n#G 100bpm 4/4 treble\n\nVS\n\"Below\" G ^\"Above\" C\n@guitar \"Hook\"\nD\n@drums \"Fill\"\nG // \"Halfway\" C //\n",
    ),
    same(
        "repeats",
        "Again - Nobody\n#G 100bpm 4/4 treble\n\nVS\n|: G | C :|\n\nCH\n|: G | [1] D :| [2] G |\n\nBR\n|: C | D :|x4\n\nOUT\n|: G | C | [1,2] D :| [3] G |\n",
    ),
    same(
        "jumps",
        "Roads - Nobody\n#G 100bpm 4/4 treble\n\nIN\nG\n\nVS\n^\"Segno\" G C\n^\"To Coda\" D G\n^\"D.S. al Coda\" C\n\n[Coda]\n^\"Coda\" G D\n",
    ),
    same(
        "fine",
        "Home - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG C\n^\"Fine\" G\n\nBR\nD\n^\"D.C. al Fine\" D7\n",
    ),
    same("simile", "Same - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG % C %\n"),
    same(
        "rests",
        "Quiet - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG\nR1*4\nC r1\n\nCH\nR1*2\nD\n",
    ),
    same(
        "breaks",
        "Lines - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG C\n\\break D G\n\\pageBreak C D\n",
    ),
    same(
        "barlines",
        "Lines - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG\n\\doubleBar C\n\\dashedBar R1*2\n\\finalBar D\nG\n",
    ),
    same(
        "changes",
        "Changes - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG C\nT3/4\nG D\nT4/4\n#A\nA D\n->80bpm\nE A\n\nCH\n#Eb\nEb Ab\n",
    ),
    same("one-bar-meter", "Short - Nobody\n#G 100bpm 4/4 treble\n\nVS\nG C\n!T2/4 D\nG\n"),
    same(
        "compound",
        "Rocking - Nobody\n#D 66bpm 6/8 treble\n\nVS\nD G\nD /// A ///\nD_4. A_8 G_4\nG 'D\n",
    ),
    same(
        "odd-meters",
        "Odd - Nobody\n#D 120bpm 7/8 treble\n\nVS\nD G\n\nCH\nT5/4\nD_2. A_2\nG\n",
    ),
    same(
        "melody",
        "Tune - Nobody\n#Eb 100bpm 4/4 treble\n\nVS\n<< Eb ; m{ Eb:44 G:48( F:48) Eb:42 } >>\n<< Ab // Bb // ; m{ C:54. Bb:48-. Ab:44-> G:44-- } >>\n\
         << Eb ; m{ G:41~ } >>\n<< Bb ; m{ ~G:44 F:48t G:48t A:48t Bb:42-fermata } >>\n<< Eb ; m{ <Eb:4 G:4 Bb:4>2 r4 F#:44 } >>\n",
    ),
    same(
        "voices",
        "Two - Nobody\n#C 100bpm 4/4 treble\n\nVS\n<< C ; m{ E:54 D:54 C:52 } ; m{ C:42 G:32 } >>\n<< F ; m{ C:51 } ; m{ F:44 A:44 r2 } >>\nC\n",
    ),
    same(
        "words",
        "Sung - Nobody\n#C 100bpm 4/4 treble\n\nVS\n<< C ; m{ E:44 E:44 D:42 } >>\n<< F ; m{ C:42 A:42 } >>\nC\nG\n[lyrics lrc]\n@1 Pa- @1:2 per @1:3 boats _\n@2 on\n@3 the @4:3 sea\n\
         [lyrics lrc]\n@1 Tin @1:2 and @1:3 string\n",
    ),
    same(
        "sections",
        "Parts - Nobody\n#C 100bpm 4/4 treble\n\nCount 2\n\nIN\nC\n\nVS\nC F\n\nPRE\nG\n\nCH (loud)\nC G\n\nVS\nF C\n\n[Half Time Feel] (keys only)\nC\n\nSOLO\nF\n\nINT\nG\n\nOUT\nC\n",
    ),
];
