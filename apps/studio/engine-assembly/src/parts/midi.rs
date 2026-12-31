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
            let opened = midi.ports.as_ref().map_or(0, |ports| ports.openings());
            let moved = midi.ports.is_some() && (midi.routed != state.ports || midi.opened != opened);
            if moved {
                midi.routed.clone_from(&state.ports);
                midi.opened = opened;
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
            midi.opened = ports.openings();
            midi.ports = Some(ports.clone());
        }
        self.hold_midi();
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
        use control_surface::SurfaceAction as S;
        let surfaces = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            // A network surface whose address can't be had isn't added.
            let socket = match change {
                S::AddSurface { surface } if hosted.host.surfaces().surface(&surface.id).is_none() => network(surface)?,
                _ => None,
            };
            hosted.host.apply(change).map_err(actions::Refusal::ControlSurface)?;
            if let (Some(socket), S::AddSurface { surface }) = (socket, change) {
                hosted.sockets.insert(surface.id.clone(), socket);
            }
            if let S::RemoveSurface { id } = change {
                hosted.heard.remove(id);
                hosted.plugged.remove(id);
                hosted.sockets.remove(id);
                hosted.rides.retain(|(surface, _), _| surface != id);
            }
            let kept = matches!(
                change,
                S::AddSurface { .. }
                    | S::RemoveSurface { .. }
                    | S::MapControl { .. }
                    | S::UnmapControl { .. }
                    | S::SetGuard { .. }
                    | S::HearControl { .. }
            );
            if kept && let Some(path) = &hosted.file {
                // They hold while the engine runs either way.
                if let Err(why) = keep(path, hosted.host.surfaces()) {
                    tracing::warn!(%why, path = %path.display(), "the control surfaces weren't saved");
                }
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

    /// This device's surfaces, as they were left, from `path`: kept there
    /// from now on.
    pub(crate) fn open_surfaces(&self, path: std::path::PathBuf) {
        let read = std::fs::read_to_string(&path).ok();
        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).file = Some(path);
        let Some(text) = read else { return };
        let kept: control_surface::Surfaces = match serde_json::from_str(&text) {
            Ok(kept) => kept,
            Err(why) => {
                tracing::warn!(%why, "the control surfaces kept here weren't read");
                return;
            }
        };
        for surface in kept.all() {
            let add = control_surface::SurfaceAction::AddSurface { surface: surface.clone() };
            if let Err(why) = self.control_surface(&add) {
                tracing::warn!(surface = %surface.id, %why, "a control surface isn't back");
            }
        }
    }

    /// Every control surface, and what waits for a control.
    pub fn control_surfaces(&self) -> control_surface::Surfaces {
        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).host.surfaces().clone()
    }

    /// While something waits for a control on any surface, every input
    /// that's no surface's is heard too: the first with a control moved
    /// becomes one.
    fn hear_for_learning(&self) {
        use control_surface::{SurfaceAction, Wire};
        let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
        let waits = hosted.host.surfaces().learning().is_some_and(|learning| learning.surface.is_none());
        if !waits {
            hosted.ears.clear();
            return;
        }
        let Some(ports) = self.midi_ports() else { return };
        for port in ports.listed().devices(midi_device::Direction::Input) {
            let taken = |surface: &control_surface::Surface| surface.input.as_ref() == Some(&port.id.0);
            if hosted.ears.contains_key(&port.id.0) || hosted.host.surfaces().all().iter().any(taken) {
                continue;
            }
            let (to, heard) = std::sync::mpsc::channel();
            if ports.listen(&port.id, to).is_ok() {
                hosted.ears.insert(port.id.0.clone(), (port.name.clone(), heard));
            }
        }
        let moved = hosted.ears.iter().find_map(|(port, (name, heard))| {
            let mut messages = heard.try_iter().map(|(_, bytes)| bytes);
            let first = messages.find(|bytes| surface_host::wire::is_a_control(bytes))?;
            Some((port.clone(), name.clone(), first))
        });
        let Some((port, name, bytes)) = moved else { return };
        hosted.ears.clear();
        let id = free_id(&name, hosted.host.surfaces());
        drop(hosted);
        let mut surface = surface_host::profile(Wire::Midi, &id, Some(port), None);
        surface.name = name;
        let added = self.run(actions::Request {
            by: session::Author::LOCAL,
            action: SurfaceAction::AddSurface { surface }.into(),
        });
        for refused in added.err().into_iter().chain(self.surface_bytes(&id, &bytes)) {
            tracing::warn!(surface = %id, %refused, "a control wasn't learned");
        }
    }

    /// What has come in for the surfaces on the network.
    fn network_heard(&self) -> Vec<(String, Vec<Vec<u8>>)> {
        let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
        let mut packet = [0; 2_048];
        let mut all = Vec::new();
        for (id, socket) in &hosted.sockets {
            // Its own device only, when it says which.
            let from = hosted
                .host
                .surfaces()
                .surface(id)
                .and_then(|surface| peer(surface.output.as_deref()?));
            let mut heard = Vec::new();
            // So many a look: a flood holds nothing else up.
            for _ in 0..64 {
                let Ok((size, sender)) = socket.recv_from(&mut packet) else { break };
                if from.is_none_or(|from| from.ip() == sender.ip()) {
                    heard.push(packet[..size].to_vec());
                }
            }
            all.push((id.clone(), heard));
        }
        all
    }

    /// Hear every surface on MIDI that isn't heard yet, and turn its
    /// output on.
    pub(crate) fn listen_surfaces(&self) {
        use midi_device::MidiDevice as _;
        let Some(ports) = self.midi_ports() else { return };
        let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
        let surfaces: Vec<control_surface::Surface> = hosted.host.surfaces().all().to_vec();
        let mut refreshed = Vec::new();
        for surface in surfaces.into_iter().filter(|surface| surface.wire != control_surface::Wire::Osc) {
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
        self.surfaces
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .rides
            .retain(|(surface, _), _| surface != id);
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
    /// through the dispatch every front end uses, a strip's control moving
    /// its groups as the mixer's own does. The refusals, if any.
    pub fn surface_bytes(&self, surface: &str, bytes: &[u8]) -> Vec<actions::Refusal> {
        let gestures = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted.host.hear(surface, bytes)
        };
        gestures.iter().flat_map(|gesture| self.surface_gesture(surface, gesture)).collect()
    }

    fn surface_gesture(&self, surface: &str, gesture: &surface_host::wire::Gesture) -> Vec<actions::Refusal> {
        use automation_writing::WritingAction;
        use surface_host::wire::{Gesture, on_strip};
        let state = self.project.state();
        let seen = self.surface_sees(surface, &state);
        let control = gesture.control();
        let key = (surface.to_owned(), on_strip(control).map_or(8, |(_, strip)| strip));
        let faders = || self.writing.faders.lock().unwrap_or_else(PoisonError::into_inner);
        let (call, ride) = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            let call = hosted.host.call(surface, gesture, &seen);
            let ride = match gesture {
                Gesture::Touched { touched: true, .. } => hosted.host.ride(surface, control, &state),
                Gesture::Moved { .. } => hosted.rides.get(&key).cloned(),
                _ => None,
            };
            (call, ride)
        };
        match gesture {
            Gesture::Touched { touched: false, .. } => {
                self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).rides.remove(&key);
                let held = faders().remove(&key);
                return held.map_or_else(Vec::new, |touch| self.surface_write(WritingAction::EndTouch { touch, at: None }));
            }
            Gesture::Touched { .. } => {
                let Some(ride) = ride.filter(|_| !faders().contains_key(&key)) else {
                    return Vec::new();
                };
                let parameter = match ride.what {
                    control_surface::Shows::Pan => parameters::strip::PAN,
                    _ => parameters::strip::VOLUME,
                };
                match self.begin_surface_ride(parameters::Address::new(holder(ride.strip), parameter)) {
                    Ok(Some(touch)) => {
                        faders().insert(key.clone(), touch);
                        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).rides.insert(key, ride);
                    }
                    Ok(None) => {}
                    Err(why) => return vec![why],
                }
                return Vec::new();
            }
            Gesture::Moved { control, pos } if control == "master" || control.starts_with("fader") => {
                let held = faders().get(&key).copied();
                if let (Some(touch), Some(ride)) = (held, ride) {
                    let value = match (surface_host::value_at(Some(&ride.what), *pos), ride.what) {
                        (value, control_surface::Shows::Pan) => value,
                        (value, _) => self.envelope_of_fader(&state, ride.strip, value),
                    };
                    return self.surface_write(WritingAction::TouchValue { touch, value, at: None });
                }
            }
            Gesture::Moved { .. } | Gesture::Turned { .. } | Gesture::Pressed { .. } | Gesture::Switched { .. } => {}
        }
        call.map_or_else(Vec::new, |call| self.surface_call(&state, call))
    }

    /// A surface's `call` run.
    fn surface_call(&self, state: &project::ProjectState, call: action_call::Call) -> Vec<actions::Refusal> {
        use automation_writing::WritingAction;
        let action = match actions::Action::from_value(call.to_value()) {
            Ok(actions::Action::Mixer(moved)) => {
                if let Some((address, value)) = self.unheld_ride(state, &moved) {
                    return self.surface_write(WritingAction::UntouchedValue { address, value, at: None });
                }
                let Some(grouped) = self.under_its_envelope(state, moved) else {
                    return Vec::new();
                };
                // With its groups, as the same control in the mixer.
                if state.groups.ganged(&state.mixer, &grouped).len() > 1 {
                    project::Gesture::Gang { grouped }.into()
                } else {
                    grouped.into()
                }
            }
            // The window's own: its keymap's commands, its selection, and a save that may ask where.
            Ok(
                action @ (actions::Action::Command(_)
                | actions::Action::Timeline(_)
                | actions::Action::ProjectFile(project_file::ProjectFileAction::SaveSession { .. })),
            ) => {
                let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
                hosted.for_window.push((std::time::Instant::now(), action));
                return Vec::new();
            }
            Ok(action) => action,
            Err(why) => return vec![actions::Refusal::Action(why)],
        };
        let by = session::Author::LOCAL;
        self.run(actions::Request { by, action }).err().into_iter().collect()
    }

    /// What the surfaces' buttons asked of the window since it last took
    /// them: its frame runs them. One it took too long to come for is
    /// dropped (a recording never starts by itself later).
    pub fn asked_of_the_window(&self) -> Vec<actions::Action> {
        let asked = {
            let mut hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut hosted.for_window)
        };
        let fresh = |(at, action): (std::time::Instant, _)| (at.elapsed() < FOR_WINDOW).then_some(action);
        asked.into_iter().filter_map(fresh).collect()
    }

    /// The show as its buttons' lights say it.
    fn show_on_surfaces(&self, state: &project::ProjectState) -> surface_host::lights::Show {
        use setlist::SetPerformer as _;
        use transport::Transport as _;
        let sent = self.transport.sent();
        let seconds = sent.rate.seconds(sent.position_at(self.transport.now())).0;
        let set = self.set().and_then(|set| set.performer.performance());
        surface_host::lights::Show {
            seconds,
            playing: sent.playing,
            recording: self.recorder_state().recording(),
            looping: sent.looping,
            metronome: sent.metronome,
            live: set.as_ref().is_some_and(|set| set.live),
            vamping: set.as_ref().is_some_and(|set| set.vamping.is_some()),
            pad: set.as_ref().is_some_and(|set| set.pad.on),
            queued: set.and_then(|set| set.queued).map(|queued| queued.to),
            on_the_beat: state.tempo.beats_at(time::Seconds(seconds)).0.rem_euclid(1.0) < 0.5,
        }
    }

    /// The surfaces told the time and how the show is, and the buttons held
    /// long enough done.
    fn surfaces_told(&self) {
        let hosted = || self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
        if hosted().host.surfaces().all().is_empty() {
            return;
        }
        let state = self.project.state();
        let show = self.show_on_surfaces(&state);
        let due = {
            let mut hosted = hosted();
            hosted.host.sees(show);
            hosted.for_window.retain(|(at, _)| at.elapsed() < FOR_WINDOW);
            hosted.host.held_long()
        };
        for (id, call) in due {
            for refused in self.surface_call(&state, call) {
                tracing::debug!(surface = %id, %refused, "a surface's call was refused");
            }
        }
    }

    /// What moved a strip's control with nothing saying a hand is on it (a
    /// knob, an encoder, a button), where that's written as it plays: its
    /// parameter, and the value for its envelope. The writer lets go of it
    /// by itself, a moment after the last.
    fn unheld_ride(&self, state: &project::ProjectState, moved: &mixer::MixerAction) -> Option<(parameters::Address, f64)> {
        use mixer::MixerAction as M;
        use parameters::strip::{MUTE, PAN, VOLUME};
        let (id, parameter, value) = match *moved {
            M::SetVolume { id, gain } => (id, VOLUME, self.envelope_of_fader(state, id, gain)),
            M::SetPan { id, pan } => (id, PAN, pan),
            M::SetMute { id, muted } => (id, MUTE, f64::from(muted)),
            _ => return None,
        };
        let address = parameters::Address::new(holder(id), parameter);
        self.is_written(state, &address).then_some((address, value))
    }

    /// What strip `id`'s volume envelope is where its fader shows `shown`:
    /// what the strip's own level leaves of it. All of it with none yet
    /// (its first ride makes one, and puts the level at 0 dB).
    fn envelope_of_fader(&self, state: &project::ProjectState, id: mixer::StripId, shown: f64) -> f64 {
        let own = control_surface::strip_of(state, id).gain;
        let plays = self.envelope_at(state, &parameters::Address::new(holder(id), parameters::strip::VOLUME));
        if plays.is_some_and(|(_, first)| !first) && own > 0.0 {
            shown / own
        } else {
            shown
        }
    }

    /// `moved` as the strip's own value that shows it, where an envelope
    /// plays: a fader's is what its envelope leaves of it. None where none
    /// does (an envelope at silence, or a pan its envelope places).
    fn under_its_envelope(&self, state: &project::ProjectState, moved: mixer::MixerAction) -> Option<mixer::MixerAction> {
        use mixer::MixerAction as M;
        let envelope = |id, parameter| {
            let at = self.envelope_at(state, &parameters::Address::new(holder(id), parameter));
            at.map(|(value, _)| value)
        };
        match moved {
            M::SetVolume { id, gain } => match envelope(id, parameters::strip::VOLUME) {
                Some(envelope) => (envelope > 0.0).then(|| M::SetVolume {
                    id,
                    gain: (gain / envelope).min(mixer::MAX_GAIN),
                }),
                None => Some(M::SetVolume { id, gain }),
            },
            M::SetPan { id, .. } if envelope(id, parameters::strip::PAN).is_some() => None,
            other => Some(other),
        }
    }

    /// What the envelope of `address` is played at now, or a hand holds it
    /// at, and whether it's its first, the song having none of it yet. None
    /// where it moves nothing: none there, or in trim/read, where a fader
    /// stays where it's put.
    fn envelope_at(&self, state: &project::ProjectState, address: &parameters::Address) -> Option<(f64, bool)> {
        use transport::Transport as _;
        let envelope = state.automation.on(address).filter(|envelope| state.plays(envelope));
        let mut under_way = Vec::new();
        self.writing.writer.under_way(&mut under_way);
        if let Some(held) = under_way.iter().find(|one| one.address == *address).and_then(|one| one.held) {
            return Some((held, envelope.is_none()));
        }
        let envelope = envelope.filter(|_| state.mode_for(address) != automation::Mode::TrimRead)?;
        let playing = self.transport.sent();
        let at = playing.rate.seconds(playing.position_at(self.transport.now())).0;
        let mut points = automation::flatten_in_seconds(envelope, &state.automation_items, &state.tempo);
        for point in &mut points {
            point.value = envelope.scaling.to_curve(point.value);
        }
        Some((envelope.scaling.gain(curve::value_at(&points, at)?), false))
    }

    /// `state` as surface `surface` shows it: its strips' faders and pans
    /// where their envelopes play them now, as the mixer's own are.
    fn surface_sees<'a>(&self, surface: &str, state: &'a project::ProjectState) -> std::borrow::Cow<'a, project::ProjectState> {
        use mixer::{MixerAction, StripId};
        use std::borrow::Cow;
        let strips: std::collections::BTreeSet<StripId> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(surface) = hosted.host.surfaces().surface(surface) else {
                return Cow::Borrowed(state);
            };
            let on = |mapping: &control_surface::Mapping| surface.acts_on(mapping, &mapping.control, state).ok().flatten();
            surface.mappings.iter().filter_map(on).collect()
        };
        let moved = strips.into_iter().flat_map(|id| {
            let at = |parameter| self.envelope_at(state, &parameters::Address::new(holder(id), parameter));
            let fader = at(parameters::strip::VOLUME).map(|(envelope, first)| {
                let gain = if first {
                    envelope
                } else {
                    envelope * control_surface::strip_of(state, id).gain
                };
                let gain = gain.min(mixer::MAX_GAIN);
                MixerAction::SetVolume { id, gain }
            });
            let pan = at(parameters::strip::PAN).map(|(pan, _)| MixerAction::SetPan { id, pan });
            fader.into_iter().chain(pan)
        });
        // Copied only when an envelope moves something: this is asked for many times a second.
        let mut seen = Cow::Borrowed(state);
        for moved in moved {
            // A fader that's locked shows its own level.
            if let Ok(mixer) = seen.mixer.apply(&seen.tracks, &moved) {
                seen.to_mut().mixer = mixer;
            }
        }
        seen
    }

    /// What surface `surface` must be sent to show the project now: only
    /// what changed since it was last sent.
    pub fn surface_feedback(&self, surface: &str) -> Vec<Vec<u8>> {
        let state = self.project.state();
        let state = self.surface_sees(surface, &state);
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
        self.hear_for_learning();
        let now_us = u64::try_from(self.surfaces_since.elapsed().as_micros()).unwrap_or(u64::MAX);
        self.surfaces.lock().unwrap_or_else(PoisonError::into_inner).host.clock(now_us);
        for (id, messages) in heard.iter().chain(&self.network_heard()) {
            for bytes in messages {
                for refused in self.surface_bytes(id, bytes) {
                    tracing::debug!(surface = %id, %refused, "a surface's call was refused");
                }
            }
        }
        self.surfaces_told();
        self.show_on_the_network();
        let Some(ports) = self.midi_ports() else { return };
        let outputs: Vec<(String, String)> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            hosted
                .host
                .surfaces()
                .all()
                .iter()
                .filter(|s| s.wire != control_surface::Wire::Osc)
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

    /// What changed, sent to each surface on the network that has said
    /// where it is.
    fn show_on_the_network(&self) {
        let shown: Vec<(String, std::net::SocketAddr)> = {
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            let on = |id: &String| peer(hosted.host.surfaces().surface(id)?.output.as_deref()?);
            hosted.sockets.keys().filter_map(|id| Some((id.clone(), on(id)?))).collect()
        };
        let now_us = u64::try_from(self.surfaces_since.elapsed().as_micros()).unwrap_or(u64::MAX);
        for (id, to) in shown {
            let packets: Vec<_> = self
                .surface_feedback(&id)
                .into_iter()
                .chain(self.surface_meters(&id, now_us))
                .collect();
            let hosted = self.surfaces.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(socket) = hosted.sockets.get(&id) else { continue };
            for packet in packets {
                // One lost is the network's: what changes next is sent anyway.
                let _ = socket.send_to(&packet, to);
            }
        }
    }
}

