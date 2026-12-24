//! The phone's audio session, set before the engine opens the sound card:
//! Playback to listen (heard with the ring switch on silent, and on in the
//! background: `UIBackgroundModes` audio, Dioxus.toml), or PlayAndRecord
//! with the speaker as the default route for Signal's rig (the instrument
//! in from the phone's microphone or an audio interface; Measurement
//! mode, so iOS doesn't process what comes in). Built off iOS it refuses:
//! there's no AVAudioSession.

use audio_session::{AudioSession, AudioSessionError, Use};

/// AVAudioSession's shared instance.
#[derive(Debug, Default)]
pub struct IosAudioSession;

impl AudioSession for IosAudioSession {
    fn activate(&self, wanted: Use) -> Result<(), AudioSessionError> {
        #[cfg(target_os = "ios")]
        return ios::activate(wanted == Use::Recording).map_err(AudioSessionError);
        #[cfg(not(target_os = "ios"))]
        Err(AudioSessionError(format!("no AVAudioSession off iOS ({wanted:?})")))
    }
}

#[cfg(target_os = "ios")]
mod ios {
    use objc2_avf_audio::{
        AVAudioSession, AVAudioSessionCategoryOptions, AVAudioSessionCategoryPlayAndRecord, AVAudioSessionCategoryPlayback,
        AVAudioSessionModeDefault, AVAudioSessionModeMeasurement,
    };

    /// `DefaultToSpeaker` and `AllowBluetoothA2DP` (AVAudioSessionTypes.h).
    const SPEAKER_AND_A2DP: usize = 0x8 | 0x20;

    pub fn activate(recording: bool) -> Result<(), String> {
        // SAFETY: AVAudioSession's shared instance and its setters, called
        // on the main thread before the sound card opens; the category and
        // mode constants are AVFAudio's own.
        unsafe {
            let session = AVAudioSession::sharedInstance();
            let (category, mode, options) = if recording {
                (
                    AVAudioSessionCategoryPlayAndRecord,
                    AVAudioSessionModeMeasurement,
                    AVAudioSessionCategoryOptions::from_bits_retain(SPEAKER_AND_A2DP),
                )
            } else {
                (
                    AVAudioSessionCategoryPlayback,
                    AVAudioSessionModeDefault,
                    AVAudioSessionCategoryOptions::empty(),
                )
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
        tracing::info!(recording, "the audio session is active");
        Ok(())
    }
}
