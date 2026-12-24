//! **The lights, read back** (#1151): what the rig got, for anyone who
//! can't see it (an agent over MCP, a test, a script). Two of the reads are
//! answered from the bytes the lighting outlet last published and the
//! patch, so they say what went out, not what was meant:
//!
//! - [`LightsRead::Frame`]: every patched fixture's level, colour, pan,
//!   tilt and strobe now ([`LightsFrame`]), and a universe's bytes when
//!   asked.
//! - [`LightsRead::Picture`]: the stage seen from above, as a PNG
//!   ([`StagePng`]), drawn without a window.
//! - [`LightsRead::Safety`]: what the safety rules are holding back
//!   ([`LightsSafety`]), why the lights aren't doing what the show asks.
//!
//! All answer `null` when the project has no lighting. The one rule:
//! a picture is 1 to [`MOST_PICTURE`] pixels each way
//! ([`LightsReadError::PictureSize`], [`check`]).
//!
//! - [`camera`]: the 3D stage's camera by name ([`StageCameraAction`]),
//!   what the keymap's `stage` context binds.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod camera;

pub use self::camera::StageCameraAction;

use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The widest or tallest picture [`LightsRead::Picture`] draws, pixels.
pub const MOST_PICTURE: u32 = 4096;

/// What anyone can ask of the lights as they leave the engine, without
/// changing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum LightsRead {
    /// Every patched fixture as the rig got it ([`LightsFrame`]): the
    /// fixtures in `universe` only, when one is named (a universe nothing
    /// is patched in answers an empty list, not a refusal); with `bytes`,
    /// the universes' 512 levels too.
    Frame {
        #[serde(default)]
        universe: Option<u16>,
        #[serde(default)]
        bytes: bool,
    },
    /// The stage from above, `width` by `height` pixels, as a PNG
    /// ([`StagePng`]): each fixture a dot where it hangs, in the colour and
    /// level it shows; a mover's beam a line the way it points. Fixtures
    /// with no place in the room aren't drawn.
    Picture { width: u32, height: u32 },
    /// What the safety rules hold the lights back from ([`LightsSafety`]):
    /// panic, strobes off, and how many fixtures were held in the last frame
    /// and ever.
    Safety,
}

/// [`LightsRead::Safety`]'s answer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct LightsSafety {
    /// Blacked out until `light_safety.clear_panic`.
    pub panic: bool,
    /// No shutter strobe opens ("no strobes" for the room).
    pub strobes_off: bool,
    /// Frames with a shutter's strobe slowed to a ceiling, since the engine
    /// started: a number that grew says one was in between.
    #[serde(default)]
    pub slowed: u64,
    /// Flashes a second the last of them was slowed to; 0: held open, on a
    /// light that can't be slowed.
    #[serde(default)]
    pub slowed_to_hz: u32,
    /// Fixtures held in the last frame.
    pub now: Held,
    /// Fixtures held, a frame at a time, since the engine started: read
    /// again, a number that grew says it happened in between (a held flash
    /// is one frame long).
    pub ever: Held,
}

/// How many fixtures the safety rules held back, by which rule.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Held {
    /// A flash over the strobe ceiling.
    pub flashes: u64,
    /// A protected fixture asked past its levels.
    pub levels: u64,
    /// A moving head asked to point where it may not: at the edge.
    pub heads_stopped: u64,
    /// A moving head kept dark: on its way through a keep-out zone, or with
    /// nowhere it may point.
    pub heads_dark: u64,
    /// A moving head its limits would have dark, lit: it has no dimmer, and
    /// no shutter known to close.
    #[serde(default)]
    pub heads_lit: u64,
}

/// One fixture as the rig got it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct FixtureLight {
    /// Its number in the patch.
    pub chan: u32,
    pub name: String,
    /// The patch's groups it's in, by name.
    pub groups: Vec<String>,
    /// Where it's patched: universe and first channel (1 to 512). None:
    /// not patched to an address (it's dark).
    pub address: Option<(u16, u16)>,
    /// Where it hangs, metres across (stage left negative) and downstage.
    /// None: no place in the room.
    pub place: Option<(f64, f64)>,
    /// Its intensity, 0 to 1 (its dimmer; a fixture with colour and no
    /// dimmer is at full).
    pub level: f32,
    /// The colour it makes at full, red, green and blue 0 to 1, after its
    /// own emitters are mixed (white and amber added in); white for a
    /// fixture with no colour.
    pub colour: [f32; 3],
    /// A mover's pan and tilt, degrees from the middle of its range.
    pub pan: Option<f32>,
    pub tilt: Option<f32>,
    /// Its shutter strobe channel's level, 0 to 1, when it has one: what
    /// rate that is depends on the fixture's own chart, which the fixture
    /// library doesn't hold, so it isn't given in hertz.
    pub strobe: Option<f32>,
}

