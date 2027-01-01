//! The phone's audio session, set before the engine opens the sound card:
//! Playback to listen (heard with the ring switch on silent, and on in the
//! background: `UIBackgroundModes` audio, Dioxus.toml), or PlayAndRecord
//! with the speaker as the default route for Signal's rig (the instrument
//! in from the phone's microphone or an audio interface; Measurement
//! mode, so iOS doesn't process what comes in). Beside is Playback mixed
//! with the other apps'. A call or another app taking the sound, and giving
//! it back, is told by `news`. Built off iOS it refuses: there's no
//! AVAudioSession.

use audio_session::{AudioSession, AudioSessionError, News, Use};

/// AVAudioSession's shared instance.
#[derive(Debug, Default)]
pub struct IosAudioSession;

impl AudioSession for IosAudioSession {
    fn activate(&self, wanted: Use) -> Result<(), AudioSessionError> {
        #[cfg(target_os = "ios")]
        return ios::activate(wanted).map_err(AudioSessionError);
        #[cfg(not(target_os = "ios"))]
        Err(AudioSessionError(format!("no AVAudioSession off iOS ({wanted:?})")))
    }

    fn news(&self) -> Option<News> {
        #[cfg(target_os = "ios")]
        return ios::news();
        #[cfg(not(target_os = "ios"))]
        None
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use std::ptr::NonNull;
    use std::sync::{Mutex, Once, PoisonError};

    use audio_session::{News, Use};
    use block2::RcBlock;
    use objc2_avf_audio::{
        AVAudioSession, AVAudioSessionCategoryOptions, AVAudioSessionCategoryPlayAndRecord, AVAudioSessionCategoryPlayback,
        AVAudioSessionInterruptionNotification, AVAudioSessionInterruptionOptionKey, AVAudioSessionInterruptionOptions,
        AVAudioSessionInterruptionType, AVAudioSessionInterruptionTypeKey, AVAudioSessionModeDefault, AVAudioSessionModeMeasurement,
    };
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSNumber, NSString};

    /// What the system did last, until it's asked for.
    // layout:allow(static) iOS has one audio session per process, and its notices carry nothing of ours
    static NEWS: Mutex<Option<News>> = Mutex::new(None);

    pub fn news() -> Option<News> {
        NEWS.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// Hear of the sound being taken and given back, from the first
    /// activation until the program ends.
    fn listen() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            let heard = RcBlock::new(|said: NonNull<NSNotification>| {
                // SAFETY: the centre hands the block a live notification.
                let news = read(unsafe { said.as_ref() });
                tracing::info!(?news, "the audio session was interrupted");
                *NEWS.lock().unwrap_or_else(PoisonError::into_inner) = news;
            });
            // SAFETY: the name is AVFAudio's; the block touches nothing but a
            // mutex, so it runs on any thread. The observer is never removed.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    AVAudioSessionInterruptionNotification,
                    None,
                    None,
                    &heard,
                );
            }
        });
    }

    fn read(said: &NSNotification) -> Option<News> {
        let told = said.userInfo()?;
        let number = |key: Option<&'static NSString>| {
            let value = told.objectForKey(key?)?;
            value.downcast::<NSNumber>().ok().map(|number| number.as_usize())
        };
        // SAFETY: AVFAudio's own constants.
        let (kind, options) = unsafe { (AVAudioSessionInterruptionTypeKey, AVAudioSessionInterruptionOptionKey) };
        if number(kind)? == AVAudioSessionInterruptionType::Began.0 {
            return Some(News::Taken);
        }
        let options = AVAudioSessionInterruptionOptions(number(options).unwrap_or(0));
        Some(News::GivenBack {
            resume: options.contains(AVAudioSessionInterruptionOptions::ShouldResume),
        })
    }

    /// `DefaultToSpeaker` and `AllowBluetoothA2DP` (AVAudioSessionTypes.h).
    const SPEAKER_AND_A2DP: usize = 0x8 | 0x20;

    pub fn activate(wanted: Use) -> Result<(), String> {
        listen();
        // SAFETY: AVAudioSession's shared instance and its setters, called
        // on the main thread before the sound card opens; the category and
        // mode constants are AVFAudio's own.
        unsafe {
            let session = AVAudioSession::sharedInstance();
            let (category, mode, options) = match wanted {
                Use::Recording => (
                    AVAudioSessionCategoryPlayAndRecord,
                    AVAudioSessionModeMeasurement,
                    AVAudioSessionCategoryOptions::from_bits_retain(SPEAKER_AND_A2DP),
                ),
                Use::Playing | Use::Beside => (
                    AVAudioSessionCategoryPlayback,
                    AVAudioSessionModeDefault,
                    if wanted == Use::Beside {
                        AVAudioSessionCategoryOptions::MixWithOthers
                    } else {
                        AVAudioSessionCategoryOptions::empty()
                    },
                ),
            };
            let (Some(category), Some(mode)) = (category, mode) else {
                return Err("AVFAudio has no such category".to_owned());
            };
            session
                .setCategory_mode_options_error(category, mode, options)
                .map_err(|why| why.localizedDescription().to_string())?;
            session
                .setActive_error(true)
                .map_err(|why| why.localizedDescription().to_string())?;
        }
        tracing::info!(?wanted, "the audio session is active");
        Ok(())
    }
}
