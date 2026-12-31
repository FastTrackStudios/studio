extern crate std;

use alloc::{vec, vec::Vec};

use item::KindValue;
use mixer::Input;

use comping::CompId;

use super::*;
use mixer::Monitoring;

const T1: TrackId = TrackId(1);
const T2: TrackId = TrackId(2);

fn settings(mode: RecordMode, measures: f64) -> RecordingSettings {
    RecordingSettings {
        mode,
        pre_roll: PreRoll {
            on: measures > 0.0,
            measures,
            count_in: true,
        },
        ..RecordingSettings::default()
    }
}

fn running(step: Result<Step, RecordingError>) -> InProgress {
    match step.expect("taken") {
        Step::Running(recording) => recording,
        Step::Finished(finished) => panic!("finished early: {finished:?}"),
    }
}

fn finished(step: Result<Step, RecordingError>) -> Finished {
    match step.expect("taken") {
        Step::Finished(finished) => finished,
        Step::Running(recording) => panic!("still running: {recording:?}"),
    }
}

// ── settings ────────────────────────────────────────────────────────────

#[test]
fn each_setting_is_set() {
    let s = RecordingSettings::default();
    let punch = RecordMode::Punch { start: 4.0, end: 12.0 };
    assert_eq!(s.apply(&RecordingAction::SetRecordMode { mode: punch }).unwrap().mode, punch);
    assert_eq!(
        s.apply(&RecordingAction::SetTakeLanePolicy {
            policy: LanePolicy::AlwaysNew
        })
        .unwrap()
        .lanes,
        LanePolicy::AlwaysNew
    );
    assert_eq!(
        s.apply(&RecordingAction::SetPreRoll { measures: 2.0 }).unwrap().pre_roll.measures,
        2.0
    );
    assert!(s.apply(&RecordingAction::SetCountIn { on: true }).unwrap().pre_roll.count_in);
    assert_eq!(
        s.apply(&RecordingAction::SetRecordOffset { frames: -64 }).unwrap().offset_frames,
        -64
    );
}

#[test]
fn pre_roll_doubles_from_nothing_to_a_measure_and_halves_to_an_eighth() {
    let none = RecordingSettings::default();
    let one = none.apply(&RecordingAction::DoublePreRoll).unwrap();
    assert_eq!(one.pre_roll.measures, 1.0);
    assert_eq!(one.apply(&RecordingAction::DoublePreRoll).unwrap().pre_roll.measures, 2.0);
    let mut eighth = one;
    for _ in 0..3 {
        eighth = eighth.apply(&RecordingAction::HalvePreRoll).unwrap();
    }
    assert_eq!(eighth.pre_roll.measures, 0.125);
    assert_eq!(
        eighth.apply(&RecordingAction::HalvePreRoll),
        Err(RecordingError::PreRollOutOfRange { measures: 0.0625 })
    );
    let sixteen = none.apply(&RecordingAction::SetPreRoll { measures: 16.0 }).unwrap();
    assert_eq!(
        sixteen.apply(&RecordingAction::DoublePreRoll),
        Err(RecordingError::PreRollOutOfRange { measures: 32.0 })
    );
}

#[test]
fn a_pre_roll_turned_on_with_no_length_leads_by_a_measure_and_set_to_none_goes_off() {
    let none = RecordingSettings::default();
    assert!(!none.pre_roll.on);
    let on = none.apply(&RecordingAction::SetPreRollOn { on: true }).unwrap();
    assert!(on.pre_roll.on);
    assert_eq!(on.pre_roll.measures, 1.0);
    // Its length is kept when it's turned off, and on again.
    let two = on.apply(&RecordingAction::SetPreRoll { measures: 2.0 }).unwrap();
    let off = two.apply(&RecordingAction::SetPreRollOn { on: false }).unwrap();
    assert_eq!((off.pre_roll.on, off.pre_roll.measures), (false, 2.0));
    assert_eq!(
        off.apply(&RecordingAction::SetPreRollOn { on: true }).unwrap().pre_roll.measures,
        2.0
    );
    // A length of none is off.
    assert!(!two.apply(&RecordingAction::SetPreRoll { measures: 0.0 }).unwrap().pre_roll.on);
    // A length set while it's off leaves it off.
    assert!(!off.apply(&RecordingAction::SetPreRoll { measures: 4.0 }).unwrap().pre_roll.on);
}

#[test]
fn a_post_roll_is_turned_on_and_off_and_its_length_set_within_range() {
    let none = RecordingSettings::default();
    assert_eq!(none.post_roll, PostRoll::default());
    let on = none.apply(&RecordingAction::SetPostRollOn { on: true }).unwrap();
    assert_eq!(on.post_roll, PostRoll { on: true, measures: 1.0 });
    let three = on.apply(&RecordingAction::SetPostRoll { measures: 3.0 }).unwrap();
    assert_eq!(three.post_roll, PostRoll { on: true, measures: 3.0 });
    assert_eq!(
        three.apply(&RecordingAction::SetPostRollOn { on: false }).unwrap().post_roll,
        PostRoll { on: false, measures: 3.0 }
    );
    assert!(!three.apply(&RecordingAction::SetPostRoll { measures: 0.0 }).unwrap().post_roll.on);
    assert_eq!(
        none.apply(&RecordingAction::SetPostRoll { measures: 17.0 }),
        Err(RecordingError::PostRollOutOfRange { measures: 17.0 })
    );
    assert!(none.apply(&RecordingAction::SetPostRoll { measures: f64::NAN }).is_err());
    assert!(none.apply(&RecordingAction::SetPostRoll { measures: -1.0 }).is_err());
}

