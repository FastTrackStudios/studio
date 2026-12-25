//! A whole chart moved: what each kind of writing becomes, and every
//! chart of the repository moved through all twelve keys.

use std::path::{Path, PathBuf};

use crate::transpose;
use crate::transpose::moved as only_moved;
use keyflow_lang::text::chart::read_document;

fn moved(text: &str, by: i8) -> String {
    transpose(text, by).unwrap_or_else(|why| panic!("{why}\n{text}"))
}

/// `bars` in `key`, moved: its key and its bars.
fn bars(key: &str, bars: &str, by: i8) -> (String, String) {
    let text = moved(&format!("Song - Band\n120bpm 4/4 {key}\n\nVS\n{bars}\n"), by);
    let mut lines = text.lines();
    let key = lines.nth(1).and_then(|line| line.rsplit(' ').next()).expect("the key").to_owned();
    (key, lines.nth(2).expect("the bars").to_owned())
}

#[test]
fn a_key_its_chords_and_its_basses_move_together() {
    assert_eq!(
        bars("#G", "G | D/F# | Em7 | Cmaj7", 1),
        ("bAb".into(), "Ab | Eb/G | Fm7 | Dbmaj7".into())
    );
    assert_eq!(
        bars("#G", "G | D/F# | Em7 | Cmaj7", -1),
        ("#F#".into(), "F# | C#/F | D#m7 | Bmaj7".into())
    );
    assert_eq!(bars("bEb", "Eb | Bb/D | Cm7 | Ab", 1), ("#E".into(), "E | B/D# | C#m7 | A".into()));
    assert_eq!(bars("#Em", "Em | C | G/B | D", 1), ("bFm".into(), "Fm | Db | Ab/C | Eb".into()));
    assert_eq!(bars("#Bm", "Bm | G | D | A/C#", 2), ("#C#m".into(), "C#m | A | E | B/D#".into()));
}

#[test]
fn a_borrowed_chord_is_spelled_as_players_write_it() {
    // The flat seventh of D, there and back.
    assert_eq!(bars("#D", "D | C | Bb | G", 1).1, "Eb | Db | B | Ab");
    assert_eq!(bars("bEb", "Eb | Db | B | Ab", -1).1, "D | C | Bb | G");
    // A third in the bass stays the chord's third.
    assert_eq!(bars("#C", "C | E/G# | Am | G#dim7", 2).1, "D | F#/A# | Bm | A#dim7");
}

#[test]
fn a_chords_rhythm_and_marks_stay_as_typed() {
    let typed = "'G_4. >A_8 ~ A_2 | .D_4 r4 G' // | \"Am I\" G /// !C / | Em7 // . //";
    assert_eq!(
        bars("#G", typed, 2).1,
        "'A_4. >B_8 ~ B_2 | .E_4 r4 A' // | \"Am I\" A /// !D / | F#m7 // . //"
    );
}

#[test]
fn an_altered_chord_never_becomes_another() {
    assert_eq!(bars("bEb", "Ebb5 | Bb7", 1).1, "E(b5) | B7");
    assert_eq!(bars("#E", "E(b5) | B7", -1).1, "Eb(b5) | Bb7");
}

#[test]
fn a_small_b_is_never_written_for_the_note() {
    assert_eq!(bars("#G", "g | a7 | em", 2).1, "a | B7 | f#m");
    assert_eq!(bars("#D", "d | em | a", 6).1, "ab | Bbm | eb");
}

#[test]
fn numbers_stay_and_their_key_moves() {
    assert_eq!(bars("bAb", "1 | 4/1 | 6m | b7", 2), ("bBb".into(), "1 | 4/1 | 6m | b7".into()));
}

#[test]
fn every_key_moves_and_each_part_is_spelled_in_its_own() {
    let text = "S - B\n120bpm 4/4 #D\n\nVS 2\nD | A\n\nBR 2 bF\nF | C7sus\n\nCH 2 #E\nE | B/D#\n";
    assert_eq!(
        moved(text, 1),
        "S - B\n120bpm 4/4 bEb\n\nVS 2\nEb | Bb\n\nBR 2 #F#\nF# | C#7sus\n\nCH 2 bF\nF | C/E\n"
    );
}

