//! The library's per-frame effects as a stage plays them
//! (`effect_library_folder::show`).

use std::collections::BTreeMap;

use effect_library_folder::show::per_frame;
use light_effect_library::{Library, Loaded};
use show_cook::per_frame::{PerFrameAt, PerFrameClip, PerFrameEffects as _, PerFrameFixture, PerFrameTricks};

/// Each fixture's unit, a thousand apiece, plus its phase.
const UNITS: &str = "return {\n\tabout = \"unit and phase\",\n\tframe = function(ctx, fixture, params) return { Dimmer = fixture.unit * 1000 + fixture.phase } end,\n}\n";

fn clip(tricks: Option<PerFrameTricks>, matricks: Option<&str>) -> PerFrameClip {
    PerFrameClip {
        effect: "units".into(),
        matricks: matricks.map(str::to_string),
        tricks,
        params: BTreeMap::new(),
        fixtures: (1..=4).map(|chan| PerFrameFixture { chan, place: [0.0; 3], groups: Vec::new(), can: Vec::new() }).collect(),
    }
}

fn played(library: &Library, clip: &PerFrameClip) -> Vec<f32> {
    let mut player = per_frame(library).player();
    let mut out = Vec::new();
    player.frame(clip, PerFrameAt { tempo: 120.0, ..PerFrameAt::default() }, &mut out);
    out.iter().map(|v| v.value).collect()
}

/// A clip's own tricks (block, phase) reach a per-frame effect, over the
/// preset it names.
#[test]
fn a_clips_inline_tricks_reach_a_per_frame_effect() {
    let mut library = Library::default();
    assert_eq!(library.load("units", UNITS), Loaded::Ok);
    assert_eq!(library.load("wings two", "return { matricks = { wings = 2 } }"), Loaded::Ok);
    assert_eq!(played(&library, &clip(None, None)), [0.0, 1000.0, 2000.0, 3000.0], "one unit each, no phase");
    let block = PerFrameTricks { block: Some(2), phase: Some((0.0, 90.0)), ..PerFrameTricks::default() };
    assert_eq!(played(&library, &clip(Some(block), None)), [0.0, 0.0, 1090.0, 1090.0], "blocks of two, phased 0 to 90");
    let preset = played(&library, &clip(None, Some("wings two")));
    let over = played(&library, &clip(Some(PerFrameTricks { phase: Some((0.0, 90.0)), ..PerFrameTricks::default() }), Some("wings two")));
    assert_eq!(preset.iter().map(|v| (v / 1000.0).floor()).collect::<Vec<_>>(), over.iter().map(|v| (v / 1000.0).floor()).collect::<Vec<_>>(), "the preset's wings kept");
    assert!(over.iter().any(|v| v % 1000.0 > 0.0), "the clip's phase over the preset: {over:?}");
}
