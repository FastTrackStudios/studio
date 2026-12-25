//! The sound card, kept open only while there's a use for it: on a phone the
//! system lets an app with a card open run on behind the others for as long
//! as it likes, and closes the card itself for a call.

use audio_device::AudioDevice as _;
use sound_card::SoundCard;

/// An open card, and what it was last seen doing.
pub(crate) struct Awake {
    card: SoundCard,
    /// Whether the app is the one on screen.
    pub(crate) front: bool,
    pub(crate) running: bool,
    /// The blocks' clock when last looked at.
    frames: u64,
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
    /// `card`, just opened by the app on screen.
    pub(crate) fn new(card: SoundCard) -> Awake {
        Awake {
            card,
            front: true,
            running: true,
            frames: 0,
        }
    }

    /// Looked at every half second, and as the app comes to the front:
    /// the card rested or woken as [`next`] says.
    pub(crate) fn tend(&mut self, playing: bool) {
        let frames = self.card.status().frames;
        let step = next(self.front || playing, self.running, frames != self.frames);
        self.frames = frames;
        let done = match step {
            Next::Nothing => return,
            Next::Rest => self.card.rest(),
            Next::Wake => {
                session();
                self.card.wake()
            }
        };
        self.running = step == Next::Wake && done.is_ok();
        if let Err(why) = done {
            tracing::warn!(%why, "keyflow: the sound card");
        }
    }
}

/// Heard with the ring switch on silent, as any player is.
pub(crate) fn session() {
    #[cfg(target_os = "ios")]
    if let Err(why) = audio_session::AudioSession::activate(&audio_session_ios::IosAudioSession, audio_session::Use::Playing) {
        tracing::warn!(%why, "keyflow: the audio session wasn't set");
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
