//! The phone's Lights tab: what a picture on a phone spends next to a
//! desk's, the recording it plays until the wire says something, and the
//! readback's rows packed.

use std::time::Duration;

use stage_3d::budget::{Screen, Spend};
use stage_3d::offscreen::packed;
use stage_3d::recording::{Lights, Recording, lights};

#[test]
fn a_phone_spends_less_than_a_desk_on_every_dial() {
    let (phone, desk) = (Spend::on(Screen::Phone), Spend::on(Screen::Desk));
    assert_eq!(phone.quality.shadow_maps, 0, "no shadow maps on a phone");
    assert!(desk.quality.shadow_maps > 0, "a desk keeps its budget");
    assert!(phone.quality.fog_steps < desk.quality.fog_steps, "cheaper beams");
    assert_eq!(stage_3d::beams::tier_for(phone.quality.fog_steps), stage_3d::air::BeamTier::Low, "the low beam tier: no gobo in the air, no occluders");
    let q = phone.quality;
    assert!(!q.taa && !q.ssr && !q.ssao && !q.dof && !q.msaa, "no screen-space pass");
    assert!(q.deferred, "the deck is a deferred material: without the prepasses it isn't drawn");
    assert!(phone.scale < desk.scale && phone.fps < desk.fps);
    assert_eq!(phone.fps, 30);
    assert_eq!(phone.frame_time(), Duration::from_secs(1) / 30);
}

#[test]
fn a_phones_picture_is_half_its_tab_each_way_even_and_never_tiny() {
    let phone = Spend::on(Screen::Phone);
    // An iPhone's tab at 3x: 390 x 600 points.
    assert_eq!(phone.picture_size((1170, 1800)), (584, 900));
    assert_eq!(phone.picture_size((3, 5)), (16, 16), "a tab not laid out yet still gets a picture");
    assert_eq!(Spend::on(Screen::Desk).picture_size((1170, 1800)), (1170, 1800));
}

fn ramp(frames: usize, universes: usize) -> Vec<u8> {
    (0..frames * universes * 512).map(|n| u8::try_from(n / 512 % 256).unwrap()).collect()
}

#[test]
fn a_recording_plays_at_its_rate_and_loops() {
    let recording = Recording::from_raw(ramp(4, 2), 40, &[1, 2]).unwrap();
    assert_eq!(recording.frames(), 4);
    assert_eq!(recording.frame_at(Duration::ZERO), 0);
    assert_eq!(recording.frame_at(Duration::from_millis(26)), 1, "a frame every 25 ms");
    assert_eq!(recording.frame_at(Duration::from_millis(100)), 0, "from the top again after the fourth");
    let levels: Vec<(u16, u8)> = recording.levels(1).map(|(universe, bytes)| (universe, bytes[0])).collect();
    assert_eq!(levels, [(1, 2), (2, 3)], "each frame every universe in turn");
}

#[test]
fn a_recording_that_isnt_whole_frames_is_refused() {
    assert!(Recording::from_raw(vec![0; 700], 40, &[1]).unwrap_err().contains("whole frames"));
    assert!(Recording::from_raw(vec![0; 512], 0, &[1]).is_err(), "no rate");
    assert!(Recording::from_raw(vec![0; 512], 40, &[]).is_err(), "no universe");
    assert!(Recording::from_packed(b"not zlib", 40, &[1]).unwrap_err().contains("inflate"));
}

#[test]
fn the_shipped_recording_reads() {
    let packed = std::fs::read(lighting_data::root().join("data/goldens/out-of-the-black.frames.zz")).unwrap();
    let recording = Recording::from_packed(&packed, 40, &[1]).unwrap();
    assert_eq!(recording.frames(), 12_965, "the goldens' README");
}

#[test]
fn the_wire_wins_once_it_says_anything() {
    assert_eq!(lights(false, true), Lights::Recorded);
    assert_eq!(lights(true, true), Lights::Live);
    assert_eq!(lights(true, false), Lights::Live);
    assert_eq!(lights(false, false), Lights::Dark);
}

#[test]
fn a_readbacks_padded_rows_are_packed_and_another_sizes_skipped() {
    // 10 pixels a row: 40 bytes, padded to 256.
    let mut padded = vec![0_u8; 256 * 2];
    padded[0] = 1;
    padded[256] = 2;
    let rgba = packed(&padded, (10, 2)).unwrap();
    assert_eq!(rgba.len(), 80);
    assert_eq!((rgba[0], rgba[40]), (1, 2));
    assert_eq!(packed(&padded, (12, 3)), None, "read back before a resize");
}
