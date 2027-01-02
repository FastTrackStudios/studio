//! The table's text and the page.

use render::{FileMark, FileReport, FileStats, Format, Meter, Phase, RenderMix, RenderReport, RenderRequest, Series};

use crate::{HEADS, length, page, row, signed};

fn file(path: &str, stats: Option<FileStats>) -> FileReport {
    FileReport {
        losses: vec![],
        path: path.into(),
        length_s: 456.504,
        series: Series {
            slice_s: 0.5,
            peaks: vec![vec![[0.5, -0.4], [0.6, -0.7]]],
            clipped: vec![0],
            momentary: vec![-14.0],
            short_term: vec![-16.0],
        },
        stats,
        marks: vec![FileMark {
            name: "Verse <1>".into(),
            at_s: 10.0,
            end_s: Some(40.0),
        }],
    }
}

fn stats() -> FileStats {
    FileStats {
        peak_dbfs: 0.12,
        true_peak_dbtp: 0.4,
        clips: 15,
        max_momentary_lufs: -6.61,
        max_short_term_lufs: -8.8,
        integrated_lufs: -13.48,
        range_lu: 14.2,
        range_low_lufs: -24.1,
    }
}

fn report(files: Vec<FileReport>) -> RenderReport {
    RenderReport {
        id: 1,
        request: RenderMix {
            request: RenderRequest::default(),
            change: Vec::new(),
            bypass_signal: false,
            exact: true,
            full: false,
        },
        format: render::format_line(Format::default()),
        folder: "/songs/Untitled".into(),
        files,
        phase: Phase::Finished,
        progress: 1.0,
        elapsed_s: 35.0,
        rendered_s: 276.5,
        meter: Meter::silent(2),
        saved: None,
    }
}

/// REAPER's row for the same numbers: `untitled.wav 7:36.504 +0.1 15
/// -6.6 -8.8 -13.5 14.2`.
#[test]
fn a_files_row_reads_as_reapers() {
    let measured = row(&file("Renders/untitled.wav", Some(stats())));
    assert_eq!(
        measured.cells(),
        ["untitled.wav", "7:36.504", "+0.1", "+0.4", "15", "-6.6", "-8.8", "-13.5", "14.2"]
    );
    let waiting = row(&file("Renders/next.wav", None));
    assert_eq!(waiting.cells()[2..], ["–"; 7], "not measured yet: dashes");
    assert_eq!(HEADS.len(), measured.cells().len());
    assert_eq!(
        (length(0.0), signed(-1.25), signed(render::SILENCE)),
        ("0:00.000".into(), "-1.2".into(), "-inf".into())
    );
}

/// The page holds the table, the status line, a chart for each file and
/// its data, with names made safe.
#[test]
fn the_page_holds_the_table_and_a_chart_a_file() {
    let html = page(
        &report(vec![file("Renders/a.wav", Some(stats())), file("Renders/b.wav", Some(stats()))]),
        "today",
    );
    assert!(html.contains("<td>a.wav</td><td>7:36.504</td><td>+0.1</td>"), "the table");
    assert!(html.contains("Finished in 0:35 (7.9x realtime)"), "the status line");
    assert!(html.contains("WAV: 32bit FP, 48000Hz, 2ch, 3072kbps"), "the format line");
    assert!(html.contains("id=\"chart_0\"") && html.contains("id=\"chart_1\"") && !html.contains("chart_2\""));
    assert!(html.contains("\"integrated\":-13.48"), "the charts' data");
    assert!(html.contains("\"name\":\"Verse <1>\""), "a mark's name is in the charts' data");
    assert_eq!(html.matches("</script>").count(), 1, "one script, not ended early by the data");
}

#[test]
fn the_files_table_includes_escaped_plugin_losses() {
    let mut print = file("mix.wav", None);
    print.losses.push("Delay on <Voice> stopped at 1.500 s".into());
    let html = page(&report(vec![print]), "Song");
    assert!(html.contains("Delay on &lt;Voice&gt; stopped at 1.500 s"));
}
