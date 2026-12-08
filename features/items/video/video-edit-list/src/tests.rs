use item::{Fade, Item, ItemId};
use track::TrackId;
use video::FrameRate;
use video_item::{FadeTo, VideoInfo, VideoItem};

use super::*;

const TOP: TrackId = TrackId(1);
const UNDER: TrackId = TrackId(2);

fn looked_at(source: &str, frames: u64) -> VideoItem {
    VideoItem {
        info: Some(VideoInfo {
            rate: FrameRate::PAL,
            width: 1920,
            height: 1080,
            pixel_aspect: 1.0,
            frames,
            has_audio: false,
        }),
        ..VideoItem::new(source)
    }
}

/// A wide shot under the whole 10 s (2 s into it, fading in over 1 s); a
/// close-up on top from 4 s to 6 s at double speed, fading out over 0.4 s;
/// and an item whose media hasn't been looked at.
fn song() -> Vec<Item> {
    vec![
        Item {
            offset: 2.0,
            fade_in: Fade::linear(1.0),
            ..looked_at("wide.mov", 1_000).item(ItemId(1), UNDER, 0.0, 10.0)
        },
        Item {
            rate: 2.0,
            fade_out: Fade::linear(0.4),
            ..looked_at("close.mov", 500).item(ItemId(2), TOP, 4.0, 2.0)
        },
        VideoItem::new("unprobed.mov").item(ItemId(3), TOP, 20.0, 1.0),
    ]
}

#[test]
fn the_list_is_what_is_on_top_frame_by_frame() {
    let list = edit_list("Song", &song(), &[TOP, UNDER], FrameRate::PAL);
    let runs: Vec<_> = list
        .clips
        .iter()
        .map(|clip| {
            (
                clip.item.0,
                clip.source_in,
                clip.source_out,
                clip.record_in,
                clip.record_out,
                clip.fade_in,
                clip.fade_out,
            )
        })
        .collect();
    assert_eq!(
        runs,
        [
            (1, 50, 150, 0, 100, 25, 0),
            (2, 0, 100, 100, 150, 0, 10),
            (1, 200, 300, 150, 250, 0, 0)
        ],
        "the wide shot is cut around the close-up, and picks up where it would be"
    );
    assert_eq!(list.clips[1].rate, 2.0);
    assert_eq!(list.left_out, [ItemId(3)]);
}

#[test]
fn the_track_order_decides_what_shows() {
    let list = edit_list("Song", &song(), &[UNDER, TOP], FrameRate::PAL);
    assert_eq!(list.clips.len(), 1, "the wide shot on top hides the close-up");
    assert_eq!(
        (list.clips[0].record_in, list.clips[0].record_out, list.clips[0].fade_in),
        (0, 250, 25)
    );
}

#[test]
fn gaps_are_left_black_and_off_frame_edges_round_to_the_next_frame() {
    let items = [
        looked_at("a.mov", 1_000).item(ItemId(1), TOP, 0.01, 1.0),
        looked_at("b.mov", 1_000).item(ItemId(2), TOP, 3.0, 1.0),
    ];
    let list = edit_list("Gaps", &items, &[TOP], FrameRate::PAL);
    let records: Vec<_> = list.clips.iter().map(|clip| (clip.record_in, clip.record_out)).collect();
    assert_eq!(records, [(1, 26), (75, 100)]);
}

#[test]
fn a_cmx3600_edl_matches_the_one_written_by_hand() {
    let list = edit_list("Song", &song(), &[TOP, UNDER], FrameRate::PAL);
    assert_eq!(cmx3600(&list, 25 * 3_600), include_str!("expected.edl"));
}

#[test]
fn fading_to_transparent_is_written_as_to_black() {
    let mut items = song();
    let mut wide = VideoItem::of(&items[0]).unwrap();
    wide.fade_to = FadeTo::Transparent;
    items[0].data = wide.to_data();
    let list = edit_list("Song", &items, &[TOP, UNDER], FrameRate::PAL);
    assert_eq!(list.clips[0].fade_to, FadeTo::Transparent);
    assert_eq!(cmx3600(&list, 25 * 3_600), include_str!("expected.edl"));
}

#[test]
fn timecode_counts_hours_minutes_seconds_and_frames() {
    assert_eq!(timecode(0, 25), "00:00:00:00");
    assert_eq!(timecode(90_000 + 25 * 61 + 3, 25), "01:01:01:03");
    assert_eq!(timecode(30 * 3_600, 30), "01:00:00:00", "29.97 counts 30 a second, not dropping");
}

#[test]
fn a_picture_with_its_sound_linked_is_written_on_channel_b() {
    let mut picture = looked_at("take.mov", 250);
    picture.audio = Some(ItemId(2));
    let mut alone = looked_at("cutaway.mov", 250);
    alone.audio = Some(ItemId(9)); // linked to a sound that's gone: picture only
    let items = [
        picture.item(ItemId(1), TOP, 0.0, 2.0),
        audio_item::AudioItem::new("take.mov").item(ItemId(2), UNDER, 0.0, 2.0),
        alone.item(ItemId(3), TOP, 2.0, 1.0),
    ];
    let list = edit_list("Take", &items, &[TOP, UNDER], FrameRate::PAL);
    assert_eq!(list.clips.iter().map(|clip| clip.sound).collect::<Vec<_>>(), [true, false]);
    let edl = cmx3600(&list, 25 * 3_600);
    let events: Vec<&str> = edl.lines().filter(|line| line.starts_with("00")).collect();
    assert_eq!(
        events,
        [
            "001  AX       B     C        00:00:00:00 00:00:02:00 01:00:00:00 01:00:02:00",
            "002  AX       V     C        00:00:00:00 00:00:01:00 01:00:02:00 01:00:03:00",
        ]
    );
}
