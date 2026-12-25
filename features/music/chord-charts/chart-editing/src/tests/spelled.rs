use crate::{Spelled, spelled};

fn bars(so: Spelled, key: &str, line: &str) -> String {
    let text = format!("Song - Band\n{key} 100bpm 4/4\n\nVS\n{line}\n");
    let made = spelled(&text, so).unwrap_or_else(|why| panic!("{why}\n{text}"));
    assert_eq!(made.lines().nth(1), text.lines().nth(1), "its key stays");
    made.lines().nth(4).expect("the bars").to_owned()
}

#[test]
fn letters_read_as_numbers_of_their_key() {
    let numbers = |key, line| bars(Spelled::Numbers, key, line);
    assert_eq!(numbers("#G", "G | D/F# | Em7 | Cmaj7"), "1 | 5/7 | 6m7 | 4maj7");
    assert_eq!(numbers("#G", "'G_4. >C_8 C_2 | D // Em //"), "'1_4. >4_8 4_2 | 5 // 6m //");
    // Out of the key: by its letter, F# above the fourth, Gb under the fifth.
    // The key's own notes, spelt as its transposer may.
    assert_eq!(numbers("#F#", "C#/F | B"), "5/7 | 4");
    assert_eq!(numbers("#C", "Bb | F#dim | Gbmaj7 | Eb"), "b7 | #4dim | b5maj7 | b3");
    // What is a number already stays, and so do the words.
    assert_eq!(numbers("#G", "\"Go\" 1 | C | 6m | 5/7"), "\"Go\" 1 | 4 | 6m | 5/7");
}

#[test]
fn a_major_chord_where_the_key_has_a_minor_one_says_so() {
    let text = "Song\n#C 100bpm 4/4\n\nVS\nD | E7 | Am\n";
    let made = spelled(text, Spelled::Numbers).expect("in numbers");
    let back = spelled(&made, Spelled::Letters).expect("in letters");
    assert!(!made.contains("\n2 |"), "{made}");
    let chart = |text: &str| keyflow_lang::text::chart::parse_chart(text).expect("reads");
    let quality = |text: &str| {
        chart(text).sections[0]
            .measures()
            .iter()
            .map(|bar| bar.chords[0].parsed.quality)
            .collect::<Vec<_>>()
    };
    assert_eq!(quality(text), quality(&made), "{made}");
    assert_eq!(quality(text), quality(&back), "{back}");
}

#[test]
fn numbers_read_as_letters() {
    let letters = |key, line| bars(Spelled::Letters, key, line);
    assert_eq!(letters("#E", "1 | 6 | 4maj7 | 5/7"), "E | C#m | Amaj7 | B/D#");
    assert_eq!(letters("bBb", "'2m7_4. >b7_8 5_2 | 1 // 3m //"), "'Cm7_4. >Ab_8 F_2 | Bb // Dm //");
}

/// Played again under another key, letters move with it as numbers do.
#[test]
fn a_section_played_again_in_another_key_is_the_same_in_numbers() {
    let text = "Song\n#C 100bpm 4/4\n\nVS 2\nC | F\n\nCH 2 #D\nD | G\n\nVS\n";
    let made = spelled(text, Spelled::Numbers).expect("in numbers");
    assert!(made.ends_with("VS 2\n1 | 4\n\nCH 2 #D\n1 | 4\n\nVS\n"), "{made}");
    assert_eq!(spelled(&made, Spelled::Letters).expect("in letters"), text);
    let written = format!("{text}C | F\n");
    let made = spelled(&written, Spelled::Numbers).expect("in numbers");
    assert!(made.ends_with("CH 2 #D\n1 | 4\n\nVS\nb7 | b3\n"), "{made}");
    assert_eq!(spelled(&made, Spelled::Letters).expect("in letters"), written);
}

#[test]
fn a_chart_with_no_key_says_why() {
    let why = spelled("Song\n100bpm 4/4\n\nVS\nG | C\n", Spelled::Numbers).expect_err("refused");
    assert!(why.to_string().contains("key"), "{why}");
}

/// Every chart of the repository in numbers and back in letters: the same
/// music (each checks itself), and the few that can't be say why.
#[test]
fn every_chart_is_the_same_music_in_numbers() {
    let mut paths = Vec::new();
    super::transpose::charts(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."), &mut paths);
    let (mut made, mut refused) = (0, Vec::new());
    for path in &paths {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        if crate::transpose(&text, 12).is_err() {
            continue;
        }
        match spelled(&text, Spelled::Numbers).and_then(|numbers| spelled(&numbers, Spelled::Letters)) {
            Ok(_) => made += 1,
            Err(why) if why.to_string().contains("give the chart a key first") => {}
            Err(why) => refused.push(format!("{}: {why}", path.display())),
        }
    }
    assert!(
        made > 10 && refused.len() * 5 < made,
        "{made} made, refused:\n{}",
        refused.join("\n")
    );
}

#[test]
fn letters_on_both_sides_of_a_key_change_become_numbers() {
    let numbers = spelled("Song - Band\n#C 100bpm 4/4\n\nVS\nC // #G G //\n", Spelled::Numbers).unwrap();
    assert!(numbers.contains("1 // #G 1 //"), "{numbers}");
}
