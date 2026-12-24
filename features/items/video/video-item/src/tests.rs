extern crate std;
use std::{string::ToString, vec::Vec};

use audio_item::AudioItem;
use item::{Fade, Item, ItemAction, ItemError, ItemId, Items, KindData, KindValue};
use track::TrackId;
use video::FrameRate;
use video_device::{CaptureFormat, PixelFormat};

use crate::{
    action::{linked, video_of},
    picture::{Rect, levels, placement},
    recording::{ClockAlignment, Placement, RecordAction, RecordError, RecordState, Sound},
    timing::*,
    *,
};

const V: ItemId = ItemId(1);
const A: ItemId = ItemId(2);
const OTHER_A: ItemId = ItemId(3);
const PICTURE: TrackId = TrackId(1);
const SOUND: TrackId = TrackId(2);

fn hd(rate: FrameRate, frames: u64) -> VideoInfo {
    VideoInfo {
        rate,
        width: 1920,
        height: 1080,
        pixel_aspect: 1.0,
        frames,
        has_audio: true,
    }
}

/// 25 fps, 10 s of media; at 4 s on the ruler for 4 s, 1 s into its media.
fn clip() -> VideoItem {
    VideoItem {
        info: Some(hd(FrameRate::PAL, 250)),
        audio: Some(A),
        ..VideoItem::new("take.mov")
    }
}

fn video_item() -> Item {
    Item {
        offset: 1.0,
        ..clip().item(V, PICTURE, 4.0, 4.0)
    }
}

/// The video linked to its sound (which starts with it), and a loose sound.
fn items() -> Items {
    Items::from_items([
        video_item(),
        Item {
            offset: 1.0,
            ..AudioItem::new("take.mov").item(A, SOUND, 4.0, 4.0)
        },
        AudioItem::new("other.wav").item(OTHER_A, SOUND, 20.0, 1.0),
    ])
}

/// Run `action` on `items()` as the project would: all its item actions,
/// in order.
fn run(action: VideoItemAction) -> Result<Items, VideoItemError> {
    let actions = action.to_item_actions(&items())?;
    Ok(actions
        .iter()
        .fold(items(), |items, action| items.apply(action).expect("item's rule allows it")))
}

fn run_all(items: &Items, actions: &[ItemAction]) -> Result<Items, ItemError> {
    actions.iter().try_fold(items.clone(), |items, action| items.apply(action))
}

fn video(items: &Items, id: ItemId) -> VideoItem {
    VideoItem::of(items.get(id).unwrap()).unwrap()
}

// ── fields ──────────────────────────────────────────────────────────────

#[test]
fn fields_read_back_and_missing_edits_are_the_defaults() {
    let full = VideoItem {
        fade_to: FadeTo::Transparent,
        opacity: 0.5,
        crop: Crop {
            left: 0.1,
            top: 0.0,
            right: 0.2,
            bottom: 0.3,
        },
        fit: Fit::Fill,
        orientation: Orientation {
            flip_horizontal: true,
            flip_vertical: false,
            quarter_turns: 3,
        },
        ..clip()
    };
    assert_eq!(VideoItem::from_data(&full.to_data()), Some(full));
    let only_source = KindData::from([("source".to_string(), KindValue::Text("a.mov".to_string()))]);
    assert_eq!(VideoItem::from_data(&only_source), Some(VideoItem::new("a.mov")));
}

#[test]
fn bad_or_partial_fields_read_as_nothing() {
    let with = |key: &str, value| {
        let mut data = clip().to_data();
        data.insert(key.to_string(), value);
        VideoItem::from_data(&data)
    };
    assert_eq!(with("opacity", KindValue::Number(1.5)), None);
    assert_eq!(with("quarter_turns", KindValue::Number(4.0)), None);
    assert_eq!(with("quarter_turns", KindValue::Number(1.5)), None);
    assert_eq!(with("crop_left", KindValue::Number(1.0)), None, "nothing left");
    assert_eq!(with("fit", KindValue::Text("zoom".to_string())), None);
    assert_eq!(with("audio", KindValue::Number(-1.0)), None);
    assert_eq!(with("rate_per", KindValue::Number(0.0)), None);
    assert_eq!(with("source", KindValue::Flag(true)), None);
    let mut partial = clip().to_data();
    partial.remove("frames");
    assert_eq!(VideoItem::from_data(&partial), None, "what the media is is all there or none");
    assert_eq!(VideoItem::from_data(&KindData::new()), None, "no source");
}

