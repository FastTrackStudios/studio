//! Nothing of a chart is lost, or drawn off its page, on the way to paper:
//! notes in a bar of any meter, more words than a line holds, a long
//! subtitle, a heading with no bars, letters no face has.

use super::rhythm_chart_layout::count_glyphs;
use kurbo::{Affine, Rect};

use crate::api::pipeline::{ChartPipeline, Paper, Preset, PresetOptions};
use crate::engraver::layout::chart::lyric_lane::SungWord;
use crate::engraver::layout::chart::notation_renderer::scene_ink_bounds;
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

/// Each text drawn on the pages of `text`, and its `x`.
fn words_at(text: &str) -> Vec<(f64, String)> {
    let pipeline = ChartPipeline::shared().expect("the pipeline builds");
    let svg = pipeline.export_svg_pages_linked(&laid_out(text)).join("");
    svg.split("<text")
        .skip(1)
        .filter_map(|text| {
            let x = text.split(" x=\"").nth(1)?.split('"').next()?.parse().ok()?;
            Some((x, text.split('>').nth(1)?.trim_end_matches("</text").to_owned()))
        })
        .collect()
}

#[test]
fn a_cue_longer_than_the_line_starts_on_the_page() {
    let long = "Kick on one and three, hats closed until the last two bars, then open up ".repeat(3);
    let drawn = words_at(&format!("S - B\n#C 100bpm 4/4\n\nVS 1\n@drums \"{}\"\nC\n", long.trim()));
    let cue = drawn.iter().find(|(_, words)| words.starts_with("Kick")).expect("the cue is drawn");
    assert!(cue.0 >= 0.0, "it starts at {}", cue.0);
}

#[test]
fn a_hairpin_into_the_next_section_is_drawn_there_too() {
    let count = |text: &str| {
        let mut found = 0;
        visit(&laid_out(text).scene, Affine::IDENTITY, &mut |node, _| {
            found += usize::from(node.get_element_type() == Some("hairpin"));
        });
        found
    };
    let text = |to: &str| format!("S - B\n#C 100bpm 4/4\n\nVS 1\nhairpin < 1..{to}\nG\n\nCH 2\nC\nF\n");
    assert_eq!(count(&text("4")), 1);
    assert_eq!(count(&text("+1:4")), 2);
}

#[test]
fn a_long_section_note_is_wrapped_not_shrunk_away() {
    let drawn = words_at("S - B\n#C 100bpm 4/4\n\nVS 1 (drums and bass only, keys pad)\nC\n");
    let lines: Vec<_> = drawn
        .iter()
        .filter(|(_, words)| "DRUMS AND BASS ONLY, KEYS PAD".contains(words.as_str()))
        .collect();
    assert!(lines.len() > 1, "{drawn:?}");
}

/// The left and right of the ink of the text opening with `start`, on the page `scene` is.
fn ink_of(text: &str, start: &str) -> Rect {
    let mut found = None;
    visit(&laid_out(text).scene, Affine::IDENTITY, &mut |node, at| {
        let has = node
            .commands
            .iter()
            .any(|command| matches!(command, PaintCommand::Text { text, .. } if text.starts_with(start)));
        if has && let Some(ink) = scene_ink_bounds(node, at * node.transform.inverse()) {
            found = Some(ink);
        }
    });
    found.expect("it is drawn")
}

#[test]
fn a_cue_after_a_dynamic_ends_on_the_page() {
    let cue = "@drums:3 \"hats closed until the last bar, then open up all the way\"";
    let ink = ink_of(&format!("S - B\n#C 100bpm 4/4\n\nVS 4\nC\nF\nG\ndyn f\n{cue}\nC\n"), "hats");
    assert!(ink.x1 <= 595.0, "{ink:?}");
}

#[test]
fn a_very_long_title_leaves_the_page_number_alone() {
    let title = "A Song With A Title Longer Than Any Page Is Wide ".repeat(4);
    let drawn = words_at(&format!("{title}- B\n#C 100bpm 4/4\n\nVS 160\n{}", "C\n".repeat(160)));
    let head = drawn.iter().find(|(_, words)| words.ends_with('…')).expect("it is cut short");
    assert!(head.1.chars().count() < 100, "{}", head.1);
}

#[test]
fn a_bar_of_six_eight_is_as_long_as_its_chords() {
    use crate::engraver::layout::chart::rhythm_builder::{RhythmBuildConfig, RhythmSource, build_rhythm};
    let ticks = |bar: &str, meter: (u8, u8)| -> Vec<i32> {
        let text = format!("S - B\n#C 100bpm {}/{}\n\nVS 1\n{bar}\n", meter.0, meter.1);
        let chart = keyflow_lang::text::chart::parse_chart(&text).expect("parses");
        let config = RhythmBuildConfig {
            time_signature: meter,
            ..RhythmBuildConfig::default()
        };
        let built = build_rhythm(
            RhythmSource::SlashNotation {
                chords: &chart.sections[0].measures()[0].chords,
                spillbacks: None,
            },
            &config,
        );
        built.entries.iter().map(|entry| entry.duration().ticks()).collect()
    };
    assert_eq!(ticks("C // Dm7 / G7 ///", (6, 8)), [480, 240, 720]);
    assert_eq!(ticks("C /// G7 ///", (6, 8)), [720, 720]);
    assert_eq!(ticks("C ////// F //// G //", (12, 8)), [720, 720, 720, 240, 480]);
}

