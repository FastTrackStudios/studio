//! The phone's Lights tab: what a picture on a phone spends next to a
//! desk's, the recording it plays until the wire says something, and the
//! readback's rows packed.

use std::time::Duration;

use crate::budget::{Screen, Spend};
use crate::offscreen::packed;
use crate::recording::{Lights, Recording, lights};

#[test]
fn a_phone_spends_less_than_a_desk_on_every_dial() {
    let (phone, desk) = (Spend::on(Screen::Phone), Spend::on(Screen::Desk));
    assert_eq!(phone.quality.shadow_maps, 0, "no shadow maps on a phone");
    assert!(desk.quality.shadow_maps > 0, "a desk keeps its budget");
    assert!(phone.quality.fog_steps < desk.quality.fog_steps, "cheaper beams");
    assert_eq!(
        crate::beams::tier_for(phone.quality.fog_steps),
        crate::air::BeamTier::Low,
        "the low beam tier: no gobo in the air, no occluders"
    );
    let q = phone.quality;
    assert!(q.taa, "anti-aliased: a stretched picture's edges don't crawl");
    assert!(!q.ssr && !q.ssao && !q.dof && !q.msaa, "no costly screen-space pass");
    assert!(q.deferred, "the deck is a deferred material: without the prepasses it isn't drawn");
    assert!(phone.scale < desk.scale);
    assert_eq!(phone.fps, 60, "beside a 120 Hz page, not thirty");
    assert_eq!(phone.frame_time(), Duration::from_secs(1) / 60);
}

#[test]
fn a_browser_keeps_the_old_phone_spend() {
    let browser = Spend::on(Screen::Browser);
    assert_eq!((browser.scale, browser.fps, browser.quality.taa), (0.75, 30, false));
    assert!(browser.quality.fog_steps < Spend::on(Screen::Phone).quality.fog_steps);
}

#[test]
fn a_phones_picture_is_three_quarters_of_its_tab_each_way_even_and_never_tiny() {
    let phone = Spend::on(Screen::Phone);
    // An iPhone's stage at 3x: 402 x 226 points.
    assert_eq!(phone.picture_size((1206, 678)), (904, 508));
    assert_eq!(phone.picture_size((3, 5)), (16, 16), "a tab not laid out yet still gets a picture");
    assert_eq!(Spend::on(Screen::Desk).picture_size((1170, 1800)), (1170, 1800));
}

fn ramp(frames: usize, universes: usize) -> Vec<u8> {
    (0..frames * universes * 512)
        .map(|n| u8::try_from(n / 512 % 256).unwrap())
        .collect()
}

#[test]
fn a_recording_plays_at_its_rate_and_loops() {
    let recording = Recording::from_raw(ramp(4, 2), 40, &[1, 2]).unwrap();
    assert_eq!(recording.frames(), 4);
    assert_eq!(recording.frame_at(Duration::ZERO), 0);
    assert_eq!(recording.frame_at(Duration::from_millis(26)), 1, "a frame every 25 ms");
    assert_eq!(
        recording.frame_at(Duration::from_millis(100)),
        0,
        "from the top again after the fourth"
    );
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
fn the_wire_wins_once_it_says_anything_and_a_held_look_over_all() {
    assert_eq!(lights(false, false, true), Lights::Recorded);
    assert_eq!(lights(false, true, true), Lights::Live);
    assert_eq!(lights(false, true, false), Lights::Live);
    assert_eq!(lights(false, false, false), Lights::Dark);
    assert_eq!(lights(true, true, true), Lights::Held, "a free session hears nothing");
}

#[test]
fn a_held_look_lights_every_fixture_through_its_own_map() {
    use crate::look::Look;
    let venue = crate::Venue::load(lighting_data::root().join("data/venues/room138-cbu")).unwrap();
    let bytes = Look::HOUSE.bytes(venue.patch());
    let dmx = crate::DmxUniverses::new();
    for (universe, levels) in crate::recording::held_frames(&bytes) {
        dmx.write_universe(universe, &levels);
    }
    let lit = venue
        .patch()
        .iter()
        .filter(|(_, fixture)| fixture.map.offset_of(&fixture::Attribute::Dimmer).is_some())
        .count();
    assert!(lit > 10, "room 138 has a rig with dimmers: {lit}");
    assert!(bytes.iter().filter(|(_, _, level)| *level == 255).count() >= lit, "every dimmer up");
    for (_, fixture) in venue.patch().iter() {
        if let Some(offset) = fixture.map.offset_of(&fixture::Attribute::Dimmer) {
            let at = usize::from(fixture.address.start_channel - 1 + offset);
            assert_eq!(dmx.snapshot()[&fixture.address.universe][at], 255);
        }
    }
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

/// The stage draws the next frame into a slot that is neither the newest
/// (the host's next to show) nor held by the host's GPU; with every slot
/// busy it waits rather than clear one being read.
#[test]
fn the_stage_never_draws_into_a_slot_the_host_still_reads() {
    use crate::offscreen::{SLOTS, next_slot};
    assert_eq!(SLOTS, 4);
    assert_eq!(next_slot(1, Some(0), |_| false), Some(1), "its turn, when free");
    assert_eq!(next_slot(1, Some(1), |_| false), Some(2), "not the newest");
    assert_eq!(next_slot(1, Some(3), |slot| slot == 1 || slot == 2), Some(0), "past the held ones");
    assert_eq!(next_slot(0, Some(3), |slot| slot != 3), None, "all busy: wait");
}
