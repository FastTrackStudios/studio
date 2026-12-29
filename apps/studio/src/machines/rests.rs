//! When a Session without a window, started for somebody at another device,
//! ends by itself: once nobody has been at its song for a while. Nothing is
//! lost by that: it ends as one whose window is closed does.

use std::time::{Duration, Instant};

use studio_engine::Engine;

/// How long it waits for somebody to come back: to a song that is as its
/// file says, and to one that was changed since. A mix is left for a
/// telephone call, not for good.
const UNCHANGED: Duration = Duration::from_secs(10 * 60);
const CHANGED: Duration = Duration::from_secs(30 * 60);

/// How long a line may be gone and its person still be counted as there: a
/// song plays on for them meanwhile, and stops then.
pub(super) const GONE: Duration = Duration::from_secs(60);

/// What it looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Looks {
    /// Somebody is at the song.
    pub somebody: bool,
    pub plays: bool,
    /// It records, or is making a file.
    pub works: bool,
    /// Something isn't on the disk yet.
    pub writes: bool,
    /// It was changed since it was saved.
    pub changed: bool,
}

/// The first moment nobody was there.
#[derive(Debug, Default)]
pub(crate) struct Rests(Option<Instant>);

/// What it does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    GoesOn,
    /// It plays for nobody.
    Stops,
    Ends,
}

impl Rests {
    /// As things are at `now`; `faster` for a try of it.
    pub(crate) fn next(&mut self, looks: Looks, now: Instant, faster: u32) -> Next {
        if looks.somebody || looks.works || looks.writes {
            self.0 = None;
            return Next::GoesOn;
        }
        let gone = now.saturating_duration_since(*self.0.get_or_insert(now)) * faster.max(1);
        let rests = if looks.changed { CHANGED } else { UNCHANGED };
        match looks.plays {
            true if gone >= GONE => Next::Stops,
            false if gone >= rests => Next::Ends,
            _ => Next::GoesOn,
        }
    }
}

impl Looks {
    /// Whether ending it now would break something off.
    pub(crate) fn is_busy(self) -> bool {
        self.works || (self.plays && self.somebody)
    }

    /// `somebody` else is at the song.
    pub(crate) fn at(engine: &Engine, somebody: bool) -> Looks {
        use {jobs::Jobs as _, transport::Transport as _};
        Looks {
            somebody,
            plays: engine.transport.sent().playing,
            works: crate::studio::Recording::recording(engine) || !engine.jobs.list().is_empty(),
            writes: !engine.safe_to_close() || !matches!(engine.unwritten(), std::task::Poll::Ready(None)),
            // Not known for a moment while it's being changed.
            changed: engine.song_stands().is_none_or(|(saved, _)| saved == Some(false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALONE: Looks = Looks {
        somebody: false,
        plays: false,
        works: false,
        writes: false,
        changed: false,
    };
    const CHANGED_ALONE: Looks = Looks { changed: true, ..ALONE };
    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn it_ends_ten_minutes_after_everybody_has_gone_and_half_an_hour_when_it_was_changed() {
        let begins = Instant::now();
        let after = |looks: Looks, minutes: u32| {
            let mut rests = Rests::default();
            assert_eq!(rests.next(looks, begins, 1), Next::GoesOn);
            rests.next(looks, begins + MINUTE * minutes, 1)
        };
        assert_eq!((after(ALONE, 9), after(ALONE, 10)), (Next::GoesOn, Next::Ends));
        assert_eq!((after(CHANGED_ALONE, 29), after(CHANGED_ALONE, 30)), (Next::GoesOn, Next::Ends));
    }

    #[test]
    fn whoever_comes_back_has_the_whole_time_again_and_work_is_never_broken_off() {
        let begins = Instant::now();
        let somebody = Looks { somebody: true, ..ALONE };
        let works = Looks { works: true, ..ALONE };
        let writes = Looks { writes: true, ..ALONE };
        assert!(works.is_busy() && !somebody.is_busy() && !writes.is_busy());
        for looks in [somebody, works, writes] {
            let mut rests = Rests::default();
            let mut at = |looks: Looks, minute: u32| rests.next(looks, begins + MINUTE * minute, 1);
            assert_eq!(at(ALONE, 0), Next::GoesOn);
            assert_eq!(at(looks, 9), Next::GoesOn);
            assert_eq!(at(looks, 200), Next::GoesOn, "never while something goes on");
            assert_eq!(at(ALONE, 201), Next::GoesOn);
            assert_eq!(at(ALONE, 210), Next::GoesOn);
            assert_eq!(at(ALONE, 211), Next::Ends);
        }
    }

    #[test]
    fn a_song_that_plays_for_nobody_is_stopped_after_a_minute_and_then_rests() {
        let begins = Instant::now();
        let after = |seconds| begins + Duration::from_secs(seconds);
        let plays = Looks { plays: true, ..ALONE };
        let mut rests = Rests::default();
        assert_eq!(rests.next(plays, after(0), 1), Next::GoesOn);
        assert_eq!(rests.next(plays, after(59), 1), Next::GoesOn, "a line that's back in a moment");
        assert_eq!(rests.next(plays, after(60), 1), Next::Stops);
        assert_eq!(rests.next(ALONE, after(61), 1), Next::GoesOn);
        assert_eq!(rests.next(ALONE, after(600), 1), Next::Ends);
        let heard = Looks { somebody: true, ..plays };
        assert!(heard.is_busy() && !plays.is_busy(), "for somebody, not for nobody");
        assert_eq!(rests.next(heard, after(9_000), 1), Next::GoesOn);
    }

    #[test]
    fn an_engine_with_nobody_at_it_rests_until_it_plays_and_says_whether_it_was_changed() {
        let folder = tempfile::tempdir().unwrap();
        let engine = crate::tests::common::engine();
        engine.new_session(&folder.path().join("A song")).expect("a song");
        engine.save().expect("start with a saved song");
        let settles = |expected| {
            let until = Instant::now() + Duration::from_secs(20);
            loop {
                let now = Looks::at(&engine, false);
                if now == expected {
                    break;
                }
                assert!(Instant::now() < until, "{now:?}");
                std::thread::yield_now();
            }
        };
        settles(ALONE);
        assert!(Looks::at(&engine, true).somebody);
        let track = track::Track::new(track::TrackId(1), "Bass");
        let by = session::Author::LOCAL;
        let action = track::TrackAction::AddTrack { track }.into();
        engine.run(actions::Request { by, action }).expect("it's added");
        settles(CHANGED_ALONE);
        use transport::Transport as _;
        engine.transport.execute(transport::TransportAction::Play).expect("it plays");
        assert!(Looks::at(&engine, false).plays);
        engine.finish();
    }
}
