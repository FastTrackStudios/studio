//! Moves within the song (#1013), to the frame: the performer over the
//! transport's own rule, a block at a time.

use setlist::{MoveTo, PerformAction as Act, StopWhen, When};

use super::*;

pub(super) const SECOND: u64 = RATE as u64;
/// A bar of 4/4 at 120.
const BAR: i64 = 2 * RATE as i64;
const BLOCK: u64 = 480;

/// Intro 4 s, verse 8 s, chorus 8 s, outro 4 s: 24 s, 12 bars.
const SECTIONS: [(u64, &str, u32, u32); 4] = [(1, "Intro", 0, 4), (2, "Verse", 4, 12), (3, "Chorus", 12, 20), (4, "Outro", 20, 24)];

pub(super) struct Band {
    pub(super) performer: Performer<FakeEngine>,
    pub(super) engine: FakeEngine,
    /// Each frame's place in the song, while it played.
    pub(super) played: Vec<i64>,
}

/// The set's first song in four sections, `start` its `=START` marker.
fn sectioned(start: Option<f64>) -> ProjectState {
    let regions: Vec<_> = SECTIONS
        .iter()
        .map(|(id, name, start, end)| serde_json::json!({"id": id, "start": f64::from(*start), "end": f64::from(*end), "name": name}))
        .collect();
    let markers: Vec<_> = start
        .iter()
        .map(|at| serde_json::json!({"id": 9, "at": at, "name": render::START_MARKER}))
        .collect();
    let mut project = serde_json::to_value(session(24.0, None)).unwrap();
    project["marks"] = serde_json::json!({"markers": markers, "regions": regions});
    serde_json::from_value(project).unwrap()
}

impl Band {
    pub(super) fn new() -> Band {
        Band::starting(None)
    }

    pub(super) fn starting(start: Option<f64>) -> Band {
        let (performer, engine) = sunday();
        {
            let mut room = engine.room();
            room.sessions.insert("/One".into(), sectioned(start));
            room.rolling = Some((TransportState::new(time::SampleRate::new(RATE).unwrap(), 120.0), 0));
        }
        open(&performer);
        Band {
            performer,
            engine,
            played: Vec::new(),
        }
    }

    /// Playing, `seconds` into the song.
    pub(super) fn playing_at(seconds: f64) -> Band {
        let mut band = Band::new();
        band.perform(Act::PlaySetlist);
        band.engine.room().transport(TransportAction::SeekNow { seconds }).unwrap();
        band.roll(0.02);
        band.played.clear();
        band
    }

    #[track_caller]
    pub(super) fn perform(&self, action: Act) {
        self.performer.perform(action).unwrap();
    }

    pub(super) fn refused(&self, action: Act) -> PerformError {
        self.performer.perform(action).unwrap_err()
    }

    pub(super) fn roll(&mut self, seconds: f64) {
        for _ in 0..((seconds * f64::from(RATE)) as u64).div_ceil(BLOCK) {
            let clock = {
                let mut room = self.engine.room();
                let (state, clock) = room.rolling.unwrap();
                let end = clock + BLOCK;
                let state = state.on_block(clock, end);
                self.played
                    .extend((clock..end).filter(|at| state.plays_at(*at)).map(|at| state.position_at(at).0));
                room.rolling = Some((state, end));
                end
            };
            self.performer.advance_to(clock).unwrap();
        }
    }

    /// Where it went somewhere other than the next frame: from, to (what a
    /// fade of the two places hides is no part of it).
    fn jumps(&self) -> Vec<(f64, f64)> {
        let early = transport::DECLICK_FRAMES as i64;
        self.played
            .windows(2)
            .filter(|at| at[1] != at[0] + 1)
            .map(|at| {
                let (from, to) = (at[0] + 1, at[1]);
                let fades = if from % BAR == 0 && to % BAR == 0 { 0 } else { early };
                ((from + fades) as f64 / f64::from(RATE), (to + fades) as f64 / f64::from(RATE))
            })
            .collect()
    }

    fn queued(&self) -> Option<setlist::QueuedMove> {
        self.performer.performance().unwrap().queued
    }

    fn vamping(&self) -> Option<u64> {
        self.performer.performance().unwrap().vamping
    }
}

#[test]
fn a_section_vamped_goes_round_on_the_frame_until_released_and_leaves_at_its_end() {
    let mut band = Band::playing_at(5.0);
    band.perform(Act::VampSection);
    assert_eq!(band.vamping(), Some(2));
    band.roll(17.0);
    assert_eq!(band.jumps(), [(12.0, 4.0), (12.0, 4.0)]);
    band.perform(Act::ReleaseVamp);
    assert_eq!(band.vamping(), None);
    band.roll(8.0);
    assert_eq!(band.jumps().len(), 2, "on into the chorus");
    assert!(*band.played.last().unwrap() > 13 * i64::from(RATE));
    assert_eq!(band.refused(Act::ReleaseVamp), PerformError::NotVamping);
}

