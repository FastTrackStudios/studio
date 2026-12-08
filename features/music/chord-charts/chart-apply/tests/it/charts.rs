//! Every chart of the owner's two setlists, Merry and Bright and JT's
//! Recital, through the MIDI and back (`just charts`). The charts are read
//! where they are on the owner's machine and never copied: what this
//! repository keeps is this test and the table it writes,
//! `features/music/CHARTS.md` (song numbers and counts, no chart content).
//!
//! For each chart: (a) it parses; (b) chart → MIDI with notation → chart
//! is the same chart (`chart_midi::shape`: whitespace and comments are all
//! the source may lose); (c) no chord changed its spelling, and every note
//! of the MIDI is spelt as its chord says; (d) the chart read back
//! engraves (`engraver`, A4 pages, SVG) to the pages and systems the
//! original does, and the pages to the owner's PDF beside it (its page
//! count, read from the PDF's own page objects); (e) with its `.lrc`, each
//! lyric line lands on the same bar of the chart read back as of the
//! original (`chart_apply::lyric_lines`). A song listed in [`EXPECTED`] fails for the
//! reason given; one that passes and is listed fails the run (take it off),
//! as does one that fails and isn't.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use chart_midi::shape::shape;
use chord_chart::Chart;
use engraver::export::svg::{SvgExportConfig, SvgSerializer};
use engraver::fonts::ChartFontBundle;
use engraver::layout::chart::{ChartLayoutConfig, ChartLayoutEngine, LayoutMode};
use engraver::style::MStyle;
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
        let number: String = path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        out.push((format!("R{number}"), path));
    }
    out
}

#[derive(Debug, Default)]
pub(crate) struct Row {
    pub(crate) parse: String,
    pub(crate) round_trip: String,
    pub(crate) spelling_changes: usize,
    pub(crate) not_carried: BTreeSet<&'static str>,
    /// The features the chart uses.
    pub(crate) uses: BTreeSet<&'static str>,
    /// Pages and systems engraved: the original's, the one read back's;
    /// and the PDF's pages.
    pub(crate) engraved: Option<((usize, usize), (usize, usize))>,
    pub(crate) pdf_pages: Option<usize>,
    /// Lyric lines, and how many landed on another bar.
    pub(crate) lyric_lines: Option<(usize, usize)>,
    pub(crate) passed: bool,
}

/// Pages and systems `chart` engraves to on A4, its pages exported as SVG.
fn engrave(engine: &ChartLayoutEngine, chart: &Chart) -> (usize, usize) {
    let config = ChartLayoutConfig::master_rhythm().with_page_offsets(true);
    let layout = engine.layout_chart_with_config(chart, &LayoutMode::paginated_a4(), &config);
    for page in &layout.pages {
        let svg =
            SvgSerializer::new(SvgExportConfig::for_page(page.x_offset, page.y_offset, page.width, page.height)).serialize(&layout.scene);
        assert!(svg.contains("<svg"), "a page exports as SVG");
    }
    (layout.pages.len(), layout.pages.iter().map(|p| p.systems.len()).sum())
}

/// The pages of a PDF, by its page objects (`/Type /Page`, not `/Pages`).
fn pdf_pages(path: &Path) -> Option<usize> {
    let bytes = std::fs::read(path).ok()?;
    let count = |needle: &[u8]| {
        bytes
            .windows(needle.len() + 1)
            .filter(|w| w.starts_with(needle) && w[needle.len()] != b's')
            .count()
    };
    Some(count(b"/Type /Page") + count(b"/Type/Page"))
}

/// The PDF and `.lrc` beside a chart.
fn beside(path: &Path, ends: &[&str]) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy().into_owned();
    let dir = path.parent()?;
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|f| f.path())
        .filter(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            name.starts_with(&stem) && ends.iter().any(|e| name.ends_with(e))
        })
        .collect();
    found.sort();
    found.into_iter().next()
}

/// The bar (1 the first after the count-in) each of `lrc`'s lines starts in, laid over `text`.
fn lyric_bars(text: &str, lrc: &str) -> Option<Vec<i32>> {
    let layout = chart_apply::layout(text).ok()?;
    let (lines, _) = chart_apply::lyric_lines(lrc, &layout);
    Some(
        lines
            .iter()
            .map(|(start, _, _)| layout.tempo.bar_at(time::Seconds(*start + 1e-6)).bar)
            .collect(),
    )
}

