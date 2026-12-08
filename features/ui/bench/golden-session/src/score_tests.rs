//! The Ode to Joy's items engraved as the arrangement shows them
//! (`score-items`, #1139): pictures in `target/score-items/`.

use std::path::PathBuf;

use anyrender::{ImageRenderer as _, PaintScene as _};
use score_items::{Geometry, Staff, engrave, written};

/// The orchestra session's items on the track named `name`, as staves.
fn staves_of(name: &str) -> Vec<Staff> {
    let project = crate::orchestra();
    let track = project
        .tracks
        .all()
        .iter()
        .find(|track| track.name == name)
        .unwrap_or_else(|| panic!("a track {name}"))
        .id;
    let mut items: Vec<&item::Item> = project.items.on(track).collect();
    items.sort_by(|a, b| a.position.total_cmp(&b.position));
    items
        .into_iter()
        .map(|item| {
            let midi = midi_item::MidiItem::of(item).expect("a MIDI item");
            Staff::of_item(&midi, (item.position, item.length), &project.tempo, name)
        })
        .collect()
}

/// `staff` at `pps` pixels a second in a slot `height` tall.
fn geometry(staff: &Staff, pps: f64, height: f64) -> Geometry {
    let staves = staff.instrument.staves();
    Geometry {
        widths: staff.bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * pps).collect(),
        height,
        spatium: height / if staves > 1 { 20.0 } else { 11.0 },
        staves,
        chart: false,
    }
}

fn out(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../target/score-items");
    std::fs::create_dir_all(&dir).expect("the folder");
    dir.join(format!("{name}.png"))
}

/// A picture of `engraved` on a light ground, to look at.
fn picture(name: &str, engraved: &score_items::Engraved) {
    picture_of(name, engraved, engraved.scene.clone());
}

/// A picture of `engraved` as the arrangement paints it ([`score_items::Engraved::paint`]
/// onto a Frame canvas): the same as its recording.
fn painted(name: &str, engraved: &score_items::Engraved) {
    let mut scene = anyrender::Scene::new();
    let whole = kurbo::Rect::new(0.0, 0.0, engraved.width, engraved.height);
    engraved.paint(
        &mut frame::theme::runtime::AnyRender(&mut scene),
        whole,
        whole,
        kurbo::Affine::IDENTITY,
    );
    picture_of(name, engraved, scene);
}

fn picture_of(name: &str, engraved: &score_items::Engraved, scene: anyrender::Scene) {
    let (w, h) = (engraved.width.ceil() as u32, engraved.height.ceil() as u32);
    let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
    let mut pixels = Vec::new();
    renderer.render_to_vec(
        |painter| {
            painter.fill(
                peniko::Fill::NonZero,
                kurbo::Affine::IDENTITY,
                peniko::Color::from_rgb8(24, 34, 44),
                None,
                &kurbo::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)),
            );
            painter.append_scene(scene, kurbo::Affine::IDENTITY);
        },
        &mut pixels,
    );
    let file = std::fs::File::create(out(name)).expect("the picture");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .expect("a header")
        .write_image_data(&pixels)
        .expect("the pixels");
}

/// Each instrument's first phrase engraved at a readable zoom: its
/// barlines fall where the tempo map's bars end, within a pixel.
#[test]
fn every_instruments_first_phrase_engraves_with_its_bars_on_the_grid() {
    for name in ["Flute", "Clarinet", "Horns", "Timpani", "Violin 2", "Viola", "Cello", "Contrabass"] {
        let staff = staves_of(name).into_iter().next().expect("a phrase");
        assert_eq!(staff.bars.len(), 8, "{name}: eight bars");
        let score = written::score(&staff);
        // On a dark item: the notes in a track colour, the staff the theme's grey.
        let inks = score_items::Inks {
            notes: peniko::Color::from_rgb8(125, 211, 252),
            staff: peniko::Color::from_rgba8(212, 212, 216, 110),
        };
        let engraved = engrave(&score, &geometry(&staff, 160.0, 110.0), Some(inks)).expect("engraved");
        picture(&name.to_lowercase().replace(' ', "-"), &engraved);
        let chords: usize = score.parts[0]
            .measures
            .iter()
            .map(|m| {
                m.events
                    .iter()
                    .filter(|e| matches!(e, finale_import::score::model::Event::Chord(_)))
                    .count()
            })
            .sum();
        eprintln!("{name}: {} chords lit of {chords} written", engraved.heads.len());
        assert!(!engraved.heads.is_empty(), "{name}: its noteheads are found");
        assert!(
            engraved.off < 1.0,
            "{name}: barlines off the grid by {:.2} px ({:?})",
            engraved.off,
            engraved.barlines
        );
    }
}