#[test]
fn a_jump_lands_on_the_bar_line_or_the_sections_end_and_plays_on_from_there() {
    for (when, from) in [(When::EndOfBar, 6.0), (When::EndOfSection, 12.0)] {
        let mut band = Band::playing_at(5.0);
        band.perform(Act::JumpToSection { section: 4, when });
        let queued = band.queued().unwrap();
        assert_eq!((queued.lands_at, queued.late), (from, false));
        assert!(matches!(queued.to, MoveTo::Section { section: 4, start, .. } if start == 20.0));
        band.roll(from - 5.0 + 1.0);
        assert_eq!(band.jumps(), [(from, 20.0)], "{when:?}");
        assert_eq!(band.queued(), None);
    }
}

#[test]
fn a_jump_now_is_there_at_once_playing_or_stopped() {
    let mut band = Band::playing_at(5.0);
    band.perform(Act::NextSection { when: When::Now });
    band.roll(0.1);
    let last = *band.played.last().unwrap();
    assert!((12 * i64::from(RATE)..13 * i64::from(RATE)).contains(&last), "{last}");
    let band = Band::new();
    band.perform(Act::JumpToSection {
        section: 3,
        when: When::EndOfSection,
    });
    assert_eq!((band.engine.room().at, band.queued()), ((12.0, false), None));
}

#[test]
fn asked_too_late_it_lands_one_bar_later_and_says_so() {
    let mut band = Band::playing_at(5.97);
    band.perform(Act::PreviousSection { when: When::EndOfBar });
    let queued = band.queued().unwrap();
    assert_eq!((queued.lands_at, queued.late), (8.0, true));
    band.roll(3.0);
    assert_eq!(band.jumps(), [(8.0, 0.0)]);
}

#[test]
fn a_section_repeated_is_played_once_more_and_no_more() {
    let mut band = Band::playing_at(11.0);
    band.perform(Act::RepeatSection);
    band.roll(12.0);
    assert_eq!(band.jumps(), [(12.0, 4.0)]);
}

#[test]
fn a_section_skipped_is_left_out_and_the_last_one_ends_the_song() {
    let mut band = Band::playing_at(11.0);
    band.perform(Act::SkipSection);
    band.roll(2.0);
    assert_eq!(band.jumps(), [(12.0, 20.0)]);
    assert_eq!(band.refused(Act::SkipSection), PerformError::NoSuchSection { section: None });
    // The last left out of a set that rolls on: the next song, on that frame.
    let mut band = Band::playing_at(19.0);
    band.perform(Act::SetLive { on: true });
    band.perform(Act::SkipSection);
    assert_eq!(band.performer.rolls_on_at(), Some(20.0));
    band.roll(1.5);
    assert_eq!((current(&band.performer), band.queued()), (3, None));
}

#[test]
fn a_vamp_is_left_by_a_jump_at_its_end() {
    let mut band = Band::playing_at(5.0);
    band.perform(Act::VampSection);
    band.roll(8.0);
    band.perform(Act::JumpToSection {
        section: 1,
        when: When::EndOfSection,
    });
    band.roll(10.0);
    assert_eq!(band.jumps(), [(12.0, 4.0), (12.0, 0.0)]);
    assert_eq!(band.vamping(), None);
    assert!(!band.engine.room().rolling.unwrap().0.looping);
}

#[test]
fn a_song_vamped_or_with_a_move_to_come_does_not_hand_over() {
    let mut band = Band::playing_at(21.0);
    band.perform(Act::SetLive { on: true });
    band.perform(Act::VampSection);
    band.roll(8.0);
    assert_eq!((current(&band.performer), band.jumps().len()), (2, 2));
    band.perform(Act::ReleaseVamp);
    band.roll(4.0);
    assert_eq!(current(&band.performer), 3);
    let mut band = Band::playing_at(21.0);
    band.perform(Act::SetLive { on: true });
    band.perform(Act::JumpToSection {
        section: 1,
        when: When::EndOfSection,
    });
    assert_eq!(band.performer.rolls_on_at(), None);
    band.roll(4.0);
    assert_eq!((current(&band.performer), band.jumps()), (2, vec![(24.0, 0.0)]));
}

#[test]
fn a_set_stops_on_the_frame_and_is_faded_up_to_it() {
    for (when, at) in [
        (StopWhen::EndOfBar, 12.0),
        (StopWhen::EndOfSection, 12.0),
        (StopWhen::EndOfSong, 24.0),
    ] {
        let mut band = Band::playing_at(10.5);
        band.perform(Act::StopSetAt { when, fade_ms: 1_000 });
        band.roll(at - 10.5 + 1.0);
        assert_eq!(*band.played.last().unwrap(), (at * f64::from(RATE)) as i64 - 1, "{when:?}");
        assert_eq!(band.engine.room().fade, Some(SECOND));
        assert_eq!((band.queued(), band.performer.state().playing), (None, None));
    }
    // Now: after its fade, wherever that is.
    let mut band = Band::playing_at(5.0);
    let from = band.engine.playhead().unwrap().seconds;
    band.perform(Act::StopSetAt {
        when: StopWhen::Now,
        fade_ms: 500,
    });
    band.roll(2.0);
    assert!((*band.played.last().unwrap() as f64 / f64::from(RATE) - from - 0.5).abs() < 0.001);
}