// ── time ────────────────────────────────────────────────────────────────

#[test]
fn a_time_on_the_ruler_is_the_source_frame_that_started_by_then() {
    let item = video_item();
    let frame = |t| source_frame(&item, FrameRate::PAL, 250, t);
    assert_eq!(frame(3.99), None, "before the item");
    assert_eq!(frame(4.0), Some(25), "one second in: frame 25");
    assert_eq!(frame(4.039), Some(25));
    assert_eq!(frame(4.04), Some(26), "a frame's start is that frame");
    assert_eq!(frame(7.999), Some(124));
    assert_eq!(frame(8.0), None, "the end is outside");
    let short = Item {
        length: 20.0,
        ..item.clone()
    };
    assert_eq!(source_frame(&short, FrameRate::PAL, 250, 13.0), None, "past its media: nothing");
    let double = Item { rate: 2.0, ..item };
    assert_eq!(
        source_frame(&double, FrameRate::PAL, 250, 5.0),
        Some(75),
        "1 s at rate 2 is 2 s of media"
    );
}

#[test]
fn every_frame_of_29_97_media_lands_on_itself() {
    let item = VideoItem::new("a.mov").item(V, PICTURE, 0.0, 100.0);
    for n in [0, 1, 2, 1_000, 2_997] {
        assert_eq!(
            source_frame(&item, FrameRate::NTSC, 3_000, FrameRate::NTSC.seconds(n as i64)),
            Some(n)
        );
    }
}

