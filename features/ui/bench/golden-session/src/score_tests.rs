//! The Ode to Joy's items engraved as the arrangement shows them
//! (`score-items`, #1139): pictures in `target/score-items/`.

use std::path::PathBuf;

use anyrender::{ImageRenderer as _, PaintScene as _};
use score_items::{Geometry, Staff, engrave, written};

/// The orchestra session's items on the track named `name`, as staves.
fn staves_of(name: &str) -> Vec<Staff> {
    let project = crate::orchestra();
    let track = project.tracks.all().iter().find(|track| track.name == name).unwrap_or_else(|| panic!("a track {name}")).id;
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
    Geometry { widths: staff.bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * pps).collect(), height, spatium: height / if staves > 1 { 20.0 } else { 11.0 }, staves, chart: false }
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
    engraved.paint(&mut frame::theme::runtime::AnyRender(&mut scene), whole, whole, kurbo::Affine::IDENTITY);
    picture_of(name, engraved, scene);
}

fn picture_of(name: &str, engraved: &score_items::Engraved, scene: anyrender::Scene) {
    let (w, h) = (engraved.width.ceil() as u32, engraved.height.ceil() as u32);
    let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
    let mut pixels = Vec::new();
    renderer.render_to_vec(
        |painter| {
            painter.fill(peniko::Fill::NonZero, kurbo::Affine::IDENTITY, peniko::Color::from_rgb8(24, 34, 44), None, &kurbo::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)));
            painter.append_scene(scene, kurbo::Affine::IDENTITY);
        },
        &mut pixels,
    );
    let file = std::fs::File::create(out(name)).expect("the picture");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), w, h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().expect("a header").write_image_data(&pixels).expect("the pixels");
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
        let inks = score_items::Inks { notes: peniko::Color::from_rgb8(125, 211, 252), staff: peniko::Color::from_rgba8(212, 212, 216, 110) };
        let engraved = engrave(&score, &geometry(&staff, 160.0, 110.0), Some(inks)).expect("engraved");
        picture(&name.to_lowercase().replace(' ', "-"), &engraved);
        let chords: usize = score.parts[0].measures.iter().map(|m| m.events.iter().filter(|e| matches!(e, finale_import::score::model::Event::Chord(_))).count()).sum();
        eprintln!("{name}: {} chords lit of {chords} written", engraved.heads.len());
        assert!(!engraved.heads.is_empty(), "{name}: its noteheads are found");
        assert!(engraved.off < 1.0, "{name}: barlines off the grid by {:.2} px ({:?})", engraved.off, engraved.barlines);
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
            assert!((top - geometry.staff_top()).abs() < 0.01, "the staff where the geometry puts it: {top} against {}", geometry.staff_top());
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
    assert!(staff.chart.iter().filter(|bar| bar.is_some()).count() + 2 >= staff.bars.len(), "every bar but the count-in the chart's: {:?}", staff.chart);
    let piece = staff.window(0, 12);
    let geometry = Geometry { widths: piece.bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * 120.0).collect(), height: 140.0, spatium: 140.0 / 21.0, staves: 1, chart: true };
    let inks = score_items::Inks { notes: peniko::Color::from_rgb8(250, 250, 250), staff: peniko::Color::from_rgba8(212, 212, 216, 110) };
    let engraved = score_items::engrave_chart(text, &piece.chart, &geometry, Some(inks)).expect("engraved");
    picture("chart", &engraved);
    painted("chart-painted", &engraved);
    // As the chart's own pages ink it.
    painted("chart-paper", &score_items::engrave_chart(text, &piece.chart, &geometry, None).expect("engraved"));
    assert_eq!(engraved.barlines.len(), 12);
    assert!(engraved.staff_top.is_some_and(|top| (top - geometry.staff_top()).abs() < 1.0), "the staff where the row puts it: {:?}", engraved.staff_top);
    assert!(engraved.prefix > 0.0, "a clef, key and time at its start");
}
