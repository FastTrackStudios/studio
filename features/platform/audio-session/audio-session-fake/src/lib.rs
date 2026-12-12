//! An audio session in memory: records each activation, refuses when told.

use std::sync::Mutex;

use audio_session::{AudioSession, AudioSessionError, Use};

/// Records what it was asked; refuses with `refusal` when one is set.
#[derive(Debug, Default)]
pub struct FakeAudioSession {
    pub asked: Mutex<Vec<Use>>,
    pub refusal: Mutex<Option<String>>,
}

impl AudioSession for FakeAudioSession {
    fn activate(&self, wanted: Use) -> Result<(), AudioSessionError> {
        self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(wanted);
        match self.refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            Some(why) => Err(AudioSessionError(why)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_records_each_activation_and_refuses_when_told() {
        let fake = FakeAudioSession::default();
        assert_eq!(fake.activate(Use::Playing), Ok(()));
        *fake.refusal.lock().unwrap() = Some("busy".into());
        assert_eq!(fake.activate(Use::Recording), Err(AudioSessionError("busy".into())));
        assert_eq!(*fake.asked.lock().unwrap(), [Use::Playing, Use::Recording]);
    }
}
