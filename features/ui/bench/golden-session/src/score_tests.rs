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
    Geometry { widths: staff.bars.iter().map(|bar| (bar.seconds.1 - bar.seconds.0) * pps).collect(), height, spatium: height / if staves > 1 { 20.0 } else { 11.0 }, staves }
}

fn out(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../target/score-items");
    std::fs::create_dir_all(&dir).expect("the folder");
    dir.join(format!("{name}.png"))
}

/// A picture of `engraved` on a light ground, to look at.
fn picture(name: &str, engraved: &score_items::Engraved) {
    let (w, h) = (engraved.width.ceil() as u32, engraved.height.ceil() as u32);
    let mut renderer = anyrender_vello_cpu::VelloCpuImageRenderer::new(w, h);
    let mut pixels = Vec::new();
    renderer.render_to_vec(
        |painter| {
            painter.fill(peniko::Fill::NonZero, kurbo::Affine::IDENTITY, peniko::Color::from_rgb8(24, 34, 44), None, &kurbo::Rect::new(0.0, 0.0, f64::from(w), f64::from(h)));
            painter.append_scene(engraved.scene.clone(), kurbo::Affine::IDENTITY);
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
