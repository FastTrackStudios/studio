//! Nothing of a chart is lost, or drawn off its page, on the way to paper:
//! notes in a bar of any meter, more words than a line holds, a long
//! subtitle, a heading with no bars, letters no face has.

use kurbo::Affine;

use crate::api::pipeline::{ChartPipeline, Paper, Preset, PresetOptions};
use crate::engraver::layout::chart::lyric_lane::SungWord;
use crate::engraver::layout::chart::{ChartLayoutResult, expand_melodies_across_measures};
use crate::engraver::scene::node::{SceneNode, metadata_keys};
use crate::engraver::scene::paint::PaintCommand;

fn laid_out(source: &str) -> ChartLayoutResult {
    let chart = keyflow_lang::text::chart::parse_chart(source).expect("parses");
    let pipeline = ChartPipeline::shared().expect("the pipeline builds");
    pipeline.layout_preset(&chart, Preset::Page, PresetOptions::for_export().with_paper(Paper::A4))
}

/// Every node of the page with where it stands.
fn visit(node: &SceneNode, at: Affine, see: &mut impl FnMut(&SceneNode, Affine)) {
    let at = at * node.transform;
    see(node, at);
    for child in &node.children {
        visit(child, at, see);
    }
}

/// The sung words' boxes, left to right edges, on the page.
fn words(page: &ChartLayoutResult) -> Vec<(f64, f64)> {
    let mut boxes = Vec::new();
    visit(&page.scene, Affine::IDENTITY, &mut |node, at| {
        for word in node.get_json_metadata::<Vec<SungWord>>(metadata_keys::SUNG).into_iter().flatten() {
            let left = at * kurbo::Point::new(word.at[0], word.at[1]);
            let right = at * kurbo::Point::new(word.at[2], word.at[3]);
            boxes.push((left.x, right.x));
        }
    });
    boxes
}

/// The size and place of the text that starts with `start`.
fn text(page: &ChartLayoutResult, start: &str) -> (f64, kurbo::Point) {
    let mut found = None;
    visit(&page.scene, Affine::IDENTITY, &mut |node, at| {
        for command in &node.commands {
            if let PaintCommand::Text {
                text, font_size, position, ..
            } = command
                && text.starts_with(start)
            {
                found = Some((*font_size, at * *position));
            }
        }
    });
    found.unwrap_or_else(|| panic!("no {start:?} on the page"))
}

#[test]
fn each_bar_holds_the_notes_of_its_own_meter() {
    let chart = keyflow_lang::text::chart::parse_chart(
        "S\n#C 100bpm 2/2\n\nVS 2\n<< C ; m{ C:44 D:44 E:44 F:44 } >>\n<< G ; m{ G:44 A:44 B:44 C:54 } >>\n",
    )
    .expect("parses");
    // The chart's own count of beats is two; its bars hold four quarters.
    let bars = expand_melodies_across_measures(chart.sections[0].measures(), 2.0, 0);
    let notes = |bar: usize| bars.get(&bar).map_or(0, |bar| bar.segments.len());
    assert_eq!([notes(0), notes(1), notes(2)], [4, 4, 0]);
}

#[test]
fn more_words_than_a_line_holds_stay_on_the_page() {
    let line = "running through the broken city calling out your name again tonight";
    let words_of = |bars: usize| (1..=bars).map(|bar| format!("@{bar} {line}\n")).collect::<String>();
    let page = laid_out(&format!("S\n#C 90bpm 4/4\n\nVS 4\nC\nF\nG\nC\n[lyrics lrc]\n{}", words_of(4)));
    let sheet = &page.pages[0];
    let boxes = words(&page);
    assert_eq!(boxes.len(), 44, "every word is drawn");
    // At three quarters of their size or more: "running" on the first line.
    let full = laid_out("S\n#C 90bpm 4/4\n\nVS 4\nC\nF\nG\nC\n[lyrics lrc]\n@1 running\n");
    let width = |(left, right): (f64, f64)| right - left;
    assert!(width(boxes[0]) >= 0.74 * width(words(&full)[0]), "the words can be read");
    for (left, right) in boxes {
        assert!(
            left >= sheet.x_offset && right <= sheet.x_offset + sheet.width,
            "a word from {left} to {right} on a page from {} to {}",
            sheet.x_offset,
            sheet.x_offset + sheet.width
        );
    }
}

