//! The made-up fixture charts (`keyflow-lang/fixtures/charts/*.kf`, one per
//! chart type: a master rhythm chart, a number chart, a lead sheet with a
//! melody and words, a two-voice duet) through the same checks as the
//! owner's charts (`charts::check`: parse, MIDI and back the same, no
//! spelling changed, engraved), and the feature matrix (#942): every
//! notation feature against what reads it, carries it, draws it and makes
//! it in each input mode, written to `features/music/FEATURES.md`.
//!
//! The fixtures are invented (titles, chords and words): nothing of the
//! owner's charts is in the tree. What the owner's charts use is read from
//! `CHARTS.md`, which `just charts` writes as counts only.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chart_midi::shape::{Feature, shape};
use engraver::fonts::ChartFontBundle;
use engraver::style::MStyle;
use keyflow_lang::text::chart::parse_document;

use crate::tests::charts::check;

/// The fixture charts, by file name.
fn fixtures() -> Vec<PathBuf> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../keyflow/keyflow-lang/fixtures/charts");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&folder)
        .expect("the fixture charts")
        .flatten()
        .map(|f| f.path())
        .filter(|p| p.extension().is_some_and(|e| e == "kf"))
        .collect();
    found.sort();
    found
}

fn name(path: &Path) -> String {
    path.file_stem().expect("a file").to_string_lossy().into_owned()
}

/// Fixtures that don't come through yet, and why: each is a bug to fix
/// (#956), not a chart to change. One that passes and is listed fails the
/// run (take it off), as does one that fails and isn't.
const EXPECTED: &[(&str, &str)] = &[];