/// How long what a surface's button asks of the window waits for it.
const FOR_WINDOW: std::time::Duration = std::time::Duration::from_secs(1);

/// Whose strip `id` is, as its parameters say.
fn holder(id: mixer::StripId) -> parameters::Holder {
    match id {
        mixer::StripId::Track(track) => parameters::Holder::Track(track.0),
        mixer::StripId::Master(_) => parameters::Holder::Master,
    }
}

/// Where a network surface is sent to: `192.168.1.20:9001`.
fn peer(address: &str) -> Option<std::net::SocketAddr> {
    address.parse().ok()
}

/// The socket a network surface is heard on: its `input`, an address of
/// this computer (`127.0.0.1:9000`, or `0.0.0.0:9000` for the whole network).
fn network(surface: &control_surface::Surface) -> Result<Option<std::net::UdpSocket>, actions::Refusal> {
    let Some(address) = surface.input.as_ref().filter(|_| surface.wire == control_surface::Wire::Osc) else {
        return Ok(None);
    };
    let refused = || actions::Refusal::ControlSurface(control_surface::SurfaceError::NoAddress { address: address.clone() });
    if surface.output.as_deref().is_some_and(|output| peer(output).is_none()) {
        return Err(refused());
    }
    let at = peer(address).ok_or_else(refused)?;
    let socket = std::net::UdpSocket::bind(at).map_err(|_| refused())?;
    socket.set_nonblocking(true).map_err(|_| refused())?;
    Ok(Some(socket))
}

