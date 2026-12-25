//! The platform's audio session, set before the engine opens the sound
//! card: on iOS, AVAudioSession's category (playback, heard with the ring
//! switch on silent and in the background; or play-and-record for Signal's
//! rig); on a desktop or in a browser, nothing to set.
//!
//! Implementations: `audio-session-ios`, `audio-session-none`; the fake,
//! `audio-session-fake`. The assembly picks one per platform.

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::string::String;
use alloc::sync::Arc;

/// What the sound card is opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Playing only: the set heard. Another app's sound stops for it.
    Playing,
    /// Open and quiet, or a note at a time: heard together with what
    /// another app plays.
    Beside,
    /// Playing and recording: an instrument in (Signal's rig).
    Recording,
}

/// Why the session wasn't set: the platform's words. The engine opens the
/// sound card anyway (it plays, maybe not with the ring switch on silent).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the audio session wasn't set: {0}")]
pub struct AudioSessionError(pub String);

/// What the system did with the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// Taken: a call, an alarm, another app playing, the headphones gone.
    Taken,
    /// Given back; `resume`: what played is to go on by itself (a call
    /// ended), not only when it's asked to.
    GivenBack { resume: bool },
}

/// The platform's audio session.
// conformance:none. Each platform's session is its OS's (AVAudioSession, or
// none to set): there is no shared promise beyond "activate answers".
pub trait AudioSession: Send + Sync {
    /// Set for `wanted`, and made active.
    ///
    /// # Errors
    ///
    /// The platform refused it (its words).
    fn activate(&self, wanted: Use) -> Result<(), AudioSessionError>;

    /// The last thing the system did with the sound since this was asked,
    /// for the program's one player to ask. None where nothing takes it.
    fn news(&self) -> Option<News> {
        None
    }
}

/// The handle everyone holds.
pub type AudioSessionRef = Arc<dyn AudioSession>;
