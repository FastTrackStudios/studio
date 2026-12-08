//! `--frame`: one frame as Studio answers it, read into the viewer's DMX
//! with no network.

use serde_json::json;
use stage_viz::DmxUniverses;
use stage_viz::dmx::frame_from_json;

fn bytes(first: &[u8]) -> Vec<u8> {
    let mut levels = vec![0_u8; 512];
    levels[..first.len()].copy_from_slice(first);
    levels
}

#[test]
fn a_frame_reads_as_the_engine_and_the_lens_answer_it() {
    let engine =
        json!({ "fixtures": [], "universes": [{ "universe": 1, "bytes": bytes(&[255, 10]) }, { "universe": 2, "bytes": bytes(&[7]) }] });
    let frame = frame_from_json(&engine).unwrap();
    assert_eq!(
        frame.iter().map(|(n, levels)| (*n, levels[0], levels.len())).collect::<Vec<_>>(),
        vec![(1, 255, 512), (2, 7, 512)]
    );
    let wrapped = json!({ "result": { "at": { "seconds": 30.0 }, "universes": [{ "universe": 1, "bytes": bytes(&[255, 10]) }] } });
    assert_eq!(frame_from_json(&wrapped).unwrap()[0], frame[0], "an MCP tool's answer, as is");
    let dmx = DmxUniverses::new();
    for (universe, levels) in &frame {
        dmx.write_universe(*universe, levels);
    }
    assert_eq!(dmx.snapshot()[&1][..2], [255, 10], "the viewer's DMX holds it");
}

#[test]
fn a_frame_without_bytes_says_what_to_ask_for() {
    assert!(
        frame_from_json(&json!({ "fixtures": [] }))
            .unwrap_err()
            .contains("lights_read.frame with bytes")
    );
    assert!(
        frame_from_json(&json!({ "universes": [{ "universe": 1, "bytes": [256] }] }))
            .unwrap_err()
            .contains("0 to 255")
    );
    assert!(
        frame_from_json(&json!({ "universes": [] }))
            .unwrap_err()
            .contains("nothing is patched")
    );
}
