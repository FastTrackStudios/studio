use alloc::vec::Vec;

use time::SampleRate;

use super::*;

const RATE: u32 = 48_000;
const A: SongId = SongId(1);
const B: SongId = SongId(2);

/// Song A playing from 0 since frame 0.
fn playing() -> SetState {
    SetState::default()
        .apply(&SetAction::PlaySong { song: A, from: 0.0 }, 0, RATE)
        .unwrap()
}

fn queued(at: f64) -> SetState {
    playing().apply(&SetAction::QueueSong { song: B, at }, 0, RATE).unwrap()
}

#[test]
fn a_song_plays_from_where_its_asked_since_now_and_stops() {
    let state = SetState::default()
        .apply(&SetAction::PlaySong { song: A, from: 2.0 }, 960, RATE)
        .unwrap();
    assert_eq!(state.phase(), Phase::Playing);
    assert_eq!(state.playing.unwrap().at(960 + 48_000, RATE), 3.0);
    assert_eq!(state.apply(&SetAction::StopSong, 0, RATE).unwrap().phase(), Phase::Stopped);
}

#[test]
fn playing_over_a_song_or_stopping_nothing_is_refused() {
    assert_eq!(
        playing().apply(&SetAction::PlaySong { song: B, from: 0.0 }, 0, RATE),
        Err(SetError::AlreadyPlaying)
    );
    assert_eq!(SetState::default().apply(&SetAction::StopSong, 0, RATE), Err(SetError::NotPlaying));
    assert_eq!(
        SetState::default().apply(&SetAction::PlaySong { song: A, from: -1.0 }, 0, RATE),
        Err(SetError::NotATime { seconds: -1.0 })
    );
}

#[test]
fn nothing_happens_far_from_the_end() {
    let state = queued(60.0);
    assert_eq!(state.phase(), Phase::Queued);
    assert_eq!(state.tick(48_000 * 10, RATE), state);
}

#[test]
fn the_hand_over_is_scheduled_just_before_the_end_on_the_ends_frame() {
    let state = queued(60.0).tick(48_000 * 59 + 24_000, RATE);
    assert_eq!(state.phase(), Phase::Scheduled);
    assert_eq!(state.queued.unwrap().frame, Some(48_000 * 60));
    assert_eq!(queued(60.0).tick(48_000 * 59, RATE).phase(), Phase::Queued, "a second out: not yet");
}

#[test]
fn the_next_song_starts_on_the_frame_the_first_ends_not_when_its_noticed() {
    let scheduled = queued(60.0).tick(48_000 * 59 + 30_000, RATE);
    // Noticed a whole block late: the next song still began on the frame.
    let after = scheduled.tick(48_000 * 60 + 256, RATE);
    assert_eq!(
        after,
        SetState {
            playing: Some(Playing {
                song: B,
                from: 0.0,
                since: 48_000 * 60,
                speed: 1.0
            }),
            queued: None
        }
    );
    assert_eq!(after.playing.unwrap().at(48_000 * 60 + 256, RATE), 256.0 / 48_000.0);
}

#[test]
fn queued_close_to_the_end_it_is_scheduled_at_once() {
    let state = playing().apply(&SetAction::QueueSong { song: B, at: 0.25 }, 0, RATE).unwrap();
    assert_eq!(state.queued.unwrap().frame, Some(12_000));
}

#[test]
fn the_hand_over_falls_on_its_sample_inside_a_block() {
    let queued = Queued {
        song: B,
        at: 1.0,
        frame: Some(48_100),
    };
    let rate = SampleRate::constant(RATE);
    assert_eq!(queued.offset_in(&Block::new(48_000, 256, rate)), Some(100));
    assert_eq!(queued.offset_in(&Block::new(47_744, 256, rate)), None);
    assert_eq!(Queued { frame: None, ..queued }.offset_in(&Block::new(48_000, 256, rate)), None);
}

#[test]
fn a_stop_before_the_moment_calls_the_hand_over_off() {
    let scheduled = queued(1.0).tick(30_000, RATE);
    assert_eq!(scheduled.phase(), Phase::Scheduled);
    let stopped = scheduled.apply(&SetAction::StopSong, 30_000, RATE).unwrap();
    assert_eq!(stopped, SetState::default());
    assert_eq!(stopped.tick(48_000 * 2, RATE), SetState::default(), "nothing starts by itself");
}

#[test]
fn a_point_the_song_has_passed_is_refused() {
    assert_eq!(
        playing().apply(&SetAction::QueueSong { song: B, at: 1.0 }, 96_000, RATE),
        Err(SetError::PointPassed { playhead: 2.0, at: 1.0 })
    );
    assert_eq!(
        SetState::default().apply(&SetAction::QueueSong { song: B, at: 1.0 }, 0, RATE),
        Err(SetError::NotPlaying)
    );
    // NaN equals nothing, so the refusal is matched, not compared.
    assert!(matches!(
        playing().apply(&SetAction::QueueSong { song: B, at: f64::NAN }, 0, RATE),
        Err(SetError::NotATime { .. })
    ));
}

