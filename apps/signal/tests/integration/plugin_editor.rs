//! A block's face as a plug-in's editor (`block-faces`' `editor`, frame's
//! nice-plug embed): the face its block wears opens from the generated
//! faces, paints, shows the block's values, and an edit of it is the
//! block's.

use std::sync::{Arc, Mutex, PoisonError};

use block_faces::choice::Pick;
use block_faces::editor::{BlockEditor, block_edit};
use frame::embed::{EngineCall, Tally};
use frame::surface::proto::{Catalog, EditPhase, ParamAddr};

/// The tape delay's block, at its contract's defaults.
fn tape_delay() -> Vec<(String, f64)> {
    delay::parameters()
        .iter()
        .map(|p| {
            let key = signal::parameter_key(&p.id);
            let value = if key == "profile" { 2.0 } else { p.default };
            (key, value)
        })
        .collect()
}

#[test]
fn a_blocks_face_opens_as_a_plug_in_editor_and_its_edits_are_the_blocks() {
    let dir = tempfile::tempdir().expect("a folder");
    plugin_faces::write_only(dir.path(), &["60-dly-tape".to_owned()]);
    let params = tape_delay();
    let heard: Arc<Mutex<Vec<(String, f64)>>> = Arc::default();
    let into = Arc::clone(&heard);
    let pick = Pick {
        algorithm: Some("tape"),
        ..Pick::default()
    };
    let editor = BlockEditor::open(dir.path(), "delay", pick, &params, move |key, value| {
        into.lock().unwrap_or_else(PoisonError::into_inner).push((key, value))
    })
    .expect("the tape delay's face opens");
    assert_eq!(editor.face.face, "60-dly-tape");

    // It lays itself out for a slot and paints.
    let painted = editor.with(|embed| {
        embed.set_size(760.0, 164.0);
        let mut tally = Tally::default();
        embed.record(&mut tally, kurbo::Affine::IDENTITY);
        tally.fills + tally.strokes
    });
    assert!(painted > 100, "the face paints: {painted} marks");

    // An edit of its Level (0 dB, all wet) is the block's mix.
    let catalog: Catalog =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("rig-faces/rig-faces.catalog.json")).expect("the catalog"))
            .expect("a catalog");
    let level = catalog
        .param(&ParamAddr::new("dly/level"))
        .expect("a level")
        .range
        .to_normalized(0.0);
    let call = EngineCall::SetParam {
        addr: ParamAddr::new("dly/level"),
        value: level,
        phase: EditPhase::Change,
    };
    let (key, mix) = block_edit("dly", &catalog, &call, &params).expect("bound");
    assert_eq!(key, "mix");
    assert!((mix - 1.0).abs() < 1e-6, "{mix}");
    // A control that is none of the block's (its nameplate's arrow) is none.
    let arrow = EngineCall::SetParam {
        addr: ParamAddr::new("dly/preset_next"),
        value: 1.0,
        phase: EditPhase::Change,
    };
    assert_eq!(block_edit("dly", &catalog, &arrow, &params), None);
    // The bypass is the block's.
    let on = EngineCall::SetParam {
        addr: ParamAddr::new("dly/on"),
        value: 0.0,
        phase: EditPhase::End,
    };
    assert_eq!(block_edit("dly", &catalog, &on, &params), Some(("on".to_owned(), 0.0)));
    editor.show(&params);
    assert!(
        heard.lock().unwrap_or_else(PoisonError::into_inner).is_empty(),
        "showing values edits nothing"
    );
}

/// The same face drawn on the CPU from its markup, as a browser draws it
/// (`block_faces::surface`): it paints, and a hand dragging on it edits
/// the block.
#[test]
fn a_blocks_face_drawn_from_its_markup_paints_and_a_hand_on_it_edits_the_block() {
    let dir = tempfile::tempdir().expect("a folder");
    plugin_faces::write_only(dir.path(), &["60-dly-tape".to_owned()]);
    let set = dir.path().join("rig-faces");
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(set.join("faces.json")).expect("the manifest")).expect("json");
    let face = block_faces::choice::editor_face_in(
        &doc,
        "delay",
        Pick {
            algorithm: Some("tape"),
            ..Pick::default()
        },
    )
    .expect("a face");
    let markup = std::fs::read_to_string(set.join(format!("{}.frame", face.face))).expect("its markup");
    let catalog = std::fs::read_to_string(set.join("rig-faces.catalog.json")).expect("the catalog");
    let mut surface = block_faces::surface::FaceSurface::parse(face, &markup, &catalog).expect("it parses");
    let (w, h) = surface.fit((598.0, 237.0));
    assert!(
        w <= 598.0 + 1e-9 && h <= 237.0 + 1e-9 && (w > 590.0 || h > 230.0),
        "fitted whole: {w}×{h}"
    );
    surface.show(&tape_delay());
    let png = surface.png(1.0, 0.0).expect("a picture");
    assert!(
        png.len() > 2_000 && png.starts_with(&[0x89, b'P', b'N', b'G']),
        "a PNG of the face: {} bytes",
        png.len()
    );
    let mut edits = Vec::new();
    'grid: for y in (10..h as i32).step_by(14) {
        for x in (10..w as i32).step_by(14) {
            let (x, y) = (f64::from(x), f64::from(y));
            edits.extend(surface.down((x, y), false, 0.0));
            edits.extend(surface.moved((x + 30.0, y - 30.0), 16.0));
            edits.extend(surface.up((x + 30.0, y - 30.0), 32.0));
            if edits.iter().any(|(key, _)| key != "on") {
                break 'grid;
            }
        }
    }
    let keys: Vec<String> = delay::parameters().iter().map(|p| signal::parameter_key(&p.id)).collect();
    assert!(
        edits.iter().any(|(key, _)| keys.contains(key)),
        "a drag on the face edits a parameter of the block: {edits:?}"
    );
}