/// Every phrase of a part puts its staff at one height in the slot,
/// whatever is above it: the bassoon's three phrases line up.
#[test]
fn a_parts_phrases_put_their_staff_at_one_height() {
    let tops: Vec<f64> = staves_of("Bassoon")
        .iter()
        .map(|staff| {
            let geometry = geometry(staff, 40.0, 70.0);
            let engraved = engrave(&written::score(staff), &geometry, None).expect("engraved");
            let top = engraved.staff_top.expect("its staff lines");
            assert!(
                (top - geometry.staff_top()).abs() < 0.01,
                "the staff where the geometry puts it: {top} against {}",
                geometry.staff_top()
            );
            top
        })
        .collect();
    assert_eq!(tops.len(), 3);
    assert!(tops.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01), "{tops:?}");
}

/// A chord chart's bars along the timeline, engraved by the chart
/// engraver itself (its fonts, slashes, symbols, cues), each where the
/// song's tempo map puts it: "Harbor Lights", keyflow-lang's made-up
/// master rhythm chart (pushes, hits, a key and a meter change).
#[test]
fn a_chord_charts_bars_engrave_along_the_timeline_as_its_pages_draw_them() {
    let text = include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf");
    let layout = chart_apply::layout(text).expect("the chart lays out");
    let played: Vec<(f64, usize, usize)> = layout.bars.iter().map(|bar| (bar.at, bar.section, bar.index)).collect();
    let staff = Staff::of_chart(std::sync::Arc::from(text), &played, (0.0, layout.song_end), &layout.tempo, "CHORD");
    assert!(staff.bars.len() > 8, "the song's bars");
    assert!(
        staff.chart.iter().filter(|bar| bar.is_some()).count() + 2 >= staff.bars.len(),
        "every bar but the count-in the chart's: {:?}",
        staff.chart
    );
    let piece = staff.window(0, 12);
    let geometry = Geometry {
        widths: piece.bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * 120.0).collect(),
        height: 140.0,
        spatium: 140.0 / 21.0,
        staves: 1,
        chart: true,
    };
    let inks = score_items::Inks {
        notes: peniko::Color::from_rgb8(250, 250, 250),
        staff: peniko::Color::from_rgba8(212, 212, 216, 110),
    };
    let engraved = score_items::engrave_chart(text, &piece.chart, &geometry, Some(inks)).expect("engraved");
    picture("chart", &engraved);
    painted("chart-painted", &engraved);
    // As the chart's own pages ink it.
    painted(
        "chart-paper",
        &score_items::engrave_chart(text, &piece.chart, &geometry, None).expect("engraved"),
    );
    assert_eq!(engraved.barlines.len(), 12);
    assert!(
        engraved.staff_top.is_some_and(|top| (top - geometry.staff_top()).abs() < 1.0),
        "the staff where the row puts it: {:?}",
        engraved.staff_top
    );
    assert!(engraved.prefix > 0.0, "a clef, key and time at its start");
}

