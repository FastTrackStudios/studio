//! Whether the system lets this app hear an input, and having it ask: a
//! Mac's and an iPhone's microphone permission. Other systems don't ask.

use audio_device::InputAccess;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple {
    use audio_device::InputAccess;
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};

    pub fn access() -> InputAccess {
        // SAFETY: AVFoundation's own constant, given to the call made for it.
        let status = unsafe {
            let Some(audio) = AVMediaTypeAudio else {
                return InputAccess::Granted;
            };
            AVCaptureDevice::authorizationStatusForMediaType(audio)
        };
        match status {
            AVAuthorizationStatus::Authorized => InputAccess::Granted,
            AVAuthorizationStatus::NotDetermined => InputAccess::NotAsked,
            _ => InputAccess::Denied,
        }
    }

    pub fn ask(answered: impl Fn(bool) + 'static) {
        let answered = RcBlock::new(move |granted: Bool| answered(granted.as_bool()));
        // SAFETY: AVFoundation's own constant; the block is copied by the
        // call, and what it holds is `Send` (see `super::ask`).
        unsafe {
            if let Some(audio) = AVMediaTypeAudio {
                AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answered);
            }
        }
    }
}

/// What the system says now. Never asks the person.
#[must_use]
pub fn input_access() -> InputAccess {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    return apple::access();
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    InputAccess::Granted
}

/// Have the system ask the person, if it hasn't yet; `answered` hears
/// whether the input may be heard, on a thread of the system's. Doesn't
/// wait.
pub fn ask_for_input(answered: impl Fn(bool) + Send + 'static) {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    apple::ask(answered);
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    answered(true);
}

#[cfg(test)]
mod tests {
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn a_system_that_never_asks_has_the_input_allowed() {
        assert_eq!(super::input_access(), super::InputAccess::Granted);
        let (tell, told) = std::sync::mpsc::channel();
        super::ask_for_input(move |granted| tell.send(granted).unwrap());
        assert_eq!(told.try_recv(), Ok(true));
    }
}
