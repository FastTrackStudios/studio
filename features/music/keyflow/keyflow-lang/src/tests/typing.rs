//! A chart is read at every key typed into it: half a cue, a bracket not yet
//! closed, a bar with too much in it. Whatever it says, it reads or says why
//! not; it never takes the window down.

use std::panic::catch_unwind;

/// Every kind of thing a chart is written with, whole and cut short.
const PUT: &[&str] = &[
    "\"",
    "'",
    "''",
    "/",
    "//",
    "|",
    "|:",
    ":|",
    ":|x2",
    "||",
    "~",
    "^",
    "_",
    ".",
    "..",
    ";",
    ":",
    "-",
    "->",
    "->9",
    "->90bpm\n",
    ">",
    "<",
    "<<",
    ">>",
    "{",
    "}",
    "m{",
    "m{ C:4",
    "m{ cue ",
    "[",
    "]",
    "[1",
    "[lyrics lrc]\n@1 la @2:3 di\n",
    "(",
    ")",
    "@",
    "@guitar",
    "@guitar \"hi",
    "\\",
    "\\fermata",
    "\\stop",
    "\\title \"",
    "!",
    "!T",
    "!T3/4",
    "!STOP",
    "T7/8",
    "#",
    "#A",
    "b",
    "bA",
    "%",
    "x",
    "x2",
    "x99",
    "0",
    "1",
    "7",
    "9",
    "13",
    "C",
    "G7",
    "Am7b5",
    "Cb6/9",
    "F#m",
    "_4",
    "_4.",
    "_8t",
    "_",
    "r4",
    "s2.",
    "r",
    "R1*4",
    "\n",
    "\n\n",
    " ",
    "\t",
    "\nVS 8\n",
    "\nVS",
    "\nCH 4 = VS\n",
    "\nVS 0\n",
    "\n[Bridge] 4\n",
    "\nCount 2\n",
    "dyn mf",
    "\ndyn f@3\n",
    "\nhairpin < 1..4\n",
    "\nhairpin < 3..+1:2\n",
    "hairpin",
    "é",
    "♭",
    "😀",
    "4/4",
    "0/4",
    "4/0",
    "120bpm",
    "0bpm",
    "99999999999999999999",
    "-1",
];

fn fixtures() -> Vec<String> {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/charts");
    let mut paths: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "kf"))
        .collect();
    paths.sort();
    paths.iter().map(|path| std::fs::read_to_string(path).unwrap()).collect()
}

/// What `text` is read by as it is typed.
fn read(text: &str) {
    let _ = crate::text::chart::parse_chart(text);
    let _ = crate::text::ide::analyze(text);
}

#[test]
fn a_cue_begun_after_a_chord_reads() {
    for text in [
        "C\"",
        "T\n120bpm 4/4 #C\n\nVS 1\nC\"\n",
        "T\n120bpm 4/4 #C\n\nVS 1\nC\"B\n",
        "T\n120bpm 4/4 #C\n\nVS 1\nC\"\"\n",
    ] {
        read(text);
    }
}

#[test]
fn nothing_typed_takes_the_reader_down() {
    let mut at = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move |below: usize| {
        at ^= at << 13;
        at ^= at >> 7;
        at ^= at << 17;
        (at % below.max(1) as u64) as usize
    };
    let rounds = std::env::var("KEYFLOW_TYPED").ok().and_then(|n| n.parse().ok()).unwrap_or(60);
    let mut down: Vec<(String, String)> = Vec::new();
    for chart in fixtures() {
        let mut text = chart.clone();
        for step in 0..rounds {
            if step % 8 == 0 {
                text = chart.clone();
            }
            let place = (next(text.len() + 1)..).find(|&at| text.is_char_boundary(at)).unwrap();
            if next(4) == 0 {
                let end = (place + next(4)..)
                    .find(|&at| at >= text.len() || text.is_char_boundary(at))
                    .unwrap()
                    .min(text.len());
                text.replace_range(place..end.max(place), "");
            } else {
                text.insert_str(place, PUT[next(PUT.len())]);
            }
            let typed = text.clone();
            if let Err(why) = catch_unwind(move || read(&typed)) {
                let why = why
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| why.downcast_ref::<&str>().map(ToString::to_string))
                    .unwrap_or_default();
                down.push((why, text.clone()));
                text = chart.clone();
            }
        }
    }
    assert!(
        down.is_empty(),
        "{} texts took it down, the first ({}):\n{}",
        down.len(),
        down[0].0,
        down[0].1
    );
}