/// `surfaces` in the file at `path`: whole, or as it was.
fn keep(path: &std::path::Path, surfaces: &control_surface::Surfaces) -> std::io::Result<()> {
    let text = serde_json::to_string_pretty(surfaces).map_err(std::io::Error::other)?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let beside = path.with_extension("json.new");
    std::fs::write(&beside, text)?;
    std::fs::rename(&beside, path)
}

/// `name`, or with a number after it when a surface is called that.
fn free_id(name: &str, surfaces: &control_surface::Surfaces) -> String {
    let numbered = (2..).map(|n| format!("{name} {n}"));
    let mut ids = std::iter::once(name.to_owned()).chain(numbered);
    ids.find(|id| surfaces.surface(id).is_none()).expect("one of them is free")
}

/// The MIDI ports, once open, and the settings asked for before.
#[derive(Default)]
pub(crate) struct MidiHost {
    pub(crate) ports: Option<Arc<midi_ports::MidiPorts>>,
    pub(crate) pending: midi_device::MidiState,
    /// The ports there were when the tracks were last routed.
    routed: Vec<midi_device::PortInfo>,
    /// How many times an output had been opened then: one opened since has
    /// a synth behind it that knows nothing.
    opened: u32,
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
        actions.push(A::SetPatchLead {
            port: port.clone(),
            ms: output.patch_lead_ms,
        });
        actions.push(A::EnableOutput {
            port: port.clone(),
            enabled: output.enabled,
        });
    }
    actions
}
