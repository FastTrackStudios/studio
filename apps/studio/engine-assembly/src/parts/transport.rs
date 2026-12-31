//! The transport: moving it, where the playhead is, and keeping time with the outside (the transport link).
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

/// Measured on the control thread, once per edit while playing.
#[derive(Clone, Copy)]
pub(crate) struct PlaybackEnd {
    revision: u64,
    seconds: f64,
    effects: bool,
}

impl PlaybackEnd {
    fn reached(self, start: f64, position: f64, speed: f64, quiet_seconds: f64) -> bool {
        let past = (position - self.seconds) / speed;
        // A dry song stops straight away. Leave a gap between echoes, but
        // bound a feedback loop or live input that never falls silent.
        start < self.seconds && past >= 0.0 && (!self.effects || quiet_seconds >= 1.0 || past >= 10.0)
    }
}

/// How often a song an outside player is in, not here, is asked for again.
const ENTRY_ASKED_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// Where `transport` is, seconds, once what was sent is applied.
pub(crate) fn playhead_of(transport: &(impl Transport + ?Sized)) -> f64 {
    let state = transport.sent();
    state.rate.seconds(state.position_at(transport.now())).0
}

impl Engine {
    /// [`run`](Self::run)'s transport actions (its arms, as they were).
    pub(crate) fn run_transport(&self, action: &actions::Action, request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, Refusal};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // Stopping while recording ends the recording too (its takes in,
            // one step): a stop never leaves one running.
            Action::Transport(TransportAction::Stop) if self.recorder.state().recording() => {
                use transport::Transport as _;
                let stopped = self.run_recorder(recording::RecorderAction::StopRecording, request.by);
                // The song before's recording, just ended as this one plays
                // on; or one that couldn't be stopped as it should.
                if self.transport.sent().playing {
                    self.move_transport(TransportAction::Stop).map_err(Refusal::from)?;
                }
                // Studio a remote: the outside player with it.
                if let Some(sent) = route(&self.link, &self.project, &self.transport, &TransportAction::Stop) {
                    sent.map_err(Refusal::from)?;
                }
                stopped.map_err(Refusal::Recording)
            }
            Action::Transport(action) => {
                // Studio a remote: the outside player moves, and the engine
                // as it's heard to.
                if let Some(sent) = route(&self.link, &self.project, &self.transport, action) {
                    return sent.map(|()| None).map_err(Refusal::from);
                }
                self.move_transport(*action).map_err(Refusal::from)?;
                self.hear_transport();
                Ok(None)
            }
            // Ableton Live by its address, and the Lives on the network.
            Action::TransportLink(transport_link::LinkAction::ConnectAbleton {
                host,
                port,
                listen,
                seconds,
                password,
            }) => self
                .connect_ableton(host, *port, *listen, *seconds, password.as_deref())
                .map(|connected| answer(serde_json::to_value(connected))),
            Action::TransportLink(change @ transport_link::LinkAction::FindAbleton { port, seconds }) => {
                transport_link::Link::default().apply(change).map_err(Refusal::TransportLink)?;
                let ports = transport_link::command_ports(*port);
                let found = ableton_remote::find(&ableton_remote::broadcasts(&ports), std::time::Duration::from_secs_f64(*seconds));
                found
                    .map(|found| answer(serde_json::to_value(found)))
                    .map_err(Refusal::TransportLink)
            }
            // Keeping time with the outside over MIDI.
            Action::TransportLink(change) => self.transport_link(change).map(|link| answer(serde_json::to_value(link))),
            Action::Read(actions::read::ReadAction::GetFollowing) => Ok(answer(serde_json::to_value(self.following()))),
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Where the transport is, seconds, once what was sent is applied.
    pub(crate) fn playhead(&self) -> f64 {
        playhead_of(&*self.transport)
    }

    /// The setlist's follow table was read from `file` (`studio`'s
    /// `follow_table::load`): a follow offset set is saved there.
    pub fn keep_follow_table(&self, file: std::path::PathBuf) {
        self.link.lock().unwrap_or_else(PoisonError::into_inner).table_file = Some(file);
    }

    /// How much later Studio's sound is than the outside player's, both
    /// from the place each plays, seconds: Studio's output latency (the
    /// device's, and the graph's compensated plug-in latency) less the
    /// player's own (the link's follow offset). Following, Studio's
    /// playhead runs this far ahead of the place heard, so the two are
    /// heard together.
    fn heard_later(&self, link: &transport_link::Link, hz: f64) -> f64 {
        let device = self
            .device
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_device()
            .status()
            .latency
            .output_frames;
        let graph = self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.latency();
        f64::from(device.saturating_add(graph)) / hz - link.follow_offset_ms / 1_000.0
    }

