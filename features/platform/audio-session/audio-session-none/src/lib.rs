//! A desktop's or a browser's audio session: there's none to set, so
//! every activation is done at once.

use audio_session::{AudioSession, AudioSessionError, Use};

/// Nothing to set.
#[derive(Debug, Default)]
pub struct NoAudioSession;

impl AudioSession for NoAudioSession {
    fn activate(&self, _wanted: Use) -> Result<(), AudioSessionError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_activation_is_done() {
        assert_eq!(NoAudioSession.activate(Use::Playing), Ok(()));
        assert_eq!(NoAudioSession.activate(Use::Recording), Ok(()));
    }
}