#[test]
fn a_document_from_before_the_switch_reads_its_pre_roll_as_on_when_it_had_a_length() {
    let had = r#"{"pre_roll": {"measures": 2.0, "count_in": true}}"#;
    let read: RecordingSettings = serde_json::from_str(had).unwrap();
    assert_eq!(
        read.pre_roll,
        PreRoll {
            on: true,
            measures: 2.0,
            count_in: true
        }
    );
    assert_eq!(read.post_roll, PostRoll::default(), "no post-roll then");
    let none: RecordingSettings = serde_json::from_str(r#"{"pre_roll": {"measures": 0.0, "count_in": false}}"#).unwrap();
    assert!(!none.pre_roll.on);
    // Written now, the switch is written, and read back as it was.
    let off = RecordingSettings {
        pre_roll: PreRoll {
            on: false,
            measures: 2.0,
            count_in: false,
        },
        ..RecordingSettings::default()
    };
    assert_eq!(
        serde_json::from_str::<RecordingSettings>(&serde_json::to_string(&off).unwrap()).unwrap(),
        off
    );
}

#[test]
fn a_pre_roll_that_is_off_leads_by_nothing() {
    let mut s = settings(RecordMode::Normal, 2.0);
    s.pre_roll.on = false;
    let start = InProgress::start(&s, vec![T1], 10.0, 2.0).unwrap();
    assert_eq!(start.play_from, 10.0);
    assert!(start.recording.capturing());
}

#[test]
fn a_punch_with_a_post_roll_stops_by_itself_that_many_measures_past_its_end() {
    let mut s = settings(RecordMode::Punch { start: 4.0, end: 8.0 }, 0.0);
    s.post_roll = PostRoll { on: true, measures: 2.0 };
    let start = InProgress::start(&s, vec![T1], 0.0, 2.0).unwrap();
    assert_eq!(start.recording.stop_at, Some(12.0));
    let punched = running(start.recording.on(Event::Reached { at: 9.0 }));
    assert_eq!(punched.phase, Phase::PunchedOut);
    assert!(!punched.post_roll_done(11.9));
    assert!(punched.post_roll_done(12.0));
    // Off, or not a punch: it plays on until stopped.
    s.post_roll.on = false;
    assert_eq!(InProgress::start(&s, vec![T1], 0.0, 2.0).unwrap().recording.stop_at, None);
    let mut normal = settings(RecordMode::Normal, 0.0);
    normal.post_roll = PostRoll { on: true, measures: 2.0 };
    assert_eq!(InProgress::start(&normal, vec![T1], 0.0, 2.0).unwrap().recording.stop_at, None);
}

#[test]
fn a_range_that_isnt_one_is_refused() {
    let s = RecordingSettings::default();
    for (start, end) in [(5.0, 5.0), (6.0, 5.0), (-1.0, 2.0), (0.0, f64::NAN)] {
        for mode in [RecordMode::Punch { start, end }, RecordMode::Loop { start, end }] {
            assert!(matches!(
                s.apply(&RecordingAction::SetRecordMode { mode }),
                Err(RecordingError::BadRange { .. })
            ));
        }
    }
}

#[test]
fn a_pre_roll_or_offset_out_of_range_is_refused() {
    let s = RecordingSettings::default();
    assert_eq!(
        s.apply(&RecordingAction::SetPreRoll { measures: -1.0 }),
        Err(RecordingError::PreRollOutOfRange { measures: -1.0 })
    );
    assert!(s.apply(&RecordingAction::SetPreRoll { measures: f64::NAN }).is_err());
    assert_eq!(
        s.apply(&RecordingAction::SetRecordOffset { frames: 200_000 }),
        Err(RecordingError::OffsetOutOfRange { frames: 200_000 })
    );
    assert!(s.apply(&RecordingAction::SetRecordOffset { frames: i32::MIN }).is_err());
}

#[test]
fn the_actions_to_settings_make_them() {
    let to = RecordingSettings {
        mode: RecordMode::Loop { start: 1.0, end: 9.0 },
        lanes: LanePolicy::AlwaysNew,
        pre_roll: PreRoll {
            on: true,
            measures: 2.0,
            count_in: true,
        },
        post_roll: PostRoll { on: true, measures: 4.0 },
        offset_frames: 32,
        midi_merge: crate::MidiMerge::Overdub,
        input_quantize: Some(crate::InputQuantize {
            grid: 240,
            swing: 0.0,
            strength: 1.0,
        }),
        click: crate::ClickWhen::CountIn,
    };
    let from = RecordingSettings::default();
    let actions = from.actions_to(&to);
    assert_eq!(actions.len(), 11);
    let made = actions.iter().try_fold(from, |settings, action| settings.apply(action)).unwrap();
    assert_eq!(made, to);
    assert!(to.actions_to(&to).is_empty());
}

#[test]
fn settings_read_back_as_themselves() {
    let s = settings(RecordMode::Loop { start: 1.0, end: 9.0 }, 2.0);
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(serde_json::from_str::<RecordingSettings>(&json).unwrap(), s);
    let action: RecordingAction =
        serde_json::from_str(r#"{"action": "set_record_mode", "mode": {"mode": "punch", "start": 4, "end": 12}}"#).unwrap();
    assert_eq!(
        action,
        RecordingAction::SetRecordMode {
            mode: RecordMode::Punch { start: 4.0, end: 12.0 }
        }
    );
}

// ── monitoring ──────────────────────────────────────────────────────────

#[test]
fn an_armed_tracks_input_is_heard_by_its_monitoring() {
    let strip = |monitoring| Strip {
        armed: true,
        monitoring,
        input: Some(Input::Audio { channel: 0 }),
        ..Strip::default()
    };
    assert!(!hears_input(&strip(Monitoring::Off), false, true));
    assert!(hears_input(&strip(Monitoring::On), true, false));
    // Tape-style: heard stopped and recording, not playing back.
    assert!(hears_input(&strip(Monitoring::Auto), false, false));
    assert!(hears_input(&strip(Monitoring::Auto), true, true));
    assert!(!hears_input(&strip(Monitoring::Auto), true, false));
    let disarmed = Strip {
        armed: false,
        ..strip(Monitoring::On)
    };
    assert!(!hears_input(&disarmed, false, false));
    let no_input = Strip {
        input: None,
        ..strip(Monitoring::On)
    };
    assert!(!hears_input(&no_input, false, false));
}

// ── a recording in progress ─────────────────────────────────────────────

#[test]
fn nothing_armed_is_refused() {
    assert_eq!(
        InProgress::start(&RecordingSettings::default(), vec![], 0.0, 2.0),
        Err(RecordingError::NothingArmed)
    );
}

#[test]
fn a_normal_recording_leads_in_by_its_pre_roll_and_records_from_where_it_started() {
    let start = InProgress::start(&settings(RecordMode::Normal, 1.0), vec![T1], 10.0, 2.0).unwrap();
    assert_eq!(start.play_from, 8.0, "a measure of 2 s before");
    assert!(start.recording.counting_in());
    let rec = running(start.recording.on(Event::Reached { at: 9.0 }));
    assert!(!rec.capturing());
    let rec = running(rec.on(Event::Reached { at: 10.5 }));
    assert_eq!(rec.phase, Phase::Recording { pass: 1, since: 10.0 });
    let done = finished(rec.on(Event::Stop { at: 14.0 }));
    assert_eq!(done.passes, [Pass { start: 10.0, end: 14.0 }]);
}

#[test]
fn with_no_pre_roll_it_records_at_once() {
    let start = InProgress::start(&settings(RecordMode::Normal, 0.0), vec![T1], 3.0, 2.0).unwrap();
    assert_eq!(start.play_from, 3.0);
    assert_eq!(start.recording.phase, Phase::Recording { pass: 1, since: 3.0 });
}

#[test]
fn a_pre_roll_doesnt_go_before_the_start() {
    let start = InProgress::start(&settings(RecordMode::Normal, 2.0), vec![T1], 1.0, 2.0).unwrap();
    assert_eq!(start.play_from, 0.0);
}

#[test]
fn a_punch_records_only_inside_its_range() {
    let start = InProgress::start(&settings(RecordMode::Punch { start: 4.0, end: 8.0 }, 1.0), vec![T1, T2], 0.0, 2.0).unwrap();
    assert_eq!(start.play_from, 2.0);
    let rec = running(start.recording.on(Event::Reached { at: 5.0 }));
    assert_eq!(rec.phase, Phase::Recording { pass: 1, since: 4.0 });
    let rec = running(rec.on(Event::Reached { at: 9.0 }));
    assert_eq!(rec.phase, Phase::PunchedOut);
    let done = finished(rec.on(Event::Stop { at: 11.0 }));
    assert_eq!(done.passes, [Pass { start: 4.0, end: 8.0 }]);
    assert_eq!(done.tracks, [T1, T2]);
}

#[test]
fn a_punch_already_under_way_starts_at_once_and_one_passed_is_refused() {
    let mode = RecordMode::Punch { start: 4.0, end: 8.0 };
    let start = InProgress::start(&settings(mode, 1.0), vec![T1], 5.0, 2.0).unwrap();
    assert_eq!(
        (start.play_from, start.recording.phase),
        (5.0, Phase::Recording { pass: 1, since: 5.0 })
    );
    assert_eq!(
        InProgress::start(&settings(mode, 1.0), vec![T1], 8.0, 2.0),
        Err(RecordingError::PunchPassed { at: 8.0, end: 8.0 })
    );
}

#[test]
fn each_loop_pass_is_a_take_of_its_own() {
    let start = InProgress::start(&settings(RecordMode::Loop { start: 2.0, end: 6.0 }, 0.0), vec![T1], 0.0, 2.0).unwrap();
    assert_eq!(start.play_from, 2.0);
    let mut rec = start.recording;
    for _ in 0..2 {
        rec = running(rec.on(Event::Reached { at: 5.9 }));
        rec = running(rec.on(Event::Wrapped { from: 6.0, to: 2.0 }));
    }
    assert_eq!(rec.phase, Phase::Recording { pass: 3, since: 2.0 });
    let done = finished(rec.on(Event::Stop { at: 3.5 }));
    assert_eq!(
        done.passes,
        [
            Pass { start: 2.0, end: 6.0 },
            Pass { start: 2.0, end: 6.0 },
            Pass { start: 2.0, end: 3.5 }
        ]
    );
}

#[test]
fn stopped_in_the_lead_it_leaves_nothing() {
    let start = InProgress::start(&settings(RecordMode::Normal, 1.0), vec![T1], 10.0, 2.0).unwrap();
    let done = finished(start.recording.on(Event::Stop { at: 9.0 }));
    assert!(done.passes.is_empty());
    assert!(done.takes(|_| "x.wav".into(), &Compensation::default(), 48_000).is_empty());
}

#[test]
fn time_going_backwards_without_a_loop_is_refused() {
    let start = InProgress::start(&settings(RecordMode::Normal, 0.0), vec![T1], 3.0, 2.0).unwrap();
    let rec = running(start.recording.on(Event::Reached { at: 5.0 }));
    assert_eq!(
        rec.on(Event::Reached { at: 4.0 }),
        Err(RecordingError::Backwards { from: 5.0, to: 4.0 })
    );
    assert_eq!(
        rec.on(Event::Stop { at: 4.0 }),
        Err(RecordingError::Backwards { from: 5.0, to: 4.0 })
    );
}

// ── what a finished recording leaves ────────────────────────────────────

#[test]
fn a_finished_loop_leaves_a_take_per_pass_per_track_from_one_file_each() {
    let done = Finished {
        tracks: vec![T1, T2],
        passes: vec![Pass { start: 2.0, end: 6.0 }, Pass { start: 2.0, end: 4.0 }],
    };
    let takes = done.takes(|track| format!("Media/track{}-01.wav", track.0), &Compensation::default(), 48_000);
    assert_eq!(takes.len(), 4);
    assert_eq!(
        takes[1],
        Take {
            gaps: Default::default(),
            track: T1,
            media: "Media/track1-01.wav".into(),
            pass: 2,
            position: 2.0,
            length: 2.0,
            offset: 4.0
        }
    );
    assert_eq!(takes[2].track, T2);
}

#[test]
fn the_round_trip_moves_every_take_earlier_in_its_file() {
    let done = Finished {
        tracks: vec![T1],
        passes: vec![Pass { start: 1.0, end: 3.0 }],
    };
    let compensation = Compensation {
        input_frames: 240,
        output_frames: 240,
        manual_frames: 480,
    };
    assert_eq!(compensation.frames(), 960);
    let takes = done.takes(|_| "a.wav".into(), &compensation, 48_000);
    assert_eq!(takes[0].offset, 0.02);
    let later = Compensation {
        manual_frames: -48_000,
        ..Compensation::default()
    };
    assert_eq!(
        done.takes(|_| "a.wav".into(), &later, 48_000)[0].offset,
        0.0,
        "never before the file"
    );
}

#[test]
fn what_a_take_lost_is_read_back_from_its_item() {
    let take = Take {
        gaps: Default::default(),
        track: T1,
        media: "Media/Vox-01.wav".into(),
        pass: 1,
        position: 0.0,
        length: 2.5,
        offset: 0.0,
    };
    for (written, gaps) in [
        (None, vec![]),
        (Some("[]"), vec![]),
        (Some("[[96,480]]"), vec![(96, 480)]),
        (Some("[[96, 480], [9600, 64]]"), vec![(96, 480), (9_600, 64)]),
        (Some("nothing"), vec![]),
    ] {
        let mut data = item::KindData::new();
        if let Some(written) = written {
            data.insert("recording_gaps".into(), KindValue::Text(written.into()));
        }
        let ItemAction::AddItem { item } = take.add_item(ItemId(7), "audio", data) else {
            panic!("a take is added as an item")
        };
        assert_eq!(gaps_of(&item), gaps, "{written:?}");
    }
}

#[test]
fn a_take_is_an_ordinary_item_of_the_kind_the_recorder_names() {
    let take = Take {
        gaps: Default::default(),
        track: T1,
        media: "Media/Vox-01.wav".into(),
        pass: 1,
        position: 4.0,
        length: 2.5,
        offset: 0.01,
    };
    let data = item::KindData::from([("source".into(), KindValue::Text(take.media.clone()))]);
    let ItemAction::AddItem { item } = take.add_item(ItemId(7), "audio", data.clone()) else {
        panic!("a take is added as an item")
    };
    assert_eq!(
        (item.id, item.track, item.position, item.length, item.offset),
        (ItemId(7), T1, 4.0, 2.5, 0.01)
    );
    assert_eq!((item.kind.as_str(), item.data), ("audio", data));
}

// ── where a take goes: old recording.rs's tests, ported ─────────────────

#[test]
fn lowest_free_takes_the_first_lane_empty_over_the_range() {
    // Lanes 0 and 1 hold the intro (7–21 s); lane 2 is free.
    let occupied = [(0, 7.0, 21.0), (1, 7.0, 21.0)];
    let pick = |span| choose_take_lane(&[0, 1, 2], &occupied, span, LanePolicy::LowestFree);
    assert_eq!(pick((7.0, 21.0)), LaneChoice::Existing(2));
    assert_eq!(pick((21.0, 49.0)), LaneChoice::Existing(0));
}

#[test]
fn lowest_free_makes_a_lane_when_every_take_lane_is_used() {
    let occupied = [(0, 0.0, 10.0), (1, 5.0, 6.0)];
    assert_eq!(
        choose_take_lane(&[0, 1], &occupied, (4.0, 8.0), LanePolicy::LowestFree),
        LaneChoice::New
    );
}

#[test]
fn a_comp_lane_is_never_a_take_lane() {
    // Lane 0 is C1, so it isn't offered: the take goes on lane 1.
    let names = ["C1", "1"];
    let take_lanes: Vec<u32> = (0..2).filter(|lane| !names_a_comp_or_edit(names[*lane as usize])).collect();
    assert_eq!(
        choose_take_lane(&take_lanes, &[], (0.0, 1.0), LanePolicy::LowestFree),
        LaneChoice::Existing(1)
    );
}

#[test]
fn always_new_uses_an_empty_tracks_first_lane_then_new_ones() {
    assert_eq!(
        choose_take_lane(&[0], &[], (0.0, 1.0), LanePolicy::AlwaysNew),
        LaneChoice::Existing(0)
    );
    assert_eq!(
        choose_take_lane(&[0, 1], &[(0, 0.0, 1.0)], (5.0, 6.0), LanePolicy::AlwaysNew),
        LaneChoice::New
    );
    assert_eq!(
        choose_take_lane::<u32>(&[], &[], (0.0, 1.0), LanePolicy::AlwaysNew),
        LaneChoice::New
    );
}

#[test]
fn touching_spans_do_not_overlap() {
    assert_eq!(
        choose_take_lane(&[0], &[(0, 0.0, 7.0)], (7.0, 9.0), LanePolicy::LowestFree),
        LaneChoice::Existing(0)
    );
}

/// Lanes 1 (playing) and 2, as a track with two takes has them.
fn two_lanes() -> Comping {
    [
        CompingAction::AddLane {
            lane: Lane::new(LaneId(1), "Edit"),
            at: None,
        },
        CompingAction::AddLane {
            lane: Lane::new(LaneId(2), "1"),
            at: None,
        },
        CompingAction::PlayLane { lane: LaneId(1) },
    ]
    .iter()
    .fold(Comping::default(), |lanes, action| lanes.apply(action).unwrap())
}

fn on(id: u64, lane: Option<u64>, from: f64, to: f64) -> Item {
    Item {
        lane: lane.map(LaneId),
        ..Item::new(ItemId(id), T1, "audio", from, to - from)
    }
}

fn pass(lane: u64, start: f64, end: f64) -> Recorded {
    Recorded {
        lane: LaneId(lane),
        start,
        end,
    }
}

/// What `lanes` plays after `recorded`: the lane and stretch of each part.
fn played(lanes: &Comping, before: &[Item], recorded: &[Recorded], crossfade: f64) -> Comping {
    plays_after(lanes, before, recorded, crossfade, "Comp", || CompId(9))
        .iter()
        .fold(lanes.clone(), |lanes, action| lanes.apply(action).expect("every action is taken"))
}

fn parts(lanes: &Comping) -> Vec<(u64, f64, f64)> {
    lanes.segments().iter().map(|part| (part.lane.0, part.start, part.end)).collect()
}

#[test]
fn a_punch_into_a_song_keeps_what_played_around_it() {
    let before = [on(1, Some(1), 0.0, 4.0), on(2, Some(1), 4.0, 10.0)];
    let after = played(&two_lanes(), &before, &[pass(2, 3.0, 5.0)], 0.0);
    assert_eq!(parts(&after), [(1, 0.0, 3.0), (2, 3.0, 5.0), (1, 5.0, 11.0)]);
    // A second punch goes into the same comp.
    let again = played(&after, &before, &[pass(2, 8.0, 9.0)], 0.0);
    assert_eq!(
        parts(&again),
        [(1, 0.0, 3.0), (2, 3.0, 5.0), (1, 5.0, 8.0), (2, 8.0, 9.0), (1, 9.0, 11.0)]
    );
    assert_eq!(again.comps().len(), 1);
}

#[test]
fn a_punchs_edges_cross_and_the_takes_first_sound_is_whole() {
    let after = played(&two_lanes(), &[on(1, Some(1), 0.0, 10.0)], &[pass(2, 3.0, 5.0)], 0.01);
    let [old, new, rest] = after.segments()[..] else {
        panic!("{after:?}")
    };
    assert_eq!((old.fade_out, new.fade_in, new.fade_out, rest.fade_in), (0.01, 0.0, 0.01, 0.01));
    // What a fade covers reaches half its length past the edge.
    assert!((old.end + old.fade_out / 2.0 - 3.0).abs() < 1e-9, "silent where the take starts");
    assert!(new.start < 3.0, "the take is not cut into");
    assert_eq!(new.end, rest.start);
    assert!(new.end + new.fade_out / 2.0 < 5.0, "it ends inside what was recorded");
}

#[test]
fn a_pass_with_nothing_heard_of_it_takes_no_crossfade_away() {
    let before = [on(1, Some(1), 0.0, 10.0)];
    let whole = played(&two_lanes(), &before, &[pass(2, 3.0, 5.0)], 0.01);
    // Stopped so soon after the loop came round that it ends before it starts.
    let cut_short = played(&two_lanes(), &before, &[pass(2, 3.0, 5.0), pass(1, 3.0, 2.99)], 0.01);
    assert_eq!(cut_short.segments(), whole.segments());
}

#[test]
fn a_kits_mics_get_a_comp_of_one_name() {
    let old = two_lanes()
        .apply(&CompingAction::CreateComp {
            id: CompId(1),
            name: "Comp".into(),
        })
        .unwrap();
    assert_eq!(new_comp_name([&two_lanes(), &old].into_iter()), "Comp 2");
    assert_eq!(new_comp_name([&two_lanes()].into_iter()), "Comp");
}

#[test]
fn a_pass_over_all_there_was_plays_alone() {
    let before = [on(1, Some(1), 1.0, 4.0)];
    let recorded = [pass(2, 0.0, 6.0)];
    let actions = plays_after(&two_lanes(), &before, &recorded, 0.01, "Comp", || CompId(9));
    assert_eq!(actions, [CompingAction::PlayLane { lane: LaneId(2) }]);
    // As does a first take, and one put on the lane that plays.
    let first = plays_after(&two_lanes(), &[], &recorded, 0.01, "Comp", || CompId(9));
    assert_eq!(first, [CompingAction::PlayLane { lane: LaneId(2) }]);
    let beside = plays_after(&two_lanes(), &before, &[pass(1, 5.0, 6.0)], 0.01, "Comp", || CompId(9));
    assert_eq!(beside, [CompingAction::PlayLane { lane: LaneId(1) }]);
}

#[test]
fn a_loop_stopped_early_plays_the_pass_before_it_for_the_rest() {
    let after = played(
        &two_lanes(),
        &[on(1, Some(1), 0.0, 10.0)],
        &[pass(2, 2.0, 6.0), pass(1, 2.0, 3.0), pass(2, 2.0, 2.5)],
        0.0,
    );
    assert_eq!(
        parts(&after),
        [(1, 0.0, 2.0), (2, 2.0, 2.5), (1, 2.5, 3.0), (2, 3.0, 6.0), (1, 6.0, 11.0)]
    );
}

#[test]
fn what_is_on_no_lane_is_given_one_only_when_a_take_lies_over_it() {
    let loose = [on(1, None, 0.0, 4.0), on(2, None, 4.0, 8.0)];
    let none = laned(&Comping::default(), &loose, &[(9.0, 10.0)], || LaneId(7));
    assert_eq!(none, Laned::default());
    let first = laned(&Comping::default(), &loose, &[(3.0, 5.0)], || LaneId(7));
    assert_eq!(first.lanes.last(), Some(&CompingAction::PlayLane { lane: LaneId(7) }));
    assert_eq!(first.moved.len(), 2, "both go, or the second would sound under a comp");
    // Lanes with nothing chosen are silent, and stay so.
    let silent = two_lanes().apply(&CompingAction::SetActiveComp { id: None }).unwrap();
    let chosen = laned(&silent, &loose, &[(3.0, 5.0)], || LaneId(7));
    assert_eq!(chosen.lanes.last(), Some(&CompingAction::PlayLane { lane: LaneId(7) }));
    // Beside a comp, each gets an area of it where the comp plays nothing.
    let comp = played(&two_lanes(), &[on(9, Some(1), 5.0, 8.0)], &[pass(2, 6.0, 7.0)], 0.0);
    let beside = laned(&comp, &loose, &[(1.0, 6.5)], || LaneId(7));
    assert_eq!(beside.moved, [(ItemId(1), LaneId(7))], "the comp plays where the other is");
    let after = beside.lanes.iter().fold(comp, |lanes, action| lanes.apply(action).unwrap());
    assert_eq!(parts(&after)[0], (7, 0.0, 4.0));
    let playing = laned(&two_lanes(), &loose, &[(3.0, 5.0)], || LaneId(7));
    let mut locked = loose.clone();
    locked[0].locked = true;
    let items = laned(&two_lanes(), &locked, &[(3.0, 5.0)], || LaneId(7)).items;
    let after = item::Items::from_items(locked);
    let after = items
        .iter()
        .fold(after, |items, action| items.apply(action).expect("a lock is no bar"));
    let first = after.get(ItemId(1)).unwrap();
    assert_eq!((first.lane, first.locked), (Some(LaneId(1)), true));
    assert_eq!(playing.lanes, []);
    assert_eq!(
        playing.items[0],
        ItemAction::SetItemLane {
            id: ItemId(1),
            lane: Some(LaneId(1))
        }
    );
}

#[test]
fn comp_and_edit_lanes_are_known_by_name() {
    for name in ["C1", "c12", "COMP", "EDIT", "Source", "Takes"] {
        assert!(names_a_comp_or_edit(name), "{name}");
    }
    for name in ["1", "C", "Chorus"] {
        assert!(!names_a_comp_or_edit(name), "{name}");
    }
}

#[test]
fn a_new_take_lane_is_named_one_past_the_highest_number() {
    assert_eq!(next_take_lane_name(&["1", "2"]), "3");
    assert_eq!(next_take_lane_name(&["Lead", "Harmony"]), "3");
    assert_eq!(next_take_lane_name(&[]), "1");
}

#[test]
fn take_files_are_numbered_past_what_is_there() {
    let first = take_file_name("Guitar/Clean", |_| false);
    assert_eq!(first, "Guitar_Clean-01.wav");
    let second = take_file_name("Guitar/Clean", |name| name == first);
    assert_eq!(second, "Guitar_Clean-02.wav");
    assert_eq!(take_file_name("  ", |_| false), "Track-01.wav");
}

// ── placing a take on comping's lanes ───────────────────────────────────

fn take_at(position: f64, length: f64) -> Take {
    Take {
        gaps: Default::default(),
        track: TrackId(1),
        media: "Vox.wav".into(),
        pass: 1,
        position,
        length,
        offset: 0.0,
    }
}

/// Lanes 1 and 2 (takes), C1 (a comp's, never a take lane); an item on lane 1 over 0..4.
fn lanes_and_items() -> (Comping, Vec<Item>) {
    let lanes = Comping::from_parts(
        [Lane::new(LaneId(1), "1"), Lane::new(LaneId(2), "2"), Lane::new(LaneId(3), "C1")],
        None,
        [],
        None,
    );
    let mut on_one = Item::new(ItemId(1), TrackId(1), "audio", 0.0, 4.0);
    on_one.lane = Some(LaneId(1));
    (lanes, vec![on_one])
}

#[test]
fn a_take_goes_on_the_lowest_take_lane_free_over_it() {
    let (lanes, items) = lanes_and_items();
    let placed = take_at(1.0, 2.0).place(
        ItemId(9),
        "audio",
        KindData::new(),
        &lanes,
        &items,
        LanePolicy::LowestFree,
        LaneId(9),
    );
    assert_eq!(placed.lane, None, "no new lane: lane 2 is free");
    let ItemAction::AddItem { item } = placed.item else {
        panic!("an item")
    };
    assert_eq!((item.id, item.lane, item.position), (ItemId(9), Some(LaneId(2)), 1.0));
    // After the first item, lane 1 is free again.
    let placed = take_at(5.0, 1.0).place(
        ItemId(9),
        "audio",
        KindData::new(),
        &lanes,
        &items,
        LanePolicy::LowestFree,
        LaneId(9),
    );
    assert!(matches!(placed.item, ItemAction::AddItem { item } if item.lane == Some(LaneId(1))));
}

#[test]
fn with_no_take_lane_free_comping_gets_a_new_one_named_after_the_last() {
    let (lanes, mut items) = lanes_and_items();
    let mut on_two = Item::new(ItemId(2), TrackId(1), "audio", 0.0, 4.0);
    on_two.lane = Some(LaneId(2));
    items.push(on_two);
    let placed = take_at(1.0, 2.0).place(
        ItemId(9),
        "audio",
        KindData::new(),
        &lanes,
        &items,
        LanePolicy::LowestFree,
        LaneId(7),
    );
    assert_eq!(
        placed.lane,
        Some(CompingAction::AddLane {
            lane: Lane::new(LaneId(7), "3"),
            at: None
        }),
        "named past the take lanes' numbers; C1 isn't one"
    );
    assert!(matches!(placed.item, ItemAction::AddItem { item } if item.lane == Some(LaneId(7))));
    // Always new: a new lane even with one free.
    let (lanes, items) = lanes_and_items();
    let placed = take_at(10.0, 1.0).place(
        ItemId(9),
        "audio",
        KindData::new(),
        &lanes,
        &items,
        LanePolicy::AlwaysNew,
        LaneId(7),
    );
    assert!(placed.lane.is_some());
}

#[test]
fn a_track_with_no_lanes_gets_its_first() {
    let placed = take_at(0.0, 1.0).place(
        ItemId(9),
        "audio",
        KindData::new(),
        &Comping::default(),
        &[],
        LanePolicy::LowestFree,
        LaneId(1),
    );
    assert_eq!(
        placed.lane,
        Some(CompingAction::AddLane {
            lane: Lane::new(LaneId(1), "1"),
            at: None
        })
    );
}

#[test]
fn the_record_button_starts_and_stops_and_each_refusal_says_why() {
    let normal = settings(RecordMode::Normal, 0.0);
    let at = |armed: Vec<TrackId>, at: f64| RecorderContext {
        settings: &normal,
        armed,
        at,
        measure_seconds: 2.0,
    };
    assert_eq!(
        Recorder::Idle.apply(&RecorderAction::RecordAnyway, at(vec![T1], 2.0)),
        Recorder::Idle.apply(&RecorderAction::StartRecording, at(vec![T1], 2.0))
    );
    let Ok(RecorderStep::Started(start)) = Recorder::Idle.apply(&RecorderAction::ToggleRecording, at(vec![T1], 2.0)) else {
        panic!("a toggle when idle starts");
    };
    assert_eq!((start.play_from, start.recording.capturing()), (2.0, true));
    let running = Recorder::Recording {
        recording: start.recording,
    };
    assert_eq!(
        running.apply(&RecorderAction::StartRecording, at(vec![T1], 3.0)),
        Err(RecordingError::AlreadyRecording)
    );
    assert_eq!(
        running.apply(&RecorderAction::ToggleRecording, at(vec![T1], 5.0)),
        Ok(RecorderStep::Stopped(Finished {
            tracks: vec![T1],
            passes: vec![Pass { start: 2.0, end: 5.0 }],
        })),
        "a toggle while recording stops, closing its pass"
    );
    assert_eq!(
        Recorder::Idle.apply(&RecorderAction::StopRecording, at(vec![T1], 5.0)),
        Err(RecordingError::NotRecording)
    );
    assert_eq!(
        Recorder::Idle.apply(&RecorderAction::ToggleRecording, at(vec![], 0.0)),
        Err(RecordingError::NothingArmed)
    );
    assert_eq!(
        running.apply(&RecorderAction::StopRecording, at(vec![T1], 1.0)),
        Err(RecordingError::Backwards { from: 2.0, to: 1.0 })
    );
}

#[test]
fn a_pass_has_one_name_on_the_tracks_recorded_together() {
    let track = |names: &[&str]| {
        let lanes = names.iter().zip(1..).map(|(name, id)| Lane::new(LaneId(id), *name));
        Comping::from_parts(lanes, None, [], None)
    };
    let on = |lane: u64, end: f64| Item {
        lane: Some(LaneId(lane)),
        ..Item::new(ItemId(lane), TrackId(1), "audio", 0.0, end)
    };
    let (kick, snare) = (track(&["1", "C1"]), track(&["1", "2", "3"]));
    let (kicks, snares) = ([on(1, 4.0)], [on(1, 4.0), on(2, 4.0), on(3, 9.0)]);
    let both = [(&kick, &kicks[..]), (&snare, &snares[..])];
    let names = |passes: &[(f64, f64)], policy| pass_lane_names(&both, passes, policy);
    // A loop's passes over what's there: past every take of either.
    assert_eq!(names(&[(1.0, 3.0), (1.0, 3.0)], LanePolicy::LowestFree), ["4", "5"]);
    // After the first takes lane 1 is free on both.
    assert_eq!(names(&[(5.0, 6.0), (5.0, 6.0)], LanePolicy::LowestFree), ["1", "2"]);
    assert_eq!(names(&[(5.0, 6.0)], LanePolicy::AlwaysNew), ["4"]);

    // Lane 2 is on the snare only: the kick gets one called that.
    let placed = take_at(5.0, 1.0).place_on(ItemId(9), "audio", KindData::new(), &kick, &kicks, "2", LaneId(7));
    let lane = Lane::new(LaneId(7), "2");
    assert_eq!(placed.lane, Some(CompingAction::AddLane { lane, at: None }));
    let placed = take_at(5.0, 1.0).place_on(ItemId(9), "audio", KindData::new(), &snare, &snares, "2", LaneId(7));
    assert_eq!(placed.lane, None);
    assert!(matches!(placed.item, ItemAction::AddItem { item } if item.lane == Some(LaneId(2))));
}

#[test]
fn recording_time_counts_each_armed_channel() {
    assert_eq!(Recorder::check_space(Some(60), false), Ok(()));
    assert_eq!(
        Recorder::check_space(Some(59), false),
        Err(RecordingError::LowSpace { seconds: 59 })
    );
    assert_eq!(Recorder::check_space(Some(Recorder::LEAST_SPACE), true), Ok(()));
    assert_eq!(
        Recorder::check_space(Some(Recorder::LEAST_SPACE - 1), true),
        Err(RecordingError::NoSpace {
            seconds: Recorder::LEAST_SPACE - 1
        }),
        "nobody can say to record on a full drive"
    );
    assert_eq!(Recorder::check_space(None, false), Ok(()));
    let bytes = 48000 * 4 * 3 * 60;
    assert_eq!(crate::take_seconds_left(bytes, 48000, 3, crate::Depth::Pcm24), Some(80));
    assert_eq!(
        Recorder::check_space_below(Some(80), false, 300),
        Err(RecordingError::LowSpace { seconds: 80 })
    );
    assert_eq!(Recorder::check_space_below(Some(80), true, 300), Ok(()));
    assert_eq!(crate::seconds_left(bytes, 48000, 3), Some(60));
    assert_eq!(crate::seconds_left(bytes - 1, 48000, 3), Some(59));
    assert_eq!(crate::seconds_left(bytes, 48000, 0), None);
    assert_eq!(crate::seconds_left(bytes, 96000, 1), Some(90));
}

#[test]
fn midi_goes_where_its_told_and_a_grid_is_a_tick_or_more() {
    let swung = InputQuantize {
        grid: 240,
        swing: 0.3,
        strength: 0.9,
    };
    let start = RecordingSettings::default();
    assert_eq!((start.midi_merge, start.input_quantize), (MidiMerge::NewTake, None));
    let set = [
        RecordingAction::SetMidiMerge {
            merge: MidiMerge::TouchReplace,
        },
        RecordingAction::SetInputQuantize { quantize: Some(swung) },
    ];
    let now = set.iter().try_fold(start, |now, action| now.apply(action)).expect("taken");
    assert_eq!((now.midi_merge, now.input_quantize), (MidiMerge::TouchReplace, Some(swung)));
    assert_eq!(start.actions_to(&now), set);
    let off = RecordingAction::SetInputQuantize { quantize: None };
    assert_eq!(now.apply(&off).expect("taken").input_quantize, None);
    for bad in [
        InputQuantize { grid: 0, ..swung },
        InputQuantize { swing: 1.5, ..swung },
        InputQuantize {
            strength: f64::NAN,
            ..swung
        },
    ] {
        let refused = start.apply(&RecordingAction::SetInputQuantize { quantize: Some(bad) });
        assert_eq!(refused, Err(RecordingError::QuantizeOutOfRange), "{bad:?}");
    }
}

/// A pre-roll of two bars from 4 s to 8 s, a bar 2 s long there.
#[test]
fn the_click_stops_where_its_asked_to() {
    let between = |when: crate::ClickWhen| when.between(4.0, 8.0, 2.0);
    assert_eq!(between(crate::ClickWhen::Always), None);
    assert_eq!(between(crate::ClickWhen::CountIn), Some((6.0, 8.0)));
    assert_eq!(between(crate::ClickWhen::PreRoll), Some((4.0, 8.0)));
    let (from, to) = between(crate::ClickWhen::Recording).unwrap();
    assert!(from == 8.0 && to > 100_000.0);
    assert_eq!(
        crate::ClickWhen::CountIn.between(7.0, 8.0, 2.0),
        Some((7.0, 8.0)),
        "no earlier than it plays"
    );
}

#[test]
fn when_it_clicks_is_the_songs_and_a_song_without_it_reads() {
    let settings = RecordingSettings::default();
    let when = crate::ClickWhen::CountIn;
    let set = settings.apply(&RecordingAction::SetClickWhen { when }).unwrap();
    assert_eq!(settings.actions_to(&set), [RecordingAction::SetClickWhen { when }]);
    let old = serde_json::to_string(&settings).unwrap();
    assert!(!old.contains("click"));
    assert_eq!(serde_json::from_str::<RecordingSettings>(&old).unwrap(), settings);
}
