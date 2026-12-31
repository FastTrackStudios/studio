use alloc::vec;

use super::*;

const FREE: Context<'static> = Context {
    rolling: None,
    playing: true,
    inputs: 4,
    minutes_left: Some(600),
};
const ROLLING: Context<'static> = Context {
    rolling: Some("/shows/one"),
    ..FREE
};

fn apply(action: ShowRecordingAction, now: Context<'_>) -> Result<Step, ShowRecordingError> {
    ShowRecordingSettings::default().apply(&action, now)
}

#[test]
fn one_is_begun_once_with_something_to_record_and_room_for_it() {
    let start = ShowRecordingAction::StartShowRecording { folder: None };
    assert_eq!(apply(start.clone(), FREE), Ok(Step::Start { folder: None }));
    assert_eq!(
        apply(start.clone(), ROLLING),
        Err(ShowRecordingError::AlreadyRolling {
            folder: "/shows/one".into()
        })
    );
    let full = Context {
        minutes_left: Some(9),
        ..FREE
    };
    assert_eq!(apply(start.clone(), full), Err(ShowRecordingError::DiskTooFull { minutes: 9 }));
    let untold = Context {
        minutes_left: None,
        ..FREE
    };
    assert!(apply(start.clone(), untold).is_ok(), "a disk that can't be asked isn't full");
    let nothing = ShowRecordingSettings {
        inputs: Some(vec![9]),
        prints: vec![],
        ..ShowRecordingSettings::default()
    };
    assert_eq!(nothing.apply(&start, FREE), Err(ShowRecordingError::NoInputs));
}

#[test]
fn one_is_ended_while_it_goes_on() {
    assert_eq!(apply(ShowRecordingAction::StopShowRecording, ROLLING), Ok(Step::Stop));
    assert_eq!(
        apply(ShowRecordingAction::StopShowRecording, FREE),
        Err(ShowRecordingError::NotRolling)
    );
}

#[test]
fn what_is_recorded_is_chosen_even_while_one_goes_on() {
    let kept = |action| match apply(action, ROLLING) {
        Ok(Step::Keep(settings)) => settings,
        other => panic!("{other:?}"),
    };
    let inputs = kept(ShowRecordingAction::SetInputs {
        inputs: Some(vec![3, 1, 1, 12]),
    });
    assert_eq!(inputs.inputs_of(4), [1, 3], "once each, in order, those there are");
    assert_eq!(inputs.channels(4), 4, "and the house");
    assert_eq!(ShowRecordingSettings::default().inputs_of(3), [0, 1, 2]);
    let ears = Print::Outputs { first: 2, count: 2 };
    assert_eq!(kept(ShowRecordingAction::SetPrints { prints: vec![ears] }).prints, [ears]);
    assert!(kept(ShowRecordingAction::SetWithShow { on: true }).with_show);
}

#[test]
fn a_marker_needs_something_to_mark() {
    let drop = ShowRecordingAction::DropMarker {
        name: Some("  ".into()),
        color: Some(0xff),
    };
    let mark = Ok(Step::Mark {
        name: None,
        color: Some(0xff),
    });
    assert_eq!(apply(drop.clone(), FREE), mark);
    let stopped = |now| Context { playing: false, ..now };
    assert_eq!(apply(drop.clone(), stopped(ROLLING)), mark, "between two songs");
    assert_eq!(apply(drop, stopped(FREE)), Err(ShowRecordingError::NothingPlaying));
}

fn piece(at: u64, clock: u64, frames: Option<u64>) -> Piece {
    Piece {
        at,
        clock: Some(clock),
        frames,
        gaps: vec![],
        files: vec![],
    }
}

#[test]
fn a_frame_of_the_clock_is_found_in_the_show() {
    let mut show = Show {
        rate: 48_000,
        pieces: vec![piece(0, 1_000, Some(500)), piece(2_000, 1_500, None)],
        ..Show::default()
    };
    let at = |show: &Show, clock| show.frame_of(clock).unwrap();
    assert_eq!(at(&show, 10), 0, "before it");
    assert_eq!(at(&show, 1_200), 200);
    assert_eq!(at(&show, 1_499), 499);
    assert_eq!(at(&show, 1_500), 2_000, "the sound card came back 1500 frames later");
    assert_eq!(at(&show, 1_700), 2_200);
    assert!(show.cut_short());
    show.pieces[1].frames = Some(100);
    assert_eq!((at(&show, 9_000), show.frames()), (2_100, 2_100), "after it");
    assert_eq!(Show::default().frame_of(5), None);
}

#[test]
fn it_reads_back_as_written() {
    let mut show = Show {
        set: "Friday".into(),
        began: 1,
        rate: 44_100,
        log: Some("/logs/friday.showlog".into()),
        pieces: vec![piece(0, 7, Some(3))],
    };
    show.pieces[0].files = vec![Recorded {
        file: "Kick-01.wav".into(),
        name: "Kick".into(),
        of: Source::Print(Print::Outputs { first: 2, count: 2 }),
    }];
    let text = serde_json::to_string(&show).unwrap();
    assert_eq!(serde_json::from_str::<Show>(&text).unwrap(), show);
    let none: ShowRecordingSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(none, ShowRecordingSettings::default());
}