/// One universe's levels as they went out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct UniverseBytes {
    pub universe: u16,
    /// Its 512 channels, 0 to 255.
    pub bytes: Vec<u8>,
}

/// [`LightsRead::Frame`]'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct LightsFrame {
    /// Every patched fixture asked for, by number.
    pub fixtures: Vec<FixtureLight>,
    /// The universes' levels, when asked (`bytes`), by number.
    pub universes: Vec<UniverseBytes>,
}

/// [`LightsRead::Picture`]'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StagePng {
    pub width: u32,
    pub height: u32,
    /// The PNG file, base64 (standard alphabet, padded).
    pub png_base64: String,
}

/// Why a read of the lights was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum LightsReadError {
    #[error("a stage picture is 1 to {MOST_PICTURE} pixels each way, not {width}x{height}")]
    PictureSize { width: u32, height: u32 },
}

/// The rule: whether `read` can be answered as asked.
///
/// # Errors
/// [`LightsReadError::PictureSize`] for a picture with no pixels one way,
/// or more than [`MOST_PICTURE`].
pub fn check(read: &LightsRead) -> Result<(), LightsReadError> {
    match *read {
        LightsRead::Picture { width, height } if !(1..=MOST_PICTURE).contains(&width) || !(1..=MOST_PICTURE).contains(&height) => {
            Err(LightsReadError::PictureSize { width, height })
        }
        _ => Ok(()),
    }
}

/// The JSON Schema of [`LightsRead`], for the command line's and MCP's lists.
pub fn read_schema() -> schemars::Schema {
    schemars::schema_for!(LightsRead)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_action_names_a_number_keys_slot_or_none() {
        let recall: StageCameraAction = serde_json::from_str(r#"{"action":"recall_camera","slot":2}"#).expect("reads");
        assert_eq!(recall, StageCameraAction::RecallCamera { slot: 2 });
        let save: StageCameraAction = serde_json::from_str(r#"{"action":"save_camera"}"#).expect("a slot may be left out");
        assert_eq!(save, StageCameraAction::SaveCamera { slot: None });
        assert!(recall.is_valid() && save.is_valid() && StageCameraAction::CameraBack.is_valid());
        assert!(!StageCameraAction::RecallCamera { slot: 10 }.is_valid(), "no key for 10");
        assert!(!StageCameraAction::SaveCamera { slot: Some(12) }.is_valid());
    }

    #[test]
    fn a_picture_with_no_pixels_or_too_many_is_refused() {
        assert_eq!(
            check(&LightsRead::Picture { width: 0, height: 10 }),
            Err(LightsReadError::PictureSize { width: 0, height: 10 })
        );
        assert_eq!(
            check(&LightsRead::Picture {
                width: 10,
                height: MOST_PICTURE + 1
            }),
            Err(LightsReadError::PictureSize {
                width: 10,
                height: MOST_PICTURE + 1
            })
        );
        assert_eq!(
            check(&LightsRead::Picture {
                width: MOST_PICTURE,
                height: 1
            }),
            Ok(())
        );
    }

    #[test]
    fn a_frame_of_any_universe_is_answered() {
        assert_eq!(
            check(&LightsRead::Frame {
                universe: Some(9),
                bytes: true
            }),
            Ok(())
        );
    }

    #[test]
    fn the_reads_read_from_their_names() {
        let frame: LightsRead = serde_json::from_str(r#"{"action": "frame"}"#).unwrap();
        assert_eq!(
            frame,
            LightsRead::Frame {
                universe: None,
                bytes: false
            }
        );
        let picture: LightsRead = serde_json::from_str(r#"{"action": "picture", "width": 640, "height": 360}"#).unwrap();
        assert_eq!(picture, LightsRead::Picture { width: 640, height: 360 });
        let safety: LightsRead = serde_json::from_str(r#"{"action": "safety"}"#).unwrap();
        assert_eq!((safety, check(&safety)), (LightsRead::Safety, Ok(())));
        let refused = serde_json::to_value(LightsReadError::PictureSize { width: 0, height: 1 }).unwrap();
        assert_eq!(refused["error"], "picture_size");
    }
}