pub(crate) fn check(engine: &ChartLayoutEngine, path: &Path) -> Row {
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
    row.uses = shape(&chart).features().into_iter().map(|f| f.name()).collect();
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
    row.round_trip = if differences.is_empty() {
        "same".into()
    } else {
        format!("{} features differ", differences.len())
    };
    // (c) Spelling: every chord's name, and every note against its chord.
    let (before, after) = (chart_midi::shape::chord_names(&chart), chart_midi::shape::chord_names(&back));
    row.spelling_changes = before.iter().zip(&after).filter(|(a, b)| a != b && same_pitches(a, b)).count();
    row.spelling_changes += chart_midi::misspelt_notes(&midi);
    // (d) Engraved: the same pages and systems as the original, and the PDF's pages.
    let engraved = (engrave(engine, &chart), engrave(engine, &back));
    row.engraved = Some(engraved);
    row.pdf_pages = beside(path, &[".pdf"]).and_then(|pdf| pdf_pages(&pdf));
    let pages_match = row.pdf_pages.is_none_or(|pages| pages == engraved.1.0);
    // (e) Lyrics on the same bars.
    if let Some(lrc) = beside(path, &[".lrc"]).and_then(|p| std::fs::read_to_string(p).ok()) {
        let (before, after) = (lyric_bars(&text, &lrc), lyric_bars(&back_text, &lrc));
        if let (Some(before), Some(after)) = (before, after) {
            let moved = before.iter().zip(&after).filter(|(a, b)| a != b).count() + before.len().abs_diff(after.len());
            row.lyric_lines = Some((before.len(), moved));
        }
    }
    let lyrics_same = row.lyric_lines.is_none_or(|(_, moved)| moved == 0);
    row.passed = differences.is_empty() && row.spelling_changes == 0 && engraved.0 == engraved.1 && pages_match && lyrics_same;
    row
}

/// Two symbols of one sound, spelt differently (`C#m` and `Dbm`).
fn same_pitches(a: &str, b: &str) -> bool {
    let root = |s: &str| {
        spelling::Spelling::parse(
            &s[..s
                .char_indices()
                .skip(1)
                .find(|(_, c)| !matches!(c, '#' | 'b'))
                .map_or(s.len(), |(i, _)| i)],
        )
    };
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
         Generated by `just charts` (`cargo test -p chart-apply --test it charts -- --ignored`) from the charts on the owner's machine; \
         nothing of the charts is kept here but these counts. **M** is Merry and Bright (its songs in name order), **R** JT's Recital (its numbers). \
         *Round trip*: chart → MIDI with notation → chart is the same chart (`chart_midi::shape`). *Spelling changes*: chords that came back spelt \
         another way, plus notes whose spelling isn't their chord's. *Not carried*: features whose facts differ. *Engraved*: pages/systems of the \
         chart read back (the original's, where different), and the owner's PDF's pages. *Lyrics*: lines of the `.lrc`, and how many landed on \
         another bar.\n\n\
         | Song | Parse | Round trip | Spelling changes | Not carried | Engraved | PDF pages | Lyrics |\n|---|---|---|---|---|---|---|---|\n",
    );
    let mut wrong = Vec::new();
    let mut used: BTreeMap<&'static str, usize> = BTreeMap::new();
    let style: &'static MStyle = Box::leak(Box::new(MStyle::new()));
    let engine = ChartFontBundle::shared().expect("the engraving fonts").create_layout_engine(style);
    for (number, path) in songs() {
        let row = check(&engine, &path);
        for feature in &row.uses {
            *used.entry(feature).or_default() += 1;
        }
        let not_carried = if row.not_carried.is_empty() {
            "—".to_string()
        } else {
            row.not_carried.iter().copied().collect::<Vec<_>>().join(", ")
        };
        let parse = if row.parse == "ok" { "ok".to_string() } else { "error".to_string() };
        let engraved = match row.engraved {
            Some((original, back)) if original == back => format!("{}/{}", back.0, back.1),
            Some((original, back)) => format!("{}/{} (was {}/{})", back.0, back.1, original.0, original.1),
            None => "—".into(),
        };
        let pdf = row.pdf_pages.map_or("—".to_string(), |p| p.to_string());
        let lyrics = row
            .lyric_lines
            .map_or("—".to_string(), |(lines, moved)| format!("{lines} lines, {moved} moved"));
        let _ = writeln!(
            table,
            "| {number} | {parse} | {} | {} | {not_carried} | {engraved} | {pdf} | {lyrics} |",
            row.round_trip, row.spelling_changes
        );
        println!(
            "{number}\t{}\t{}\t{}\t{not_carried}\t{engraved}\t{pdf}\t{lyrics}",
            row.parse, row.round_trip, row.spelling_changes
        );
        match (row.passed, expected.contains_key(number.as_str())) {
            (true, true) => wrong.push(format!("{number} passes now: take it off EXPECTED")),
            (false, false) => wrong.push(format!(
                "{number} fails: {} / {} / {} / {not_carried}",
                row.parse, row.round_trip, row.spelling_changes
            )),
            _ => {}
        }
    }
    let _ = writeln!(
        table,
        "\n## What the charts use\n\nHow many of the charts use each feature the round trip checks (every one is carried):\n\n| Feature | Charts |\n|---|---|"
    );
    for (feature, charts) in &used {
        let _ = writeln!(table, "| {feature} | {charts} |");
    }
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CHARTS.md");
    if std::env::var_os("UPDATE_CHARTS").is_some() {
        std::fs::write(&committed, &table).expect("write CHARTS.md");
    }
    assert_eq!(
        std::fs::read_to_string(&committed).unwrap_or_default(),
        table,
        "CHARTS.md is stale: run `UPDATE_CHARTS=1 just charts`"
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