#[test]
fn bars_are_counted_in_before_a_move_and_before_a_start() {
    let mut band = Band::playing_at(5.0);
    band.perform(Act::NextSection { when: When::EndOfSection });
    band.perform(Act::CountIn { bars: 2 });
    assert_eq!(
        (band.engine.room().counted, band.queued().unwrap().count_in),
        (Some((8.0, 12.0)), 2)
    );
    band.roll(8.0);
    assert_eq!(band.engine.room().counted, None, "not again");
    // Stopped, from as many bars before here.
    let mut band = Band::new();
    band.perform(Act::JumpToSection {
        section: 3,
        when: When::Now,
    });
    band.perform(Act::CountIn { bars: 1 });
    assert_eq!(band.engine.room().counted, Some((10.0, 12.0)));
    assert_eq!(band.engine.room().at, (10.0, true));
    band.roll(3.0);
    assert_eq!((band.engine.room().counted, band.jumps()), (None, vec![]));
    // Nothing before the song's beginning.
    assert_eq!(Band::new().refused(Act::CountIn { bars: 1 }), PerformError::NoBarToCount);
    let band = Band::starting(Some(4.0));
    band.perform(Act::CountIn { bars: 1 });
    assert_eq!(band.engine.room().counted, Some((2.0, 4.0)), "the song begins at its marker");
}

#[test]
fn a_queued_move_called_off_or_moved_past_never_comes() {
    let mut band = Band::playing_at(5.5);
    band.perform(Act::NextSection { when: When::EndOfBar });
    band.roll(0.2);
    band.perform(Act::CancelQueued);
    band.roll(2.0);
    assert_eq!((band.jumps(), band.queued()), (vec![], None));
    band.perform(Act::PreviousSection { when: When::EndOfSection });
    band.engine.room().transport(TransportAction::SeekNow { seconds: 21.0 }).unwrap();
    band.roll(0.1);
    assert_eq!(band.queued(), None);
    // The transport stopped by hand: nor then.
    band.perform(Act::PreviousSection { when: When::EndOfSection });
    band.engine.room().transport(TransportAction::Stop).unwrap();
    band.roll(0.1);
    assert_eq!(band.queued(), None);
}

#[test]
fn what_cannot_be_done_says_why() {
    let stopped = Band::new();
    assert_eq!(stopped.refused(Act::RepeatSection), PerformError::NotPlaying);
    assert_eq!(stopped.refused(Act::SkipSection), PerformError::NotPlaying);
    assert_eq!(
        stopped.refused(Act::StopSetAt {
            when: StopWhen::EndOfBar,
            fade_ms: 0
        }),
        PerformError::NotPlaying
    );
    assert_eq!(stopped.refused(Act::CancelQueued), PerformError::NothingQueued);
    assert_eq!(stopped.refused(Act::CountIn { bars: 0 }), PerformError::CountOutOfRange { bars: 0 });
    let when = When::EndOfBar;
    assert_eq!(
        stopped.refused(Act::JumpToSection { section: 77, when }),
        PerformError::NoSuchSection { section: Some(77) }
    );
    assert_eq!(
        stopped.refused(Act::PreviousSection { when }),
        PerformError::NoSuchSection { section: None }
    );
    let playing = Band::playing_at(21.0);
    assert_eq!(
        playing.refused(Act::NextSection { when }),
        PerformError::NoSuchSection { section: None }
    );
    assert_eq!(playing.refused(Act::CountIn { bars: 1 }), PerformError::NothingQueued);
    assert_eq!(
        playing.refused(Act::StopSetAt {
            when: StopWhen::Now,
            fade_ms: 30_001
        }),
        PerformError::FadeTooLong { fade_ms: 30_001 }
    );
}

/// Whatever is asked, whenever: every jump is from a bar line to one.
#[test]
fn any_moves_at_any_time_land_on_bar_lines() {
    for seed in 1..=24_u64 {
        let mut dice = seed;
        let mut roll = |sides: u64| {
            dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) % sides
        };
        let mut band = Band::playing_at(0.1);
        for _ in 0..12 {
            let when = [When::EndOfBar, When::EndOfSection][roll(2) as usize];
            let action = match roll(8) {
                0 => Act::VampSection,
                1 => Act::ReleaseVamp,
                2 => Act::NextSection { when },
                3 => Act::PreviousSection { when },
                4 => Act::RepeatSection,
                5 => Act::SkipSection,
                6 => Act::CancelQueued,
                _ => Act::JumpToSection {
                    section: 1 + roll(4),
                    when,
                },
            };
            // Refused is fine: there's no such section, or nothing to call off.
            let _ = band.performer.perform(action);
            band.roll(roll(2_500) as f64 / 1_000.0);
        }
        for (from, to) in band.jumps() {
            assert!(from % 2.0 == 0.0 && to % 2.0 == 0.0, "seed {seed}: from {from} to {to}");
        }
    }
}
