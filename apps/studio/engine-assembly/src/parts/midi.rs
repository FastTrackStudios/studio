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
            Action::MidiDevice(change) => self.midi_device(change).map(|state| answer(serde_json::to_value(state))),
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
    /// the settings waiting for them).
    pub fn midi_state(&self) -> midi_device::MidiState {
        self.midi.lock().unwrap_or_else(PoisonError::into_inner).state()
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
        self.mix
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .live
            .follow(&self.project.state());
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
            }
            hosted.host.surfaces().clone()
        };
        if matches!(change, control_surface::SurfaceAction::AddSurface { .. }) {
            self.listen_surfaces();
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
        for surface in surfaces {
            if let Some(output) = &surface.output {
                let _ = ports.execute(midi_device::MidiDeviceAction::EnableOutput {
                    port: midi_device::PortId(output.clone()),
                    enabled: true,
                });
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
    }

    /// What `bytes` from surface `surface` do: each call it makes run
    /// through the dispatch every front end uses. The refusals, if any.
    pub fn surface_bytes(&self, surface: &str, bytes: &[u8]) -> Vec<actions::Refusal> {
        let state = self.project.state();
        let calls = self
            .surfaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .host
            .input(surface, bytes, &state);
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
}

impl MidiHost {
    pub(crate) fn state(&self) -> midi_device::MidiState {
        use midi_device::MidiDevice as _;
        self.ports.as_ref().map_or_else(|| self.pending.clone(), |ports| ports.state())
    }
}

/// The input slot a track's MIDI device number (`mixer::Input::Midi`'s)
/// comes in on, once it has been on: the n-th hardware input
/// ([`midi_device::MidiState::device`]) or the virtual keyboard.
pub(crate) fn input_slot(ports: &midi_ports::MidiPorts, device: u8) -> Option<usize> {
    let port = if device == mixer::VIRTUAL_KEYBOARD {
        midi_device::PortId(midi_device::VIRTUAL_KEYBOARD.into())
    } else {
        ports
            .listed()
            .device(midi_device::Direction::Input, usize::from(device))?
            .id
            .clone()
    };
    ports.input_slot(&port)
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
