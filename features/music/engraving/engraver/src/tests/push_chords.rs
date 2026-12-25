//! A chord pushed inside a bar (`Dsus2 // 'D //`) is played an eighth before
//! its written beat. The rhythm builder draws that anticipation; these tests
//! pin that the chord symbol prints over it and that the anticipation is tied
//! into the beat it was pushed from, so the beat does not read as a second
//! attack.

use crate::api::pipeline::{ChartPipeline, Preset, PresetOptions};
use crate::engraver::layout::chart::ChartLayoutResult;
use crate::engraver::scene::node::SceneNode;
use crate::engraver::scene::paint::PaintCommand;
use kurbo::Affine;

fn render(source: &str) -> ChartLayoutResult {
    let chart = keyflow_lang::text::chart::parse_chart(source).expect("the chart parses");
    ChartPipeline::shared()
        .expect("the pipeline builds")
        .layout_preset(&chart, Preset::Page, PresetOptions::for_export())
}

/// Every chord symbol as `(text, world x of its first glyph run)`.
fn symbols(scene: &SceneNode) -> Vec<(String, f64)> {
    fn texts(node: &SceneNode, parent: Affine, out: &mut Vec<(String, f64)>) {
        let t = parent * node.transform;
        for command in &node.commands {
            if let PaintCommand::Text { text, position, .. } = command {
                out.push((text.clone(), (t * *position).x));
            }
        }
        for child in &node.children {
            texts(child, t, out);
        }
    }
    fn walk(node: &SceneNode, parent: Affine, out: &mut Vec<(String, f64)>) {
        let t = parent * node.transform;
        if node.metadata.get("element_type").map(String::as_str) == Some("chord") {
            let mut runs = Vec::new();
            texts(node, parent, &mut runs);
            if let Some(x) = runs.iter().map(|(_, x)| *x).reduce(f64::min) {
                out.push((runs.iter().map(|(s, _)| s.as_str()).collect(), x));
            }
            return;
        }
        for child in &node.children {
            walk(child, t, out);
        }
    }
    let mut out = Vec::new();
    walk(scene, Affine::IDENTITY, &mut out);
    out
}

fn count(node: &SceneNode, element_type: &str) -> usize {
    usize::from(node.metadata.get("element_type").map(String::as_str) == Some(element_type))
        + node.children.iter().map(|c| count(c, element_type)).sum::<usize>()
}

/// A wide symbol (`Dsus2`) before the push used to leave too little room
/// for the pushed one, which then printed on its written beat (3) instead
/// of over its anticipation (the and of 2).
#[test]
fn a_pushed_chord_prints_over_its_anticipation() {
    let result = render("T - X\n#Bm 112bpm 4/4\n\nVS 2\nDsus2 // 'D // Bm\n");
    let (_, d_x) = symbols(&result.scene)
        .into_iter()
        .find(|(text, _)| text == "D")
        .expect("the pushed D prints");
    let bar = |tick: i32| {
        result
            .beat_positions
            .iter()
            .find(|b| b.measure == 0 && b.tick == tick)
            .unwrap_or_else(|| panic!("a segment at tick {tick}: {:?}", result.beat_positions))
            .x
    };
    let anticipation = bar(720); // the and of 2
    assert!(
        (d_x - anticipation).abs() < 1.0,
        "D sits {:.1}pt off its anticipation at the and of 2 (beat 3 is at {:.1})",
        d_x - anticipation,
        bar(960) - anticipation
    );
}

#[test]
fn a_push_that_keeps_sounding_is_tied_into_its_beat() {
    // D is pushed from beat 3 and held through beat 4: one tie.
    let held = render("T - X\n#Bm 112bpm 4/4\n\nVS 1\nDsus2 // 'D //\n");
    assert_eq!(count(&held.scene, "push_tie"), 1);

    // G lasts one beat: the anticipation is all of it, and the note after
    // it is Am's, so nothing is tied.
    let short = render("T - X\n#Bm 112bpm 4/4\n\nVS 1\nC // 'G_4 Am_4\n");
    assert_eq!(count(&short.scene, "push_tie"), 0);

    // No push, no tie.
    let plain = render("T - X\n#Bm 112bpm 4/4\n\nVS 1\nDsus2 // D //\n");
    assert_eq!(count(&plain.scene, "push_tie"), 0);
}

/// In 6/8 a slash is a dotted quarter: a push or a pull splits that, and the
/// bar is as long as its meter.
#[test]
fn a_push_or_a_pull_in_six_eight_splits_a_dotted_beat() {
    for (second, comes_in) in [("'D", 480), ("''D", 600), ("D'", 960), ("D''", 840)] {
        let result = render(&format!("T - X\n#G 60bpm 6/8\n\nVS 2\nC /. {second} /.\nG\n"));
        let (_, x) = symbols(&result.scene).into_iter().find(|(text, _)| text == "D").expect("D prints");
        let ticks: Vec<i32> = result
            .beat_positions
            .iter()
            .filter(|beat| beat.measure == 0)
            .map(|beat| beat.tick)
            .collect();
        assert!(ticks.contains(&0) && ticks.contains(&720), "{second}: both beats: {ticks:?}");
        let at = result
            .beat_positions
            .iter()
            .find(|beat| beat.measure == 0 && beat.tick == comes_in)
            .unwrap_or_else(|| panic!("{second}: {ticks:?}"));
        assert!((x - at.x).abs() < 1.0, "{second}: D at {x}, its note at {}", at.x);
    }
}

