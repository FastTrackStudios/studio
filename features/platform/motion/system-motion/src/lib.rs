//! Whether the person at this machine asked their system for less motion:
//! "Reduce motion" on macOS and iOS, the desktop's reduced motion on Linux
//! (the settings portal). Anywhere else, and where nothing answers: no. (A
//! browser's page asks the browser itself.)
//!
//! An assembly makes one [`Motion`] and hands its answer in; the windows
//! look at [`Motion::less`] now and then, so a change is followed while
//! they're open.

#[cfg(target_os = "linux")]
mod portal;

/// The system's setting. Making one never waits for the system: on Linux
/// the desktop is asked on a thread of its own.
#[derive(Debug, Clone, Default)]
pub struct Motion {
    #[cfg(target_os = "linux")]
    setting: portal::Setting,
}

impl Motion {
    /// The setting of the system this runs on, followed from here on.
    #[must_use]
    pub fn of_this_system() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            setting: portal::Setting::followed(),
        }
    }

    /// Whether less motion is asked for now. Cheap: a window may look
    /// twice a second. On a Mac or an iPhone, from the main thread.
    #[must_use]
    pub fn less(&self) -> bool {
        #[cfg(target_os = "linux")]
        return self.setting.less();
        #[cfg(target_os = "macos")]
        return objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();
        #[cfg(target_os = "ios")]
        return ios_less();
        #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "ios")))]
        false
    }
}

/// Settings › Accessibility › Motion › Reduce Motion.
#[cfg(target_os = "ios")]
fn ios_less() -> bool {
    #[link(name = "UIKit", kind = "framework")]
    unsafe extern "C" {
        fn UIAccessibilityIsReduceMotionEnabled() -> bool;
    }
    // SAFETY: a plain query of a system setting, no arguments.
    unsafe { UIAccessibilityIsReduceMotionEnabled() }
}