#[test]
fn at_a_rate_mismatch_each_output_frame_shows_what_has_started() {
    let item = VideoItem::new("a.mov").item(V, PICTURE, 0.0, 10.0);
    let shown = |rate, project| {
        (0..10)
            .map(|n| frame_for_output(&item, rate, 1_000, project, n).unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shown(FrameRate::FILM, FrameRate::THIRTY),
        [0, 0, 1, 2, 3, 4, 4, 5, 6, 7],
        "24 into 30 repeats every fifth output frame"
    );
    assert_eq!(
        shown(FrameRate::THIRTY, FrameRate::FILM),
        [0, 1, 2, 3, 5, 6, 7, 8, 10, 11],
        "30 into 24 skips"
    );
}

#[test]
fn frame_starts_are_found_on_the_ruler() {
    let item = video_item();
    assert_eq!(frame_starts(&item, FrameRate::PAL, 26), 4.04);
    assert!(is_frame_start(&item, FrameRate::PAL, 4.04));
    assert!(!is_frame_start(&item, FrameRate::PAL, 4.05));
    assert!((start_of_frame_at(&item, FrameRate::PAL, 4.05) - 4.04).abs() < 1e-12);
    assert_eq!(start_of_frame_at(&item, FrameRate::PAL, 1.0), 1.0, "outside: unchanged");
}

#[test]
fn the_top_track_is_on_top_then_the_latest_start() {
    let at = |id, track, position| VideoItem::new("a.mov").item(ItemId(id), TrackId(track), position, 10.0);
    let items = [
        at(1, 2, 0.0),
        at(2, 1, 0.0),
        at(3, 1, 1.0),
        at(4, 3, 0.0),
        Item {
            muted: true,
            ..at(5, 1, 0.0)
        },
        at(6, 1, 50.0),
        AudioItem::new("a.wav").item(ItemId(7), TrackId(1), 0.0, 10.0),
    ];
    let order = |tracks: &[TrackId]| showing_at(&items, tracks, 2.0).iter().map(|item| item.id.0).collect::<Vec<_>>();
    assert_eq!(order(&[TrackId(1), TrackId(2), TrackId(3)]), [3, 2, 1, 4]);
    assert_eq!(
        order(&[TrackId(2), TrackId(1)]),
        [1, 3, 2],
        "the track list's order, and unlisted tracks don't show"
    );
}

// ── picture ─────────────────────────────────────────────────────────────

#[test]
fn a_picture_fits_fills_or_stretches_into_the_frame() {
    let info = hd(FrameRate::PAL, 1);
    let place = |orientation, fit, crop| placement(&info, crop, orientation, fit, 1080.0, 1920.0);
    let upright = Orientation::UPRIGHT;
    let rect = |x, y, width, height| Rect { x, y, width, height };
    assert_eq!(
        place(upright, Fit::Fit, Crop::NONE),
        rect(0.0, 656.25, 1080.0, 607.5),
        "landscape in portrait: bars"
    );
    let fill = place(upright, Fit::Fill, Crop::NONE);
    assert_eq!((fill.height, fill.y), (1920.0, 0.0));
    assert!(
        (fill.width - 3413.333).abs() < 0.001 && (fill.x + 1166.666).abs() < 0.001,
        "overhangs both sides"
    );
    assert_eq!(place(upright, Fit::Stretch, Crop::NONE), rect(0.0, 0.0, 1080.0, 1920.0));
    let turned = Orientation {
        quarter_turns: 1,
        ..upright
    };
    assert_eq!(
        place(turned, Fit::Fit, Crop::NONE),
        rect(0.0, 0.0, 1080.0, 1920.0),
        "a quarter turn makes it portrait"
    );
    let half = Crop {
        left: 0.25,
        right: 0.25,
        ..Crop::NONE
    };
    assert_eq!(
        place(upright, Fit::Fit, half),
        rect(0.0, 352.5, 1080.0, 1215.0),
        "cropped to 960×1080"
    );
    let anamorphic = VideoInfo {
        pixel_aspect: 2.0,
        width: 960,
        ..info
    };
    assert_eq!(
        placement(&anamorphic, Crop::NONE, upright, Fit::Fit, 1920.0, 1080.0),
        rect(0.0, 0.0, 1920.0, 1080.0)
    );
}

#[test]
fn a_fade_darkens_or_lets_through_what_is_underneath() {
    assert_eq!(levels(0.8, FadeTo::Black, 0.25), (0.8, 0.25));
    assert_eq!(levels(0.8, FadeTo::Transparent, 0.25), (0.2, 1.0));
}

// ── actions ─────────────────────────────────────────────────────────────

#[test]
fn moving_the_picture_moves_its_sound_and_moving_the_sound_moves_the_picture() {
    let moved = run(VideoItemAction::MoveVideo {
        id: V,
        track: TrackId(5),
        position: 10.0,
    })
    .unwrap();
    assert_eq!((moved.get(V).unwrap().track, moved.get(V).unwrap().position), (TrackId(5), 10.0));
    assert_eq!(
        (moved.get(A).unwrap().track, moved.get(A).unwrap().position),
        (SOUND, 10.0),
        "the sound keeps its track"
    );
    let by_sound = run_all(
        &items(),
        &keep_linked(
            &items(),
            &ItemAction::MoveItem {
                id: A,
                track: SOUND,
                position: 3.0,
            },
        ),
    )
    .unwrap();
    assert_eq!(by_sound.get(V).unwrap().position, 3.0);
}

#[test]
fn trim_slip_and_rate_keep_the_two_in_sync() {
    let trimmed = run(VideoItemAction::TrimVideo {
        id: V,
        start: 5.0,
        end: 7.0,
    })
    .unwrap();
    for id in [V, A] {
        let item = trimmed.get(id).unwrap();
        assert_eq!((item.position, item.length, item.offset), (5.0, 2.0, 2.0));
    }
    let slipped = run(VideoItemAction::SlipVideo { id: V, by: 0.5 }).unwrap();
    assert_eq!((slipped.get(V).unwrap().offset, slipped.get(A).unwrap().offset), (1.5, 1.5));
    let faster = run(VideoItemAction::SetVideoRate { id: V, rate: 2.0 }).unwrap();
    for id in [V, A] {
        assert_eq!((faster.get(id).unwrap().rate, faster.get(id).unwrap().length), (2.0, 2.0));
    }
}

/// An offset set on one (item's `set_item_offset`, a place in its content)
/// slips the other by the same timeline amount.
#[test]
fn an_offset_set_on_one_slips_the_other_with_it() {
    let before = items();
    let (video_offset, sound_offset) = (before.get(V).unwrap().offset, before.get(A).unwrap().offset);
    let actions = keep_linked(
        &before,
        &ItemAction::SetItemOffset {
            id: V,
            offset: video_offset + 0.5,
        },
    );
    let after = run_all(&before, &actions).unwrap();
    assert_eq!(after.get(V).unwrap().offset, video_offset + 0.5);
    assert_eq!(after.get(A).unwrap().offset, sound_offset + 0.5, "the sound slips with it");
}

#[test]
fn a_sound_that_starts_apart_keeps_its_distance_in_content_through_a_rate_change() {
    let mut apart = items();
    apart = apart
        .apply(&ItemAction::MoveItem {
            id: A,
            track: SOUND,
            position: 6.0,
        })
        .unwrap();
    let actions = keep_linked(&apart, &ItemAction::SetRate { id: V, rate: 2.0 });
    let after = run_all(&apart, &actions).unwrap();
    assert_eq!(after.get(A).unwrap().position, 5.0, "2 s apart at rate 1 is 1 s apart at rate 2");
}

#[test]
fn an_unlinked_item_moves_alone() {
    let unlinked = run(VideoItemAction::UnlinkAudio { id: V }).unwrap();
    assert_eq!(video(&unlinked, V).audio, None);
    let moved = run_all(
        &unlinked,
        &keep_linked(
            &unlinked,
            &ItemAction::MoveItem {
                id: V,
                track: PICTURE,
                position: 0.0,
            },
        ),
    )
    .unwrap();
    assert_eq!(moved.get(A).unwrap().position, 4.0);
}

#[test]
fn a_split_cuts_picture_and_sound_on_a_frame_and_links_the_second_parts() {
    let split = run(VideoItemAction::SplitVideo {
        id: V,
        at: 5.04,
        new_id: ItemId(10),
        new_audio_id: Some(ItemId(11)),
    })
    .unwrap();
    let (first, second) = (split.get(V).unwrap(), split.get(ItemId(10)).unwrap());
    assert!((first.length - 1.04).abs() < 1e-9 && (second.offset - 2.04).abs() < 1e-9);
    assert_eq!(
        source_frame(second, FrameRate::PAL, 250, 5.04),
        Some(51),
        "the second part starts on a whole frame"
    );
    assert_eq!(
        (video(&split, V).audio, video(&split, ItemId(10)).audio),
        (Some(A), Some(ItemId(11)))
    );
    assert_eq!(split.get(ItemId(11)).unwrap().position, 5.04);
}

#[test]
fn a_split_is_refused_between_frames_before_the_media_is_known_or_without_an_id_for_the_sound() {
    let refused = |action| VideoItemAction::to_item_actions(&action, &items()).unwrap_err();
    let between = refused(VideoItemAction::SplitVideo {
        id: V,
        at: 5.05,
        new_id: ItemId(10),
        new_audio_id: Some(ItemId(11)),
    });
    let VideoItemError::NotOnAFrame { frame_starts, .. } = between else {
        panic!("{between:?}")
    };
    assert!((frame_starts - 5.04).abs() < 1e-9, "says where to cut instead");
    assert_eq!(
        refused(VideoItemAction::SplitVideo {
            id: V,
            at: 5.04,
            new_id: ItemId(10),
            new_audio_id: None,
        }),
        VideoItemError::NeedsAnIdForItsSound { id: V }
    );
    let unprobed = Items::from_items([VideoItem::new("a.mov").item(V, PICTURE, 0.0, 1.0)]);
    assert_eq!(
        VideoItemAction::SplitVideo {
            id: V,
            at: 0.4,
            new_id: ItemId(10),
            new_audio_id: None
        }
        .to_item_actions(&unprobed),
        Err(VideoItemError::NotProbed { id: V })
    );
}

#[test]
fn a_plain_split_of_a_linked_picture_leaves_the_new_part_unlinked() {
    let action = ItemAction::SplitItem {
        id: V,
        at: 6.0,
        new_id: ItemId(10),
    };
    let after = run_all(&items(), &keep_linked(&items(), &action)).unwrap();
    assert_eq!((video(&after, V).audio, video(&after, ItemId(10)).audio), (Some(A), None));
    assert_eq!(video_of(&after, A).unwrap().id, V, "one picture per sound");
}

#[test]
fn removing_the_sound_unlinks_its_picture() {
    let after = run_all(&items(), &keep_linked(&items(), &ItemAction::RemoveItem { id: A })).unwrap();
    assert_eq!(video(&after, V).audio, None);
}

#[test]
fn the_picture_edits_set_their_field() {
    let edited = |action| video(&run(action).unwrap(), V);
    assert_eq!(edited(VideoItemAction::SetOpacity { id: V, opacity: 0.25 }).opacity, 0.25);
    let crop = Crop { top: 0.5, ..Crop::NONE };
    assert_eq!(edited(VideoItemAction::SetCrop { id: V, crop }).crop, crop);
    assert_eq!(edited(VideoItemAction::SetFit { id: V, fit: Fit::Stretch }).fit, Fit::Stretch);
    let orientation = Orientation {
        flip_vertical: true,
        quarter_turns: 2,
        ..Orientation::UPRIGHT
    };
    assert_eq!(
        edited(VideoItemAction::SetOrientation { id: V, orientation }).orientation,
        orientation
    );
    let source = edited(VideoItemAction::SetVideoSource {
        id: V,
        source: "b.mov".into(),
        info: None,
    });
    assert_eq!((source.source, source.info), ("b.mov".into(), None));
    let faded = run(VideoItemAction::SetVideoFades {
        id: V,
        fade_in: 1.0,
        fade_out: 0.5,
        to: FadeTo::Transparent,
    })
    .unwrap();
    assert_eq!(video(&faded, V).fade_to, FadeTo::Transparent);
    assert_eq!(
        (faded.get(V).unwrap().fade_in, faded.get(V).unwrap().fade_out),
        (Fade::linear(1.0), Fade::linear(0.5))
    );
}

#[test]
fn linking_takes_an_audio_item_no_other_picture_has() {
    let unlinked = Items::from_items([
        VideoItem::new("a.mov").item(V, PICTURE, 0.0, 1.0),
        AudioItem::new("a.wav").item(A, SOUND, 0.0, 1.0),
    ]);
    let actions = VideoItemAction::LinkAudio { id: V, audio: A }.to_item_actions(&unlinked).unwrap();
    let linked_now = run_all(&unlinked, &actions).unwrap();
    assert_eq!(linked(&linked_now, linked_now.get(V).unwrap()).unwrap().id, A);
    let refused = |action: VideoItemAction| action.to_item_actions(&items()).unwrap_err();
    let second = VideoItem::new("b.mov").item(ItemId(9), PICTURE, 0.0, 1.0);
    let with_second = Items::from_items(items().all().iter().cloned().chain([second]));
    assert_eq!(
        VideoItemAction::LinkAudio { id: ItemId(9), audio: A }.to_item_actions(&with_second),
        Err(VideoItemError::AlreadyLinked { audio: A, video: V })
    );
    assert!(
        VideoItemAction::LinkAudio { id: V, audio: OTHER_A }
            .to_item_actions(&items())
            .is_ok(),
        "relinking replaces"
    );
    assert_eq!(
        refused(VideoItemAction::LinkAudio { id: V, audio: V }),
        VideoItemError::NotAudio { id: V }
    );
    assert_eq!(
        refused(VideoItemAction::LinkAudio { id: V, audio: ItemId(99) }),
        VideoItemError::NoSuchItem { id: ItemId(99) }
    );
    assert_eq!(
        VideoItemAction::UnlinkAudio { id: V }.to_item_actions(&unlinked),
        Err(VideoItemError::NotLinked { id: V })
    );
}

#[test]
fn each_refusal_says_why() {
    let refused = |action: VideoItemAction| action.to_item_actions(&items()).unwrap_err();
    assert_eq!(
        refused(VideoItemAction::SetOpacity {
            id: ItemId(99),
            opacity: 1.0
        }),
        VideoItemError::NoSuchItem { id: ItemId(99) }
    );
    assert_eq!(
        refused(VideoItemAction::SetOpacity { id: A, opacity: 1.0 }),
        VideoItemError::NotVideo { id: A }
    );
    assert_eq!(
        refused(VideoItemAction::SetOpacity { id: V, opacity: -0.1 }),
        VideoItemError::OpacityOutOfRange { opacity: -0.1 }
    );
    assert!(matches!(
        refused(VideoItemAction::SetOpacity { id: V, opacity: f64::NAN }),
        VideoItemError::OpacityOutOfRange { .. }
    ));
    let too_much = Crop {
        left: 0.5,
        right: 0.5,
        ..Crop::NONE
    };
    assert_eq!(
        refused(VideoItemAction::SetCrop { id: V, crop: too_much }),
        VideoItemError::CropOutOfRange
    );
    let negative = Crop { top: -0.1, ..Crop::NONE };
    assert_eq!(
        refused(VideoItemAction::SetCrop { id: V, crop: negative }),
        VideoItemError::CropOutOfRange
    );
    let spun = Orientation {
        quarter_turns: 4,
        ..Orientation::UPRIGHT
    };
    assert_eq!(
        refused(VideoItemAction::SetOrientation { id: V, orientation: spun }),
        VideoItemError::TooManyTurns
    );
    assert_eq!(
        refused(VideoItemAction::SetVideoSource {
            id: V,
            source: "".into(),
            info: None
        }),
        VideoItemError::NoSource
    );
    assert_eq!(
        refused(VideoItemAction::SetVideoSource {
            id: V,
            source: "a.mov".into(),
            info: Some(hd(FrameRate::PAL, 0))
        }),
        VideoItemError::BadInfo
    );
}

#[test]
fn what_item_refuses_is_still_refused_when_the_actions_run() {
    let actions = VideoItemAction::TrimVideo {
        id: V,
        start: 2.0,
        end: 7.0,
    }
    .to_item_actions(&items())
    .unwrap();
    assert_eq!(run_all(&items(), &actions), Err(ItemError::BeforeItsContent { id: V }));
}

#[test]
fn actions_read_as_json_and_the_schema_lists_them() {
    let action: VideoItemAction = serde_json::from_str(r#"{"action": "set_fit", "id": 1, "fit": "fill"}"#).unwrap();
    assert_eq!(action, VideoItemAction::SetFit { id: V, fit: Fit::Fill });
    assert_eq!(
        serde_json::to_value(action_schema()).unwrap()["oneOf"].as_array().unwrap().len(),
        13
    );
}

// ── recording ───────────────────────────────────────────────────────────

const CAMERA: CaptureFormat = CaptureFormat {
    width: 1280,
    height: 720,
    rate: FrameRate::PAL,
    pixels: PixelFormat::Yuyv,
};

fn armed() -> RecordState {
    RecordState::Idle
        .apply(&RecordAction::ArmVideoCapture {
            source: "camera".into(),
            format: CAMERA,
        })
        .unwrap()
}

fn start(alignment: ClockAlignment) -> RecordAction {
    RecordAction::StartVideoCapture {
        file: "Media/take 1.mov".into(),
        track: PICTURE,
        started: 12.0,
        started_audio: 100.0,
        alignment,
    }
}

fn recording(alignment: ClockAlignment) -> recording::Recording {
    let RecordState::Recording { recording } = armed().apply(&start(alignment)).unwrap() else {
        panic!("recording")
    };
    recording
}

#[test]
fn a_recording_arms_starts_and_stops_in_order() {
    let running = armed().apply(&start(ClockAlignment::default())).unwrap();
    assert!(matches!(running, RecordState::Recording { .. }));
    assert_eq!(running.apply(&RecordAction::StopVideoCapture).unwrap(), armed());
    assert_eq!(armed().apply(&RecordAction::DisarmVideoCapture).unwrap(), RecordState::Idle);
    let realigned = running
        .apply(&RecordAction::RealignVideoCapture {
            alignment: ClockAlignment {
                offset: 1.0,
                drift_ppm: 0.0,
            },
        })
        .unwrap();
    let RecordState::Recording { recording } = realigned else {
        panic!()
    };
    assert_eq!(recording.alignment.offset, 1.0);
}

#[test]
fn a_recording_refuses_what_its_state_does_not_allow() {
    let running = armed().apply(&start(ClockAlignment::default())).unwrap();
    for action in [
        RecordAction::ArmVideoCapture {
            source: "camera".into(),
            format: CAMERA,
        },
        RecordAction::DisarmVideoCapture,
        start(ClockAlignment::default()),
    ] {
        assert_eq!(running.apply(&action), Err(RecordError::Recording));
    }
    assert_eq!(
        RecordState::Idle.apply(&start(ClockAlignment::default())),
        Err(RecordError::NotArmed)
    );
    assert_eq!(armed().apply(&RecordAction::StopVideoCapture), Err(RecordError::NotRecording));
    assert_eq!(
        RecordState::Idle.apply(&RecordAction::RealignVideoCapture {
            alignment: ClockAlignment::default()
        }),
        Err(RecordError::NotRecording)
    );
    let flat = CaptureFormat { height: 0, ..CAMERA };
    assert_eq!(
        RecordState::Idle.apply(&RecordAction::ArmVideoCapture {
            source: "camera".into(),
            format: flat
        }),
        Err(RecordError::BadFormat)
    );
    let nowhere = RecordAction::StartVideoCapture {
        file: "".into(),
        track: PICTURE,
        started: 0.0,
        started_audio: 0.0,
        alignment: ClockAlignment::default(),
    };
    assert_eq!(armed().apply(&nowhere), Err(RecordError::NoFile));
    let before = RecordAction::StartVideoCapture {
        file: "a.mov".into(),
        started: -1.0,
        track: PICTURE,
        started_audio: 0.0,
        alignment: ClockAlignment::default(),
    };
    assert_eq!(armed().apply(&before), Err(RecordError::BeforeTheStart));
}

#[test]
fn two_readings_of_both_clocks_give_the_offset_and_the_drift() {
    // The camera's clock reads 0 at 99.5 s of audio and runs 100 ppm fast.
    let ratio = 1.0001;
    let reading = |audio: f64| (((audio - 99.5) * ratio * 1e9) as u64, audio);
    let alignment = ClockAlignment::between(reading(100.0), reading(200.0)).unwrap();
    assert!(
        (alignment.offset - 99.5).abs() < 1e-6 && (alignment.drift_ppm - 100.0).abs() < 1e-3,
        "{alignment:?}"
    );
    assert!((alignment.audio_seconds(reading(150.0).0) - 150.0).abs() < 1e-6);
    assert_eq!(ClockAlignment::between(reading(200.0), reading(100.0)), None, "backwards");
}

#[test]
fn frames_go_to_their_slot_on_the_audio_clock_dropping_and_repeating_to_stay_there() {
    // The camera's 0 is 99.98 s of audio: half a frame before the recording starts.
    let mut take = recording(ClockAlignment {
        offset: 99.98,
        drift_ppm: 0.0,
    });
    let at = |frame: u64| FrameRate::PAL.nanos(frame);
    assert_eq!(take.take(at(0)), Placement::Write { slot: 0, repeat: 0 }, "nearest: slot 0");
    assert_eq!(take.take(at(1)), Placement::Write { slot: 1, repeat: 0 });
    assert_eq!(take.take(at(1) + 1_000_000), Placement::Drop, "a second frame for slot 1");
    assert_eq!(
        take.take(at(4)),
        Placement::Write { slot: 4, repeat: 2 },
        "slots 2 and 3 repeat frame 1"
    );
    assert_eq!((take.written, take.dropped, take.repeated), (5, 1, 2));
    let mut early = recording(ClockAlignment {
        offset: 99.0,
        drift_ppm: 0.0,
    });
    assert_eq!(early.take(0), Placement::Drop, "from before the recording started");
}

#[test]
fn a_finished_recording_adds_its_picture_and_its_sound_linked() {
    let mut take = recording(ClockAlignment {
        offset: 100.0,
        drift_ppm: 0.0,
    });
    for frame in 0..50 {
        take.take(FrameRate::PAL.nanos(frame));
    }
    let sound = Sound {
        id: A,
        track: SOUND,
        file: "Media/take 1.wav".into(),
        length: 2.01,
    };
    let actions = take.finish(V, Some(sound));
    let after = run_all(&Items::default(), &actions).unwrap();
    let picture = after.get(V).unwrap();
    assert_eq!((picture.track, picture.position, picture.length), (PICTURE, 12.0, 2.0));
    let video = VideoItem::of(picture).unwrap();
    assert_eq!(
        (video.source.0.as_str(), video.audio, video.info.unwrap().frames),
        ("Media/take 1.mov", Some(A), 50)
    );
    assert_eq!(linked(&after, picture).unwrap().length, 2.01);
    assert!(
        recording(ClockAlignment::default()).finish(V, None).is_empty(),
        "nothing written, nothing added"
    );
    let alone = take.finish(V, None);
    let [ItemAction::AddItem { item }] = alone.as_slice() else {
        panic!("{alone:?}")
    };
    assert_eq!(
        VideoItem::of(item).unwrap().audio,
        None,
        "without sound, the picture alone, unlinked"
    );
}