#[test]
fn written_notes_move_with_their_octave() {
    let text = |melody: &str, chord: &str, key: &str| format!("S - B\n100bpm 4/4 {key} treble\n\nVS 1\n<< {chord} ; m{{ {melody} }} >>\n");
    assert_eq!(
        moved(&text("B:44 C:54 Bb:44-> A:44~", "C", "#C"), 2),
        text("C#:54 D:54 C:54-> B:44~", "D", "#D")
    );
    assert_eq!(moved(&text("C:52 D:52", "C", "#C"), -1), text("B:42 C#:52", "B", "#B"));
    // `Cb:4` is the B under middle C, `B#:3` middle C: the octave is the letter's.
    assert_eq!(moved(&text("Cb:41", "Gb", "#Gb"), 1), text("C:41", "G", "#G"));
    assert_eq!(moved(&text("C:41", "G", "#G"), -1), text("B:31", "F#", "#F#"));
    // A cue line is still one, and its notes move too.
    assert_eq!(
        moved(&text("cue B:44 C:54 B:44 A:44", "C", "#C"), 2),
        text("cue C#:54 D:54 C#:54 B:44", "D", "#D")
    );
    // Notes with no octave of their own: the first says where it now is.
    let made = moved(&text("F_4 G_4 A_4 B_4", "C", "#C"), 3);
    assert_eq!(
        moved(&made, -3),
        text("F:4_4 G_4 A_4 B_4", "C", "#C").replace("F:4", if made.contains(':') { "F:4" } else { "F" })
    );
}

#[test]
fn words_comments_and_titles_are_left_alone() {
    let text = "Day in A - Band A\n120bpm 4/4 #G\n; A and E are guesses\n\\progression G D\n\nVS 2\ndyn f\n@guitar \"A big G\"\n^\"E now\" G | D ; not A\n[lyrics lrc]\n@1 A day @2 E\n";
    let made = moved(text, 2);
    let want = "Day in A - Band A\n120bpm 4/4 #A\n; A and E are guesses\n\\progression A E\n\nVS 2\ndyn f\n@guitar \"A big G\"\n^\"E now\" A | E ; not A\n[lyrics lrc]\n@1 A day @2 E\n";
    assert_eq!(made, want);
}

#[test]
fn chords_over_words_move_too() {
    let text = "--- keyflow ---\nS - B\n72bpm 4/4 #G\n\nVS 1: | 1 4 |\n\n--- chordpro ---\n{key: G}\n[G]Worthy [C/G]Chorus [Chorus]\n";
    assert_eq!(
        moved(text, 2),
        "--- keyflow ---\nS - B\n72bpm 4/4 #A\n\nVS 1: | 1 4 |\n\n--- chordpro ---\n{key: A}\n[A]Worthy [D/A]Chorus [Chorus]\n"
    );
}

#[test]
fn a_chart_with_nothing_to_move_says_so() {
    let why = transpose("S - B\n120bpm 4/4\n\nVS 2\n1 | 4\n", 1)
        .expect_err("no key, numbers only")
        .to_string();
    assert!(why.contains("nothing to transpose"), "{why}");
}

#[test]
fn a_bar_behind_a_break_or_a_barline_moves_too() {
    let text = "S - B\n#G 120bpm 4/4\n\nVS 3\nG\n\\doubleBar D\n\\break \\finalBar C // D //\n";
    let moved = transpose(text, 2).expect("it moves");
    assert!(moved.contains("\nA\n\\doubleBar E\n\\break \\finalBar D // E //\n"), "{moved}");
}

pub(super) fn charts(at: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(at).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            charts(&path, out);
        } else if path.extension().is_some_and(|kind| kind == "kf") {
            out.push(path);
        }
    }
}