#[test]
fn every_fixture_reads_comes_back_from_its_midi_and_engraves() {
    let style: &'static MStyle = Box::leak(Box::new(MStyle::new()));
    let engine = ChartFontBundle::shared().expect("the engraving fonts").create_layout_engine(style);
    let found = fixtures();
    assert!(found.len() >= 4, "a fixture per chart type: {found:?}");
    let mut wrong = Vec::new();
    for path in &found {
        let (name, row) = (name(path), check(&engine, path));
        match (row.passed, EXPECTED.iter().any(|(expected, _)| *expected == name)) {
            (true, true) => wrong.push(format!("{name} passes now: take it off EXPECTED")),
            (false, false) => wrong.push(format!(
                "{name}: parse {}, round trip {}, spelling changes {}, not carried {:?}, engraved {:?}",
                row.parse, row.round_trip, row.spelling_changes, row.not_carried, row.engraved
            )),
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The features the owner's charts use, from the counts `just charts` wrote.
fn used_by_the_owners_charts() -> BTreeSet<String> {
    let table = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHARTS.md")).expect("CHARTS.md");
    let (_, uses) = table.split_once("## What the charts use").expect("CHARTS.md has its usage table");
    uses.lines()
        .filter_map(|line| {
            let cells: Vec<&str> = line.trim().trim_matches('|').split('|').map(str::trim).collect();
            (cells.len() == 2 && cells[1].parse::<usize>().is_ok_and(|n| n > 0)).then(|| cells[0].to_owned())
        })
        .collect()
}

/// The features each fixture uses.
fn used_by_fixtures() -> Vec<(String, BTreeSet<Feature>)> {
    fixtures()
        .iter()
        .map(|path| {
            let text = std::fs::read_to_string(path).expect("readable");
            let (chart, _) = parse_document(&text).unwrap_or_else(|why| panic!("{} reads: {why}", name(path)));
            (name(path), shape(&chart).features())
        })
        .collect()
}

#[test]
fn fixtures_cover_every_feature_the_owners_charts_use() {
    let owners = used_by_the_owners_charts();
    assert!(!owners.is_empty(), "CHARTS.md lists what the charts use");
    let covered: BTreeSet<&str> = used_by_fixtures()
        .iter()
        .flat_map(|(_, used)| used.iter().map(|f| f.name()))
        .collect();
    let missing: Vec<&String> = owners.iter().filter(|f| !covered.contains(f.as_str())).collect();
    assert!(
        missing.is_empty(),
        "no fixture uses {missing:?}: add it to a chart in keyflow-lang/fixtures/charts"
    );
}

/// How far a stage gets with a feature.
#[derive(Clone, Copy)]
enum Can {
    Yes,
    No,
    /// Partly, and why not wholly.
    Partly(&'static str),
}

impl Can {
    fn cell(self) -> String {
        match self {
            Can::Yes => "yes".into(),
            Can::No => "no".into(),
            Can::Partly(why) => format!("partly ({why})"),
        }
    }
}

/// One row of the matrix: a notation feature, the round trip's name for
/// it when it counts it, and what draws it and makes it in each mode.
/// **Each issue that closes a gap edits its row here** (and the matrix
/// test then wants `FEATURES.md` written again).
struct Row {
    feature: &'static str,
    counted: Option<Feature>,
    parsed: Can,
    engraved: Can,
    chart: Can,
    gui: Can,
    text: Can,
}

const fn row(feature: &'static str, counted: Option<Feature>, parsed: Can, engraved: Can, chart: Can, gui: Can, text: Can) -> Row {
    Row {
        feature,
        counted,
        parsed,
        engraved,
        chart,
        gui,
        text,
    }
}

use Can::{No, Partly, Yes};

/// The engraver sees to it, wherever the chart was made.
const SELF: Can = Partly("by itself");

/// Every feature a master rhythm chart, a lead sheet and a full score
/// need (#942's list), as of `rw/keyflow-editor`.
const MATRIX: &[Row] = &[
    row("title, subtitle, credit", Some(Feature::Title), Yes, Yes, Yes, No, Yes),
    row("header: key, tempo, meter", Some(Feature::Header), Yes, Yes, Yes, No, Yes),
    row("settings (`\\directives`)", Some(Feature::Setting), Yes, Yes, No, No, Yes),
    row("count-in", None, Yes, Yes, No, No, Yes),
    row(
        "sections: built-in, custom, subtitle",
        Some(Feature::Section),
        Yes,
        Yes,
        Partly("name and move"),
        No,
        Yes,
    ),
    row("sections: recall, `= VS`", None, Yes, Yes, No, No, Yes),
    row("bars", Some(Feature::Bar), Yes, Yes, Yes, No, Yes),
    row(
        "chords, slash chords, number degrees",
        Some(Feature::Chord),
        Yes,
        Yes,
        Yes,
        Partly("type a chord on a selected beat"),
        Yes,
    ),
    row("beat slashes, note values, dots", Some(Feature::Rhythm), Yes, Yes, Yes, No, Yes),
    row("tuplets", None, Yes, Yes, Yes, No, Yes),
    row("rests", Some(Feature::Rest), Yes, Yes, Yes, No, Yes),
    row("spaces", Some(Feature::Space), Yes, Yes, Yes, No, Yes),
    row("simile `%`, `%%`, `.`, `x2`", Some(Feature::Simile), Yes, Yes, Yes, No, Yes),
    row("pushes and pulls", Some(Feature::Push), Yes, Yes, Yes, No, Yes),
    row(
        "accent, staccato, marcato, fermata, stop",
        Some(Feature::Articulation),
        Yes,
        Yes,
        Yes,
        Yes,
        Yes,
    ),
    row("ties", None, Yes, Yes, Yes, No, Yes),
    row(
        "slurs",
        None,
        Partly("melody lanes only"),
        Partly("melody lanes only"),
        No,
        No,
        Partly("melody lanes only"),
    ),
    row("text cues above and below", Some(Feature::StaffText), Yes, Yes, Yes, No, Yes),
    row("instrument cues", Some(Feature::Cue), Yes, Yes, Yes, No, Yes),
    row("dynamics, mid-bar dynamics", Some(Feature::Dynamic), Yes, Yes, Yes, Yes, Yes),
    row(
        "hairpins",
        Some(Feature::Hairpin),
        Yes,
        Yes,
        Partly("over whole bars"),
        Partly("over whole bars"),
        Yes,
    ),
    row("key changes", Some(Feature::KeyChange), Yes, Yes, Yes, No, Yes),
    row("meter changes, one-bar and lasting", Some(Feature::Meter), Yes, Yes, Yes, Yes, Yes),
    row("tempo changes", Some(Feature::TempoChange), Yes, Yes, Yes, Yes, Yes),
    row("rit., rall., accel., a tempo", Some(Feature::Pace), Yes, Yes, Yes, Yes, Yes),
    row(
        "lyric lanes: stamps, hyphens, melisma",
        Some(Feature::Lyrics),
        Yes,
        Yes,
        Partly("one line per bar"),
        No,
        Yes,
    ),
    row("lyrics: verses", None, Yes, Yes, Partly("one line per bar"), No, Yes),
    row("melody lanes", Some(Feature::Melody), Yes, Yes, No, No, Yes),
    row("voices", None, Yes, Yes, No, No, Yes),
    row("repeat signs", Some(Feature::Repeat), Yes, Yes, Yes, Yes, Yes),
    row("voltas", None, Yes, Yes, Yes, Yes, Yes),
    row("segno, coda, D.S., D.C., Fine", None, Yes, Yes, Yes, Yes, Yes),
    row("multi-measure rests", None, Yes, Yes, Yes, Yes, Yes),
    row("cue notes", None, Yes, Yes, No, No, Yes),
    row("beaming control", None, Yes, Yes, Yes, No, Yes),
    row(
        "clefs",
        None,
        Partly("the chart's and a section's"),
        Yes,
        Partly("the chart's and a section's"),
        No,
        Partly("the chart's and a section's"),
    ),
    row(
        "transposing parts",
        None,
        Yes,
        Partly("the whole chart, for one reader"),
        Partly("the whole chart, for one reader"),
        No,
        Yes,
    ),
    row("layout breaks", None, Yes, Yes, Yes, Yes, Yes),
    row("courtesy key and meter signs", None, SELF, Yes, SELF, SELF, SELF),
    row("double, final and dashed barlines", Some(Feature::Barline), Yes, Yes, Yes, Yes, Yes),
];

/// The matrix as Markdown: the table above, with which fixtures use each
/// counted feature and whether the MIDI carries it there.
fn matrix() -> String {
    let using = used_by_fixtures();
    let carried: BTreeSet<Feature> = using
        .iter()
        .flat_map(|(_, used)| used.iter().copied())
        .filter(|feature| {
            fixtures()
                .iter()
                .filter(|path| !EXPECTED.iter().any(|(expected, _)| *expected == name(path)))
                .all(|path| {
                    let text = std::fs::read_to_string(path).expect("readable");
                    let (chart, _) = parse_document(&text).expect("reads");
                    let back = chart_midi::read(&chart_midi::write(&chart, &chart_midi::written_bars(&chart))).expect("reads back");
                    let (back, _) = parse_document(&back).expect("reparses");
                    !shape(&chart).differences(&shape(&back)).iter().any(|(f, _)| f == feature)
                })
        })
        .collect();
    let mut out = String::from(
        "# Keyflow's features, and what can make each\n\n\
         Generated by `cargo test -p chart-apply --lib tests::fixtures` (`UPDATE_FEATURES=1` writes it) from the made-up charts in \
         `features/music/keyflow/keyflow-lang/fixtures/charts` and the table `MATRIX` in \
         `features/music/chord-charts/chart-apply/src/tests/fixtures.rs`, which each issue of #877 edits as it closes a gap. \
         *Fixtures*: which fixture charts use it (only for the features the round trip counts). *MIDI*: carried through the chart item's \
         notated MIDI and back unchanged. *Engraved*: drawn on the page. *Chart*, *Engraved GUI*, *Text*: can it be **made** in that input mode.\n\n\
         | Feature | Fixtures | Parsed | MIDI | Engraved | Chart | Engraved GUI | Text |\n|---|---|---|---|---|---|---|---|\n",
    );
    for row in MATRIX {
        let (used, midi) = match row.counted {
            Some(feature) => {
                let users: Vec<&str> = using
                    .iter()
                    .filter(|(_, used)| used.contains(&feature))
                    .map(|(name, _)| name.as_str())
                    .collect();
                let checked = users.iter().any(|user| !EXPECTED.iter().any(|(expected, _)| expected == user));
                let midi = if users.is_empty() {
                    "—"
                } else if !checked {
                    "not checked"
                } else if carried.contains(&feature) {
                    "yes"
                } else {
                    "no"
                };
                (
                    if users.is_empty() { "none".to_string() } else { users.join(", ") },
                    midi.to_string(),
                )
            }
            None => ("not counted".to_string(), "—".to_string()),
        };
        let _ = writeln!(
            out,
            "| {} | {used} | {} | {midi} | {} | {} | {} | {} |",
            row.feature,
            row.parsed.cell(),
            row.engraved.cell(),
            row.chart.cell(),
            row.gui.cell(),
            row.text.cell()
        );
    }
    let gaps = MATRIX
        .iter()
        .map(|row| {
            [row.parsed, row.engraved, row.chart, row.gui, row.text]
                .iter()
                .filter(|c| !matches!(c, Yes))
                .count()
        })
        .sum::<usize>();
    let _ = writeln!(out, "\n{gaps} gaps of {} cells.", MATRIX.len() * 5);
    if !EXPECTED.is_empty() {
        let _ = writeln!(out, "\n*MIDI* leaves out the fixtures that don't come back from the MIDI yet:\n");
        for (fixture, why) in EXPECTED {
            let _ = writeln!(out, "- `{fixture}`: {why}");
        }
    }
    out
}

#[test]
fn every_counted_feature_has_a_row() {
    let counted: BTreeSet<&str> = MATRIX.iter().filter_map(|row| row.counted).map(Feature::name).collect();
    let used: BTreeSet<String> = used_by_fixtures()
        .into_iter()
        .flat_map(|(_, used)| used.into_iter().map(|f| f.name().to_owned()))
        .collect();
    let missing: Vec<&String> = used.iter().filter(|f| !counted.contains(f.as_str())).collect();
    assert!(missing.is_empty(), "the matrix has no row for {missing:?}");
}

#[test]
fn matrix_is_current() {
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../FEATURES.md");
    let table = matrix();
    if std::env::var_os("UPDATE_FEATURES").is_some() {
        std::fs::write(&committed, &table).expect("write FEATURES.md");
    }
    assert_eq!(
        std::fs::read_to_string(&committed).unwrap_or_default(),
        table,
        "FEATURES.md is stale: UPDATE_FEATURES=1 cargo test -p chart-apply --lib tests::fixtures"
    );
}
