//! A phone's sound, taken by a call or another app and given back: the
//! system closes the card without a word from the card, and opens nothing
//! again by itself.

use std::time::{Duration, Instant};

use audio_session::News;

/// Taken for longer, the song doesn't go on by itself.
const GOES_ON_WITHIN: Duration = Duration::from_secs(5);
/// A card that asks for nothing this long was closed.
const STILL_FOR: Duration = Duration::from_secs(2);

/// What the card is to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Card {
    Leave,
    Rest,
    Open,
}

/// What plays, as the sound's taking sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Song {
    pub playing: bool,
    /// Another computer plays it, and goes on whatever happens to the sound here.
    pub elsewhere: bool,
}

#[derive(Debug, Clone, Copy)]
struct Taken {
    since: Instant,
    /// For so long that the song doesn't go on by itself.
    long: bool,
    /// It plays on all the same, elsewhere: that's no press of Play here.
    plays_on: bool,
}

/// Who has the sound, looked at about once a second.
#[derive(Debug, Default)]
pub struct Sound {
    /// Another has it.
    taken: Option<Taken>,
    /// The card's blocks, since when it's at them, and whether it was
    /// opened again there already.
    still: Option<(u64, Instant, bool)>,
}

impl Sound {
    /// Whether another has it.
    pub fn is_taken(&self) -> bool {
        self.taken.is_some()
    }

    /// Whether it's time to ask for it back, nobody having said it's free
    /// (iOS doesn't promise to): every few seconds.
    pub fn asks(&self, now: Instant) -> bool {
        self.taken
            .is_some_and(|taken| taken.long && (now - taken.since).as_secs().is_multiple_of(5))
    }

    /// Remote playback has no local Play press to reclaim a route after
    /// a missed end notification. Activation may still be denied during a call.
    pub fn retry_remote(&self, now: Instant) -> bool {
        self.taken.is_some_and(|taken| now - taken.since >= STILL_FOR)
    }

    /// It was given.
    pub fn given(&mut self) {
        (self.taken, self.still) = (None, None);
    }

    /// What `news` asks for at `now`, `song` as it is and the card at
    /// `frames`: whether what plays is stopped, and the card's part. The song
    /// goes on after a moment (a call declined); after longer it waits for
    /// Play, which takes the sound back. One that plays elsewhere isn't this
    /// phone's to stop: it's heard again, where it is by then.
    pub fn look(&mut self, news: Option<News>, song: Song, frames: u64, now: Instant) -> (bool, Card) {
        let (stop, card) = match (news, &mut self.taken) {
            (Some(News::Taken), None) => {
                self.still = None;
                self.taken = Some(Taken {
                    since: now,
                    long: false,
                    plays_on: false,
                });
                (false, Card::Rest)
            }
            (Some(News::GivenBack { resume }), taken) => {
                let taken = taken.take();
                self.still = None;
                let stopped = taken.is_some_and(|taken| taken.long);
                let long = taken.is_some_and(|taken| now - taken.since > GOES_ON_WITHIN);
                (!stopped && (long || !resume), Card::Open)
            }
            (_, Some(taken)) if taken.long => {
                if song.playing && !taken.plays_on {
                    self.given();
                    return (false, Card::Open);
                }
                taken.plays_on &= song.playing;
                (false, Card::Leave)
            }
            (_, Some(taken)) => {
                taken.long = now - taken.since > GOES_ON_WITHIN;
                taken.plays_on = song.elsewhere && song.playing;
                (taken.long, Card::Leave)
            }
            (None, None) => {
                let (stop, card) = self.moving(frames, now);
                (stop && !song.elsewhere, card)
            }
        };
        (stop && !song.elsewhere, card)
    }

