//! The sound card, kept open only while there's a use for it: on a phone the
//! system lets an app with a card open run on behind the others for as long
//! as it likes, and closes the card itself for a call.

use std::time::{Duration, Instant};

use studio_engine::Engine;

/// How often the card is looked at.
const TENDED: Duration = Duration::from_millis(500);

/// What the engine's card was last seen doing.
pub struct Awake {
    /// Whether the app is the one on screen.
    front: bool,
    running: bool,
    /// The blocks' clock when last looked at, and when that was.
    frames: u64,
    looked: Instant,
}

/// What the card needs next.
#[derive(Debug, PartialEq, Eq)]
enum Next {
    Nothing,
    Rest,
    Wake,
}

/// `wanted`: on screen, or playing; `moved`: it has played since last looked at.
fn next(wanted: bool, running: bool, moved: bool) -> Next {
    match (wanted, running) {
        (false, true) => Next::Rest,
        (true, false) => Next::Wake,
        // The system closed it (a call, an alarm).
        (true, true) if !moved => Next::Wake,
        _ => Next::Nothing,
    }
}

impl Awake {
    /// The card just opened by the app on screen.
    pub fn new() -> Awake {
        Awake {
            front: true,
            running: true,
            frames: 0,
            looked: Instant::now(),
        }
    }

    /// The app came to the front, or went behind the others. What plays goes
    /// on playing there; with nothing playing the card rests.
    pub fn front(&mut self, front: bool, engine: &Engine) {
        self.front = front;
        // Behind, it's looked at in its turn.
        if front && !self.running {
            self.tend(engine);
        }
    }

    /// The card looked at, if it wasn't for a while.
    pub fn look(&mut self, engine: &Engine) {
        if self.looked.elapsed() >= TENDED {
            self.tend(engine);
        }
    }

    /// The card rested or woken as [`next`] says.
    fn tend(&mut self, engine: &Engine) {
        self.looked = Instant::now();
        let playing = transport::Transport::state(&*engine.transport).playing;
        let frames = engine.device_status().frames;
        let step = next(self.front || playing, self.running, frames != self.frames);
        self.frames = frames;
        let done = match step {
            Next::Nothing => return,
            Next::Rest => engine.rest_output(),
            Next::Wake => {
                super::heard_on_silent();
                engine.wake_output()
            }
        };
        self.running = step == Next::Wake && done.is_ok();
        if let Err(why) = done {
            tracing::warn!(%why, "keyflow: the sound card");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_card_is_open_on_screen_or_playing_and_opened_again_when_it_was_closed() {
        assert_eq!(next(true, true, true), Next::Nothing);
        assert_eq!(next(false, true, true), Next::Rest);
        assert_eq!(next(false, false, false), Next::Nothing);
        assert_eq!(next(true, false, false), Next::Wake);
        assert_eq!(next(true, true, false), Next::Wake);
    }
}
