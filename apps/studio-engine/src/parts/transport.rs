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
                    TransportAction::Seek { .. } | TransportAction::SeekNow { .. } | TransportAction::LocateOnBlock { .. } => Some(automation_writing::Transport::Locate),
                    _ => None,
                };
                if let Some(moved) = moved {
                    self.writer_heard(moved);
                }
                Ok(None)
            }
            // Keeping time with the outside over MIDI.
            Action::TransportLink(change) => self.transport_link(change).map(|link| answer(serde_json::to_value(link))),
            Action::Read(actions::read::ReadAction::GetFollowing) => Ok(answer(serde_json::to_value(self.following()))),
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
        self.listen_osc(match &link.mode {
            Mode::Follow { source: Source::Osc { port } } => Some(*port),
            _ => None,
        });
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
        mix.following = follow.is_some();
        mix.follow(&self.project.state());
    }

    /// Once every few milliseconds, from a control loop (the window's, or
    /// `engine serve`'s): what the followed clock said, where that is (the
    /// outside arrangement's song and place, through its tempo map), and
    /// the transport moved to keep with it (a start or stop, a locate past
    /// a frame, a song of the setlist gone to). Never the tempo: that's the
    /// song's. `now_us` is the MIDI ports' clock.
    pub fn link_tick(&self, now_us: u64) {
        use transport_link::{Following, Mode, Place, Source};
        let (heard, link) = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            let Mode::Follow { source: source @ (Source::MidiClock { .. } | Source::Mtc { .. } | Source::Osc { .. }) } = host.link.mode.clone() else {
                host.following = Following::default();
                return;
            };
            let messages: Vec<(u64, Vec<u8>)> = host.heard.as_ref().map(|from| from.try_iter().collect()).unwrap_or_default();
            for (at, bytes) in &messages {
                match source {
                    Source::Mtc { .. } => host.mtc.message(*at, bytes),
                    Source::Osc { .. } => host.osc.packet(*at, bytes),
                    _ => host.clock.message(*at, bytes),
                }
            }
            let heard = match source {
                Source::Mtc { .. } => host.mtc.heard(now_us),
                Source::Osc { .. } => host.osc.heard(now_us),
                _ => host.clock.heard(now_us),
            };
            (heard, host.link.clone())
        };
        let mtc = matches!(link.mode, Mode::Follow { source: Source::Mtc { .. } });
        let osc = matches!(link.mode, Mode::Follow { source: Source::Osc { .. } });
        // Where the heard position is: a place of the outside arrangement,
        // or with none, the song's own time (timecode less the offset, or
        // beats through the song's tempo map).
        let place = heard.position.map(|position| match (&link.arrangement, mtc) {
            (Some(arrangement), true) => arrangement.place_seconds(link.song_seconds(position), heard.note),
            (Some(arrangement), false) => arrangement.place_beats(position, heard.note, heard.wrapped),
            (None, true) => Place::Song { entry: 0, seconds: link.song_seconds(position) },
            (None, false) => Place::Song { entry: 0, seconds: self.project.state().tempo.seconds_at(time::Beats(position)).0 },
        });
        let target = match place {
            Some(Place::Song { entry, seconds }) => {
                if link.arrangement.is_some() {
                    self.follow_entry(entry, seconds);
                }
                Some(seconds)
            }
            Some(Place::Between | Place::Unknown { .. }) | None => None,
        };
        {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            host.following = Following {
                lock: Some(heard.lock),
                playing: heard.playing,
                position: heard.position,
                note: heard.note,
                place: link.arrangement.as_ref().and(place),
            };
        }
        let ours = midi_sync::Ours { playing: self.transport.sent().playing, seconds: self.heading() };
        // A frame of timecode; for clock, a tick at 120 bpm; for OSC (its
        // place exact, its clock mapped onto ours), what drift between the
        // two machines' audio clocks builds up in a few minutes.
        let tolerance = match (mtc, osc) {
            (true, _) => 1.0 / link.frame_rate.fps(),
            (_, true) => OSC_TOLERANCE_SECONDS,
            _ => 60.0 / 120.0 / f64::from(midi_sync::PPQN),
        };
        for action in midi_sync::follow(&heard, target, ours, tolerance) {
            // A move refused (the queue full) is asked again next tick.
            let _ = match action {
                // The outside player stopped: in place, where it says. The
                // device's stop behaviour (back where play started) is for
                // a person's stop.
                transport::TransportAction::Stop => {
                    use transport::Transport as _;
                    self.transport.execute(action).map_err(|_| ())
                }
                _ => self.move_transport(action).map_err(|_| ()),
            };
        }
    }

    /// Hear OSC on UDP `port` (all addresses of this machine), or nothing:
    /// a thread of its own stamps each packet by the clock `link_tick` is
    /// handed and passes it on as the MIDI ports pass theirs. A port
    /// already heard is left; another stops the one before.
    fn listen_osc(&self, port: Option<u16>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        if host.osc_listening.as_ref().map(|(heard, _)| *heard) == port {
            return;
        }
        if let Some((_, stop)) = host.osc_listening.take() {
            stop.store(true, Ordering::Release);
            // A MIDI port's, when one is listened to now, stays.
            if host.listening.is_none() {
                host.heard = None;
            }
        }
        host.osc = midi_sync::osc::OscFollower::new();
        let Some(port) = port else { return };
        let clock = self.midi_ports().map_or_else(|| self.midi_clock.clone(), |ports| ports.clock().clone());
        let stop = Arc::new(AtomicBool::new(false));
        let (to, heard) = std::sync::mpsc::channel();
        let stopping = stop.clone();
        let spawned = std::thread::Builder::new().name("transport link osc".into()).spawn(move || {
            // The port may still be the last listener's for a moment.
            let socket = (0..50).find_map(|_| {
                let bound = std::net::UdpSocket::bind(("0.0.0.0", port));
                if bound.is_err() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                bound.ok()
            });
            let Some(socket) = socket else {
                tracing::warn!(port, "the OSC port won't open: nothing is followed");
                return;
            };
            let _ = socket.set_read_timeout(Some(std::time::Duration::from_millis(100)));
            let mut buffer = [0u8; 1_536];
            while !stopping.load(Ordering::Acquire) {
                if let Ok(size) = socket.recv(&mut buffer)
                    && to.send((clock.now_us(), buffer[..size].to_vec())).is_err()
                {
                    return;
                }
            }
        });
        match spawned {
            Ok(_) => {
                host.heard = Some(heard);
                host.osc_listening = Some((port, stop));
            }
            Err(why) => tracing::warn!(%why, "no thread to hear OSC on: nothing is followed"),
        }
    }

    /// Where the playhead is going: a locate under way's target (where it
    /// will be when it lands, on the clock now), else where it is. What
    /// following compares with, so a locate isn't asked twice.
    pub(crate) fn heading(&self) -> f64 {
        use transport::Transport as _;
        let state = self.transport.sent();
        let now = self.transport.now();
        match state.locating.filter(|locate| now < locate.at) {
            Some(locate) => {
                let early = i64::try_from(locate.at - now).unwrap_or(i64::MAX);
                state.rate.seconds(time::Samples(locate.to.0 - early)).0
            }
            None => self.playhead(),
        }
    }

    /// What following an outside clock reads now (locked, riding, lost;
    /// where it says; the song note; the place): for a screen or an agent.
    pub fn following(&self) -> transport_link::Following {
        self.link.lock().unwrap_or_else(PoisonError::into_inner).following
    }

    /// The setlist open goes to `entry` when it's another song: its
    /// session (made ready) swapped in, landing on `seconds` of it (where
    /// the outside player is), its graph and the playhead on one block.
    fn follow_entry(&self, entry: u64, seconds: f64) {
        use setlist::{EntryId, PerformAction, SetPerformer as _};
        let Some(performer) = self.performer() else { return };
        let Some(performance) = performer.performance() else { return };
        if performance.current != EntryId(entry) {
            *self.switch_to.lock().unwrap_or_else(PoisonError::into_inner) = Some(seconds);
            // Refused (not a song here): the place still follows within
            // what's loaded; the state shows the entry asked for.
            let _ = performer.perform(PerformAction::GoToSong { entry: EntryId(entry) });
            self.switch_to.lock().unwrap_or_else(PoisonError::into_inner).take();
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

/// Following OSC, the playhead is moved when it's off by more than this:
/// 3 ms. Where Live is, is known to a quarter of a millisecond (its own
/// stamps, mapped by the least delay), so this is never jitter: it's what
/// 50 ppm between two audio clocks builds up in a minute, or a place taken
/// while the clock mapping was still young (after a dropout), put right.
pub(crate) const OSC_TOLERANCE_SECONDS: f64 = 0.003;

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
    pub(crate) osc: midi_sync::osc::OscFollower,
    pub(crate) heard: Option<std::sync::mpsc::Receiver<(u64, Vec<u8>)>>,
    pub(crate) listening: Option<midi_device::PortId>,
    /// The UDP port OSC is heard on, and its thread's stop.
    pub(crate) osc_listening: Option<(u16, Arc<std::sync::atomic::AtomicBool>)>,
    /// What following read at the last tick.
    pub(crate) following: transport_link::Following,
}

/// The engine's transport as it hands it out: every play, stop and seek,
/// whoever asked (a window, an agent, the setlist, an outside player), is a
/// wide event (`transport.moved`): the song open and its session's
/// document, the players sounding and the songs' players parked ready, and
/// whether it was applied. Two songs heard at once shows as players of more
/// tracks than the song has, or another document than the song's.
pub(crate) struct Heard<T> {
    pub(crate) inner: T,
    pub(crate) session: SessionHistory,
    pub(crate) mix: Arc<Mutex<Mix>>,
}

/// What the event tells of the mix: players sounding (lighting's aside),
/// the tracks they're on, and the songs parked ready.
fn sounding(mix: &Mix) -> (usize, usize, usize) {
    let players: Vec<TrackId> = mix.players.keys().filter(|(_, kind)| *kind != lighting_item::KIND).map(|(track, _)| *track).collect();
    let tracks = players.iter().collect::<std::collections::BTreeSet<_>>().len();
    (players.len(), tracks, mix.ready.len())
}

impl<T: transport::Transport> transport::Transport for Heard<T> {
    fn execute(&self, action: TransportAction) -> Result<(), transport::TransportError> {
        let (moved, seconds) = match action {
            TransportAction::Play => ("play", None),
            TransportAction::Stop => ("stop", None),
            TransportAction::Seek { seconds } | TransportAction::SeekNow { seconds } => ("seek", Some(seconds)),
            _ => return self.inner.execute(action),
        };
        let span = tracing::info_span!(
            "transport.moved",
            transport.action = moved,
            transport.seconds = seconds,
            transport.was_playing = self.inner.sent().playing,
            song.folder = tracing::field::Empty,
            song.document = tracing::field::Empty,
            mix.players = tracing::field::Empty,
            mix.player_tracks = tracing::field::Empty,
            mix.songs_ready = tracing::field::Empty,
            outcome = tracing::field::Empty,
        );
        let _entered = span.enter();
        // Never waiting on either: a move made while one is busy is still told.
        if let Some((document, folder)) = self.session.document_now() {
            span.record("song.folder", folder.as_str());
            span.record("song.document", document);
        }
        if let Ok(mix) = self.mix.try_lock() {
            let (players, tracks, ready) = sounding(&mix);
            span.record("mix.players", players);
            span.record("mix.player_tracks", tracks);
            span.record("mix.songs_ready", ready);
        }
        let result = self.inner.execute(action);
        span.record("outcome", if result.is_ok() { "applied" } else { "refused" });
        result
    }

    fn state(&self) -> transport::TransportState {
        self.inner.state()
    }

    fn sent(&self) -> transport::TransportState {
        self.inner.sent()
    }

    fn now(&self) -> u64 {
        self.inner.now()
    }

    fn states(&self) -> architect::Subscription<transport::TransportState> {
        self.inner.states()
    }
}
