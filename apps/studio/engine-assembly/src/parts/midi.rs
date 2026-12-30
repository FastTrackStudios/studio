//! MIDI: the computer's ports, MIDI devices and control surfaces.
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
    /// [`run`](Self::run)'s midi actions (its arms, as they were).
    pub(crate) fn run_midi(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::Action;
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The computer's MIDI ports: their settings, kept until the
            // ports open when they aren't yet.
            Action::MidiDevice(change) => {
                let state = self.midi_device(change)?;
                if !matches!(change, midi_device::MidiDeviceAction::VirtualNote { .. }) {
                    self.change_settings(device_settings::DeviceAction::Midi(state.clone()))?;
                }
                Ok(answer(serde_json::to_value(state)))
            }
            // Control surfaces: hosted, heard and shown in `surface_tick`.
            Action::ControlSurface(change) => self.control_surface(change).map(|surfaces| answer(serde_json::to_value(surfaces))),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// The computer's MIDI inputs by name (the hardware, in device order:
    /// a track's `Input::Midi` device numbers), as last listed, and how many
    /// messages have come in on the ports since the start; none before the
    /// ports open: what the window's MIDI icon says.
    pub fn midi_inputs(&self) -> Option<(Vec<String>, u64)> {
        let midi = self.midi.lock().unwrap_or_else(PoisonError::into_inner);
        midi.ports.as_ref().map(|ports| {
            let inputs = ports
                .listed()
                .devices(midi_device::Direction::Input)
                .map(|port| port.name.clone())
                .collect();
            (inputs, ports.arrived())
        })
    }

    /// The MIDI ports and every port's settings, plugged in or not: what
    /// the Settings window's MIDI page lists (asked before the ports open,
    /// the settings waiting for them). The ports are listed again, and when
    /// one has come or gone since the tracks were last routed, they're
    /// routed again: a track finds its own port back wherever it's listed.
    pub fn midi_state(&self) -> midi_device::MidiState {
        let (state, moved) = {
            let mut midi = self.midi.lock().unwrap_or_else(PoisonError::into_inner);
            let state = midi.state();
            let moved = midi.ports.is_some() && midi.routed != state.ports;
            if moved {
                midi.routed.clone_from(&state.ports);
            }
            (state, moved)
        };
        if moved {
            self.route_midi();
            // A clock led to a port that has just come starts there.
            self.relink();
        }
        state
    }

    /// The MIDI ports a track can listen to and play into, as last listed
    /// (by [`midi_state`](Self::midi_state)); none before they open. What a
    /// track's port is found in, and missed from.
    pub fn listed_midi_ports(&self) -> Option<mixer::ListedPorts> {
        self.midi_ports().map(|ports| listed_ports(&ports.listed()))
    }

    /// `action`, a MIDI input or output set by number alone with the port
    /// at that number now beside it, so the track keeps the device whoever
    /// asked meant (`mixer::ListedPorts::named`).
    pub(crate) fn name_ports(&self, action: actions::Action) -> actions::Action {
        match action {
            actions::Action::Mixer(
                change @ (mixer::MixerAction::SetInput { port: None, .. } | mixer::MixerAction::SetMidiOutput { port: None, .. }),
            ) => actions::Action::Mixer(self.listed_midi_ports().unwrap_or_default().named(change)),
            other => other,
        }
    }

    /// Every track's MIDI input and output routed again, by the ports there
    /// are now.
    fn route_midi(&self) {
        self.mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .live
            .follow(&self.project.state());
    }

    /// MIDI coming in from `ports` from now on: the audio thread reads
    /// them, and each track whose input names one of them hears it.
    pub fn open_midi(&self, ports: Arc<midi_ports::MidiPorts>) {
        use midi_device::MidiDevice as _;
        {
            let mut midi = self.midi.lock().unwrap_or_else(PoisonError::into_inner);
            for action in settings_of(&midi.pending) {
                // A port that won't open keeps its settings and says why;
                // the rest go on.
                let _ = ports.execute(action);
            }
            midi.routed = ports.listed().ports;
            midi.ports = Some(ports.clone());
        }
        {
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(reader) = ports.take_reader() {
                mix.live.control.give_reader(reader, ports.clock().clone());
            }
            if let Some(writer) = ports.take_writer() {
                mix.live.control.give_writer(writer);
            }
            mix.live.ports = Some(ports);
            mix.live.follow(&self.project.state());
        }
        self.listen_surfaces();
        self.relink();
    }

    /// The computer's own MIDI ports (CoreMIDI, ALSA, WinMM), stamped by a
    /// monotonic clock, opened and taken up ([`open_midi`](Self::open_midi)):
    /// what the app does at start. Refused, with why, where they won't open.
    pub fn open_system_midi(&self) -> Result<(), String> {
        let ports = midi_ports::MidiPorts::new("Studio", midi_ports::Clock::monotonic()).map_err(|why| why.to_string())?;
        self.open_midi(Arc::new(ports));
        Ok(())
    }

    /// The MIDI ports' clock now, in microseconds: what [`link_tick`](Self::link_tick)
    /// is handed. Before any ports open, a monotonic clock of the engine's.
    pub fn midi_now_us(&self) -> u64 {
        match self.midi_ports() {
            Some(ports) => ports.clock().now_us(),
            None => self.midi_clock.now_us(),
        }
    }

    pub(crate) fn midi_ports(&self) -> Option<Arc<midi_ports::MidiPorts>> {
        self.midi.lock().unwrap_or_else(PoisonError::into_inner).ports.clone()
    }

    pub(crate) fn restore_midi(&self, settings: &midi_device::MidiState) -> Result<(), String> {
        let mut wanted = settings.clone();
        for id in self.midi_state().inputs.into_keys() {
            wanted.inputs.entry(id).or_default();
        }
        for id in self.midi_state().outputs.into_keys() {
            wanted.outputs.entry(id).or_default();
        }
        for action in settings_of(&wanted) {
            self.midi_device(&action).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A MIDI port's settings changed: on the ports once open (tracks'
    /// inputs routed again), else kept for when they are.
    pub(crate) fn midi_device(&self, change: &midi_device::MidiDeviceAction) -> Result<midi_device::MidiState, actions::Refusal> {
        use midi_device::MidiDevice as _;
        // A note into the virtual keyboard: played on the open ports, no
        // setting changed and nothing routed again (a play surface sends
        // many a second).
        if let midi_device::MidiDeviceAction::VirtualNote { .. } = change {
            let ports = self.midi_ports().ok_or_else(|| {
                actions::Refusal::MidiDevice(midi_device::MidiDeviceError::Driver {
                    why: "the MIDI ports aren't open".into(),
                })
            })?;
            ports.execute(change.clone()).map_err(actions::Refusal::MidiDevice)?;
            return Ok(ports.listed());
        }
        let state = {
            let mut midi = self.midi.lock().unwrap_or_else(PoisonError::into_inner);
            match &midi.ports {
                Some(ports) => ports.execute(change.clone()).map_err(actions::Refusal::MidiDevice)?,
                None => midi.pending = midi.pending.apply(change).map_err(actions::Refusal::MidiDevice)?,
            }
            midi.state()
        };
        self.route_midi();
        Ok(state)
    }

    /// The surfaces changed by the contract's rule; a surface on MIDI
    /// ports is heard on its input and its output turned on.
    pub(crate) fn control_surface(&self, change: &control_surface::SurfaceAction) -> Result<control_surface::Surfaces, actions::Refusal> {
        let surfaces = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted.host.apply(change).map_err(actions::Refusal::ControlSurface)?;
            if let control_surface::SurfaceAction::RemoveSurface { id } = change {
                hosted.heard.remove(id);
                hosted.plugged.remove(id);
            }
            hosted.host.surfaces().clone()
        };
        if matches!(change, control_surface::SurfaceAction::AddSurface { .. }) {
            self.listen_surfaces();
        }
        if let control_surface::SurfaceAction::RemoveSurface { id } = change {
            self.release_surface(id);
        }
        Ok(surfaces)
    }

    /// Hear every surface on MIDI that isn't heard yet, and turn its
    /// output on.
    pub(crate) fn listen_surfaces(&self) {
        use midi_device::MidiDevice as _;
        let Some(ports) = self.midi_ports() else { return };
        let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
        let surfaces: Vec<control_surface::Surface> = hosted.host.surfaces().all().to_vec();
        let mut refreshed = Vec::new();
        for surface in surfaces {
            if let Some(output) = &surface.output {
                let _ = ports.execute(midi_device::MidiDeviceAction::EnableOutput {
                    port: midi_device::PortId(output.clone()),
                    enabled: true,
                });
            }
            // Plugged in again, it shows nothing of what it was sent.
            let plugged = surface
                .output
                .as_ref()
                .and_then(|output| ports.plugged_as(&midi_device::PortId(output.clone())));
            if plugged != hosted.plugged.get(&surface.id).cloned() {
                match plugged {
                    Some(plugged) => hosted.plugged.insert(surface.id.clone(), plugged),
                    None => hosted.plugged.remove(&surface.id),
                };
                refreshed.push(surface.id.clone());
                hosted.host.refresh(&surface.id);
            }
            let Some(input) = &surface.input else { continue };
            if hosted.heard.contains_key(&surface.id) {
                continue;
            }
            let (to, heard) = std::sync::mpsc::channel();
            if ports.listen(&midi_device::PortId(input.clone()), to).is_ok() {
                hosted.heard.insert(surface.id.clone(), heard);
            }
        }
        drop(hosted);
        for id in refreshed {
            self.release_surface(&id);
        }
    }

    fn release_surface(&self, id: &str) {
        let held: Vec<_> = self
            .writing
            .faders
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extract_if(.., |(surface, _), _| surface == id)
            .map(|(_, touch)| touch)
            .collect();
        for touch in held {
            let _ = self.surface_write(automation_writing::WritingAction::EndTouch { touch, at: None });
        }
    }

    fn surface_write(&self, action: automation_writing::WritingAction) -> Vec<actions::Refusal> {
        self.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::AutomationWriting(action),
        })
        .err()
        .into_iter()
        .collect()
    }

    /// What `bytes` from surface `surface` do: each call it makes run
    /// through the dispatch every front end uses. The refusals, if any.
    pub fn surface_bytes(&self, surface: &str, bytes: &[u8]) -> Vec<actions::Refusal> {
        let state = self.project.state();
        use automation_writing::WritingAction;
        use surface_host::wire;
        let gesture = wire::gesture(bytes);
        let (calls, target) = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            let calls = hosted.host.input(surface, bytes, &state);
            let target = match gesture {
                Some(wire::Gesture::Touched { strip, touched: true }) => hosted.host.volume_touch(surface, strip, &state),
                _ => None,
            };
            (calls, target)
        };
        let faders = || self.writing.faders.lock().unwrap_or_else(PoisonError::into_inner);
        let key = |strip| (surface.to_owned(), strip);
        if let Some(wire::Gesture::Touched { strip, touched }) = gesture {
            let id = key(strip);
            if !touched {
                let held = faders().remove(&id);
                if let Some(touch) = held {
                    return self.surface_write(WritingAction::EndTouch { touch, at: None });
                }
            } else if !faders().contains_key(&id) {
                let holder = match target {
                    Some(surface_host::Volume::Track(track)) => parameters::Holder::Track(track.0),
                    Some(surface_host::Volume::Master) => parameters::Holder::Master,
                    _ => return Vec::new(),
                };
                let address = parameters::Address::new(holder, parameters::ParameterId::from(parameters::strip::VOLUME));
                match self.begin_surface_ride(address) {
                    Ok(Some(touch)) => {
                        faders().insert(id, touch);
                    }
                    Ok(None) => {}
                    Err(why) => return vec![why],
                }
            }
            return Vec::new();
        }
        if let Some((strip, value)) = wire::fader(bytes) {
            let held = faders().get(&key(strip)).copied();
            if let Some(touch) = held {
                return self.surface_write(WritingAction::TouchValue { touch, value, at: None });
            }
        }
        calls
            .into_iter()
            .filter_map(|call| {
                let action = match actions::Action::from_value(call.to_value()) {
                    Ok(action) => action,
                    Err(why) => return Some(actions::Refusal::Action(why)),
                };
                self.run(actions::Request {
                    by: session::Author::LOCAL,
                    action,
                })
                .err()
            })
            .collect()
    }

    /// What surface `surface` must be sent to show the project now: only
    /// what changed since it was last sent.
    pub fn surface_feedback(&self, surface: &str) -> Vec<Vec<u8>> {
        let state = self.project.state();
        self.surfaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .host
            .feedback(surface, &state)
    }

    /// What surface `surface`'s meters must show at `now_us`: each strip's
    /// track's peak now (the louder side), from the engine's strip meters;
    /// nothing between the host's meter frames (10 a second) or while no
    /// level rose.
    pub fn surface_meters(&self, surface: &str, now_us: u64) -> Vec<Vec<u8>> {
        let state = self.project.state();
        let levels = self.levels();
        let peak = |track: TrackId| levels.track(track).map(|l| f64::from(l.peak_left.max(l.peak_right)));
        self.surfaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .host
            .meters(surface, &state, now_us, peak)
    }

    /// Once every few milliseconds, from the app's control loop: what
    /// every surface said, run; what each must show, sent.
    pub fn surface_tick(&self) {
        use midi_device::MidiDevice as _;
        // What plug-ins' own editors did, and quiet controllers, to the writer (automation 08).
        self.writing_tick();
        let heard: Vec<(String, Vec<Vec<u8>>)> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted
                .heard
                .iter()
                .map(|(id, from)| (id.clone(), from.try_iter().map(|(_, bytes)| bytes).collect()))
                .collect()
        };
        for (id, messages) in &heard {
            for bytes in messages {
                for refused in self.surface_bytes(id, bytes) {
                    tracing::debug!(surface = %id, %refused, "a surface's call was refused");
                }
            }
        }
        let Some(ports) = self.midi_ports() else { return };
        let outputs: Vec<(String, String)> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted
                .host
                .surfaces()
                .all()
                .iter()
                .filter_map(|s| s.output.clone().map(|out| (s.id.clone(), out)))
                .collect()
        };
        let now_us = ports.clock().now_us();
        for (id, output) in outputs {
            for message in self.surface_feedback(&id).into_iter().chain(self.surface_meters(&id, now_us)) {
                let _ = ports.send(midi_device::PortId(output.clone()), message);
            }
        }
    }
}

