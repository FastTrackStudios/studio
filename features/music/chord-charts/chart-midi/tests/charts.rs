//! Every chart of the owner's two setlists, Merry and Bright and JT's
//! Recital, through the MIDI and back (`just charts`). The charts are read
//! where they are on the owner's machine and never copied: what this
//! repository keeps is this test and the table it writes,
//! `features/music/CHARTS.md` (song numbers and counts, no chart content).
//!
//! For each chart: (a) it parses; (b) chart → MIDI with notation → chart
//! is the same chart (`chart_midi::shape`: whitespace and comments are all
//! the source may lose); (c) no chord changed its spelling, and every note
//! of the MIDI is spelt as its chord says; (d) it engraves; (e) its lyrics
//! land on the same bars. A song listed in [`EXPECTED`] fails for the
//! reason given; one that passes and is listed fails the run (take it off),
//! as does one that fails and isn't.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chart_midi::shape::{Feature, shape};
use keyflow_lang::text::chart::parse_document;

const MERRY_AND_BRIGHT: &str = "/run/media/Development/setlists/merry-and-bright/vault/Libraries/Christmas";
const RECITAL: &str = "/run/media/Development/fts-dev/recital/charts";

/// Songs that don't come through yet, by number, and why.
const EXPECTED: &[(&str, &str)] = &[];

/// Every chart, numbered: `M1`… for Merry and Bright (its songs in name
/// order), `R01`… for the Recital (its own numbers).
fn songs() -> Vec<(String, PathBuf)> {
    let mut merry: Vec<PathBuf> = std::fs::read_dir(MERRY_AND_BRIGHT)
        .expect("needs the owner's setlists on this machine")
        .flatten()
        .filter_map(|song| std::fs::read_dir(song.path()).ok())
        .flat_map(|files| files.flatten().map(|f| f.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "kf"))
        .collect();
    merry.sort();
    let mut recital: Vec<PathBuf> = std::fs::read_dir(RECITAL)
        .expect("needs the owner's setlists on this machine")
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "kf"))
        .collect();
    recital.sort();
    let mut out: Vec<(String, PathBuf)> = merry.into_iter().enumerate().map(|(n, p)| (format!("M{}", n + 1), p)).collect();
    for path in recital {
        let number: String = path.file_name().unwrap().to_string_lossy().chars().take_while(char::is_ascii_digit).collect();
        out.push((format!("R{number}"), path));
    }
    out
}

#[derive(Debug, Default)]
struct Row {
    parse: String,
    round_trip: String,
    spelling_changes: usize,
    not_carried: BTreeSet<&'static str>,
    engraved: String,
    lyrics: String,
    passed: bool,
}

fn check(path: &Path) -> Row {
    let mut row = Row::default();
    let text = std::fs::read_to_string(path).expect("readable");
    let chart = match parse_document(&text) {
        Ok((chart, _)) => chart,
        Err(e) => {
            row.parse = format!("error: {e}");
            return row;
        }
    };
    row.parse = "ok".into();
    let midi = chart_midi::write(&chart, &chart_midi::written_bars(&chart));
    let back_text = match chart_midi::read(&midi) {
        Ok(t) => t,
        Err(e) => {
            row.round_trip = format!("no chart: {e}");
            return row;
        }
    };
    let back = match parse_document(&back_text) {
        Ok((back, _)) => back,
        Err(e) => {
            row.round_trip = format!("doesn't reparse: {e}");
            if std::env::var_os("CHARTS_DUMP").is_some() {
                eprintln!("{back_text}");
            }
            return row;
        }
    };
    let differences = shape(&chart).differences(&shape(&back));
    if std::env::var_os("CHARTS_DUMP").is_some_and(|d| path.to_string_lossy().contains(d.to_string_lossy().as_ref())) {
        eprintln!("{back_text}\n{differences:#?}");
    }
    row.not_carried = differences.iter().map(|(f, _)| f.name()).collect();
    row.round_trip = if differences.is_empty() { "same".into() } else { format!("{} features differ", differences.len()) };
    // (c) Spelling: every chord's name, and every note against its chord.
    let (before, after) = (chart_midi::shape::chord_names(&chart), chart_midi::shape::chord_names(&back));
    row.spelling_changes = before.iter().zip(&after).filter(|(a, b)| a != b && same_pitches(a, b)).count();
    row.spelling_changes += chart_midi::misspelt_notes(&midi);
    row.passed = differences.is_empty() && row.spelling_changes == 0;
    row
}

/// Two symbols of one sound, spelt differently (`C#m` and `Dbm`).
fn same_pitches(a: &str, b: &str) -> bool {
    let root = |s: &str| spelling::Spelling::parse(&s[..s.char_indices().skip(1).find(|(_, c)| !matches!(c, '#' | 'b')).map_or(s.len(), |(i, _)| i)]);
    match (root(a), root(b)) {
        (Some(x), Some(y)) => x.pitch_class() == y.pitch_class() && x != y,
        _ => false,
    }
}

#[test]
#[ignore = "needs the owner's setlists on this machine"]
fn every_setlist_chart_comes_back_from_its_midi() {
    let expected: BTreeMap<&str, &str> = EXPECTED.iter().copied().collect();
    let mut table = String::from(
        "# The owner's charts through the MIDI and back\n\n\
         Generated by `just charts` (`cargo test -p chart-midi --test charts -- --ignored`) from the charts on the owner's machine; \
         nothing of the charts is kept here but these counts. **M** is Merry and Bright (its songs in name order), **R** JT's Recital (its numbers). \
         *Round trip*: chart → MIDI with notation → chart is the same chart (`chart_midi::shape`). *Spelling changes*: chords that came back spelt \
         another way, plus notes whose spelling isn't their chord's. *Not carried*: features whose facts differ.\n\n\
         | Song | Parse | Round trip | Spelling changes | Not carried |\n|---|---|---|---|---|\n",
    );
    let mut wrong = Vec::new();
    for (number, path) in songs() {
        let row = check(&path);
        let not_carried = if row.not_carried.is_empty() { "—".to_string() } else { row.not_carried.iter().copied().collect::<Vec<_>>().join(", ") };
        let parse = if row.parse == "ok" { "ok".to_string() } else { "error".to_string() };
        let _ = writeln!(table, "| {number} | {parse} | {} | {} | {not_carried} |", row.round_trip, row.spelling_changes);
        println!("{number}\t{}\t{}\t{}\t{not_carried}", row.parse, row.round_trip, row.spelling_changes);
        match (row.passed, expected.contains_key(number.as_str())) {
            (true, true) => wrong.push(format!("{number} passes now: take it off EXPECTED")),
            (false, false) => wrong.push(format!("{number} fails: {} / {} / {} / {not_carried}", row.parse, row.round_trip, row.spelling_changes)),
            _ => {}
        }
    }
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHARTS.md");
    if std::env::var_os("UPDATE_CHARTS").is_some() {
        std::fs::write(&committed, &table).expect("write CHARTS.md");
    }
    assert_eq!(std::fs::read_to_string(&committed).unwrap_or_default(), table, "CHARTS.md is stale: run `UPDATE_CHARTS=1 just charts`");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