    /// The link changed by the contract's rule, then followed or led.
    pub(crate) fn transport_link(&self, change: &transport_link::LinkAction) -> Result<transport_link::Link, actions::Refusal> {
        let (before, link, saving) = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            let before = host.link.clone();
            host.link = host.link.apply(change).map_err(actions::Refusal::TransportLink)?;
            if host.link.commands().is_none() {
                host.asked = None;
            }
            // A follow offset is saved with the setlist's follow table:
            // written below, once the link is let go (the window reads it
            // every frame, and a write may take seconds on a slow drive).
            let saving = matches!(change, transport_link::LinkAction::SetFollowOffset { .. })
                .then(|| host.table_file.clone().zip(host.link.arrangement.clone()))
                .flatten();
            (before, host.link.clone(), saving)
        };
        if let Some((file, table)) = saving
            && let Err(why) = serde_json::to_string_pretty(&table)
                .map_err(std::io::Error::other)
                .and_then(|json| {
                    // Beside it first: a full disk must not leave the table empty.
                    let part = file.with_extension("part");
                    std::fs::write(&part, json)
                        .and_then(|()| std::fs::rename(&part, &file))
                        .inspect_err(|_| _ = std::fs::remove_file(&part))
                })
        {
            tracing::warn!(file = %file.display(), %why, "the follow offset wasn't saved with the follow table");
        }
        if (before.role(), before.detached) != (link.role(), link.detached) {
            // One wide event a mode change: who moves the transport, from what.
            tracing::info!(
                link.role = ?link.role(),
                link.role_was = ?before.role(),
                link.detached = link.detached,
                link.detached_was = before.detached,
                link.source = ?link.mode,
                link.remote = link.remote.as_ref().map(|remote| format!("{}:{}", remote.host, remote.port)),
                link.table_songs = link.arrangement.as_ref().map(|table| table.songs.len()),
                link.asked_by = ?change,
                "transport link mode"
            );
        }
        self.relink();
        Ok(link)
    }

    /// Studio Ableton Live's remote by Live's address
    /// ([`ConnectAbleton`](transport_link::LinkAction::ConnectAbleton)):
    /// follow it over OSC on `listen` (listen only: role follow, never
    /// remote unless `password` unlocks it), and tell its Studio Link where
    /// Studio is until its transport is heard here (locked; the link ticked
    /// from a control loop, as following always is). No `port`: the hello
    /// goes to every one of [`COMMAND_PORTS`](transport_link::COMMAND_PORTS),
    /// and Live's commands port is the one it answers on. Not heard within `seconds`, the
    /// link is as it was. Waits, so never call it from the loop that ticks
    /// the link.
    pub(crate) fn connect_ableton(
        &self,
        host: &str,
        port: Option<u16>,
        listen: u16,
        seconds: f64,
        password: Option<&str>,
    ) -> Result<transport_link::Connected, actions::Refusal> {
        use transport_link::{LinkAction, LinkMode, Lock, Role};
        let password = password.map(String::from);
        let change = LinkAction::ConnectAbleton {
            host: host.to_string(),
            port,
            listen,
            seconds,
            password: password.clone(),
        };
        let before = self.link.lock().unwrap_or_else(PoisonError::into_inner).link.clone();
        // The rule, then Live's address, before anything changes.
        before.apply(&change).map_err(actions::Refusal::TransportLink)?;
        let host = host.trim();
        let ports = transport_link::command_ports(port);
        let live = ableton_remote::live_address(host, ports[0]).map_err(actions::Refusal::TransportLink)?;
        // Looked up once, here: commands never look it up again.
        self.link.lock().unwrap_or_else(PoisonError::into_inner).addresses.found(host, live);
        let lives: Vec<std::net::SocketAddr> = ports.iter().map(|port| std::net::SocketAddr::new(live.ip(), *port)).collect();
        self.transport_link(&change)?;
        let made = self.link.lock().unwrap_or_else(PoisonError::into_inner).link.clone();
        let heard = || {
            let following = self.following();
            following.role != Role::Local && following.lock == Some(Lock::Locked)
        };
        let connected = ableton_remote::connect(host, &lives, listen, std::time::Duration::from_secs_f64(seconds), heard);
        // One wide event a connect: where, from where, and how it went.
        tracing::info!(
            link.live = %live.ip(),
            link.port = connected.as_ref().ok().map(|done| done.live.port),
            link.listen = listen,
            link.studio = connected.as_ref().ok().map(|done| done.studio.host.clone()),
            link.heard_after_ms = connected.as_ref().ok().map(|done| done.heard_after_ms),
            link.refused = connected.as_ref().err().map(ToString::to_string),
            "connect ableton"
        );
        // Live answered on another of the ports: its commands port is
        // that one (kept; sent to only in role remote, with the password).
        let connected = connected.map_err(actions::Refusal::TransportLink).and_then(|done| {
            if done.live.port != ports[0] {
                let mode = if password.is_some() { LinkMode::Remote } else { LinkMode::Follow };
                self.transport_link(&LinkAction::SetMode {
                    mode,
                    port: None,
                    host: None,
                    remote_port: Some(done.live.port),
                    password: password.clone(),
                })?;
            }
            Ok(done)
        });
        connected.inspect_err(|_| {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            // Chosen otherwise while Live was waited for: that stays.
            if host.link == made {
                host.link = before;
                drop(host);
                self.relink();
            }
        })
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
            Mode::Follow {
                source: Source::MidiClock { port } | Source::Mtc { port },
            } => Some(midi_device::PortId(port.clone())),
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
            Mode::Follow {
                source: Source::Osc { port },
            } => Some(*port),
            _ => None,
        });
        let mut leading = midi_ports::lead::Leading {
            frame_rate: link.frame_rate,
            offset: link.offset,
            ..midi_ports::lead::Leading::NOWHERE
        };
        let (mut clock_port, mut clock_to) = (None, None);
        if let (Mode::Lead { outputs }, Some(ports)) = (&link.mode, &ports) {
            let slot_of = |port: &str| {
                let port = midi_device::PortId(port.to_string());
                let _ = ports.execute(midi_device::MidiDeviceAction::EnableOutput {
                    port: port.clone(),
                    enabled: true,
                });
                ports.output_slot(&port).and_then(|slot| u16::try_from(slot).ok())
            };
            for output in outputs {
                match output {
                    Output::MidiClock { port } => {
                        leading.clock = slot_of(port);
                        clock_port = ports.plugged_as(&midi_device::PortId(port.clone()));
                        clock_to = Some(midi_device::PortId(port.clone()));
                    }
                    Output::Mtc { port } => leading.mtc = slot_of(port),
                    Output::Link { .. } | Output::Studio | Output::ArtNet | Output::Ltc { .. } => {}
                }
            }
        }
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        // The gear left behind stops: the node that told it goes below, maybe
        // before another block.
        let left = std::mem::replace(&mut mix.lead.clock_to, clock_to.clone());
        if let (Some(left), Some(ports), true) = (
            left.filter(|left| Some(left) != clock_to.as_ref()),
            &ports,
            transport::Transport::sent(&*self.transport).playing,
        ) {
            let _ = ports.send(left, vec![0xfc]);
        }
        mix.lead.set(leading, clock_port);
        // Detached, Studio plays by itself and is heard.
        let following = follow.is_some() && link.follows();
        let newly_followed = following && !mix.following;
        let detached = mix.following && !following;
        mix.following = following;
        // Following any clock (OSC included), the play rate is drift
        // correction: never heard as pitch.
        mix.keep_pitch.set(link.follows() || mix.chasing || mix.nudged);
        mix.follow(&self.project.state());
        drop(mix);
        if detached {
            self.song_transport.resume(&self.project.state());
        }
        // Practised slower before: a clock's place is only kept with at the
        // song's own speed.
        if newly_followed && transport::Transport::sent(&*self.transport).play_rate != 1.0 {
            let _ = self.move_transport(transport::TransportAction::SetPlayRate { rate: 1.0 });
        }
    }

    /// Whether an outside player moves the transport now, a press here
    /// undone by its next word: not one gone quiet, or not heard yet.
    pub fn is_led(&self) -> bool {
        let host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        host.leads_here()
            && host.link.role() == transport_link::Role::Follow
            && !matches!(host.following.lock, None | Some(transport_link::Lock::Seeking))
    }

    /// Whether the clock followed isn't heard though it could be: its MIDI
    /// port listed now and not listened to (it was unplugged when it was
    /// chosen), or its OSC port not opened (another program had it).
    fn clock_unheard(&self) -> bool {
        use transport_link::{Mode, Source};
        let host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        match &host.link.mode {
            Mode::Follow {
                source: Source::MidiClock { port } | Source::Mtc { port },
            } => {
                host.listening.is_none()
                    && self
                        .midi_ports()
                        .is_some_and(|ports| ports.plugged_as(&midi_device::PortId(port.clone())).is_some())
            }
            Mode::Follow {
                source: Source::Osc { .. },
            } => host
                .osc_listening
                .as_ref()
                .is_none_or(|(_, stop)| stop.load(std::sync::atomic::Ordering::Acquire)),
            _ => false,
        }
    }

    /// Whether the port the MIDI clock is led to was unplugged and in again,
    /// as quickly as may be: what's there now hasn't heard it start.
    fn clock_plugged_again(&self) -> bool {
        use transport_link::{Mode, Output};
        let mode = self.link.lock().unwrap_or_else(PoisonError::into_inner).link.mode.clone();
        let (Mode::Lead { outputs }, Some(ports)) = (mode, self.midi_ports()) else {
            return false;
        };
        // The one led to, when there are several ([`relink`](Self::relink)).
        let led = outputs.iter().rev().find_map(|output| match output {
            Output::MidiClock { port } => Some(midi_device::PortId(port.clone())),
            _ => None,
        });
        let clock = led.and_then(|port| ports.plugged_as(&port));
        clock.is_some() && self.mix.lock().unwrap_or_else(PoisonError::into_inner).lead.clock_port != clock
    }

    /// About once a second, off the loop [`link_tick`](Self::link_tick)
    /// runs on: a MIDI device plugged in again (a clock followed or led, a
    /// controller, a keyboard) heard and played as before it went.
    pub fn keep_links(&self) {
        self.midi_state();
        if self.clock_unheard() || self.clock_plugged_again() {
            self.relink();
        }
        self.listen_surfaces();
    }

    /// Once every few milliseconds, from a control loop (the window's, or
    /// `engine serve`'s): what the followed clock said, where that is (the
    /// outside arrangement's song and place, through its tempo map), and
    /// the transport moved to keep with it (a start or stop, a locate past
    /// a frame, a song of the setlist gone to). Never the tempo: that's the
    /// song's. `now_us` is the MIDI ports' clock.
    pub fn link_tick(&self, now_us: u64) {
        use transport_link::{Following, Mode, Place, Source};
        if self.let_freeze_go_on_play() {
            tracing::info!(lighting.freeze = "let go", "the transport started: the stage's freeze let go");
        }
        self.levels_land();
        self.stop_at_song_end();
        self.keep_set_moves();
        self.roll_on();
        self.send_patches_ahead();
        self.recording_over();
        self.log_show();
        self.follow_calls();
        self.follow_clips();
        self.watch_show_recording();
        self.others_watched();
        self.follow_media_brought();
        let (heard, link) = {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            let Mode::Follow {
                source: source @ (Source::MidiClock { .. } | Source::Mtc { .. } | Source::Osc { .. }),
            } = host.link.mode.clone()
            else {
                host.following = Following::default();
                // Following over: the rate it pulled to goes with it.
                if host.by_rate.seeks() > 0 || host.by_rate.rate() != 1.0 {
                    host.by_rate = midi_sync::ByRate::default();
                    drop(host);
                    let _ = self.move_transport(transport::TransportAction::SetPlayRate { rate: 1.0 });
                }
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
        let mtc = matches!(
            link.mode,
            Mode::Follow {
                source: Source::Mtc { .. }
            }
        );
        let osc = matches!(
            link.mode,
            Mode::Follow {
                source: Source::Osc { .. }
            }
        );
        // Where the heard position is: a place of the outside arrangement,
        // or with none, the song's own time (timecode less the offset, or
        // beats through the song's tempo map).
        let place = heard.position.map(|position| match (&link.arrangement, mtc) {
            (Some(arrangement), true) => arrangement.place_seconds(link.song_seconds(position), heard.note),
            (Some(arrangement), false) => arrangement.place_beats(position, heard.note, heard.wrapped),
            (None, true) => Place::Song {
                entry: 0,
                seconds: link.song_seconds(position),
            },
            (None, false) => Place::Song {
                entry: 0,
                seconds: self.project.state().tempo.seconds_at(time::Beats(position)).0,
            },
        });
        // An outside player says when it stops: gone quiet is a network gap
        // (or its app closed), and what plays here plays on by itself, a
        // press here done here, until it's heard again.
        let gone = osc && heard.lock == transport_link::Lock::Lost;
        // Detached: heard (so attaching again is at once), never followed.
        let follows = link.follows() && !gone;
        let mut elsewhere = false;
        let target = match place {
            Some(Place::Song { entry, seconds }) => {
                if link.arrangement.is_some() && follows {
                    elsewhere = !self.follow_entry(entry, seconds);
                }
                Some(seconds)
            }
            Some(Place::Between | Place::Unknown { .. }) | None => None,
        };
        {
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(Place::Song { entry, .. }) = place {
                host.entry = Some(entry);
            }
            if let Some(asked) = host.asked.take() {
                match asked.heard_done(&heard) {
                    Some(done) => {
                        host.unheard = done == "unheard";
                        tracing::info!(
                            command.verb = asked.command.verb(),
                            command.ms = asked.sent.elapsed().as_secs_f64() * 1e3,
                            command.outcome = done,
                            "remote command heard"
                        );
                    }
                    None => host.asked = Some(asked),
                }
            }
            host.following = Following {
                lock: Some(heard.lock),
                playing: heard.playing,
                position: heard.position,
                note: heard.note,
                place: link.arrangement.as_ref().and(place),
                role: link.role(),
                detached: link.detached,
                asked: host.asked.is_some(),
                unheard: host.unheard,
                remote_known: link.remote.is_some(),
                quiet_ms: heard.quiet_us.map(|us| us as f64 / 1_000.0),
                late_ms: heard.late_us.map(|us| us / 1_000.0),
                error_ms: None,
                rate_ppm: None,
                seeks: 0,
            };
        }
        if !follows {
            // Let go of while pulled along: at the rate it had, not the pull.
            let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
            if (link.detached || gone) && host.by_rate.rate() != 1.0 {
                host.by_rate = midi_sync::ByRate::default();
                drop(host);
                let _ = self.move_transport(transport::TransportAction::SetPlayRate { rate: 1.0 });
            }
            return;
        }
        // Where our playhead is at `now_us`: the engine's clock moved on to
        // its last block's end, and the playhead since. Only OSC, followed
        // by rate to a fraction of a ms, reads past the block; timecode and
        // clock are a frame or a tick off before they move it, more than a
        // block, and an offline engine's clock moves only as it renders.
        let sent = self.transport.sent();
        let since = self.link.lock().unwrap_or_else(PoisonError::into_inner).block_clock.since_block(
            now_us,
            self.transport.now(),
            f64::from(sent.rate.hz()),
        );
        let moved = if sent.playing && osc { since * sent.play_rate } else { 0.0 };
        let ours = midi_sync::Ours {
            playing: sent.playing,
            seconds: self.heading() + moved,
        };
        // Playing, the place followed is where Studio's playhead must be
        // for both to be heard together (output latencies lined up);
        // stopped, the place itself.
        let target = if heard.playing {
            target.map(|to| to + self.heard_later(&link, f64::from(sent.rate.hz())))
        } else {
            target
        };
        // OSC (its place exact, its clock mapped onto ours): kept with by
        // rate, a seek only on a jump (old Studio's daw-sync). Timecode
        // and clock, a frame or a tick at 120 bpm off is a locate.
        let actions = if osc {
            let actions = self
                .link
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .by_rate
                .follow(&heard, target, ours, now_us as f64);
            // A seek with the source playing lands at the next block's
            // start, the engine's clock, `since` before now: met where the
            // source was then, so the two run together from that block.
            let lands = if heard.playing { since } else { 0.0 };
            actions
                .into_iter()
                .map(|action| match action {
                    transport::TransportAction::Seek { seconds } => transport::TransportAction::Seek { seconds: seconds - lands },
                    other => other,
                })
                .collect()
        } else {
            let tolerance = if mtc {
                1.0 / link.frame_rate.fps()
            } else {
                60.0 / 120.0 / f64::from(midi_sync::PPQN)
            };
            midi_sync::follow(&heard, target, ours, tolerance)
        };
        // Between two songs while the outside player plays on (the gaps of
        // a set's timeline): Studio plays on as it does, never stopped
        // there; the next song is gone to where the player reaches it.
        let playing_between = heard.playing && matches!(place, Some(Place::Between)) && link.arrangement.is_some();
        let actions = if playing_between { Vec::new() } else { actions };
        // In a song that isn't here: silence, not the song before at that place.
        let actions = match (elsewhere, sent.playing) {
            (true, true) => vec![transport::TransportAction::Stop],
            (true, false) => Vec::new(),
            (false, _) => actions,
        };
        for action in actions {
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
        // Studio's playhead against where the source is, once this tick's
        // move is made (a locate under way counts as landed), while both
        // play in a song: what's left after following, not the jump.
        let error_ms = match (target, heard.playing, self.transport.sent().playing) {
            (Some(to), true, true) => Some((self.heading() + moved - to) * 1_000.0),
            _ => None,
        };
        let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        host.following.error_ms = error_ms;
        if osc {
            host.following.rate_ppm = Some((host.by_rate.rate() - 1.0) * 1e6);
            host.following.seeks = host.by_rate.seeks();
            host.worst_ms = host.worst_ms.max(error_ms.map_or(0.0, f64::abs));
            // Once a second while following: one wide event of how it
            // keeps (a seek after the first is a jump, or a clock gone
            // wrong).
            if host.told.is_none_or(|told| now_us.saturating_sub(told) >= 1_000_000) {
                tracing::info!(
                    link.source = "osc",
                    link.lock = ?heard.lock,
                    link.playing = heard.playing,
                    follow.error_ms = error_ms,
                    follow.gap_ms = host.by_rate.gap().map(|gap| gap * 1_000.0),
                    follow.worst_ms = host.worst_ms,
                    follow.rate_ppm = (host.by_rate.rate() - 1.0) * 1e6,
                    follow.learned_ppm = host.by_rate.learned() * 1e6,
                    follow.seeks = host.by_rate.seeks(),
                    follow.late_ms = heard.late_us.map(|us| us / 1_000.0),
                    "transport link following"
                );
                host.told = Some(now_us);
                host.worst_ms = 0.0;
            }
        }
    }

    /// The move queued in the set's song put to the transport as it nears,
    /// and done with once it's made. A stop so made ends a recording, as
    /// the transport's own does.
    fn keep_set_moves(&self) {
        let Some(set) = self.set() else { return };
        match set.performer.keep_moves() {
            Ok(set_performance::Kept::Nothing) => {}
            Ok(set_performance::Kept::Stopped) => {
                if let Some(Err(why)) = self.stop_if_recording() {
                    tracing::warn!(%why, "recording stopped with the set, not as it should");
                    self.tell(format!("Recording stopped with the set: {why}"));
                }
            }
            Err(why) => tracing::warn!(%why, "the set's queued move couldn't be made"),
        }
    }

    /// Studio alone, playing a setlist that rolls on: as the playhead nears
    /// the song's end, the next song is gone to, landing on the frame after
    /// the song's last, playing (on a real-time output; an offline render
    /// hands over through `Performer::render`). Following or a remote, the
    /// outside player says where to be, and nothing is done here.
    fn roll_on(&self) {
        use setlist::{PerformAction, PerformError, SetPerformer as _};
        use std::sync::atomic::Ordering;
        use transport::Transport as _;
        let Some(set) = self.set() else { return };
        let state = self.transport.sent();
        if !state.playing && set.performer.is_edited() {
            self.set_edited();
        }
        // One gone quiet, or never heard, takes the set nowhere: it goes on
        // by itself.
        if self.link.lock().unwrap_or_else(PoisonError::into_inner).leads_here() || matches!(self.config.output, Output::Offline) {
            return;
        }
        let Some(end) = set.performer.rolls_on_at().filter(|_| state.playing) else {
            return;
        };
        if self.goes_round(&state, end) {
            return;
        }
        let left = (end - self.heading()) / state.play_rate;
        if !(end > 0.0 && left <= ROLL_ON_AHEAD_SECONDS) {
            self.roll_refused.store(false, Ordering::Relaxed);
            self.roll_waits.store(false, Ordering::Relaxed);
            return;
        }
        if self.roll_refused.load(Ordering::Relaxed) {
            return;
        }
        // Not made ready, opening it takes away what plays: this song is
        // left to its end first.
        if left > 0.0 {
            // Nor is the session open moved to another key under its ending.
            let ready = || {
                !set.performer.next_moves_the_key()
                    && set
                        .performer
                        .next_folder()
                        .is_none_or(|folder| self.mix.lock().unwrap_or_else(PoisonError::into_inner).is_ready(&folder))
            };
            if self.roll_waits.load(Ordering::Relaxed) || !ready() {
                self.roll_waits.store(true, Ordering::Relaxed);
                return;
            }
        }
        let frame = self.transport.now() + (left.max(0.0) * f64::from(self.config.rate.hz())).round() as u64;
        // A song that won't open is said and gone past, as next goes past it:
        // the set plays on. Every song of it tried, or the last played, the
        // end is left alone.
        let from = set.performer.performance();
        let songs = from.as_ref().map_or(1, |performance| performance.playable.len());
        *self.rolled.lock().unwrap_or_else(PoisonError::into_inner) = from.map(|from| Rolled { from, end, lands: frame });
        self.rolls_in_at.store(u64::MAX, Ordering::Release);
        // Come in at once (this song over already), it brings its levels.
        if left > 0.0 {
            self.levels_wait.store(true, Ordering::Release);
            self.song_transport.wait();
            self.mix.lock().unwrap_or_else(PoisonError::into_inner).levels_wait = true;
        }
        let last = self.synths_until(end);
        let mut rolled = false;
        for _ in 0..songs.max(1) {
            *self.land_on.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
            match self.go_on(PerformAction::NextSong) {
                Ok(()) => rolled = true,
                Err(PerformError::AtTheEnd) => {}
                Err(why) => {
                    tracing::warn!(%why, "the setlist couldn't roll on into the next song");
                    continue;
                }
            }
            break;
        }
        self.roll_refused.store(!rolled, Ordering::Relaxed);
        if !rolled {
            self.rolled.lock().unwrap_or_else(PoisonError::into_inner).take();
        }
        let lands = self.transport.sent().locating.filter(|locate| rolled && locate.on_block);
        self.rolls_in_at.store(lands.map_or(0, |locate| locate.at), Ordering::Release);
        if let Some(locate) = lands.filter(|_| left > 0.0) {
            self.patches_come(locate.at, end, state.play_rate, &last);
        }
        self.land_on.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    /// Going round a part of the song that ends at `end` (vamping its last
    /// section), it never ends; sent out past the loop, or with another
    /// song's range that reaches past its end, it does.
    fn goes_round(&self, state: &TransportState, end: f64) -> bool {
        state.active_loop().is_some_and(|range| {
            let round = state.rate.seconds(range.end).0;
            self.heading() < round && round <= end + 0.001
        })
    }

    /// The host alone stops. Phone and web clients receive the same
    /// transport change (and optional return seek) as a press on Stop.
    fn stop_at_song_end(&self) {
        use std::sync::atomic::Ordering;
        let state = self.transport.sent();
        if !state.playing || state.looping || state.locating.is_some_and(|locate| self.transport.now() < locate.at) || self.is_elsewhere() {
            return;
        }
        let Some(start) = self.started_at() else { return };
        let revision = self.wake.revision.load(Ordering::Acquire);
        let end = {
            let mut cached = self.playback_end.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(end) = cached.filter(|end| end.revision == revision) {
                end
            } else {
                let now = self.project.latest();
                if !now.current {
                    return;
                }
                let end = PlaybackEnd {
                    revision,
                    seconds: crate::mixdown::playback_end(&now.project, state.rate),
                    effects: !now.project.effects.chains().is_empty(),
                };
                *cached = Some(end);
                end
            }
        };
        let quiet = self.wake.silent_frames.load(Ordering::Relaxed) as f64 / f64::from(state.rate.hz());
        if !end.reached(start, self.playhead(), state.play_rate, quiet) {
            return;
        }
        if self.recorder_state().recording()
            || self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).is_some()
            || self.followed_source().is_some()
            || self
                .set()
                .is_some_and(|set| set.performer.performance().is_some_and(|show| show.live))
            || self.device_settings().transport.keep_playing
        {
            return;
        }
        if revision == self.wake.revision.load(Ordering::Acquire)
            && state == self.transport.sent()
            && self.move_transport(TransportAction::Stop).is_ok()
        {
            self.hear_transport();
        }
    }

    /// Whether the set goes on to its next song within `seconds`.
    pub(crate) fn song_ends_within(&self, seconds: f64) -> bool {
        use transport::Transport as _;
        let end = self.set().and_then(|set| set.performer.rolls_on_at());
        let state = self.transport.sent();
        state.playing && end.is_some_and(|end| end - self.heading() < seconds && !self.goes_round(&state, end))
    }

    /// The song rolled into is about to land (or won't: a stop, a jump):
    /// its levels from here.
    fn levels_land(&self) {
        use std::sync::atomic::Ordering;
        use transport::Transport as _;
        if !self.levels_wait.load(Ordering::Acquire) {
            return;
        }
        let state = self.transport.sent();
        let lands = self.rolls_in_at.load(Ordering::Acquire);
        // As near as the ticks and a block come.
        let near = u64::from(self.config.rate.hz()) / 100 + u64::from(self.config.block_frames);
        if state.playing
            && state.locating.is_some_and(|locate| locate.on_block && locate.at == lands)
            && self.transport.now() + near < lands
        {
            return;
        }
        self.levels_wait.store(false, Ordering::Release);
        self.song_transport.land(&self.project.state());
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.levels_land(&self.project.state());
    }

    /// Hear OSC on UDP `port` (all addresses of this machine), or nothing:
    /// a thread of its own stamps each packet by the clock `link_tick` is
    /// handed and passes it on as the MIDI ports pass theirs. A port
    /// already heard is left; another stops the one before.
    fn listen_osc(&self, port: Option<u16>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        // One whose port wouldn't open has stopped itself: tried again.
        let listening = host.osc_listening.as_ref().filter(|(_, stop)| !stop.load(Ordering::Acquire));
        if port.is_some() && listening.map(|(heard, _)| *heard) == port || port.is_none() && host.osc_listening.is_none() {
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
        let clock = self
            .midi_ports()
            .map_or_else(|| self.midi_clock.clone(), |ports| ports.clock().clone());
        let stop = Arc::new(AtomicBool::new(false));
        let (to, heard) = std::sync::mpsc::channel();
        let stopping = stop.clone();
        let arrived = Arc::new(std::sync::atomic::AtomicU64::new(0));
        host.osc_arrived = arrived.clone();
        let open = Arc::new(AtomicBool::new(false));
        host.osc_open = open.clone();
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
                tracing::warn!(port, "the OSC port won't open: nothing is followed until it does");
                stopping.store(true, Ordering::Release);
                return;
            };
            open.store(true, Ordering::Release);
            let _ = socket.set_read_timeout(Some(std::time::Duration::from_millis(100)));
            let mut buffer = [0u8; 1_536];
            while !stopping.load(Ordering::Acquire) {
                let Ok(size) = socket.recv(&mut buffer) else { continue };
                if to.send((clock.now_us(), buffer[..size].to_vec())).is_err() {
                    return;
                }
                arrived.fetch_add(1, Ordering::Release);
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
        // A new play rate on its way moves nothing.
        let going = |locate: &transport::Locate| now < locate.at && (locate.on_block || locate.rate.is_none());
        match state.locating.filter(going) {
            Some(locate) => {
                let early = i64::try_from(locate.at - now).unwrap_or(i64::MAX);
                state.rate.seconds(time::Samples(locate.to.0 - early)).0
            }
            None => self.playhead(),
        }
    }

    /// A setlist move of a person's, Studio a remote: the outside player
    /// sent to the song's start (next, previous, go to) or played or
    /// stopped; the setlist goes there as the player is heard to. `None`
    /// when not a remote or with no follow table: the setlist moves itself.
    pub fn remote_perform(&self, action: &setlist::PerformAction) -> Option<Result<(), actions::Refusal>> {
        use midi_sync::osc::Command;
        use setlist::PerformAction;
        if let Some(sent) = leader(&self.link).and_then(|leader| leader.perform(action)) {
            return Some(sent);
        }
        let mut host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        host.commands_to()?;
        let table = host.link.arrangement.as_ref()?;
        let no_song = || Err(actions::Refusal::TransportLink(transport_link::LinkError::NoSongThere));
        let start = |song: Option<&transport_link::OutsideSong>| song.map(|song| Command::Seek { beats: song.start_beats });
        let command = match action {
            PerformAction::NextSong | PerformAction::PreviousSong => {
                let here = host.following.position.unwrap_or(0.0);
                start(table.song_beside(here, matches!(action, PerformAction::NextSong)))
            }
            PerformAction::GoToSong { entry } => start(table.songs.iter().find(|song| song.entry == entry.0)),
            PerformAction::PlaySetlist => Some(Command::Play),
            PerformAction::StopSetlist => Some(Command::Stop),
            _ => return None,
        };
        let Some(command) = command else { return Some(no_song()) };
        Some(send(&mut host, command).map_err(actions::Refusal::from))
    }

    /// Send a person's moves to `leader` while this engine follows it (none:
    /// done here again). See [`Leader`].
    pub fn set_leader(&self, leader: Option<Arc<dyn Leader>>) {
        self.link.lock().unwrap_or_else(PoisonError::into_inner).leader = leader;
    }

    /// The title of song `entry` of the outside player's set, as the
    /// follow table names it (the mode selector's).
    pub fn link_song(&self, entry: u64) -> Option<String> {
        let host = self.link.lock().unwrap_or_else(PoisonError::into_inner);
        host.link
            .arrangement
            .as_ref()?
            .songs
            .iter()
            .find(|song| song.entry == entry)
            .map(|song| song.title.clone())
    }

    /// How late the outside player's sound is after the place it sends, ms
    /// (the link's follow offset): the mode selector's to show and nudge.
    pub fn follow_offset_ms(&self) -> f64 {
        self.link.lock().unwrap_or_else(PoisonError::into_inner).link.follow_offset_ms
    }

    /// What following an outside clock reads now (locked, riding, lost;
    /// where it says; the song note; the place): for a screen or an agent.
    pub fn following(&self) -> transport_link::Following {
        self.link.lock().unwrap_or_else(PoisonError::into_inner).following
    }

    /// The outside clock or player followed, if one is.
    pub fn followed_source(&self) -> Option<transport_link::Source> {
        match &self.link.lock().unwrap_or_else(PoisonError::into_inner).link.mode {
            transport_link::Mode::Follow { source } => Some(source.clone()),
            _ => None,
        }
    }

    /// The setlist open goes to `entry` when it's another song: its
    /// session (made ready) swapped in, landing on `seconds` of it (where
    /// the outside player is), its graph and the playhead on one block.
    /// Whether it's the song open now: one that isn't here, or doesn't open,
    /// is asked for again every few seconds.
    fn follow_entry(&self, entry: u64, seconds: f64) -> bool {
        use setlist::{EntryId, PerformAction, SetPerformer as _};
        let Some(performer) = self.performer() else { return true };
        let Some(performance) = performer.performance() else { return true };
        let mut refused = self.entry_refused.lock().unwrap_or_else(PoisonError::into_inner);
        if performance.current == EntryId(entry) {
            *refused = None;
            return true;
        }
        if refused.is_some_and(|(which, at)| which == entry && at.elapsed() < ENTRY_ASKED_EVERY) {
            return false;
        }
        {
            *self.switch_to.lock().unwrap_or_else(PoisonError::into_inner) = Some(seconds);
            // The state shows the entry asked for.
            let gone = self.perform(PerformAction::GoToSong { entry: EntryId(entry) });
            self.switch_to.lock().unwrap_or_else(PoisonError::into_inner).take();
            *refused = gone.is_err().then(|| (entry, std::time::Instant::now()));
            if let Err(why) = &gone {
                tracing::warn!(entry, %why, "the outside player is in a song that isn't here");
            }
            gone.is_ok()
        }
    }

    /// Move the transport, and keep where play started: a stop goes back
    /// there when this device's stop behaviour says so.
    pub(crate) fn move_transport(&self, action: transport::TransportAction) -> Result<(), transport::TransportError> {
        self.make_move(action, self.device_settings().transport.stop)
    }

    /// Where this playback started in the song open, seconds: what a stop
    /// goes back to.
    pub fn started_at(&self) -> Option<f64> {
        *self.play_started.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`move_transport`](Self::move_transport), a stop leaving the playhead
    /// as `stop` says.
    fn make_move(&self, action: transport::TransportAction, stop: transport::StopBehaviour) -> Result<(), transport::TransportError> {
        use transport::Transport as _;
        // As it will be once what's already sent is applied: a stop right
        // after play is a stop while playing.
        let before = self.transport.sent();
        // What stretches the recordings is made before a block needs it.
        if let transport::TransportAction::SetPlayPreservePitch { on } = action {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            mix.keep_pitch.stretch(on || mix.chasing);
        }
        let here = self.playhead();
        let stopping = matches!(action, transport::TransportAction::Stop) && before.playing;
        if self.is_elsewhere() {
            // Home's engine sees to all the rest where the song is played.
            let mut started = self.play_started.lock().unwrap_or_else(PoisonError::into_inner);
            let next = transport::play_started(*started, &action, here, before.playing);
            self.transport.execute(action)?;
            *started = next;
            return match transport::after_stop(stop, *started).filter(|_| stopping) {
                Some(back) => self.transport.execute(back),
                None => Ok(()),
            };
        }
        // A play, a stop or a move takes back a pre-roll under way: its
        // play is no longer wanted. (A tempo, a loop or the click leave it.)
        let mut preroll = self.preroll.lock().unwrap_or_else(PoisonError::into_inner);
        let moves = matches!(
            action,
            transport::TransportAction::Play
                | transport::TransportAction::Stop
                | transport::TransportAction::Seek { .. }
                | transport::TransportAction::SeekNow { .. }
                | transport::TransportAction::LocateOnBlock { .. }
                | transport::TransportAction::LocateAt { .. }
                | transport::TransportAction::StopAt { .. }
                | transport::TransportAction::CancelSeek
        );
        let rolling = moves && preroll.cancel();
        // The next song coming in, this one's last moment playing: a move is
        // made in that one (it's the song open), which comes in with it.
        let coming = moves && self.comes_in(&before);
        let comes = |from: u64| {
            if coming {
                self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.release_sooner(from);
            }
        };
        if coming && matches!(action, transport::TransportAction::CancelSeek) {
            return Ok(());
        }
        // During a pre-roll the transport is as good as playing.
        let playing = before.playing || rolling;
        // A loop asked for as the next song comes in was for this one's end:
        // it doesn't go round the other's bars.
        if matches!(action, transport::TransportAction::SetLooping { on: true }) && self.comes_in(&before) {
            return Ok(());
        }
        let mut started = self.play_started.lock().unwrap_or_else(PoisonError::into_inner);
        let next = transport::play_started(*started, &action, here, playing);
        // Read the landing before the first block can ask for it. While
        // stopped the cursor can move freely. Only Play needs the samples.
        let landing = match action {
            transport::TransportAction::Seek { seconds } | transport::TransportAction::SeekNow { seconds } if before.playing => {
                Some(seconds)
            }
            transport::TransportAction::Play if !playing && !coming => Some(here),
            _ => None,
        };
        if let Some(seconds) = landing {
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if !playing {
                mix.settle_bypass();
                if mix.monitoring.take_pending() {
                    mix.follow(&self.project.state());
                }
            }
            mix.prioritize(seconds, &self.streamed.0);
            mix.land(seconds);
        }
        if let transport::TransportAction::Seek { seconds } | transport::TransportAction::SeekNow { seconds } = action
            && let Some(ms) = self.seek_preroll(playing)
        {
            // Pre-rolled: stopped at once, landed, played after `ms`, so
            // an instrument that plays its timeline ahead builds the new
            // place while the transport waits, as from a stop.
            if before.playing {
                self.transport.execute(transport::TransportAction::Stop)?;
                comes(0);
            }
            self.transport.execute(transport::TransportAction::SeekNow { seconds })?;
            *started = next;
            preroll.start(
                self.transport.clone(),
                std::time::Duration::from_millis(u64::from(ms)),
                &self.preroll,
            );
            return Ok(());
        }
        // A play during a pre-roll plays now, from where it landed; a
        // take-back of a seek during one plays on from there too.
        if rolling && matches!(action, transport::TransportAction::Play | transport::TransportAction::CancelSeek) {
            self.transport.execute(transport::TransportAction::Play)?;
            *started = next;
            return Ok(());
        }
        // A stop during a pre-roll: already stopped, and stays.
        if rolling && matches!(action, transport::TransportAction::Stop) {
            *started = next;
            if let Some(back) = transport::after_stop(stop, *started) {
                self.transport.execute(back)?;
            }
            return Ok(());
        }
        let action = match action {
            transport::TransportAction::Seek { seconds } | transport::TransportAction::SeekNow { seconds } if coming => {
                let from = self.transport.now() + 2 * u64::from(self.config.block_frames);
                transport::TransportAction::LocateOnBlock { seconds, from }
            }
            action => action,
        };
        self.transport.execute(action)?;
        match action {
            transport::TransportAction::Stop => comes(0),
            transport::TransportAction::LocateOnBlock { from, .. } => comes(from),
            _ => {}
        }
        *started = next;
        // A loop set or cleared reaches every timeline now, not on the
        // next report: a plug-in that plays its timeline ahead must know
        // where it wraps before it gets there.
        if matches!(
            action,
            transport::TransportAction::SetLooping { .. } | transport::TransportAction::SetLoopRange { .. }
        ) {
            let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            if mix.set_looping(super::health::looping_of(&self.transport.sent())) {
                mix.follow_loop(|| self.project.state());
            }
        }
        // Stopped as the next one comes in: at that one's start, never as far
        // into it as the one before was.
        let start = started
            .filter(|_| coming)
            .map(|seconds| transport::TransportAction::SeekNow { seconds });
        if stopping && let Some(back) = transport::after_stop(stop, *started).or(start) {
            self.transport.execute(back)?;
        }
        Ok(())
    }

    /// How long a seek waits before it's heard, by the project's
    /// [`project::SeekPreroll`]: only playing in real time (offline,
    /// nothing waits for an instrument), never while recording, and while
    /// live input is heard (a track armed and monitoring) only if the
    /// project says so.
    fn seek_preroll(&self, playing: bool) -> Option<u32> {
        if matches!(self.rendering, effect_making::Rendering::Offline) {
            return None;
        }
        let recording = self.recording_by.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        let state = self.project.state();
        let live_input_heard = state
            .mixer
            .strips()
            .any(|(_, strip)| strip.armed && strip.monitoring != mixer::Monitoring::Off);
        state.seek_preroll.for_seek(playing, recording, live_input_heard)
    }

    /// Waits for the pre-roll under way, if there is one, to play or be
    /// taken back.
    pub fn wait_for_preroll(&self) {
        let waiting = self.preroll.lock().unwrap_or_else(PoisonError::into_inner).thread.take();
        if let Some(thread) = waiting {
            // A pre-roll thread only waits and plays: it has nothing to panic on.
            let _ = thread.join();
        }
    }
}

/// A seek's pre-roll under way: its waiting thread, and what takes it
/// back. Each one has its own number, so a thread whose pre-roll was
/// taken back never plays.
#[derive(Default)]
pub(crate) struct Preroll {
    number: u64,
    cancel: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Preroll {
    /// Whether one is waiting to play.
    pub(crate) fn under_way(&self) -> bool {
        self.cancel.is_some()
    }

    /// Takes back the pre-roll under way: whether there was one.
    pub(crate) fn cancel(&mut self) -> bool {
        self.number += 1;
        // Dropping the sender wakes the thread, which then finds its number gone.
        self.cancel.take().is_some()
    }

    /// Plays `transport` after `wait`, unless taken back first.
    fn start(&mut self, transport: transport::TransportRef, wait: std::time::Duration, shared: &Arc<Mutex<Preroll>>) {
        let (cancel, cancelled) = std::sync::mpsc::channel::<()>();
        let number = self.number;
        let shared = Arc::clone(shared);
        let fallback = transport.clone();
        let spawned = std::thread::Builder::new().name("seek pre-roll".into()).spawn(move || {
            if cancelled.recv_timeout(wait) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                return;
            }
            // Under the pre-roll's lock, so it plays before or after any
            // other transport action, never in the middle of one.
            let mut preroll = shared.lock().unwrap_or_else(PoisonError::into_inner);
            if preroll.number == number {
                preroll.cancel = None;
                if let Err(why) = transport.execute(transport::TransportAction::Play) {
                    tracing::warn!(error = %why, "a seek's pre-roll didn't play");
                }
            }
        });
        match spawned {
            Ok(thread) => {
                self.cancel = Some(cancel);
                self.thread = Some(thread);
            }
            // No thread: play now rather than stay stopped.
            Err(why) => {
                tracing::warn!(error = %why, "no thread for a seek's pre-roll: played at once");
                if let Err(why) = fallback.execute(transport::TransportAction::Play) {
                    tracing::warn!(error = %why, "a seek's pre-roll didn't play");
                }
            }
        }
    }
}

/// How long before a song's end the next is gone to when the set rolls on:
/// time to swap its session in (made ready ahead) before its first frame.
const ROLL_ON_AHEAD_SECONDS: f64 = 0.75;

/// Leading over MIDI from the graph.
#[derive(Default)]
pub(crate) struct Lead {
    pub(crate) leading: midi_ports::lead::Leading,
    pub(crate) node: Option<(midi_ports::live::OutId, rtrb::Producer<midi_ports::lead::Leading>)>,
    /// Which plugging-in of the clock's port was last led to.
    pub(crate) clock_port: Option<String>,
    /// The port the clock is led to.
    pub(crate) clock_to: Option<midi_device::PortId>,
    /// The song's time less the outside clock's as the link has it, before
    /// the song's own place on the show's timecode.
    offset: f64,
    timecode: Option<setlist::SongTimecode>,
}

impl Lead {
    /// Lead there, the clock's port plugged in as `clock_port`
    /// ([`midi_ports::MidiPorts::plugged_as`]).
    pub(crate) fn set(&mut self, mut leading: midi_ports::lead::Leading, clock_port: Option<String>) {
        leading.plugging = self.leading.plugging;
        if clock_port.is_some() && self.clock_port != clock_port {
            leading.plugging = leading.plugging.wrapping_add(1);
            self.clock_port = clock_port;
        }
        leading.song = self.leading.song;
        self.offset = leading.offset;
        self.lead(leading);
    }

    /// What's led has heard nothing from here yet: the clock starts again,
    /// from where the song is.
    pub(crate) fn start_again(&mut self) {
        let plugging = self.leading.plugging.wrapping_add(1);
        // The offset is worked out from the link's again.
        self.lead(midi_ports::lead::Leading { plugging, ..self.leading });
    }

    fn lead(&mut self, leading: midi_ports::lead::Leading) {
        let start = self.timecode.map_or(0.0, |at| {
            midi_sync::seconds_at([at.hours, at.minutes, at.seconds, at.frames], leading.frame_rate)
        });
        self.leading = midi_ports::lead::Leading {
            offset: self.offset - start,
            ..leading
        };
        if let Some((_, tell)) = &mut self.node {
            let _ = tell.push(self.leading);
        }
    }

    /// The open song starts at `timecode`; `comes`: from where it lands on.
    pub(crate) fn song_at(&mut self, timecode: Option<setlist::SongTimecode>, comes: bool) {
        if self.timecode == timecode {
            return;
        }
        self.timecode = timecode;
        let song = self.leading.song.wrapping_add(u32::from(comes));
        self.lead(midi_ports::lead::Leading { song, ..self.leading });
    }
}

impl LinkHost {
    /// Whether what's followed moves the transport: an outside player only
    /// while it's heard (a MIDI clock that stops, stops what follows it).
    fn leads_here(&self) -> bool {
        use transport_link::{Lock, Mode, Source};
        let player = matches!(
            self.link.mode,
            Mode::Follow {
                source: Source::Osc { .. }
            }
        );
        self.link.follows() && (!player || matches!(self.following.lock, Some(Lock::Locked | Lock::Riding)))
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
    /// How many packets that thread has heard and stamped: a test moves its
    /// manual clock on only when the ones it sent are in.
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests that send OSC"))]
    pub(crate) osc_arrived: Arc<std::sync::atomic::AtomicU64>,
    /// Whether that thread has its port: what's sent before is lost. A test
    /// that tried the port itself could be what kept it from opening.
    #[cfg_attr(not(test), allow(dead_code, reason = "read by the tests that send OSC"))]
    pub(crate) osc_open: Arc<std::sync::atomic::AtomicBool>,
    /// What following read at the last tick.
    pub(crate) following: transport_link::Following,
    /// The song of the set last heard: where a place of Studio's is sent
    /// as the set's beats.
    pub(crate) entry: Option<u64>,
    /// The socket commands go out on (made on the first).
    pub(crate) commands: Option<std::net::UdpSocket>,
    /// The remote's address as last looked up (host, port, where), never
    /// on the engine's path: at connect, or in the background on a miss.
    pub(crate) addresses: Addresses,
    /// The command sent and not yet heard done.
    pub(crate) asked: Option<Pending>,
    /// The last command was never heard done.
    pub(crate) unheard: bool,
    /// Where the setlist's follow table is kept: a follow offset set is
    /// written back there.
    pub(crate) table_file: Option<std::path::PathBuf>,
    /// Following OSC by rate: the drift controller and its seeks.
    pub(crate) by_rate: midi_sync::ByRate,
    /// How far the playhead is past the engine's last block when a tick
    /// reads it.
    pub(crate) block_clock: midi_sync::BlockClock,
    /// The last `transport link following` wide event: when (the ports'
    /// clock, µs), and the worst gap since, ms.
    pub(crate) told: Option<u64>,
    pub(crate) worst_ms: f64,
    /// Who a person's moves go to instead, while this engine follows them
    /// ([`Engine::set_leader`]).
    pub(crate) leader: Option<Arc<dyn Leader>>,
}

/// Where a person's transport and setlist moves go while this engine
/// follows another app (Ignition following Session over the show link):
/// done there, and here as that app is then followed. Each answers `None`
/// for a move it leaves to this engine. The engine's own following (its
/// steering) is the leader's to tell apart and let through.
pub trait Leader: Send + Sync {
    /// A play, stop or seek sent to the leader.
    fn transport(&self, action: &TransportAction) -> Option<Result<(), transport::TransportError>>;
    /// A setlist move (another song, play or stop the set) sent to the leader.
    fn perform(&self, action: &setlist::PerformAction) -> Option<Result<(), actions::Refusal>>;
}

/// The leader, if one is set: asked outside the link's lock.
fn leader(link: &Mutex<LinkHost>) -> Option<Arc<dyn Leader>> {
    link.lock().unwrap_or_else(PoisonError::into_inner).leader.clone()
}

/// A command sent to the outside player, and when: done once it's heard
/// there (a confirmation, never a move of its own).
#[derive(Debug)]
pub(crate) struct Pending {
    pub(crate) command: midi_sync::osc::Command,
    pub(crate) sent: std::time::Instant,
}

/// Unheard after this long, a command is let go of (and told so).
const ASKED_FOR: std::time::Duration = std::time::Duration::from_secs(2);

impl Pending {
    /// "heard" when the player is heard where and how it was asked to be,
    /// "unheard" past [`ASKED_FOR`]; `None` while waiting.
    fn heard_done(&self, heard: &midi_sync::Heard) -> Option<&'static str> {
        use midi_sync::osc::Command;
        let waited = self.sent.elapsed();
        // Playing on since: how far it may have gone, in beats.
        let gone = waited.as_secs_f64() * heard.rate.unwrap_or(120.0) / 60.0 + 0.05;
        let near = |beats: f64| heard.position.is_some_and(|at| at >= beats - 0.01 && at <= beats + gone);
        let done = match self.command {
            Command::Play => heard.playing,
            Command::Stop => !heard.playing,
            Command::Seek { beats } => near(beats),
            Command::PlayAt { beats } => heard.playing && near(beats),
        };
        match (done, waited > ASKED_FOR) {
            (true, _) => Some("heard"),
            (false, true) => Some("unheard"),
            (false, false) => None,
        }
    }
}

/// Where `seconds` of Studio's song is in the outside player's set, beats:
/// through the follow table (the song last heard), else the song's own
/// tempo map (a set that is the song).
fn set_beats(host: &LinkHost, project: &ProjectRef, seconds: f64) -> Option<f64> {
    match &host.link.arrangement {
        Some(table) => table.beats_in(host.entry?, seconds),
        None => Some(project.state().tempo.beats_at(time::Seconds(seconds)).0),
    }
}

/// Send `command` to the remote; refused (busy) when it can't go.
/// Where a remote's name points, looked up off the engine's path: an IP
/// address as it is, a name from what connect (or a lookup in the
/// background) found; never a lookup where a command is sent.
#[derive(Default, Clone)]
pub(crate) struct Addresses(Arc<Mutex<AddressBook>>);

#[derive(Default)]
struct AddressBook {
    found: Option<(String, u16, std::net::SocketAddr)>,
    looking: Option<String>,
}

impl Addresses {
    /// `host`'s address on `port`, found already: an IP address as it
    /// is. A name not found yet: looked up in the background, and None.
    pub(crate) fn of(&self, host: &str, port: u16) -> Option<std::net::SocketAddr> {
        let host = host.trim();
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            return Some(std::net::SocketAddr::new(ip, port));
        }
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((name, _, address)) = &book.found
            && name == host
        {
            return Some(std::net::SocketAddr::new(address.ip(), port));
        }
        if book.looking.as_deref() != Some(host) {
            book.looking = Some(host.to_string());
            let (book, host) = (self.0.clone(), host.to_string());
            let _ = std::thread::Builder::new().name("remote lookup".into()).spawn(move || {
                let found = ableton_remote::live_address(&host, port).ok();
                let mut book = book.lock().unwrap_or_else(PoisonError::into_inner);
                if book.looking.as_deref() == Some(host.as_str()) {
                    book.looking = None;
                    if let Some(address) = found {
                        book.found = Some((host, port, address));
                    }
                }
            });
        }
        None
    }

    /// `host` is at `address` (connect looked it up).
    pub(crate) fn found(&self, host: &str, address: std::net::SocketAddr) {
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        book.found = Some((host.trim().to_string(), address.port(), address));
        book.looking = None;
    }

    /// A send there failed: looked up again (in the background) next time.
    pub(crate) fn forget(&self, host: &str) {
        let mut book = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if book.found.as_ref().is_some_and(|(name, _, _)| name == host.trim()) {
            book.found = None;
        }
    }
}

impl LinkHost {
    /// Where a person's play, stop and seek go: the player controlled, while
    /// it's heard. Gone quiet, nothing there would do them: done here.
    fn commands_to(&self) -> Option<&transport_link::Remote> {
        let quiet = self.following.lock == Some(transport_link::Lock::Lost);
        self.link.commands().filter(|_| !quiet)
    }
}

fn send(host: &mut LinkHost, command: midi_sync::osc::Command) -> Result<(), transport::TransportError> {
    use transport::TransportError;
    let remote = host.link.commands().cloned().ok_or(TransportError::NotControlling)?;
    let span = tracing::info_span!(
        "transport_link.command",
        command.verb = command.verb(),
        command.beats = ?command,
        command.to = format!("{}:{}", remote.host, remote.port),
        outcome = tracing::field::Empty,
    );
    let _entered = span.enter();
    if host.commands.is_none() {
        host.commands = Some(std::net::UdpSocket::bind(("0.0.0.0", 0)).map_err(|why| {
            tracing::warn!(error = %why, "no socket to send Live's commands from");
            TransportError::RemoteUnsent
        })?);
    }
    // Never a name looked up here: the engine's path doesn't wait on DNS.
    let Some(address) = host.addresses.of(&remote.host, remote.port) else {
        span.record("outcome", "unknown");
        return Err(TransportError::RemoteUnknown);
    };
    let sent = host
        .commands
        .as_ref()
        .map(|socket| socket.send_to(&midi_sync::osc::encode_command(command), address));
    span.record("outcome", if matches!(sent, Some(Ok(_))) { "sent" } else { "unsent" });
    if let Some(Err(why)) = sent {
        host.addresses.forget(&remote.host);
        tracing::warn!(error = %why, to = %address, "a command to Live wasn't sent");
        return Err(TransportError::RemoteUnsent);
    }
    host.asked = Some(Pending {
        command,
        sent: std::time::Instant::now(),
    });
    Ok(())
}

/// A play, stop or seek of a person's, Studio a remote: sent to the outside
/// player (play from Studio's place, so it starts where Studio shows) and
/// not done here; `None` when not a remote (or another action).
pub(crate) fn route(
    link: &Mutex<LinkHost>,
    project: &ProjectRef,
    local: &TransportRef,
    action: &TransportAction,
) -> Option<Result<(), transport::TransportError>> {
    use midi_sync::osc::Command;
    use transport::Transport as _;
    if let Some(sent) = leader(link).and_then(|leader| leader.transport(action)) {
        return Some(sent);
    }
    let mut host = link.lock().unwrap_or_else(PoisonError::into_inner);
    host.commands_to()?;
    let command = match action {
        // Sent where Studio is, it would jump under the band.
        TransportAction::Play if host.following.playing && host.following.lock != Some(transport_link::Lock::Lost) => {
            return Some(Err(transport::TransportError::AlreadyPlaying));
        }
        TransportAction::Play => {
            let state = local.sent();
            let seconds = state.rate.seconds(state.position_at(local.now())).0;
            set_beats(&host, project, seconds).map_or(Command::Play, |beats| Command::PlayAt { beats })
        }
        TransportAction::Stop => Command::Stop,
        TransportAction::Seek { seconds } | TransportAction::SeekNow { seconds } => match set_beats(&host, project, *seconds) {
            Some(beats) => Command::Seek { beats },
            None => return Some(Err(transport::TransportError::NotOnTheTimeline { seconds: *seconds })),
        },
        _ => return None,
    };
    Some(send(&mut host, command))
}

/// The transport a person plays ([`Engine::played`]).
struct Played(Arc<Engine>);

impl transport::Transport for Played {
    fn execute(&self, action: TransportAction) -> Result<(), transport::TransportError> {
        let engine = &self.0;
        if let Some(sent) = route(&engine.link, &engine.project, &engine.transport, &action) {
            return sent;
        }
        // The window moves the playhead after a stop itself (its own choice
        // of what the button does).
        engine.make_move(action, transport::StopBehaviour::Stay)?;
        engine.hear_transport();
        Ok(())
    }

    fn state(&self) -> transport::TransportState {
        self.0.transport.state()
    }

    fn sent(&self) -> transport::TransportState {
        self.0.transport.sent()
    }

    fn now(&self) -> u64 {
        self.0.transport.now()
    }

    fn states(&self) -> architect::Subscription<transport::TransportState> {
        self.0.transport.states()
    }
}

impl Engine {
    /// The transport a person plays from a window: a move of the engine's
    /// own, made as an agent's or a pedal's is ([`Engine::run`]: where it
    /// lands read first, pre-rolled), but a stop's return the window's own;
    /// or, Studio an outside player's remote, that player's (play, stop and
    /// seek sent to it; the engine's moves as it's heard to). What follows
    /// an outside player moves [`transport`](Self::transport), never this,
    /// so nothing it does is sent back.
    pub fn played(self: &Arc<Engine>) -> TransportRef {
        Arc::new(Played(self.clone()))
    }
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
    let players: Vec<TrackId> = mix
        .players
        .keys()
        .filter(|(_, kind)| *kind != lighting_item::KIND)
        .map(|(track, _)| *track)
        .collect();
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

#[cfg(test)]
mod remote_tests {
    use super::{LinkHost, send};
    use midi_sync::osc::Command;
    use transport::TransportError;
    use transport_link::{LinkAction, Remote, Source};

    #[test]
    fn song_end_allows_echoes_until_quiet_or_ten_seconds() {
        let end = super::PlaybackEnd {
            revision: 1,
            seconds: 12.0,
            effects: true,
        };
        assert!(!end.reached(0.0, 11.9, 1.0, 4.0));
        assert!(!end.reached(0.0, 12.5, 1.0, 0.4));
        assert!(end.reached(0.0, 13.5, 1.0, 1.0));
        assert!(!end.reached(0.0, 16.9, 0.5, 0.0));
        assert!(end.reached(0.0, 17.0, 0.5, 0.0));
    }

    fn controlling(host: &str) -> LinkHost {
        let link = transport_link::Link::default()
            .apply(&LinkAction::FollowClock {
                source: Source::Osc { port: 9000 },
            })
            .unwrap();
        let link = link
            .apply(&LinkAction::ControlRemote {
                remote: Some(Remote {
                    host: host.into(),
                    port: 9001,
                }),
                password: Some(transport_link::REMOTE_PASSWORD.into()),
            })
            .unwrap();
        LinkHost {
            link,
            ..LinkHost::default()
        }
    }

    /// A name not looked up yet is refused at once, saying so: the
    /// engine's path never waits on DNS (an mDNS name could stall it).
    #[test]
    fn a_command_to_a_name_not_looked_up_is_refused_at_once() {
        let mut host = controlling("no-such-live.invalid");
        let started = std::time::Instant::now();
        assert_eq!(send(&mut host, Command::Play), Err(TransportError::RemoteUnknown));
        assert_eq!(
            send(&mut host, Command::Stop),
            Err(TransportError::RemoteUnknown),
            "still unknown: it never resolves"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_millis(50),
            "waited {:?}",
            started.elapsed()
        );
    }

    /// An IP address is sent to as it is; a name connect found, there.
    #[test]
    fn an_address_or_a_name_found_at_connect_is_sent_to() {
        let mut by_ip = controlling("127.0.0.1");
        assert_eq!(send(&mut by_ip, Command::Play), Ok(()));
        let mut by_name = controlling("live.example");
        by_name.addresses.found("live.example", "127.0.0.1:9001".parse().unwrap());
        assert_eq!(send(&mut by_name, Command::Play), Ok(()));
    }

    /// Following only (not controlling), a command says so.
    #[test]
    fn following_only_a_command_says_it_isnt_controlling() {
        let link = transport_link::Link::default()
            .apply(&LinkAction::FollowClock {
                source: Source::Osc { port: 9000 },
            })
            .unwrap();
        let mut host = LinkHost {
            link,
            ..LinkHost::default()
        };
        assert_eq!(send(&mut host, Command::Play), Err(TransportError::NotControlling));
    }
}
