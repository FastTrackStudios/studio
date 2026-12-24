//! A layout that keeps the lines an edit left alone is the layout from
//! nothing, whatever the edit; and it lays out no more than it has to.

use std::sync::Arc;

use crate::engraver::layout::chart::{ChartLayoutConfig, ChartLayoutEngine, ChartLayoutResult, KeptLines, LayoutMode};
use crate::fonts::ChartFontBundle;
use crate::tests::long_chart_bench::long;

fn engine() -> ChartLayoutEngine {
    ChartFontBundle::shared().unwrap().create_layout_engine(Box::leak(Box::new(crate::style::MStyle::new())))
}

/// The two ways a chart is laid out for a screen: printed pages, a phone's column.
fn ways() -> [(LayoutMode, ChartLayoutConfig); 2] {
    let mut column = ChartLayoutConfig::master_rhythm().with_page_offsets(true);
    column.section_labels_over_staff = true;
    column.tight_system_spacing = true;
    [(LayoutMode::paginated_a4(), ChartLayoutConfig::master_rhythm().with_page_offsets(true)), (LayoutMode::ContinuousScroll { width: 420.0 }, column)]
}

/// Everything a layout says, but the order of a node's metadata (a hash map).
fn said(laid: &ChartLayoutResult) -> Vec<String> {
    fn nodes(node: &crate::engraver::scene::SceneNode, out: &mut Vec<String>) {
        let mut marks: Vec<_> = node.metadata.iter().collect();
        marks.sort();
        out.push(format!("{:?} {:?} {:?} {} {marks:?}", node.id, node.transform, node.commands, node.visible));
        node.children.iter().for_each(|child| nodes(child, out));
    }
    let mut out = vec![format!("{:?} {} {}", laid.pages, laid.total_width, laid.total_height)];
    out.extend(laid.beat_positions.iter().map(|beat| format!("{beat:?}")));
    nodes(&laid.scene, &mut out);
    out
}

fn same(kept: &ChartLayoutResult, anew: &ChartLayoutResult, what: &str) {
    let (kept, anew) = (said(kept), said(anew));
    if let Some(n) = (0..kept.len().max(anew.len())).find(|&n| kept.get(n) != anew.get(n)) {
        panic!("{what}: line {n}\nkept {:?}\nanew {:?}", kept.get(n), anew.get(n));
    }
}

/// The fixture charts and the long one.
fn charts() -> Vec<(String, String)> {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../keyflow/keyflow-lang/fixtures/charts");
    let mut found: Vec<_> = std::fs::read_dir(fixtures).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|kind| kind == "kf")).collect();
    found.sort();
    let mut charts: Vec<_> = found.into_iter().map(|path| (path.file_stem().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&path).unwrap())).collect();
    charts.push(("long".to_owned(), long(6)));
    charts
}

/// What someone does to a chart's text: a chord changed, added or taken out,
/// a mark, a tie, a push, a whole line, a cue, another key or meter.
const PUT: [&str; 18] = ["G", " ", "/", " 'C ", " Am7 ", "\n", " | F#m7b5 ", "7", " ~", "\nCH 4\n", " \"cue\" ", "\ndyn p\n", " >", " << G ; m{ B:48~ B:42~ } >> ", " #A ", " !T3/4 ", "\n->90bpm\n", " % "];

#[test]
fn any_edit_kept_is_the_edit_from_nothing() {
    let engine = engine();
    let mut at = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move |below: usize| {
        at ^= at << 13;
        at ^= at >> 7;
        at ^= at << 17;
        (at % below as u64) as usize
    };
    let mut read = 0;
    for (name, text) in charts() {
        let mut kept: [KeptLines; 2] = Default::default();
        let mut text = text;
        for step in 0..40 {
            // Mostly near where the last one was read from, never inside a character.
            let place = (0..=text.len()).cycle().skip(next(text.len())).find(|&at| text.is_char_boundary(at)).unwrap();
            let mut edited = text.clone();
            if next(3) == 0 {
                let end = (place + 1 + next(3)..).find(|&at| at >= text.len() || text.is_char_boundary(at)).unwrap().min(text.len());
                edited.replace_range(place.min(end)..end, "");
            } else {
                edited.insert_str(place, PUT[next(PUT.len())]);
            }
            let Ok(chart) = keyflow_lang::text::chart::parse_chart(&edited) else { continue };
            read += 1;
            let chart = Arc::new(chart);
            for ((mode, config), kept) in ways().iter().zip(&mut kept) {
                let anew = engine.layout_chart_with_config(&chart, mode, config);
                same(&engine.layout_chart_keeping(&chart, mode, config, kept), &anew, &format!("{name}, step {step}, {mode:?}\n{edited}"));
            }
            text = edited;
        }
    }
    assert!(read > 100, "only {read} edits read as charts");
}

#[test]
fn an_edit_in_one_bar_lays_out_its_own_lines() {
    let engine = engine();
    let text = long(19);
    // A mark over a bar makes a column's line taller, and moves the rest.
    for ((mode, config), edit) in ways().into_iter().zip([">Gmaj7", "Bm7"]) {
        let mut kept = KeptLines::default();
        let mut lay = |text: &str| {
            let chart = Arc::new(keyflow_lang::text::chart::parse_chart(text).unwrap());
            engine.layout_chart_keeping(&chart, &mode, &config, &mut kept);
            kept.counts()
        };
        let (all, none) = lay(&text);
        assert!(all >= 38 && none == 0, "{all} lines laid out, {none} kept");
        assert_eq!(lay(&text), (0, all), "nothing changed: every line kept");
        // One bar half way down: its section, and the one either side.
        let at = text[text.len() / 2..].find("Gmaj7").unwrap() + text.len() / 2;
        let edited = format!("{}{edit}{}", &text[..at], &text[at + 5..]);
        let (laid, left) = lay(&edited);
        assert!(laid <= 9 && laid + left == all, "{laid} laid out, {left} kept of {all}");
    }
}

#[test]
fn another_chart_or_page_keeps_nothing() {
    let engine = engine();
    let [(pages, config), (column, narrow)] = ways();
    let chart = Arc::new(keyflow_lang::text::chart::parse_chart(&long(4)).unwrap());
    let mut kept = KeptLines::default();
    engine.layout_chart_keeping(&chart, &pages, &config, &mut kept);
    let anew = engine.layout_chart_with_config(&chart, &column, &narrow);
    same(&engine.layout_chart_keeping(&chart, &column, &narrow, &mut kept), &anew, "the column after the pages");
    assert_eq!(kept.counts().1, 0);
    let flat = Arc::new(keyflow_lang::text::chart::parse_chart(&long(4).replace("#G", "bAb")).unwrap());
    engine.layout_chart_keeping(&flat, &column, &narrow, &mut kept);
    assert_eq!(kept.counts().1, 0, "in another key");
}