#[test]
fn flat_keys_have_flats() {
    use crate::engraver::layout::chart::prefix_renderer::key_to_fifths;
    for (name, fifths) in [("bCb", -7), ("bAbm", -7), ("bGb", -6), ("bEbm", -6), ("#B", 5), ("#G#m", 5)] {
        let chart = keyflow_lang::text::chart::parse_chart(&format!("S - B\n{name} 100bpm 4/4\n\nVS 1\nC\n")).expect("parses");
        assert_eq!(key_to_fifths(chart.initial_key.as_ref().expect("a key")), fifths, "{name}");
    }
}

#[test]
fn a_voice_shows_what_another_altered() {
    let signs = |upper: &str, lower: &str| {
        let text = format!("S - B\n#C 100bpm 4/4 treble\n\nVS\n<< G ; m{{ {upper} }} ; m{{ {lower} }} >>\n");
        let page = laid_out(&text);
        ['\u{E261}', '\u{E262}']
            .map(|sign| count_glyphs(&page.scene, sign))
            .iter()
            .sum::<usize>()
    };
    let upper = "F#:54 E:54 D:52";
    assert_eq!(signs(upper, "B:42 E:54 E:54"), 1);
    assert_eq!(signs(upper, "B:42 F:54 E:54"), 2, "a natural for the lower F");
    // The upper C# is the one above its A: the lower's own is another line's.
    assert_eq!(signs("<A:4 C#>4 r4 r2", "r4 C#:44 r2"), 2);
}

/// Where each of `signs` stands on the page, left to right.
fn places(page: &ChartLayoutResult, signs: &[char]) -> Vec<(f64, f64, char)> {
    let mut found = Vec::new();
    visit(&page.scene, Affine::IDENTITY, &mut |node, at| {
        for command in &node.commands {
            if let PaintCommand::Glyph { codepoint, position, .. } = command
                && signs.contains(codepoint)
            {
                let at = at * *position;
                found.push((at.x, at.y, *codepoint));
            }
        }
    });
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found
}

#[test]
fn a_key_change_cancels_the_signs_it_drops() {
    use crate::engraver::layout::chart::prefix_renderer::naturals_width;
    let page = laid_out("S - B\n#A 100bpm 4/4\n\nVS 4\nA | D | #G G | C\n");
    // A's C# and G# are cancelled, its F# stays.
    let naturals = places(&page, &['\u{E261}']);
    let sharps = places(&page, &['\u{E262}']);
    assert_eq!(naturals.len(), 2);
    let cancelled: Vec<f64> = naturals.iter().map(|sign| sign.1).collect();
    let opening: Vec<f64> = sharps.iter().take(3).map(|sign| sign.1).collect();
    assert!(
        (cancelled[0] - opening[1]).abs() < 0.01 && (cancelled[1] - opening[2]).abs() < 0.01,
        "{cancelled:?} {opening:?}"
    );
    assert!(naturals_width(3, 1, 5.0) > 0.0);
}

#[test]
fn the_digits_of_a_meter_stand_apart() {
    let page = laid_out("S - B\n#C 100bpm 12/8\n\nVS 2\nC | F\n");
    let digits = places(&page, &['\u{E081}', '\u{E082}', '\u{E088}']);
    let (one, two) = (digits[0], digits.iter().find(|digit| digit.2 == '\u{E082}').expect("a two"));
    assert!(two.0 - one.0 > 5.5, "{digits:?}");
}

#[test]
fn a_twelve_eight_count_in_has_a_number_for_each_beat() {
    let page = laid_out("S - B\n#C 100bpm 12/8\n\nCount 2\n\nVS 2\nC | F\n");
    let mut numbers = 0;
    visit(&page.scene, Affine::IDENTITY, &mut |node, _| {
        for command in &node.commands {
            if let PaintCommand::Text { text, .. } = command {
                numbers += usize::from(text == "4");
            }
        }
    });
    assert!(numbers >= 2, "each bar's fourth beat: {numbers}");
}

#[test]
fn a_last_line_has_company() {
    for lines in 9..=22 {
        let page = laid_out(&format!("Song - Band\n#C 100bpm 4/4\n\nVS\n{}", "C | F | G | C\n".repeat(lines)));
        assert!(page.pages.last().expect("a page").systems.len() > 1, "{lines} lines");
        assert_eq!(page.pages.iter().map(|page| page.systems.len()).sum::<usize>(), lines);
    }
}

