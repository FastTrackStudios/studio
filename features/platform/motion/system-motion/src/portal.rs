//! The desktop's reduced motion, from the settings portal
//! (`org.freedesktop.portal.Settings`): read once, then followed.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::{OwnedValue, Value};

const APPEARANCE: &str = "org.freedesktop.appearance";
const REDUCED_MOTION: &str = "reduced-motion";

/// What the desktop last said; no until it has said anything.
#[derive(Debug, Clone, Default)]
pub(crate) struct Setting(Arc<AtomicBool>);

impl Setting {
    /// The desktop's setting, asked for and followed on a thread of its
    /// own: a desktop that is slow to answer, or has no portal, holds
    /// nobody up.
    pub(crate) fn followed() -> Self {
        let setting = Self::default();
        let told = setting.clone();
        let started = std::thread::Builder::new().name("reduced motion".into()).spawn(move || {
            if let Err(error) = told.follow() {
                tracing::info!(%error, "the desktop doesn't say whether it wants less motion");
            }
        });
        if let Err(error) = started {
            tracing::warn!(%error, "the desktop isn't asked whether it wants less motion");
        }
        setting
    }

    pub(crate) fn less(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Ask, then take in every change until the bus closes.
    fn follow(&self) -> zbus::Result<()> {
        let bus = Connection::session()?;
        let settings = Proxy::new(
            &bus,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
        )?;
        // Listened for before it's read: a change in between is not lost.
        let changes = settings.receive_signal_with_args("SettingChanged", &[(0, APPEARANCE), (1, REDUCED_MOTION)])?;
        // `Read`, not the newer `ReadOne`: every version of the portal has it.
        let now: OwnedValue = settings.call("Read", &(APPEARANCE, REDUCED_MOTION))?;
        self.told(&now);
        for change in changes {
            let body = change.body();
            let (_, _, now): (&str, &str, Value<'_>) = body.deserialize()?;
            self.told(&now);
        }
        Ok(())
    }

    fn told(&self, value: &Value<'_>) {
        self.0.store(wants_less(value), Ordering::Relaxed);
    }
}

/// The portal's number: 1, less motion; 0, no preference. `Read` wraps it
/// once more than a change does.
fn wants_less(value: &Value<'_>) -> bool {
    match value {
        Value::Value(inner) => wants_less(inner),
        Value::U32(number) => *number == 1,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_is_less_motion_however_deep_it_is_wrapped() {
        assert!(wants_less(&Value::U32(1)));
        assert!(wants_less(&Value::Value(Box::new(Value::Value(Box::new(Value::U32(1)))))));
    }

    #[test]
    fn no_preference_or_an_answer_that_is_no_number_is_no() {
        assert!(!wants_less(&Value::U32(0)));
        assert!(!wants_less(&Value::U32(7)));
        assert!(!wants_less(&Value::from("reduce")));
    }

    #[test]
    fn a_setting_follows_what_it_is_told() {
        let setting = Setting::default();
        let held = setting.clone();
        assert!(!held.less());
        setting.told(&Value::U32(1));
        assert!(held.less());
        setting.told(&Value::U32(0));
        assert!(!held.less());
    }
}
