//! An audio session in memory: records each activation, refuses when told.

use std::sync::Mutex;

use audio_session::{AudioSession, AudioSessionError, News, Use};

/// Records what it was asked; refuses with `refusal` when one is set.
#[derive(Debug, Default)]
pub struct FakeAudioSession {
    pub asked: Mutex<Vec<Use>>,
    pub refusal: Mutex<Option<String>>,
    /// What the system did, told once.
    pub news: Mutex<Option<News>>,
}

impl AudioSession for FakeAudioSession {
    fn activate(&self, wanted: Use) -> Result<(), AudioSessionError> {
        self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(wanted);
        match self.refusal.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            Some(why) => Err(AudioSessionError(why)),
            None => Ok(()),
        }
    }

    fn news(&self) -> Option<News> {
        self.news.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take()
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

    #[test]
    fn what_the_system_did_is_told_once() {
        let fake = FakeAudioSession::default();
        *fake.news.lock().unwrap() = Some(News::Taken);
        assert_eq!(fake.news(), Some(News::Taken));
        assert_eq!(fake.news(), None);
    }
}