/// Every chart here, a semitone at a time through all twelve keys: each
/// step checks itself, and the twelfth is the first an octave up.
#[test]
fn every_chart_of_the_repository_goes_round_the_keys() {
    let mut paths = Vec::new();
    charts(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../keyflow"), &mut paths);
    let (mut round, mut refused) = (0, Vec::new());
    for path in paths {
        let text = std::fs::read_to_string(&path).expect("a chart");
        let Ok(before) = read_document(&text) else { continue };
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut now = text;
        match (0..12).try_for_each(|step| {
            transpose(&now, 1)
                .map(|made| now = made)
                .map_err(|why| format!("{name}, step {step}: {why}"))
        }) {
            Ok(()) => {
                let after = read_document(&now).expect("it reads");
                let opens =
                    before.initial_key.as_ref().map(|key| key.root.semitone) == after.initial_key.as_ref().map(|key| key.root.semitone);
                assert!(opens, "{name}: its key");
                only_moved(&before, &after, 12, true).unwrap_or_else(|why| panic!("{name}, an octave up: {why}"));
                round += 1;
            }
            Err(why) if why.contains("nothing to transpose") || why.contains("part can't be transposed") => {}
            Err(why) => refused.push(why),
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
    assert!(round > 200, "only {round} charts moved");
}

/// To a key asked for, whole or some of its bars.
mod to_a_key {
    use chart::{BarRange, ChartAction, Way};

    use crate::edit_text;

    const HEAD: &str = "Song - Band\n120bpm 4/4 ";

    fn run(key: &str, body: &str, action: &ChartAction) -> Result<String, String> {
        edit_text(&format!("{HEAD}{key}\n\n{body}"), action)
            .map(|text| text.replacen(HEAD, "", 1))
            .map_err(|why| why.to_string())
    }

    fn to(key: &str, way: Way, bars: Option<(u32, u32)>) -> ChartAction {
        ChartAction::TransposeChartTo {
            key: key.into(),
            way,
            bars: bars.map(|(from, to)| BarRange { from, to }),
        }
    }

    fn by(semitones: i8, from: u32, to: u32) -> ChartAction {
        ChartAction::TransposeChart {
            semitones,
            bars: Some(BarRange { from, to }),
        }
    }

    #[test]
    fn a_chart_goes_to_a_key_the_way_asked_spelled_as_asked() {
        let body = "VS 3\nG D/F#\n<< Em ; m{ E:44 G:44 B:42 } >>\n";
        let sharp = run("#G", body, &to("F#", Way::Closest, None)).expect("moves");
        assert_eq!(sharp, "#F#\n\nVS 3\nF# C#/F\n<< D#m ; m{ D#:44 F#:44 A#:42 } >>\n");
        let flat = run("#G", body, &to("Gb", Way::Up, None)).expect("moves");
        assert_eq!(flat, "bGb\n\nVS 3\nGb Db/F\n<< Ebm ; m{ Eb:54 Gb:54 Bb:52 } >>\n");
        assert_eq!(
            run("#F#", "VS 2\nF# C#/F\n", &to("Gb", Way::Closest, None)).as_deref(),
            Ok("bGb\n\nVS 2\nGb Db/F\n")
        );
        // G is nearer below C than above.
        let near = run("#C", "VS 1\n<< C ; m{ C:51 } >>\n", &to("G", Way::Closest, None)).expect("moves");
        assert!(near.contains("G:41"), "{near}");
        let up = run("#C", "VS 1\n<< C ; m{ C:51 } >>\n", &to("G", Way::Up, None)).expect("moves");
        assert!(up.contains("G:51"), "{up}");
        // Major or minor as it is; a change of key inside moves along.
        assert_eq!(
            run("#Em", "VS 1\nEm\n\nBR 1 #G\nG\n", &to("G", Way::Closest, None)).as_deref(),
            Ok("bGm\n\nVS 1\nGm\n\nBR 1 bBb\nBb\n")
        );
        assert!(
            run("#G", body, &to("G", Way::Up, None))
                .expect_err("there")
                .contains("in G already")
        );
        assert!(
            run("", "VS 1\nG\n", &to("A", Way::Up, None))
                .expect_err("no key")
                .contains("names no key")
        );
    }

    #[test]
    fn some_bars_go_a_semitone_up_and_the_key_stays() {
        assert_eq!(
            run("#G", "VS 4\nG C Em D\n", &by(1, 2, 3)).as_deref(),
            Ok("#G\n\nVS 4\nG Db Fm D\n")
        );
        assert_eq!(
            run("#G", "VS 2\nG\nC\n\nCH 1\n<< Em ; m{ B:41 } >>\n", &by(-2, 3, 3)).as_deref(),
            Ok("#G\n\nVS 2\nG\nC\n\nCH 1\n<< Dm ; m{ A:41 } >>\n")
        );
        assert!(
            run("#G", "VS 2\n1\n4\n", &by(1, 1, 1))
                .expect_err("numbers")
                .contains("nothing there to transpose")
        );
    }

    #[test]
    fn some_bars_go_to_a_key_and_the_old_one_comes_again_after() {
        assert_eq!(
            run("#G", "VS 4\nG\nC\nEm\nD\n", &to("A", Way::Closest, Some((2, 3)))).as_deref(),
            Ok("#G\n\nVS 4\nG\n#A D\nF#m\n#G D\n")
        );
        // A section: on its header, and on the next one's.
        assert_eq!(
            run("#G", "VS 1\nG\n\nCH 2\nC\nD\n\nOUT 1\nG\n", &to("Ab", Way::Up, Some((2, 3)))).as_deref(),
            Ok("#G\n\nVS 1\nG\n\nCH 2 bAb\nDb\nEb\n\nOUT 1 #G\nG\n")
        );
        // The first bars: the chart opens in the new key.
        assert_eq!(
            run("#G", "VS 2\nG\nD\n", &to("A", Way::Closest, Some((1, 1)))).as_deref(),
            Ok("#A\n\nVS 2\nA\n#G D\n")
        );
        // The next section has a key of its own already.
        assert_eq!(
            run("#G", "VS 1\nG\n\nCH 1 #D\nD\n", &to("A", Way::Closest, Some((1, 1)))).as_deref(),
            Ok("#A\n\nVS 1\nA\n\nCH 1 #D\nD\n")
        );
        // Numbers stay, their key moves.
        assert_eq!(
            run("#G", "VS 2\n1\n4\n", &to("A", Way::Closest, Some((2, 2)))).as_deref(),
            Ok("#G\n\nVS 2\n1\n#A 4\n")
        );
    }

    #[test]
    fn bars_played_again_elsewhere_are_written_out_and_only_these_move() {
        assert_eq!(
            run("#G", "VS 2\nG\nC\n\nCH 1\nD\n\nVS 2\n", &by(2, 1, 2)).as_deref(),
            Ok("#G\n\nVS 2\nA\nD\n\nCH 1\nD\n\nVS 2\nG\nC\n")
        );
        assert_eq!(run("#G", "VS 4\nG C x2\n", &by(2, 3, 4)).as_deref(), Ok("#G\n\nVS 4\nG C\nA D\n"));
        assert_eq!(run("#G", "VS 3\nG\n%\nC\n", &by(2, 1, 1)).as_deref(), Ok("#G\n\nVS 3\nA\nG\nC\n"));
        assert_eq!(run("#G", "VS 3\nG\n%\nC\n", &by(2, 2, 3)).as_deref(), Ok("#G\n\nVS 3\nG\nA\nD\n"));
    }

    #[test]
    fn a_line_that_opens_with_an_ending_moves_too() {
        let up = ChartAction::TransposeChart { semitones: 2, bars: None };
        assert_eq!(
            run("#G", "VS 3\n|: G\n[1] C :|\n[2] D/F#\n", &up).as_deref(),
            Ok("#A\n\nVS 3\n|: A\n[1] D :|\n[2] E/G#\n")
        );
    }
}

#[test]
fn a_grace_note_moves_with_its_note() {
    assert_eq!(
        bars("#C", "<< C ; m{ C:54-grace:B4 E_4-grace:D5.F#5-. G:54 r } >>", 2).1,
        "<< D ; m{ D:54-grace:C#5 F#_4-grace:E5.G#5-. A:54 r } >>"
    );
}

#[test]
fn slurred_and_beamed_notes_move_and_so_does_the_bass_of_a_six_nine() {
    assert_eq!(
        bars("#C", "m{ (C:44 D:44) [E:48 F:48] G:44 }", 2).1,
        "m{ (D:44 E:44) [F#:48 G:48] A:44 }"
    );
    assert_eq!(bars("#C", "C6/9 | C6/9/G", 2).1, "D6/9 | D6/9/A");
}