/// The MIDI ports, once open, and the settings asked for before.
#[derive(Default)]
pub(crate) struct MidiHost {
    pub(crate) ports: Option<Arc<midi_ports::MidiPorts>>,
    pub(crate) pending: midi_device::MidiState,
    /// The ports there were when the tracks were last routed.
    routed: Vec<midi_device::PortInfo>,
}

impl MidiHost {
    pub(crate) fn state(&self) -> midi_device::MidiState {
        use midi_device::MidiDevice as _;
        self.ports.as_ref().map_or_else(|| self.pending.clone(), |ports| ports.state())
    }
}

/// The input slot a track's MIDI input device comes in on, once it has
/// been on: the port the track keeps, wherever it's listed, or where it
/// keeps none (`port`) the hardware input at its number
/// (`mixer::Input::Midi`'s); or the virtual keyboard. A port unplugged
/// still has the slot it had, which nothing else is ever given.
pub(crate) fn input_slot(ports: &midi_ports::MidiPorts, device: u8, port: Option<&mixer::MidiPort>) -> Option<usize> {
    let id = if device == mixer::VIRTUAL_KEYBOARD {
        midi_device::VIRTUAL_KEYBOARD.into()
    } else {
        let listed = listed_ports(&ports.listed());
        listed.input(device, port).or(port)?.id.clone()
    };
    ports.input_slot(&midi_device::PortId(id))
}