/// A pulled chord comes in partway through the beat it is written on: the
/// beat is split there, the symbol is over its second part, and the next
/// chord is on its own beat.
#[test]
fn a_pulled_chord_prints_where_it_comes_in() {
    let ticks = |result: &ChartLayoutResult, measure: usize| {
        let mut ticks: Vec<i32> = result
            .beat_positions
            .iter()
            .filter(|beat| beat.measure == measure)
            .map(|beat| beat.tick % 1920)
            .collect();
        ticks.dedup();
        ticks
    };
    for (written, comes_in) in [("D' //", 1200), ("D'' //", 1080), ("D't //", 1120)] {
        let result = render(&format!("T - X\n#G 112bpm 4/4\n\nVS 2\nC // {written}\nG // Em //\n"));
        let (_, x) = symbols(&result.scene)
            .into_iter()
            .find(|(text, _)| text == "D")
            .expect("the pulled D prints");
        let at = result
            .beat_positions
            .iter()
            .find(|beat| beat.measure == 0 && beat.tick == comes_in)
            .unwrap_or_else(|| panic!("{written}: {:?}", ticks(&result, 0)));
        assert!((x - at.x).abs() < 1.0, "{written}: D at {x}, its note at {}", at.x);
        assert_eq!(
            ticks(&result, 0).into_iter().filter(|tick| *tick != comes_in).collect::<Vec<_>>(),
            [0, 480, 960, 1440],
            "{written}"
        );
        let (_, em) = symbols(&result.scene)
            .into_iter()
            .find(|(text, _)| text == "Em")
            .expect("Em prints");
        let third = result
            .beat_positions
            .iter()
            .find(|beat| beat.measure == 1 && beat.tick % 1920 == 960)
            .expect("beat 3");
        assert!((em - third.x).abs() < 1.0, "{written}: the next bar's Em is on its beat");
    }
    // Over a barline: it's in its own bar, whose second chord stays on its beat.
    let result = render("T - X\n#G 112bpm 4/4\n\nVS 2\nC\nD' // Em //\n");
    assert_eq!(ticks(&result, 1), [0, 240, 480, 960, 1440]);
    // Written in note values, it is marked.
    let marked = render("T - X\n#G 112bpm 4/4\n\nVS 1\nC_2 D_2'\n");
    assert_eq!(count(&marked.scene, "push_marker"), 1);
}

/// The first chord of a section pushed over the barline: the bar before
/// draws the push, and its own bar is four plain beats.
#[test]
fn a_sections_first_chord_pushed_leaves_its_own_bar_plain() {
    let chart = |push: &str| format!("T - X\n#G 112bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\n{push}Em\n");
    let onsets = |source: &str, measure: usize| {
        let result = render(source);
        let mut ticks: Vec<i32> = result
            .beat_positions
            .iter()
            .filter(|beat| beat.measure == measure)
            .map(|beat| beat.tick)
            .collect();
        ticks.dedup();
        ticks
    };
    assert_eq!(
        onsets(&chart(""), 2).iter().filter(|tick| **tick < 1920).count(),
        4,
        "four beats: {:?}",
        onsets(&chart(""), 2)
    );
    for (push, early) in [("'", 1680), ("''", 1800)] {
        assert_eq!(onsets(&chart(push), 2), onsets(&chart(""), 2), "{push}: the chorus's bar");
        assert!(
            onsets(&chart(push), 1).contains(&early),
            "{push}: the push is in the verse's last bar: {:?}",
            onsets(&chart(push), 1)
        );
    }
}

#[test]
fn a_chord_pushed_over_a_barline_of_six_eight_has_its_own_beat() {
    let page = render("Song - Band\n#C 100bpm 6/8\n\nVS 2\nC /// Bbmaj7 /// | 'F#m7b5\n");
    let places: Vec<f64> = symbols(&page.scene).iter().map(|symbol| symbol.1).collect();
    assert!(places.windows(2).all(|pair| pair[1] - pair[0] > 20.0), "{places:?}");
}

#[test]
fn a_chord_pushed_into_a_line_is_right_of_its_clef() {
    let page = render("Song - Band\n#C 100bpm 4/4\n\nVS 8\nC | F | G | C\n'Ebmaj7#11 / 'F#m7b5 // | F | G | C\n");
    let first = page.beat_positions.iter().find(|beat| beat.system == 1).expect("line two").x;
    let symbols = symbols(&page.scene);
    // The restated symbol is the line's: the push itself is at the end of the line before.
    let restated = symbols
        .iter()
        .filter(|symbol| symbol.0.starts_with('E'))
        .map(|symbol| symbol.1)
        .fold(f64::MAX, f64::min);
    assert!(restated > first - 12.0, "{restated} {first}: {symbols:?}");
}

#[test]
fn a_number_is_named_again_in_a_new_key() {
    let named = |bars: &str| -> Vec<String> {
        let page = render(&format!("Song - Band\n#C 100bpm 4/4\n\nVS 4\n{bars}\n"));
        symbols(&page.scene).into_iter().map(|symbol| symbol.0).collect()
    };
    assert_eq!(named("1 | #G 1 | 1 | 4"), ["1", "1", "4"]);
    assert_eq!(named("4 | 1 // #G 1 // | 1 | 4"), ["4", "1", "1", "4"]);
    assert_eq!(named("1 // #G 1 // | 1 | 4 | 5"), ["1", "1", "4", "5"]);
    assert_eq!(named("C | #G C | C | F"), ["C", "F"], "a letter is the same chord in any key");
}
