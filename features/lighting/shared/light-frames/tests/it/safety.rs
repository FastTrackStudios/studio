//! Out of the Black against the strobe ceiling (#882, 3 Hz): where old
//! Studio's show flashed faster, which the translated show reproduces.

use light_frames::{Kinds, STROBE_CEILING_HZ, flashing, strobe_channel_frames};

use crate::ootb;

#[test]
fn where_the_show_flashes_faster_than_three_hertz() {
    let text = ootb::song_text();
    let document: serde_json::Value = serde_json::from_str(&text).unwrap();
    let stage = ootb::stage(&document);
    let kinds = Kinds::of_patch(&stage.table);
    let golden = ootb::golden();
    let over = flashing(&golden, &kinds, STROBE_CEILING_HZ);
    // A chase across fixtures is not a flash: what counts is one fixture
    // flashing faster than the ceiling. Those stretches, merged in time.
    let mut spans: Vec<(usize, usize, f64)> = Vec::new();
    let mut single: Vec<_> = over.iter().filter(|f| f.channel.is_some()).collect();
    single.sort_by_key(|f| f.from_frame);
    for f in single {
        match spans.last_mut() {
            Some(last) if f.from_frame <= last.1 + 40 => {
                last.1 = last.1.max(f.to_frame);
                last.2 = last.2.max(f.peak_hz);
            }
            _ => spans.push((f.from_frame, f.to_frame, f.peak_hz)),
        }
    }
    for (from, to, peak) in &spans {
        println!(
            "a fixture over {STROBE_CEILING_HZ} Hz: audio {:.2} s to {:.2} s, peak {peak} flashes in a second",
            *from as f64 / 40.0,
            *to as f64 / 40.0
        );
    }
    let seconds: f64 = spans.iter().map(|(from, to, _)| (to - from + 1) as f64 / 40.0).sum();
    let strobing = strobe_channel_frames(&golden, &kinds);
    println!(
        "{} stretches, {seconds:.1} s in all; a shutter strobe open in {strobing} frames",
        spans.len()
    );
    // Pinned, so a change to the show or the detector is seen.
    assert_eq!(spans.len(), SPANS, "{spans:?}");
}

/// What old Studio's Out of the Black (the recital show, voyager f2941105)
/// does over 3 Hz (and the translation reproduces): measured.
const SPANS: usize = 18;
