//! The 3D stage's camera keys are the keymap's `stage` context's
//! `stage_camera.*`, run on the viewer they were pressed in: refused with
//! no viewer showing, or a slot no number key has.

use lights::StageCameraAction;

use crate::stage_pane::{KEY, camera};

#[test]
fn a_camera_action_needs_a_viewer_showing_and_a_number_keys_slot() {
    let no_slot = camera(KEY, StageCameraAction::RecallCamera { slot: 12 }).expect_err("no key for 12");
    assert!(no_slot.contains("0 to 9"), "{no_slot}");
    let none = camera("no such viewer", StageCameraAction::CameraBack).expect_err("nothing showing");
    assert!(none.contains("show the 3D stage"), "{none}");
}
