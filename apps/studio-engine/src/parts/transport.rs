//! The transport: moving it, where the playhead is, and keeping time with the outside (the transport link).
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use account::Accounts as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s transport actions (its arms, as they were).
    pub(crate) fn run_transport(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // Stopping while recording ends the recording too (its takes in,
            // one step): a stop never leaves one running.
            Action::Transport(TransportAction::Stop) if self.recorder.state().recording() => self
                .run_recorder(recording::RecorderAction::StopRecording, request.by)
                .map_err(Refusal::Recording),
            Action::Transport(action) => {
                self.move_transport(action.clone()).map_err(Refusal::from)?;
                // The writer hears what the transport did.
                let moved = match action {
                    TransportAction::Play => Some(automation_writing::Transport::Play),
                    TransportAction::Stop => Some(automation_writing::Transport::Stop),
                    TransportAction::Seek { .. } | TransportAction::SeekNow { .. } => Some(automation_writing::Transport::Locate),
                    _ => None,
                };
                if let Some(moved) = moved {
                    self.writer_heard(moved);
                }
                Ok(None)
            }
            // Keeping time with the outside over MIDI.
            Action::TransportLink(change) => self.transport_link(change).map(|link| answer(serde_json::to_value(link))),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Where the transport is, seconds, once what was sent is applied.
    pub(crate) fn playhead(&self) -> f64 {
        use transport::Transport as _;
        let state = self.transport.sent();
        state.rate.seconds(state.position_at(self.transport.now())).0
    }

    /// The link changed by the contract's rule, then followed or led.
    pub(crate) fn transport_link(&self, change: &transport_link::LinkAction) -> Result<transport_link::Link, actions::Refusal> {
        let link = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            host.link = host.link.apply(change).map_err(actions::Refusal::TransportLink)?;
            host.link.clone()
        };
        self.relink();
        Ok(link)
    }

    /// Follow or lead as the link says: hear the port a MIDI clock is
    /// followed from; lead MIDI clock and timecode to their ports from
    /// the graph.
    pub(crate) fn relink(&self) {
        use midi_device::MidiDevice as _;
        use transport_link::{Mode, Output, Source};
        let ports = self.midi_ports();
        let link = self.link.lock().unwrap_or_else(PoisonError::into_inner).link.clone();
        let follow = match &link.mode {
            Mode::Follow { source: Source::MidiClock { port } | Source::Mtc { port } } => Some(midi_device::PortId(port.clone())),
            _ => None,
        };
        {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            if host.listening != follow {
                if let (Some(ports), Some(old)) = (&ports, host.listening.take()) {
                    ports.unlisten(&old);
                }
                host.heard = None;
                host.clock = midi_sync::ClockFollower::new();
                host.mtc = midi_sync::MtcFollower::new();
                if let (Some(ports), Some(port)) = (&ports, &follow) {
                    let (to, heard) = std::sync::mpsc::channel();
                    if ports.listen(port, to).is_ok() {
                        host.heard = Some(heard);
                        host.listening = Some(port.clone());
                    }
                }
            }
        }
        let mut leading = midi_ports::lead::Leading {
            frame_rate: link.frame_rate,
            offset: link.offset,
            ..midi_ports::lead::Leading::NOWHERE
        };
        if let (Mode::Lead { outputs }, Some(ports)) = (&link.mode, &ports) {
            let slot_of = |port: &str| {
                let port = midi_device::PortId(port.to_string());
                let _ = ports.execute(midi_device::MidiDeviceAction::EnableOutput { port: port.clone(), enabled: true });
                ports.output_slot(&port).and_then(|slot| u16::try_from(slot).ok())
            };
            for output in outputs {
                match output {
                    Output::MidiClock { port } => leading.clock = slot_of(port),
                    Output::Mtc { port } => leading.mtc = slot_of(port),
                    Output::Link { .. } | Output::Studio | Output::ArtNet | Output::Ltc { .. } => {}
                }
            }
        }
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.lead.set(leading);
        mix.follow(&self.project.state());
    }

    /// Once every few milliseconds, from the app's control loop: what the
    /// followed clock said, and the transport moved to keep with it (a
    /// start or stop, a locate past a tick or a frame, the tempo).
    /// `now_us` is the MIDI ports' clock.
    pub fn link_tick(&self, now_us: u64) {
        use transport::Transport as _;
        use transport_link::{Mode, Source};
        let (heard, mtc) = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            let messages: Vec<(u64, Vec<u8>)> = host.heard.as_ref().map(|from| from.try_iter().collect()).unwrap_or_default();
            let mtc = matches!(host.link.mode, Mode::Follow { source: Source::Mtc { .. } });
            if !matches!(host.link.mode, Mode::Follow { source: Source::MidiClock { .. } | Source::Mtc { .. } }) {
                return;
            }
            for (at, bytes) in &messages {
                if mtc {
                    host.mtc.message(*at, bytes);
                } else {
                    host.clock.message(*at, bytes);
                }
            }
            let heard = if mtc { host.mtc.heard(now_us) } else { host.clock.heard(now_us) };
            (heard, mtc.then_some(host.link.offset))
        };
        let state = self.transport.sent();
        let seconds = self.playhead();
        let ours = midi_sync::Ours {
            playing: state.playing,
            position: match mtc {
                // Timecode is the outside clock's seconds: ours less the offset.
                Some(offset) => seconds - offset,
                None => seconds * state.bpm / 60.0,
            },
            bpm: state.bpm,
        };
        let actions = match mtc {
            Some(offset) => midi_sync::correction(&heard, ours, 1.0 / 30.0, |outside| outside + offset, false),
            None => {
                let bpm = heard.rate.unwrap_or(state.bpm);
                midi_sync::correction(&heard, ours, midi_sync::LOCATE_BEYOND_BEATS, |beats| beats * 60.0 / bpm, true)
            }
        };
        for action in actions {
            let _ = self.move_transport(action);
        }
    }

    /// Move the transport, and keep where play started: a stop goes back
    /// there when this device's stop behaviour says so.
    pub(crate) fn move_transport(&self, action: transport::TransportAction) -> Result<(), transport::TransportError> {
        use transport::Transport as _;
        // As it will be once what's already sent is applied: a stop right
        // after play is a stop while playing.
        let before = self.transport.sent();
        let here = self.playhead();
        // The transport takes a play rate; the item players read a sample
        // a frame and don't follow one yet: refused rather than heard wrong.
        if let transport::TransportAction::SetPlayRate { rate } = action
            && rate != 1.0
        {
            return Err(transport::TransportError::PlayRateNotPlayed { rate });
        }
        let stopping = matches!(action, transport::TransportAction::Stop) && before.playing;
        let mut started = self.play_started.lock().unwrap_or_else(PoisonError::into_inner);
        let next = transport::play_started(*started, &action, here, before.playing);
        // A locate while playing: what is streamed from disk where it lands
        // is read first, here, so the first blocks there find it.
        if let transport::TransportAction::Seek { seconds } = action
            && before.playing
        {
            self.mix.lock().unwrap_or_else(PoisonError::into_inner).land(seconds);
        }
        self.transport.execute(action)?;
        *started = next;
        if stopping && let Some(back) = transport::after_stop(self.device_settings().transport.stop, *started) {
            self.transport.execute(back)?;
        }
        Ok(())
    }
}

/// Leading over MIDI from the graph.
#[derive(Default)]
pub(crate) struct Lead {
    pub(crate) leading: midi_ports::lead::Leading,
    pub(crate) node: Option<(midi_ports::live::OutId, rtrb::Producer<midi_ports::lead::Leading>)>,
}

impl Lead {
    pub(crate) fn set(&mut self, leading: midi_ports::lead::Leading) {
        self.leading = leading;
        if let Some((_, tell)) = &mut self.node {
            let _ = tell.push(leading);
        }
    }
}

/// The transport link and what follows a clock over MIDI.
#[derive(Default)]
pub(crate) struct LinkHost {
    pub(crate) link: transport_link::Link,
    pub(crate) clock: midi_sync::ClockFollower,
    pub(crate) mtc: midi_sync::MtcFollower,
    pub(crate) heard: Option<std::sync::mpsc::Receiver<(u64, Vec<u8>)>>,
    pub(crate) listening: Option<midi_device::PortId>,
}
