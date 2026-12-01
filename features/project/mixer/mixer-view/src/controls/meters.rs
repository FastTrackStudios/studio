//! A track's meter, drawn: the levels come from `mixer-store`'s meters.

use crate::art::vector_controls as art;
use mixer_store::use_meters;

use crate::prelude::*;

/// A track's stereo meter, with REAPER's dB scale printed down its left.
///
/// The scale belongs *inside* the meter, not beside it: `mcp.meter` is one
/// rect covering both and REAPER draws the numbers as part of the widget.
/// Laid out as a separate column the bars have nowhere to go but under the
/// button stack — which is exactly what the first version of this strip did.
///
/// Levels are linear 0..1 as the frame carries them; the marks are labels,
/// not a conversion.
#[component]
pub fn TrackMeter(
    /// The track's GUID.
    track: String,
    /// The meter's box, which includes the scale when it is printed.
    ///
    /// 26, so the block ends exactly where the fader's cap begins.
    /// Measured against REAPER: its scale's right edge is at x=23 and its
    /// cap's left at 30, with the bars between them. At 24 the block
    /// stopped short and the scale had to be set small to fit.
    #[props(default = 26)]
    width: u32,
    #[props(default = 120)] height: u32,
    /// Print the dB scale inside the meter, as the mixer does.
    #[props(default = true)]
    scale: bool,
    /// What the unlit bars sit on. The track panel passes its own
    /// background, because REAPER's meter there is invisible at rest.
    #[props(default)]
    well: Option<String>,
) -> Element {
    let meters = use_meters();
    // Its strip's own signal (found again only when the strip changes):
    // reading it subscribes this meter to that strip alone.
    let signal = use_memo(use_reactive!(|track| meters.signal(&track)));
    let l = signal()();

    rsx! {
        art::Meter {
            levels: vec![l.peak_left, l.peak_right],
            holds: vec![l.hold_left, l.hold_right],
            cell: (width as f32, height as f32),
            scale: scale,
            well: well,
            marks: if scale { marks_for(height) } else { Vec::new() },
            width: Some(width),
            height: Some(height),
        }
    }
}

/// REAPER's own scale down the mixer meter, top to bottom.
///
/// The ladder is not a fixed list: REAPER prints more of it as the meter
/// grows. A short strip shows `-6 -18 -30 -42 -54` — every 12 dB — and a
/// tall one shows every 6, `-0- -6- -12- ...` down to -60. Printing six
/// marks whatever the height left a tall meter with enormous gaps and a
/// scale that agreed with the fader at only five points.
///
/// The step is chosen so the marks stay about 22 rows apart, which is what
/// they measure in the reference.
fn marks_for(height: u32) -> Vec<String> {
    const FLOOR: i32 = -60;
    const SPACING: f32 = 22.0;

    let room = (height as f32 / SPACING).floor().max(2.0) as i32;
    // Steps that divide the floor exactly, so the ladder always lands on
    // -60 rather than stopping short of it: at 24 dB a 100-row meter read
    // -0 -24 -48 and simply never mentioned the bottom of its own scale.
    let step = [6, 12, 20, 30, 60]
        .into_iter()
        .find(|s| FLOOR.abs() / s <= room)
        .unwrap_or(60);

    let mut marks = vec!["-inf".to_string()];
    let mut db = 0;
    while db >= FLOOR {
        // The hyphens are REAPER's: the marks are printed as `-18-`, a
        // tick either side of the number.
        marks.push(if db == 0 {
            "-0-".to_string()
        } else {
            format!("{}-", db)
        });
        db -= step;
    }
    marks
}
