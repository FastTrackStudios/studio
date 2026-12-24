//! What one edit in a long chart costs, stage by stage: the text read, the
//! chart laid out, its pages written as SVG pieces (what the app draws).
//!
//! Ignored by default (timings belong to a quiet machine, not CI). Run:
//!
//! ```sh
//! cargo test --release -p engraver --lib -- tests::long_chart_bench --ignored --nocapture
//! ```

use std::hint::black_box;
use std::time::Instant;

use crate::engraver::layout::chart::{ChartLayoutConfig, LayoutMode};
use crate::export::svg::{SvgExportConfig, SvgSerializer};
use crate::tests::chart_paint_bench::report;

/// `sections` eight-bar sections of the things charts hold: plain chords,
/// splits, pushes, note values, a melody, cues and dynamics.
pub fn long(sections: usize) -> String {
    let body = "\nVS 8\ndyn mf\n\"Groove\" Gmaj7 | D/F# // Em7 // | 'Cadd9 | D7sus4 // D7 //\n<< G ; m{ B:48 A:48 G:44 D:44 E:44 } >>\nC_4. G_8 D_2 | Am7 // 'D7 // | G\n";
    std::iter::once("Long - Nobody\n120bpm 4/4 #G\n".to_owned())
        .chain((0..sections).map(|_| body.to_owned()))
        .collect()
}

#[test]
#[ignore = "benchmark: run explicitly with --ignored --nocapture"]
fn an_edit_in_a_long_chart() {
    let fonts = crate::fonts::ChartFontBundle::shared().unwrap();
    let style: &'static crate::style::MStyle = Box::leak(Box::new(crate::style::MStyle::new()));
    let engine = fonts.create_layout_engine(style);
    let config = ChartLayoutConfig::master_rhythm().with_page_offsets(true);
    for sections in [19, 60] {
        let text = long(sections);
        let mut stages: [Vec<f64>; 3] = Default::default();
        let mut count = 0;
        for n in 0..40 {
            // Another chord each time, half way down.
            let at = text[text.len() / 2..].find("Gmaj7").unwrap() + text.len() / 2;
            let edited = format!("{}{}{}", &text[..at], ["Bm7", "Gmaj7"][n % 2], &text[at + 5..]);
            let mut time = Instant::now();
            let mut lap = |stage: usize| {
                if n >= 5 {
                    stages[stage].push(time.elapsed().as_secs_f64() * 1e3);
                }
                time = Instant::now();
            };
            let chart = keyflow_lang::text::chart::parse_chart(&edited).unwrap();
            lap(0);
            let laid = engine.layout_chart_with_config(&chart, &LayoutMode::paginated_a4(), &config);
            lap(1);
            let mut writer = SvgSerializer::new(SvgExportConfig::default())
                .with_glyph_outlines(move |c, size| fonts.glyph_outline(c, size))
                .with_text_outlines(move |text, family, size, italic| fonts.text_outline(text, family, size, italic));
            let pages = laid
                .pages
                .iter()
                .map(|page| SvgExportConfig::for_page(page.x_offset, page.y_offset, page.width, page.height).drawing_only());
            black_box(writer.pages(&laid.scene, pages));
            lap(2);
            count = laid.pages.len();
        }
        let [read, laid, drawn] = stages;
        println!("{} bars, {count} pages", sections * 8);
        report("read", read);
        report("lay out", laid);
        report("draw", drawn);
    }
}

/// One layout after another, for a profiler:
/// `perf record --call-graph dwarf <the test binary> laid_out_over_and_over --ignored`.
#[test]
#[ignore = "profile: run explicitly under a profiler"]
fn laid_out_over_and_over() {
    let style: &'static crate::style::MStyle = Box::leak(Box::new(crate::style::MStyle::new()));
    let engine = crate::fonts::ChartFontBundle::shared().unwrap().create_layout_engine(style);
    let chart = keyflow_lang::text::chart::parse_chart(&long(60)).unwrap();
    for _ in 0..200 {
        // The settings made anew, as the app makes them for each edit.
        let config = ChartLayoutConfig::master_rhythm().with_page_offsets(true);
        black_box(engine.layout_chart_with_config(&chart, &LayoutMode::paginated_a4(), &config));
    }
}