#[test]
fn queueing_again_replaces_what_was_queued_until_it_is_scheduled() {
    let again = queued(60.0)
        .apply(&SetAction::QueueSong { song: SongId(3), at: 50.0 }, 0, RATE)
        .unwrap();
    assert_eq!(again.queued.unwrap().song, SongId(3));
    let scheduled = queued(1.0).tick(30_000, RATE);
    assert_eq!(
        scheduled.apply(&SetAction::QueueSong { song: SongId(3), at: 1.0 }, 30_000, RATE),
        Err(SetError::Scheduled { frame: 48_000 })
    );
    assert_eq!(
        scheduled.apply(&SetAction::Unqueue, 30_000, RATE),
        Err(SetError::Scheduled { frame: 48_000 })
    );
}

#[test]
fn unqueueing_calls_off_what_was_queued_and_nothing_queued_is_refused() {
    assert_eq!(queued(60.0).apply(&SetAction::Unqueue, 0, RATE).unwrap(), playing());
    assert_eq!(playing().apply(&SetAction::Unqueue, 0, RATE), Err(SetError::NothingQueued));
}

#[test]
fn a_frame_is_the_nearest_never_before_the_song_began() {
    let song = Playing {
        song: A,
        from: 10.0,
        since: 1_000,
        speed: 1.0,
    };
    assert_eq!(song.frame_of(10.5, RATE), 25_000);
    assert_eq!(song.frame_of(9.0, RATE), 1_000);
    assert_eq!(song.frame_of(10.0 + 1.0 / 96_000.0, RATE), 1_001, "half a frame rounds up");
}

#[test]
fn actions_read_as_json() {
    let action: SetAction = serde_json::from_str(r#"{"action": "queue_song", "song": 2, "at": 184.5}"#).unwrap();
    assert_eq!(action, SetAction::QueueSong { song: B, at: 184.5 });
}

// ── what's held ready ───────────────────────────────────────────────────

/// Songs of these sizes, the first the one the set stands on.
fn needs(bytes: &[u64]) -> Vec<Need> {
    bytes
        .iter()
        .map(|bytes| Need {
            bytes: Some(*bytes),
            ..Need::default()
        })
        .collect()
}

#[test]
fn a_set_that_fits_is_held_whole() {
    assert_eq!(held::held_ready(&needs(&[10, 20, 30, 40]), 100), [true; 4]);
}

#[test]
fn a_set_that_does_not_fit_holds_the_current_song_and_the_next_two() {
    assert_eq!(held::held_ready(&needs(&[10, 20, 30, 41]), 100), [true, true, true, false]);
    // One too big for what's left is passed over, not everything after it.
    assert_eq!(held::held_ready(&needs(&[10, 200, 30, 1]), 100), [true, false, true, false]);
    // The song that plays is held whatever it takes.
    assert_eq!(held::held_ready(&needs(&[500, 1]), 100), [true, false]);
}

#[test]
fn songs_behind_are_let_go_first_and_those_asked_for_come_first() {
    let mut songs = needs(&[40, 30, 30, 40]);
    songs[2].behind = true;
    songs[3].behind = true;
    assert_eq!(held::held_ready(&songs, 100), [true, true, false, false]);
    songs[3].asked = Some(true);
    assert_eq!(
        held::held_ready(&songs, 100),
        [true, false, false, true],
        "asked for: before the next in line"
    );
    songs[3].asked = Some(false);
    assert_eq!(
        held::held_ready(&songs, 100),
        [true, true, true, false],
        "without the one let go, the rest fit"
    );
}

#[test]
fn a_set_is_not_held_whole_before_each_songs_need_is_known() {
    let mut songs = needs(&[1, 1, 1, 1, 1]);
    songs[4].bytes = None;
    assert_eq!(held::held_ready(&songs, 100), [true, true, true, false, false]);
    songs[1].bytes = None;
    assert_eq!(held::held_ready(&songs, 100), [true, false, true, false, false]);
}

#[test]
fn asking_for_a_song_past_the_budget_is_refused_with_what_it_needs() {
    let songs = needs(&[60, 30, 41]);
    assert_eq!(held::may_prepare(&songs, 1, 100), Ok(()));
    assert_eq!(
        held::may_prepare(&songs, 2, 100),
        Err(SetError::OverBudget { needs: 101, has: 100 })
    );
    assert_eq!(held::may_prepare(&songs, 0, 10), Ok(()), "the song it stands on is held anyway");
}

#[test]
fn what_is_held_ready_changes_nothing_that_plays() {
    for action in [
        SetAction::PrepareSong { song: SongId(2) },
        SetAction::ReleaseSong { song: SongId(2) },
        SetAction::SetMemoryBudget { bytes: Some(1) },
    ] {
        assert_eq!(playing().apply(&action, 0, 48_000), Ok(playing()));
    }
}

/// Played faster, its end comes sooner: on the nearest frame.
#[test]
fn a_song_played_at_another_speed_ends_that_much_sooner() {
    let song = Playing {
        song: A,
        from: 10.0,
        since: 1_000,
        speed: 1.25,
    };
    assert_eq!(song.frame_of(20.0, RATE), 1_000 + 8 * u64::from(RATE));
    assert_eq!(song.at(1_000 + 4 * u64::from(RATE), RATE), 15.0);
}