#[test]
fn a_heading_with_no_bars_still_makes_a_page() {
    let page = laid_out("My Song - Me\n120bpm 4/4\n\nVS\n");
    assert_eq!(page.pages.len(), 1);
    text(&page, "\u{201c}My Song");
    // Its one bar is in the chart's meter: one signature, not a change too.
    let threes = |source: &str| {
        let pipeline = ChartPipeline::shared().expect("the pipeline builds");
        pipeline
            .export_svg_pages_linked(&laid_out(source))
            .join("")
            .matches('\u{E083}')
            .count()
    };
    let head = "My Song - Me\n120bpm 3/4\n\nVS";
    assert_eq!(threes(head), threes(&format!("{head}\nC\n")));
}

#[test]
fn a_long_subtitle_stays_on_the_page_and_off_the_columns() {
    let subtitle =
        "arranged for the Sunday morning band with strings, two horns, a small choir and everybody else who came along to sing with us";
    let page = laid_out(&format!(
        "Rise ({subtitle}) - A. Lee, B. Kim, C. Montgomery\n#C 100bpm 4/4\n\nVS 1\nC\n"
    ));
    let (size, at) = text(&page, "arranged for");
    let width = crate::engraver::layout::chart::lyric_lane::upright().horizontal_advance(subtitle, size);
    let sheet = &page.pages[0];
    assert!(width / 2.0 <= sheet.width / 2.0 - 10.0, "{width} wide on {}", sheet.width);
    let (_, version) = text(&page, "V1");
    let (_, writer) = text(&page, "A. Lee");
    assert!(
        version.y > at.y + 5.0 && writer.y > at.y + 5.0,
        "the columns start under the subtitle"
    );
}

#[test]
fn a_letter_no_face_has_is_a_box_and_hebrew_runs_right_to_left() {
    let fonts = crate::engraver::fonts::ChartFontBundle::new().expect("the fonts load");
    let outline = |text: &str| fonts.text_outline(text, "FreeSans", 20.0, false);
    let (boxed, wide) = outline("\u{1F3B5}");
    assert!(wide > 5.0 && !boxed.elements().is_empty());
    // Two letters of different shapes, drawn last one first.
    let (alef_shin, _) = outline("\u{05D0}\u{05E9}");
    let (shin, shin_wide) = outline("\u{05E9}");
    let (alef, _) = outline("\u{05D0}");
    let mut drawn = shin;
    drawn.extend(Affine::translate((shin_wide, 0.0)) * alef);
    assert_eq!(alef_shin.elements(), drawn.elements());
}

#[test]
fn a_melody_in_scale_degrees_is_drawn_as_the_notes_it_names() {
    let drawn = |notes: &str| {
        let pipeline = ChartPipeline::shared().expect("the pipeline builds");
        let page = laid_out(&format!("S\n#D 100bpm 4/4\n\nVS\n<< D ; m{{ {notes} }} >>\n"));
        pipeline
            .export_svg_pages_linked(&page)
            .join("")
            .split("<text")
            .skip(1)
            .map(|text| {
                let place = |name: &str| {
                    text.split(&format!("{name}=\""))
                        .nth(1)
                        .and_then(|rest| rest.split('"').next())
                        .unwrap_or_default()
                        .to_owned()
                };
                (place(" x"), place(" y"), text.split('>').nth(1).unwrap_or_default().to_owned())
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(drawn("1_4 3_4 7b_4 4#_4"), drawn("D:44 F#:44 C:54 G#:44"));
}
