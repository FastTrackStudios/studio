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

/// What it looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Looks {
    /// Somebody is at the song, or it's doing something: playing, recording,
    /// making a file, or not written yet.
    pub busy: bool,
    /// It was changed since it was saved.
    pub changed: bool,
}

/// The first moment nobody was there.
#[derive(Debug, Default)]
pub(crate) struct Rests(Option<Instant>);

impl Rests {
    /// Whether it ends, as things are at `now`; `faster` for a try of it.
    pub(crate) fn is_over(&mut self, looks: Looks, now: Instant, faster: u32) -> bool {
        if looks.busy {
            self.0 = None;
            return false;
        }
        let waits = if looks.changed { CHANGED } else { UNCHANGED } / faster.max(1);
        now.saturating_duration_since(*self.0.get_or_insert(now)) >= waits
    }
}

impl Looks {
    /// `somebody` else is at the song.
    pub(crate) fn at(engine: &Engine, somebody: bool) -> Looks {
        use {jobs::Jobs as _, transport::Transport as _};
        let writes = || !engine.safe_to_close() || !matches!(engine.unwritten(), std::task::Poll::Ready(None));
        let busy = somebody
            || engine.transport.sent().playing
            || crate::studio::Recording::recording(engine)
            || !engine.jobs.list().is_empty()
            || writes();
        Looks {
            busy,
            // Not known for a moment while it's being changed.
            changed: engine.song_stands().is_none_or(|(saved, _)| saved == Some(false)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALONE: Looks = Looks {
        busy: false,
        changed: false,
    };
    const CHANGED_ALONE: Looks = Looks {
        busy: false,
        changed: true,
    };
    const MINUTE: Duration = Duration::from_secs(60);

    #[test]
    fn it_ends_ten_minutes_after_everybody_has_gone_and_half_an_hour_when_it_was_changed() {
        let begins = Instant::now();
        let after = |looks: Looks, minutes: u32| {
            let mut rests = Rests::default();
            assert!(!rests.is_over(looks, begins, 1));
            rests.is_over(looks, begins + MINUTE * minutes, 1)
        };
        assert!(!after(ALONE, 9) && after(ALONE, 10));
        assert!(!after(CHANGED_ALONE, 29) && after(CHANGED_ALONE, 30));
    }

    #[test]
    fn whoever_comes_back_has_the_whole_time_again() {
        let begins = Instant::now();
        let mut rests = Rests::default();
        assert!(!rests.is_over(ALONE, begins, 1));
        let busy = Looks { busy: true, ..ALONE };
        assert!(!rests.is_over(busy, begins + MINUTE * 9, 1));
        assert!(!rests.is_over(busy, begins + MINUTE * 200, 1), "never while something goes on");
        assert!(!rests.is_over(ALONE, begins + MINUTE * 201, 1));
        assert!(!rests.is_over(ALONE, begins + MINUTE * 210, 1));
        assert!(rests.is_over(ALONE, begins + MINUTE * 211, 1));
    }

    #[test]
    fn an_engine_with_nobody_at_it_rests_until_it_plays_and_says_whether_it_was_changed() {
        let folder = tempfile::tempdir().unwrap();
        let engine = crate::tests::common::engine();
        engine.new_session(&folder.path().join("A song")).expect("a song");
        assert_eq!(Looks::at(&engine, false), ALONE);
        assert!(Looks::at(&engine, true).busy, "somebody is there");
        let track = track::Track::new(track::TrackId(1), "Bass");
        let by = session::Author::LOCAL;
        let action = track::TrackAction::AddTrack { track }.into();
        engine.run(actions::Request { by, action }).expect("it's added");
        let until = Instant::now() + Duration::from_secs(20);
        while Looks::at(&engine, false) != CHANGED_ALONE {
            assert!(Instant::now() < until, "{:?}", Looks::at(&engine, false));
            std::thread::yield_now();
        }
        use transport::Transport as _;
        engine.transport.execute(transport::TransportAction::Play).expect("it plays");
        assert!(Looks::at(&engine, false).busy);
        engine.finish();
    }
}