    /// The card opened again when it stopped asking for blocks and nobody
    /// said why (the phone's sound restarted).
    fn moving(&mut self, frames: u64, now: Instant) -> (bool, Card) {
        match self.still {
            Some((at, since, tried)) if at == frames => {
                if now - since < STILL_FOR {
                    return (false, Card::Leave);
                }
                self.still = Some((frames, now, true));
                (tried, Card::Open)
            }
            _ => {
                self.still = Some((frames, now, false));
                (false, Card::Leave)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BACK: Option<News> = Some(News::GivenBack { resume: true });
    const PLAYS: Song = Song {
        playing: true,
        elsewhere: false,
    };
    const STANDS: Song = Song { playing: false, ..PLAYS };

    #[test]
    fn a_call_declined_goes_on_and_one_answered_waits_for_play() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut sound = Sound::default();
        assert_eq!(sound.look(None, PLAYS, 10, at(0)), (false, Card::Leave));
        assert_eq!(sound.look(Some(News::Taken), PLAYS, 20, at(1)), (false, Card::Rest));
        assert_eq!(sound.look(None, PLAYS, 20, at(3)), (false, Card::Leave));
        assert_eq!(sound.look(BACK, PLAYS, 20, at(4)), (false, Card::Open));
        assert!(!sound.is_taken());

        assert_eq!(sound.look(Some(News::Taken), PLAYS, 30, at(10)), (false, Card::Rest));
        assert_eq!(sound.look(None, PLAYS, 30, at(16)), (true, Card::Leave), "too long: stopped");
        assert_eq!(sound.look(None, STANDS, 30, at(17)), (false, Card::Leave));
        assert_eq!(sound.look(BACK, STANDS, 30, at(90)), (false, Card::Open), "heard again, stopped");

        // Never given back in words: Play takes it back.
        sound.look(Some(News::Taken), PLAYS, 40, at(100));
        assert!(!sound.asks(at(105)));
        assert_eq!(sound.look(None, PLAYS, 40, at(106)), (true, Card::Leave));
        assert!(sound.asks(at(110)) && !sound.asks(at(111)));
        assert_eq!(sound.look(None, PLAYS, 40, at(120)), (false, Card::Open));
        assert!(!sound.is_taken());
    }

    #[test]
    fn a_song_that_plays_elsewhere_plays_on_through_a_call_and_is_heard_again() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let there = |playing| Song { playing, elsewhere: true };
        let mut sound = Sound::default();
        assert_eq!(sound.look(Some(News::Taken), there(true), 10, at(0)), (false, Card::Rest));
        for second in 1..90 {
            assert_eq!(sound.look(None, there(true), 10, at(second)), (false, Card::Leave), "{second} s");
        }
        assert_eq!(sound.look(BACK, there(true), 10, at(90)), (false, Card::Open));

        // Never given back in words: Play here takes it back, once it's been stopped.
        sound.look(Some(News::Taken), there(true), 20, at(100));
        assert_eq!(sound.look(None, there(true), 20, at(106)), (false, Card::Leave));
        assert_eq!(sound.look(None, there(false), 20, at(107)), (false, Card::Leave));
        assert_eq!(sound.look(None, there(true), 20, at(108)), (false, Card::Open));
        assert!(!sound.is_taken());
    }

    #[test]
    fn remote_route_change_and_resume_without_a_notification() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let remote = Song { elsewhere: true, ..PLAYS };
        let mut sound = Sound::default();
        sound.look(Some(News::Taken), remote, 10, start);
        assert!(!sound.retry_remote(at(1)));
        assert!(sound.retry_remote(at(2)));
        assert!(sound.retry_remote(at(90)));
        sound.given();
        assert!(!sound.retry_remote(at(91)));
        sound.look(None, remote, 20, at(92));
        for second in [94, 96] {
            assert_eq!(sound.look(None, remote, 20, at(second)), (false, Card::Open));
        }
        assert_eq!(sound.look(None, remote, 30, at(97)), (false, Card::Leave));
    }

    #[test]
    fn a_card_gone_quiet_is_opened_again() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut sound = Sound::default();
        for second in 0..5 {
            assert_eq!(sound.look(None, PLAYS, second * 100, at(second)).1, Card::Leave);
        }
        assert_eq!(sound.look(None, PLAYS, 400, at(5)), (false, Card::Leave));
        assert_eq!(sound.look(None, PLAYS, 400, at(6)), (false, Card::Open));
        assert_eq!(sound.look(None, PLAYS, 500, at(7)), (false, Card::Leave));
        assert_eq!(sound.look(None, PLAYS, 500, at(9)), (false, Card::Open));
        assert_eq!(
            sound.look(None, PLAYS, 500, at(11)),
            (true, Card::Open),
            "it didn't help: the song waits"
        );
    }
}