#[test]
fn stacked_marks_stay_off_the_staff_above() {
    let page = laid_out("Song - Band\n#C 100bpm 4/4\n\nVS 8\nC | F | G | C\n^\"One\" ^\"Two\" ^\"Three\" ->80bpm a tempo C | F | G | C\n");
    let (size, at) = text(&page, "a tempo");
    let upper = page.beat_positions.iter().find(|beat| beat.system == 0).expect("line one");
    assert!(at.y - size > upper.staff_y + upper.staff_height, "{at:?}");
}

#[test]
fn words_side_by_side_take_one_row() {
    let second_line = |bar: &str| {
        let page = laid_out(&format!("Song - Band\n#C 100bpm 4/4\n\nVS 8\nC | F | G | C\n{bar} | F | G\n"));
        page.beat_positions.iter().find(|beat| beat.system == 1).expect("line two").staff_y
    };
    let beside = second_line("^\"A\" C / ^\"B\" F / | ^\"C\" G ^\"D\" Am ^\"E\" F ^\"F\" C");
    assert_eq!(beside, second_line("^\"A\" C / F / | ^\"C\" G Am F C"));
}

#[test]
fn long_words_round_the_page_are_set_smaller() {
    use crate::engraver::layout::chart::lyric_lane::upright;
    let part = "Acoustic guitar and backing vocals, capo two, standard tuning, second and third verses only";
    let foot = "Copyright of nobody at all, made up for a test, ".repeat(5);
    let title = "千本桜".repeat(8);
    let page = laid_out(&format!(
        "{title} - The Band\n#C 100bpm 4/4\n\\part \"{part}\"\n\\footer = \"{foot}\"\n\nVS 1\nC\n"
    ));
    let sheet = page.pages[0].width;
    let (size, _) = text(&page, "\u{201c}千");
    assert!(size * 26.0 <= sheet, "a character is as wide as it is high: {size}");
    let (size, at) = text(&page, "ACOUSTIC");
    let (writer, band) = text(&page, "The Band");
    let end = at.x + upright().horizontal_advance(&part.to_uppercase(), size);
    assert!(end < band.x - 40.0 && writer > 8.0, "{end} {band:?} {writer}");
    let (size, _) = text(&page, "Copyright");
    assert!(upright().horizontal_advance(foot.trim(), size) < sheet, "{size}");
}

const LONG_NOTE: &str = "\"Drums out and bass on the root while keys swell into the chorus with guitars muted until the end\"";

/// The section labels' ink, in order.
fn labels(page: &ChartLayoutResult) -> Vec<Rect> {
    use crate::engraver::scene::id::ElementType;
    let mut found = Vec::new();
    visit(&page.scene, Affine::IDENTITY, &mut |node, at| {
        if node.id.as_ref().is_some_and(|id| id.element_type == ElementType::RehearsalMark) {
            found.extend(scene_ink_bounds(node, at * node.transform.inverse()));
        }
    });
    found
}

#[test]
fn a_long_section_note_stays_off_the_next_label_and_on_the_page() {
    let bars = "C | F | G | C\n";
    for lines in 1..=12 {
        let source = format!(
            "S - B\n#C 100bpm 4/4\n\nIN {}\n{}\nVS 4 {LONG_NOTE}\n{bars}\nCH 4\n{bars}",
            lines * 4,
            bars.repeat(lines)
        );
        let page = laid_out(&source);
        let labels = labels(&page);
        assert_eq!(labels.len(), 3);
        let sheet = &page.pages[0];
        assert!(
            labels[1].y1 <= sheet.y_offset + sheet.height - sheet.margins.bottom + 5.0,
            "{lines}: {labels:?}"
        );
        let same_page = (labels[1].x0 - labels[2].x0).abs() < 100.0;
        assert!(!same_page || labels[2].y0 >= labels[1].y1, "{lines}: {labels:?}");
    }
}

#[test]
fn a_section_longer_than_its_note_keeps_its_spacing() {
    let staves = |note: &str| {
        let page = laid_out(&format!(
            "S - B\n#C 100bpm 4/4\n\nVS 12 {note}\n{}\nCH 4\nC | F | G | C\n",
            "C | F | G | C\n".repeat(3)
        ));
        page.beat_positions.iter().map(|beat| beat.staff_y).collect::<Vec<_>>()
    };
    assert_eq!(staves(LONG_NOTE), staves(""));
}

#[test]
fn a_folded_charts_footer_stays_at_the_foot() {
    use crate::api::pipeline::ChartMode;
    let source = format!(
        "S - B\n#C 100bpm 4/4\n\n{}",
        "VS 4\nC | F | G | C\n\nCH 4\nF | G | C | C\n\n".repeat(3)
    );
    let chart = keyflow_lang::text::chart::parse_chart(&source).expect("parses");
    let options = PresetOptions::for_export().with_paper(Paper::A4).with_mode(ChartMode::Folded);
    let page = ChartPipeline::shared()
        .expect("builds")
        .layout_preset(&chart, Preset::Page, options);
    let (_, foot) = text(&page, "Created with");
    let sheet = &page.pages[0];
    assert!((foot.y - (sheet.y_offset + sheet.height - 15.0)).abs() < 0.01, "{foot:?}");
}
