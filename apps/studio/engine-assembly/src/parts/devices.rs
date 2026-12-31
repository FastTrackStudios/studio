//! The audio device and this device's settings (key bindings, transport preferences, render-ahead, the output).
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;

#[allow(unused_imports)]
use account::Accounts as _;
use audio_device::SYSTEM_DEFAULT;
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
            // The keymap as it stands (its files, your changes over them)
            // is the window's: it answers these reads, never the engine.
            Action::KeyBindings(_) if action.effect() == actions::Effect::Reads => {
                Err(actions::Refusal::Action(actions::ActionError::WindowsOwn {
                    name: action.name().to_string(),
                }))
            }
            // This device's settings: kept in its file, answered by group.
            Action::KeyBindings(keys) => self
                .change_settings(device_settings::DeviceAction::KeyBindings(keys.clone()))
                .map(|settings| answer(serde_json::to_value(settings.key_bindings))),
            Action::Macros(asked) => self.run_macros(asked),
            Action::TransportPreferences(preference) => self
                .change_settings(device_settings::DeviceAction::Transport(*preference))
                .map(|settings| answer(serde_json::to_value(settings.transport))),
            Action::RenderAhead(ahead) => self
                .change_settings(device_settings::DeviceAction::RenderAhead(ahead.clone()))
                .map(|settings| {
                    self.set_buffer_guard(settings.render_ahead.on);
                    answer(serde_json::to_value(settings.render_ahead))
                }),
            Action::AudioOutput(audio_device::OutputAction::PlayTestSound) => {
                self.monitor_pair.test();
                Ok(answer(serde_json::to_value(self.device_settings().output)))
            }
            Action::AudioOutput(audio_device::OutputAction::AllowInput) => {
                self.ask_for_input();
                Ok(answer(serde_json::to_value(self.device_settings().output)))
            }
            // Opened first, kept only once it plays: a device that refuses
            // the choice leaves the one before playing, and kept.
            Action::AudioOutput(output) => {
                let chosen = self.device_settings().output.apply(output);
                if matches!(
                    output,
                    audio_device::OutputAction::ChooseOutput { .. } | audio_device::OutputAction::ChooseInput { .. }
                ) {
                    self.take_up_output(&chosen).map_err(|why| {
                        actions::Refusal::Action(actions::ActionError::BadArguments {
                            name: action.name().to_string(),
                            why: why.to_string(),
                        })
                    })?;
                }
                // An input picked by hand is one wanted: the system may ask now.
                if matches!(output, audio_device::OutputAction::ChooseInput { .. }) {
                    self.ask_for_input();
                }
                let settings = self.change_settings(device_settings::DeviceAction::Output(output.clone()))?;
                self.monitor_reference(settings.output.reference_monitor);
                Ok(answer(serde_json::to_value(settings.output)))
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Whether the system lets the sound card's input be heard; granted
    /// with no sound card, where nothing would ask.
    pub fn input_access(&self) -> audio_device::InputAccess {
        match &*self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::SoundCard(_) => sound_card::input_access(),
            Device::Offline(_) | Device::Null(_) => audio_device::InputAccess::Granted,
        }
    }

    /// Have the system ask about the input if it hasn't yet, the person
    /// having just asked for one. Allowed, [`keep_device`](Self::keep_device)
    /// opens it at its next look.
    pub(crate) fn ask_for_input(&self) {
        if self.input_access() != audio_device::InputAccess::NotAsked {
            return;
        }
        let allowed = self.input_allowed.clone();
        sound_card::ask_for_input(move |granted| {
            tracing::info!(granted, "the system answered whether the input may be heard");
            allowed.store(granted, std::sync::atomic::Ordering::Relaxed);
        });
    }

    /// The loudest sample of each open input since this was last asked: one
    /// meter's reading ([`device_input::InputReader::take_peaks`]).
    pub fn take_input_peaks(&self) -> Vec<f32> {
        let mut peaks = self.input_peaks.take_peaks();
        peaks.truncate(self.physical_input_names().len());
        peaks
    }

    /// Whether the transport chases a leader over the show link (a
    /// follower's play rate bent toward it): its rate kept from pitch, as
    /// a followed clock's is.
    pub fn chase(&self, on: bool) {
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.chasing = on;
        let follows = self.link.lock().unwrap_or_else(PoisonError::into_inner).link.follows();
        mix.keep_pitch.set(on || follows || mix.nudged);
        // The leader may be playing slower or faster, its pitch kept.
        mix.keep_pitch
            .stretch(on || transport::Transport::sent(&*self.transport).preserve_pitch);
    }

    /// The reference monitor as `monitor` says: heard or not, and on which
    /// outputs, while songs are heard by their reference (the graph made
    /// again, the session itself untouched).
    pub(crate) fn monitor_reference(&self, monitor: audio_device::ReferenceMonitor) {
        let project = self.project.state();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).monitor(monitor, &project);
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

    /// The sound card opened again on `chosen`'s device and buffer, while
    /// the engine plays on (`SoundCard::reopen`); the same choice opens
    /// nothing. A device it doesn't name (empty) keeps the one open (the
    /// system's default, or a rig's interface); a buffer of 0 is the
    /// engine's block. The rate is the engine's, fixed while it runs: another
    /// is refused. Offline and null outputs open nothing.
    pub(crate) fn take_up_output(&self, chosen: &audio_device::OutputChoice) -> Result<(), DeviceError> {
        let rate = self.config.rate.hz();
        if chosen.sample_rate != 0 && chosen.sample_rate != rate {
            return Err(DeviceError::Driver(format!(
                "the engine runs at {rate} Hz: {} Hz takes a restart of the engine",
                chosen.sample_rate
            )));
        }
        let mut device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
        let Device::SoundCard(card) = &mut *device else { return Ok(()) };
        let next = named_by(chosen, card.choice());
        // The same choice, its device gone meanwhile, is that one again.
        if next == *card.choice() && !card.lost() {
            // Chosen: one waited for is no longer wanted.
            self.absent_output.lock().unwrap_or_else(PoisonError::into_inner).take();
            return Ok(());
        }
        tracing::info!(device = %next.output, input = %next.input, buffer = next.buffer, "the sound card opened again");
        card.reopen(next)?;
        self.absent_output.lock().unwrap_or_else(PoisonError::into_inner).take();
        Ok(())
    }

    /// The output this device chose last time, opened as the engine starts.
    /// One that isn't there (an interface not plugged in yet) is waited for
    /// ([`keep_device`](Self::keep_device)). A rate chosen in another app
    /// (they share the file) doesn't keep the device from opening at this
    /// engine's.
    pub(crate) fn take_up_saved_output(&self) {
        let saved = audio_device::OutputChoice {
            sample_rate: 0,
            ..self.device_settings().output
        };
        if let Err(why) = self.take_up_output(&saved) {
            tracing::warn!(%why, "the output chosen last time didn't open: the one opened plays on until it's there");
            *self.absent_output.lock().unwrap_or_else(PoisonError::into_inner) = Some((saved, None));
        }
    }

    /// Bring the sound back when its device went and came back (unplugged,
    /// its rate changed by another app), and take up the output chosen last
    /// time once it's plugged in. Call it about once a second, on a thread
    /// that may wait for a device to open.
    ///
    /// A device back within [`GOES_ON_WITHIN`] plays on from where it
    /// stopped; after longer the transport is stopped there, so nothing
    /// bursts out of a system plugged in again minutes later. Only the
    /// output's loss is mended while playing: opening an input again would
    /// cut what's heard.
    pub fn keep_device(self: &Arc<Self>) {
        self.watch_device();
        use transport::Transport as _;
        // Slept in the middle of a song and woken: as silent that long, and
        // it's not to burst out on its own.
        let slept = self
            .looked_awake
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .slept(std::time::Instant::now(), since_start());
        if slept > GOES_ON_WITHIN && matches!(self.config.output, Output::SoundCard) {
            tracing::info!(slept_s = slept.as_secs(), "the computer slept: what played is stopped");
            self.stop_silenced();
        }
        let playing = self.transport.sent().playing;
        let idle = !playing && !self.recorder.state().recording();
        let (lost, stands_in) = {
            let device = self.device.lock().unwrap_or_else(PoisonError::into_inner);
            let Device::SoundCard(card) = &*device else { return };
            (card.lost().then(|| card.choice().clone()), card.stands_in())
        };
        if let Some(choice) = lost {
            // Silent since the engine started, it isn't to burst out in the
            // middle of a song.
            if stands_in && !idle {
                return;
            }
            self.bring_back(&choice);
            if idle || self.device_status().lost {
                self.take_up_absent();
            }
            return;
        }
        self.device_lost_at.lock().unwrap_or_else(PoisonError::into_inner).take();
        if idle
            && let Device::SoundCard(card) = &mut *self.device.lock().unwrap_or_else(PoisonError::into_inner)
            && card.input_is_back()
            && let Err(why) = card.wake()
        {
            tracing::warn!(%why, "the sound card didn't open again with its input");
        }
        // Just allowed by the person: opened for the first time.
        if idle
            && self.input_allowed.swap(false, std::sync::atomic::Ordering::Relaxed)
            && let Device::SoundCard(card) = &mut *self.device.lock().unwrap_or_else(PoisonError::into_inner)
            && let Err(why) = card.wake()
        {
            tracing::warn!(%why, "the sound card didn't open again with the input allowed");
        }
        // Waited for only while nothing plays: taking it up moves the sound.
        if idle {
            self.take_up_absent();
        }
    }

    /// The output chosen last time taken up, if it has come.
    fn take_up_absent(&self) {
        let absent = self.absent_output.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some((chosen, refused)) = absent
            && SoundCard::is_there(&named_by(&chosen, &sound_card::Choice::default()))
            && let Err(why) = self.take_up_output(&chosen)
        {
            tracing::warn!(%why, "the output chosen last time is there and didn't open");
            let since = refused.unwrap_or_else(std::time::Instant::now);
            *self.absent_output.lock().unwrap_or_else(PoisonError::into_inner) =
                (since.elapsed() < TRIED_EACH_SECOND).then_some((chosen, Some(since)));
        }
    }

    /// What played stopped: silent too long to go on by itself. Applied on
    /// the first block of a device that comes back. A stop ends a recording
    /// with it, as any does. A song on another machine plays on there: it's
    /// heard where it is once there's a card again.
    pub fn stop_silenced(&self) {
        use transport::Transport as _;
        if self.is_elsewhere() {
            return;
        }
        match self.stop_if_recording() {
            Some(Err(why)) => tracing::warn!(%why, "the recording the sound card went from under didn't end"),
            Some(Ok(_)) => {}
            None if self.transport.sent().playing => {
                let _ = self.transport.execute(TransportAction::Stop);
            }
            None => {}
        }
    }

    /// The card of `choice`, lost, opened again if it's back.
    fn bring_back(&self, choice: &sound_card::Choice) {
        let (since, first) = {
            let mut lost_at = self.device_lost_at.lock().unwrap_or_else(PoisonError::into_inner);
            let first = lost_at.is_none();
            (lost_at.get_or_insert_with(std::time::Instant::now).elapsed(), first)
        };
        if first {
            tracing::warn!(device = %choice.output, "the sound card is gone: opened again once it's back");
        }
        if since > GOES_ON_WITHIN {
            self.stop_silenced();
        }
        // Tried at once (its streams closed, whatever comes of it), then
        // only while it's listed: looked for without the device's lock, which
        // a window reads its name through. One that's there and refuses (a
        // rate it can't do) is asked less and less often.
        let due = first || since < TRIED_EACH_SECOND || since.as_secs().is_multiple_of(5);
        if !due || !(first || SoundCard::is_there(choice)) {
            return;
        }
        if let Device::SoundCard(card) = &mut *self.device.lock().unwrap_or_else(PoisonError::into_inner)
            && card.lost()
            && card.wake().is_ok()
        {
            tracing::info!(device = %card.choice().output, "the sound card is back");
            self.device_lost_at.lock().unwrap_or_else(PoisonError::into_inner).take();
        }
    }

    /// This device's settings now.
    pub fn device_settings(&self) -> device_settings::DeviceSettings {
        use device_settings::DeviceSettingsStore as _;
        self.settings.lock().unwrap_or_else(PoisonError::into_inner).settings()
    }

    pub fn limit_undo(&self, steps: usize) {
        self.session.limit_undo(steps);
    }

    /// A portable copy of just this machine's preferences. Passes stay on the host.
    pub fn settings_text(&self) -> String {
        device_settings_file::text(&self.device_settings())
    }

    pub fn import_settings(&self, text: &str) -> Result<device_settings::DeviceSettings, String> {
        let settings = device_settings_file::import(text)?;
        if settings.output != self.device_settings().output {
            let now = audio_device::OutputChoice {
                sample_rate: 0,
                ..settings.output.clone()
            };
            self.take_up_output(&now).map_err(|e| e.to_string())?;
        }
        self.restore_midi(&settings.midi)?;
        self.set_buffer_guard(settings.render_ahead.on);
        self.monitor_reference(settings.output.reference_monitor);
        self.change_settings(device_settings::DeviceAction::Import(Box::new(settings)))
            .map_err(|e| e.to_string())
    }

    /// Change one group of this device's settings and keep it. A file that
    /// couldn't be read or written is said on the span; the change holds
    /// while the engine runs either way. Taking a new output or
    /// render-ahead up (opening the device again) waits on the engine
    /// reopening its device.
    pub fn change_settings(&self, action: device_settings::DeviceAction) -> Result<device_settings::DeviceSettings, actions::Refusal> {
        use device_settings::DeviceSettingsStore as _;
        let store = self.settings.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let monitoring = matches!(
            &action,
            device_settings::DeviceAction::Recording(_) | device_settings::DeviceAction::Import(_)
        );
        let settings = store.change(action).map_err(actions::Refusal::KeyBindings)?;
        if monitoring {
            self.set_low_latency(LowLatency::from_setting(settings.recording.low_latency));
            self.keep_before(settings.recording.keep_before);
        }
        self.monitor_pair.set(settings.output.monitor);
        *self.mixdown.alerts.policy.lock().unwrap_or_else(PoisonError::into_inner) = settings.plugin_failure;
        if let Some(trouble) = store.trouble() {
            tracing::warn!(%trouble, "device settings not kept in their file");
        }
        Ok(settings)
    }

    /// Keep the last `seconds` of the armed inputs, for a capture.
    pub(crate) fn keep_before(&self, seconds: u32) {
        self.recorder.keep_before(u16::try_from(seconds).unwrap_or(recorder::MOST_BEFORE));
    }

    /// Available hardware channels, zero while waiting for the card.
    pub fn output_channels(&self) -> u16 {
        match &*self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::SoundCard(card) => card.output_channels(),
            _ => self.config.channels,
        }
    }

    /// The open input channels' names, in order, the first the engine's
    /// input 1 (`Galaxy 32 1`…): what a track can record from. None before
    /// the input opens, or with no input device.
    pub fn input_names(&self) -> Vec<String> {
        let names = self.physical_input_names();
        let aliases = self.device_settings().recording.inputs;
        names
            .into_iter()
            .map(|name| aliases.get(&name).filter(|v| !v.trim().is_empty()).cloned().unwrap_or(name))
            .collect()
    }

    pub fn physical_input_names(&self) -> Vec<String> {
        self.device.lock().unwrap_or_else(PoisonError::into_inner).as_device().input_names()
    }

    /// The devices a track can record from, by name (the system's default,
    /// then the sound card's input devices: every PipeWire source, on
    /// Linux), each with whether it's the one open: its channels are the
    /// open inputs.
    pub fn input_devices(&self) -> Vec<(String, bool)> {
        let open = self.opened_devices().and_then(|(_, input)| input);
        with_the_open(sound_card::offered().1, open.as_deref())
    }

    /// The devices the engine can play on, by name (the system's default,
    /// then the sound card's output devices), each with whether it's the
    /// one open: what the window's audio settings offer.
    pub fn output_devices(&self) -> Vec<(String, bool)> {
        let open = self.opened_devices().and_then(|(output, _)| output);
        with_the_open(sound_card::offered().0, open.as_deref())
    }

    /// The sound card's output and input as they're open; none without one
    /// (offline, or a window heard in another app).
    fn opened_devices(&self) -> Option<(Option<String>, Option<String>)> {
        match &*self.device.lock().unwrap_or_else(PoisonError::into_inner) {
            Device::SoundCard(card) => Some(card.opened()),
            Device::Offline(_) | Device::Null(_) => None,
        }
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

/// When the device was last looked at, by a clock that stops while the
/// computer sleeps and by one that doesn't.
#[derive(Debug, Default)]
pub(crate) struct Awake(Option<(std::time::Instant, std::time::Duration)>);

impl Awake {
    /// How long the computer slept since last asked: what `since_start`
    /// moved on and `now` didn't. Never the wall clock, which a network
    /// sets.
    fn slept(&mut self, now: std::time::Instant, since_start: Option<std::time::Duration>) -> std::time::Duration {
        let was = std::mem::replace(&mut self.0, since_start.map(|at| (now, at)));
        match (was, since_start) {
            (Some((then, before)), Some(at)) => at.saturating_sub(before).saturating_sub(now.saturating_duration_since(then)),
            _ => std::time::Duration::ZERO,
        }
    }
}

/// How long the computer has been on, asleep too; `None` where it isn't said.
fn since_start() -> Option<std::time::Duration> {
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const CLOCK: libc::clockid_t = libc::CLOCK_BOOTTIME;
    // Goes on through sleep there, unlike `Instant`'s.
    #[cfg(target_vendor = "apple")]
    const CLOCK: libc::clockid_t = libc::CLOCK_MONOTONIC;
    #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
    {
        let mut at = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: `at` is a whole timespec of ours for the call to fill.
        let read = unsafe { libc::clock_gettime(CLOCK, &raw mut at) };
        (read == 0).then(|| std::time::Duration::new(at.tv_sec.unsigned_abs(), u32::try_from(at.tv_nsec).unwrap_or(0)))
    }
    #[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
    None
}

/// How long a device may be gone and playback still go on with it.
const GOES_ON_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// How long a lost sound card that's listed is tried every second: a
/// system takes a few to have one ready.
const TRIED_EACH_SECOND: std::time::Duration = std::time::Duration::from_secs(15);

/// `devices`, each with whether it's the one `open`.
fn with_the_open(devices: Vec<String>, open: Option<&str>) -> Vec<(String, bool)> {
    let known = devices.into_iter().map(|device| {
        let is_open = open == Some(device.as_str());
        (device, is_open)
    });
    known.collect()
}

/// The devices `chosen` names, over the ones `open`.
fn named_by(chosen: &audio_device::OutputChoice, open: &sound_card::Choice) -> sound_card::Choice {
    let is_named = !chosen.output_device.trim().is_empty() && !chosen.is_system_default();
    let mut next = sound_card::Choice {
        // None chosen: what's open stays (a rig's interface); the
        // system's default chosen: the computer's own output.
        output: if is_named {
            chosen.output_device.clone()
        } else if chosen.is_system_default() {
            String::new()
        } else {
            open.output.clone()
        },
        buffer: chosen.buffer_size,
        ..open.clone()
    };
    // The same for the input: none chosen keeps what's open. The system's
    // default beside an output chosen by name is said outright (an empty
    // one is that output's own).
    if chosen.input_is_system_default() && is_named {
        next.input = SYSTEM_DEFAULT.to_owned();
    } else if chosen.input_is_system_default() {
        next.input = String::new();
    } else if !chosen.input_device.trim().is_empty() {
        next.input = chosen.input_device.clone();
    }
    next
}

/// Values needed before the engine has opened its library.
pub fn at_startup(path: &std::path::Path) -> device_settings::DeviceSettings {
    use device_settings::DeviceSettingsStore as _;
    device_settings_file::SettingsFile::open(Some(path), actions::is_action).settings()
}

/// `config` on the output chosen in the device settings at `path`: what an
/// app starts on when the system's default won't open. `None`: none chosen.
pub fn on_saved_output(config: crate::Config, path: &std::path::Path) -> Option<crate::Config> {
    use device_settings::DeviceSettingsStore as _;
    let chosen = device_settings_file::SettingsFile::open(Some(path), actions::is_action)
        .settings()
        .output;
    let choice = named_by(&chosen, &sound_card::Choice::default());
    if choice.output.is_empty() {
        return None;
    }
    // Once a launch: the engine borrows it for as long as it runs.
    let choice: &'static sound_card::Choice = Box::leak(Box::new(choice));
    Some(crate::Config {
        sound_card: Some(choice),
        ..config
    })
}

#[expect(clippy::large_enum_variant, reason = "One device per engine. Keep the sound card inline.")]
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn the_systems_default_input_is_not_a_named_outputs_own_and_a_rig_keeps_its_interface() {
        let chosen = |output: &str, input: &str| audio_device::OutputChoice {
            output_device: output.into(),
            input_device: input.into(),
            ..Default::default()
        };
        let rig = sound_card::Choice {
            output: "Galaxy 32".into(),
            input_from: 4,
            ..Default::default()
        };
        assert_eq!(named_by(&chosen("", ""), &rig), rig, "none chosen: what's open stays");
        assert_eq!(named_by(&chosen("", SYSTEM_DEFAULT), &rig), rig, "and opens no other input");
        assert_eq!(named_by(&chosen("", "Galaxy 32"), &rig).input, "Galaxy 32");
        let beside = named_by(&chosen("Speakers", SYSTEM_DEFAULT), &rig);
        assert_eq!((beside.output.as_str(), beside.input.as_str()), ("Speakers", SYSTEM_DEFAULT));
        let back = named_by(&chosen("Galaxy 32", "Galaxy 32"), &beside);
        assert_eq!(back.input_from, 4, "the rig's channel is still known");
        // Both the system's: as the engine starts, so nothing opens again.
        let both = named_by(&chosen("default_output", "default_input"), &sound_card::Choice::default());
        assert_eq!(both, sound_card::Choice::default());
    }

    #[test]
    fn the_device_open_is_marked_in_the_list() {
        let marked = |open| with_the_open(vec![SYSTEM_DEFAULT.into(), "Galaxy 32".into(), "Galaxy 32 Pro".into()], open);
        let open: Vec<String> = marked(Some("Galaxy 32"))
            .into_iter()
            .filter(|(_, open)| *open)
            .map(|(name, _)| name)
            .collect();
        assert_eq!(open, ["Galaxy 32"]);
        assert!(marked(None).iter().all(|(_, open)| !open));
    }

    #[test]
    fn a_sleep_is_what_only_one_clock_counted() {
        let (mut awake, start) = (Awake::default(), Instant::now());
        let second = Duration::from_secs(1);
        assert_eq!(awake.slept(start, Some(100 * second)), Duration::ZERO, "the first look");
        assert_eq!(awake.slept(start + second, Some(101 * second)), Duration::ZERO);
        assert_eq!(awake.slept(start + 2 * second, Some(702 * second)), 600 * second);
        assert_eq!(awake.slept(start + 3 * second, Some(703 * second)), Duration::ZERO, "said once");
        assert_eq!(awake.slept(start + 60 * second, None), Duration::ZERO);
        if cfg!(any(target_os = "linux", target_vendor = "apple")) {
            assert!(since_start().is_some());
        }
    }
}
