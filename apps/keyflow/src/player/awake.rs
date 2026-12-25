//! The sound card, kept open only while there's a use for it: on a phone the
//! system lets an app with a card open run on behind the others for as long
//! as it likes, and closes the card itself for a call or another app. What
//! took it is left with it: the card opens again when it's given back, or
//! when something is played here.

use std::time::{Duration, Instant};

use audio_session::Use;
use studio_engine::Engine;

/// How often the card is looked at.
const TENDED: Duration = Duration::from_millis(500);

/// What the engine's card was last seen doing.
pub struct Awake {
    /// Whether the app is the one on screen.
    front: bool,
    running: bool,
    /// A call or another app has the sound.
    away: bool,
    /// What played was stopped for it. The engine's own word comes only
    /// with the card's next block.
    cut: bool,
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
            away: false,
            cut: false,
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

    /// The song about to play: the sound is this app's, whoever has it.
    pub fn play(&mut self, engine: &Engine) {
        super::sound(Use::Playing);
        (self.away, self.cut) = (false, false);
        if !self.running {
            self.opened(engine.wake_output());
        }
        self.looked = Instant::now();
    }

    pub fn is_away(&self) -> bool {
        self.away
    }

    /// The sound taken, and what played stopped for it.
    pub fn taken(&mut self, engine: &Engine) {
        (self.away, self.cut) = (true, true);
        self.tend(engine);
    }

    /// The sound given back, or asked for here.
    pub fn given_back(&mut self, engine: &Engine) {
        self.away = false;
        self.tend(engine);
    }

    fn opened(&mut self, done: Result<(), audio_device::DeviceError>) {
        self.running = done.is_ok();
        if let Err(why) = done {
            tracing::warn!(%why, "keyflow: the sound card");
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
        let playing = transport::Transport::state(&*engine.transport).playing && !self.cut;
        let frames = engine.device_status().frames;
        let step = next((self.front || playing) && !self.away, self.running, frames != self.frames);
        self.frames = frames;
        match step {
            Next::Nothing => {}
            Next::Rest => {
                if let Err(why) = engine.rest_output() {
                    tracing::warn!(%why, "keyflow: the sound card");
                }
                self.running = false;
            }
            Next::Wake => {
                super::sound(if playing { Use::Playing } else { Use::Beside });
                self.opened(engine.wake_output());
            }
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