/// The hardware in `state` as the mixer finds a track's ports in it: each
/// way in the order devices are numbered ([`midi_device::MidiState::device`]).
pub(crate) fn listed_ports(state: &midi_device::MidiState) -> mixer::ListedPorts {
    let ports = |direction| {
        state
            .devices(direction)
            .map(|port| mixer::MidiPort::new(port.id.0.clone(), port.name.clone()))
            .collect()
    };
    mixer::ListedPorts {
        inputs: ports(midi_device::Direction::Input),
        outputs: ports(midi_device::Direction::Output),
    }
}

/// Every setting in `state` as the actions that make it.
pub(crate) fn settings_of(state: &midi_device::MidiState) -> Vec<midi_device::MidiDeviceAction> {
    use midi_device::MidiDeviceAction as A;
    let mut actions = Vec::new();
    for (port, input) in &state.inputs {
        actions.push(A::SetInputChannels {
            port: port.clone(),
            channels: input.channels,
        });
        actions.push(A::MapInputChannel {
            port: port.clone(),
            to: input.map_to,
        });
        actions.push(A::SetInputSync {
            port: port.clone(),
            clock: input.clock,
            transport: input.transport,
        });
        actions.push(A::EnableInput {
            port: port.clone(),
            enabled: input.enabled,
        });
    }
    for (port, output) in &state.outputs {
        actions.push(A::SetOutputSync {
            port: port.clone(),
            clock: output.clock,
            transport: output.transport,
        });
        actions.push(A::EnableOutput {
            port: port.clone(),
            enabled: output.enabled,
        });
    }
    actions
}
