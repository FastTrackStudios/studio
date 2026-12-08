//! The audio device and this device's settings (key bindings, transport preferences, render-ahead, the output).
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s devices actions (its arms, as they were).
    pub(crate) fn run_devices(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::Action;
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // This device's settings: kept in its file, answered by group.
            Action::KeyBindings(keys) => self
                .change_settings(device_settings::DeviceAction::KeyBindings(keys.clone()))
                .map(|settings| answer(serde_json::to_value(settings.key_bindings))),
            Action::TransportPreferences(preference) => self
                .change_settings(device_settings::DeviceAction::Transport(*preference))
                .map(|settings| answer(serde_json::to_value(settings.transport))),
            Action::RenderAhead(ahead) => self
                .change_settings(device_settings::DeviceAction::RenderAhead(ahead.clone()))
                .map(|settings| {
                    self.set_buffer_guard(settings.render_ahead.on);
                    answer(serde_json::to_value(settings.render_ahead))
                }),
            Action::AudioOutput(output) => self
                .change_settings(device_settings::DeviceAction::Output(output.clone()))
                .map(|settings| answer(serde_json::to_value(settings.output))),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Buffer Guard on or off, when the engine has it: the live set and
    /// the tracks ahead followed again, and the block hands them over (or
    /// takes them back) at its next chance. Its window and block are the
    /// engine's (`Config::buffer_guard`), fixed while it runs.
    pub(crate) fn set_buffer_guard(&self, on: bool) {
        let Some(guard) = &self.guard else { return };
        guard.shared.on.store(on, std::sync::atomic::Ordering::Relaxed);
        let project = self.project.state();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).follow(&project);
    }

    /// This device's settings now.
    pub fn device_settings(&self) -> device_settings::DeviceSettings {
        use device_settings::DeviceSettingsStore as _;
        self.settings.lock().unwrap_or_else(PoisonError::into_inner).settings()
    }

    /// Change one group of this device's settings and keep it. A file that
    /// couldn't be read or written is said on the span; the change holds
    /// while the engine runs either way. Taking a new output or
    /// render-ahead up (opening the device again) waits on the engine
    /// reopening its device.
    pub(crate) fn change_settings(
        &self,
        action: device_settings::DeviceAction,
    ) -> Result<device_settings::DeviceSettings, actions::Refusal> {
        use device_settings::DeviceSettingsStore as _;
        let store = self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let settings = store.change(action).map_err(actions::Refusal::KeyBindings)?;
        if let Some(trouble) = store.trouble() {
            tracing::warn!(%trouble, "device settings not kept in their file");
        }
        Ok(settings)
    }

    /// What the output is called, and what it's doing.
    pub fn device_name(&self) -> String {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().name()
    }

    pub fn device_status(&self) -> Status {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().status()
    }

    /// What the null device has played (frames, the loudest sample), when
    /// it's the output ([`Output::Null`]).
    pub fn device_heard(&self) -> Option<null_device::Heard> {
        match &*self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::Null(null) => Some(null.heard()),
            Device::SoundCard(_) | Device::Offline(_) => None,
        }
    }
}

pub(crate) enum Device {
    SoundCard(SoundCard),
    Offline(OfflineDevice),
    Null(NullDevice),
}

impl Device {
    pub(crate) fn as_device(&self) -> &dyn AudioDevice {
        match self {
            Device::SoundCard(card) => card,
            Device::Offline(offline) => offline,
            Device::Null(null) => null,
        }
    }
}
