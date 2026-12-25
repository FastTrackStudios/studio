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

/// Who has the sound, looked at about once a second.
#[derive(Debug, Default)]
pub struct Sound {
    /// Since when another has it, and whether what played was stopped.
    taken: Option<(Instant, bool)>,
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
            .is_some_and(|(at, stopped)| stopped && (now - at).as_secs().is_multiple_of(5))
    }

    /// It was given.
    pub fn given(&mut self) {
        (self.taken, self.still) = (None, None);
    }

    /// What `news` asks for at `now`, the transport `playing` or not and the
    /// card at `frames`: whether what plays is stopped, and the card's part.
    /// The song goes on after a moment (a call declined); after longer it
    /// waits for Play, which takes the sound back.
    pub fn look(&mut self, news: Option<News>, playing: bool, frames: u64, now: Instant) -> (bool, Card) {
        match (news, &mut self.taken) {
            (Some(News::Taken), None) => {
                (self.taken, self.still) = (Some((now, false)), None);
                (false, Card::Rest)
            }
            (Some(News::GivenBack { resume }), taken) => {
                let since = taken.take();
                self.still = None;
                let stopped = since.is_some_and(|(_, stopped)| stopped);
                let long = since.is_some_and(|(at, _)| now - at > GOES_ON_WITHIN);
                (!stopped && (long || !resume), Card::Open)
            }
            (_, Some((_, true))) if playing => {
                self.given();
                (false, Card::Open)
            }
            (_, Some((at, stopped))) => {
                let stop = !*stopped && now - *at > GOES_ON_WITHIN;
                *stopped |= stop;
                (stop, Card::Leave)
            }
            (None, None) => self.moving(frames, now),
        }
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

    #[test]
    fn a_call_declined_goes_on_and_one_answered_waits_for_play() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut sound = Sound::default();
        assert_eq!(sound.look(None, true, 10, at(0)), (false, Card::Leave));
        assert_eq!(sound.look(Some(News::Taken), true, 20, at(1)), (false, Card::Rest));
        assert_eq!(sound.look(None, true, 20, at(3)), (false, Card::Leave));
        assert_eq!(sound.look(BACK, true, 20, at(4)), (false, Card::Open));
        assert!(!sound.is_taken());

        assert_eq!(sound.look(Some(News::Taken), true, 30, at(10)), (false, Card::Rest));
        assert_eq!(sound.look(None, true, 30, at(16)), (true, Card::Leave), "too long: stopped");
        assert_eq!(sound.look(None, false, 30, at(17)), (false, Card::Leave));
        assert_eq!(sound.look(BACK, false, 30, at(90)), (false, Card::Open), "heard again, stopped");

        // Never given back in words: Play takes it back.
        sound.look(Some(News::Taken), true, 40, at(100));
        assert!(!sound.asks(at(105)));
        assert_eq!(sound.look(None, true, 40, at(106)), (true, Card::Leave));
        assert!(sound.asks(at(110)) && !sound.asks(at(111)));
        assert_eq!(sound.look(None, true, 40, at(120)), (false, Card::Open));
        assert!(!sound.is_taken());
    }

    #[test]
    fn a_card_gone_quiet_is_opened_again() {
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let mut sound = Sound::default();
        for second in 0..5 {
            assert_eq!(sound.look(None, true, second * 100, at(second)).1, Card::Leave);
        }
        assert_eq!(sound.look(None, true, 400, at(5)), (false, Card::Leave));
        assert_eq!(sound.look(None, true, 400, at(6)), (false, Card::Open));
        assert_eq!(sound.look(None, true, 500, at(7)), (false, Card::Leave));
        assert_eq!(sound.look(None, true, 500, at(9)), (false, Card::Open));
        assert_eq!(
            sound.look(None, true, 500, at(11)),
            (true, Card::Open),
            "it didn't help: the song waits"
        );
    }
}