/// A setlist song's chart (#1139, the owner's Merry and Bright): its count-in
/// then a tempo point that sets the meter again a hair past the count-in's
/// last barline (where the recording's downbeat fell) left a bar 0 ticks
/// long, and the arrangement, judging the item by its narrowest quarter
/// note, never drew its chart. Made up here: the shape, not the song.
#[test]
fn a_tempo_point_a_hair_past_a_barline_leaves_no_bar_and_the_chart_engraves() {
    let text = "Hair Test - Nobody\n#B 85bpm 4/4\n\nCount 2\n\nVS 4\nBmaj7 / G#m7 / C#m9 / F#7 /\nBmaj7\n>F#7_4 r2.\nB\n";
    let layout = chart_apply::layout(text).expect("the chart lays out");
    let played: Vec<(f64, usize, usize)> = layout.bars.iter().map(|bar| (bar.at, bar.section, bar.index)).collect();
    let bar = 4.0 * 60.0 / 85.001;
    let four = tempo_map::TimeSignature::default();
    let point = |at: f64| tempo_map::TempoPoint {
        signature: Some(four),
        ..tempo_map::TempoPoint::new(at, 85.001)
    };
    // The count-in's two bars end at 2 bars; the song's own start 15 µs later.
    let tempo = tempo_map::TempoMap::from_points(85.001, four, [point(0.0), point(2.0 * bar + 15e-6)]);
    let staff = Staff::of_chart(std::sync::Arc::from(text), &played, (7.6e-6, 6.0 * bar), &tempo, "Chart");
    assert!(
        staff.bars.iter().all(|b| b.length >= score_items::staff::SLIVER),
        "no sliver of a bar: {:?}",
        staff.bars.iter().map(|b| (b.length, b.seconds)).collect::<Vec<_>>()
    );
    assert_eq!(staff.bars.len(), 6, "the count-in's two and the song's four");
    assert_eq!(
        staff.chart.iter().filter(|b| b.is_some()).count(),
        6,
        "every bar the chart's (the count-in its own two)"
    );
    let geometry = Geometry {
        widths: staff.bars.iter().map(|b| (b.seconds.1 - b.seconds.0) * 30.0).collect(),
        height: 138.0,
        spatium: 138.0 / 21.0,
        staves: 1,
        chart: true,
    };
    let engraved = score_items::engrave_chart(text, &staff.chart, &geometry, None).expect("engraved");
    assert!(engraved.staff_top.is_some(), "its staff drawn");
}

/// How many of `engraved`'s pixels are ink, drawn on a dark ground.
fn ink_pixels(engraved: &score_items::Engraved) -> usize {
    let (w, h) = (engraved.width.ceil() as u32, engraved.height.ceil() as u32);
    let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
    let mut pixels = Vec::new();
    renderer.render_to_vec(
        |painter| painter.append_scene(engraved.scene.clone(), kurbo::Affine::IDENTITY),
        &mut pixels,
    );
    pixels
        .chunks(4)
        .filter(|px| px[3] > 128 && (px[0] > 128 || px[1] > 128 || px[2] > 128))
        .count()
}

/// A whole song across a window (14 and 30 px a second, a bar 40 to 80 px):
/// too far out for its bars, the chart's row draws its form, never nothing:
/// its sections' labels, its barlines, its chords where they fit.
#[test]
fn a_chart_too_far_out_to_read_draws_its_form() {
    let text = include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf");
    let layout = chart_apply::layout(text).expect("the chart lays out");
    let played: Vec<(f64, usize, usize)> = layout.bars.iter().map(|bar| (bar.at, bar.section, bar.index)).collect();
    let staff = Staff::of_chart(std::sync::Arc::from(text), &played, (0.0, layout.song_end), &layout.tempo, "Chart");
    let inks = score_items::Inks {
        notes: peniko::Color::from_rgb8(250, 250, 250),
        staff: peniko::Color::from_rgba8(212, 212, 216, 110),
    };
    for pps in [14.0, 30.0] {
        let geometry = Geometry {
            widths: staff.bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * pps).collect(),
            height: 138.0,
            spatium: 138.0 / 21.0,
            staves: 1,
            chart: true,
        };
        let form = score_items::engrave_chart_form(text, &staff.chart, &geometry, Some(inks)).expect("its form");
        picture(&format!("chart-form-{pps}"), &form);
        assert!(
            ink_pixels(&form) > 2_000,
            "{pps} px/s: its form drawn ({} ink pixels)",
            ink_pixels(&form)
        );
    }
}
