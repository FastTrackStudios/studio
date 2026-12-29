//! The engine's readings: the performance meter, the audio health, the workers, the meters and the report.
//!
//! Part of [`Engine`]: moved out of `lib.rs` as it was (see the crate's
//! README for what goes where).

pub(crate) mod standstill;

#[allow(unused_imports)]
use crate::*;
#[allow(unused_imports)]
use account::Accounts as _;
use plugin_host::TimelineFeed as _;
#[allow(unused_imports)]
use room::RoomStore as _;
#[allow(unused_imports)]
use session::SessionHost as _;
#[allow(unused_imports)]
use set_playback::SetPlayback as _;

impl Engine {
    /// [`run`](Self::run)'s health actions (its arms, as they were).
    pub(crate) fn run_health(&self, action: &actions::Action, _request: Asked) -> Result<Option<serde_json::Value>, actions::Refusal> {
        use actions::{Action, read::ReadAction};
        let answer = |value: Result<serde_json::Value, serde_json::Error>| Some(value.expect("our own values serialize"));
        match action {
            // The engine's own readings, from its meters.
            Action::Read(ReadAction::GetPerformance { sort, limit }) => {
                let mut meter = self.performance();
                let order: Vec<performance_meter::TrackLoad> = meter
                    .tracks_by(*sort, limit.map(|limit| limit as usize))
                    .into_iter()
                    .cloned()
                    .collect();
                meter.tracks = order;
                let mut result = serde_json::to_value(meter).expect("performance meter");
                // Cumulative processor counters let a profiler subtract its
                // own interval without resetting the dropout monitor.
                result["dropouts"] = self.dropouts().into();
                result["timeline_drops"] = self.timeline_drops().into();
                result["inserts"] = serde_json::to_value(self.insert_costs()).expect("insert meters");
                result["processors"] = serde_json::to_value(self.meters()).expect("processor meters");
                Ok(Some(result))
            }
            Action::Read(ReadAction::GetAudioHealth) => {
                let mut result = answer(serde_json::to_value(self.audio_health()));
                if let Some(serde_json::Value::Object(fields)) = &mut result {
                    fields.insert("dropouts".into(), self.dropouts().into());
                    fields.insert("timeline_drops".into(), self.timeline_drops().into());
                }
                Ok(result)
            }
            _ => unreachable!("routed here by `run`"),
        }
    }

    /// Cumulative timeline events lost in graph compensation.
    pub fn timeline_drops(&self) -> u64 {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.timeline_drops()
    }

    /// What each meter measures, and its numbers: the graph's, the wake-up
    /// lateness, each track's effects and players.
    pub(crate) fn readings(&self) -> Vec<engine_readings::Reading> {
        use engine_readings::Part;
        let state = self.project.state();
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let roles: BTreeMap<NodeId, &Role> = mix.nodes.iter().map(|(role, node)| (*node, role)).collect();
        let of_track = |track: TrackId| track.0;
        mix.graph
            .meters()
            .into_iter()
            .map(|meter| {
                let part = match meter.node.and_then(|node| roles.get(&node)) {
                    None if meter.meter.name() == "wake-up lateness" => Part::Lateness,
                    None if meter.node.is_none() => Part::Graph,
                    Some(Role::Effect(effect)) => match match effect {
                        Effect::Block(id) => state.effects.block(*id).map(|(owner, ..)| owner),
                        Effect::Chain(owner) => Some(*owner),
                    } {
                        Some(effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track)) => {
                            Part::Effect { track: of_track(track) }
                        }
                        Some(effect_chains::Owner::Item(item)) => state.items.get(item).map_or(Part::Other, |item| Part::Effect {
                            track: of_track(item.track),
                        }),
                        _ => Part::Other,
                    },
                    Some(
                        Role::Player { track, .. }
                        | Role::MidiInput(track)
                        | Role::MidiOutput(track)
                        | Role::Fader(track)
                        | Role::PreFx(track)
                        | Role::Click(track)
                        | Role::MidiOutlet(track)
                        | Role::VideoOutlet(track),
                    ) => Part::Media { track: of_track(*track) },
                    _ => Part::Other,
                };
                engine_readings::Reading {
                    part,
                    stats: meter.meter.stats(),
                    latency_frames: meter.meter.latency_frames(),
                }
            })
            .collect()
    }

    /// Cumulative output gaps, counted on the device clock.
    pub fn dropouts(&self) -> u64 {
        self.dropouts.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(crate) fn reading_device(&self) -> engine_readings::Device {
        engine_readings::Device {
            block_frames: self.config.block_frames,
            rate_hz: self.config.rate.hz(),
            xruns: self.device_status().xruns,
        }
    }

    /// The performance meter now (`read.get_performance`): the graph's
    /// load, each track's effects and items, of one core.
    pub fn performance(&self) -> performance_meter::PerformanceMeter {
        let readings = self.readings();
        let version = {
            let mut counts = self.readings.lock().unwrap_or_else(PoisonError::into_inner);
            counts.0 += 1;
            counts.0
        };
        let state = self.project.state();
        let tracks: Vec<engine_readings::Track> = state
            .tracks
            .all()
            .iter()
            .map(|track| engine_readings::Track {
                id: track.id.0,
                name: track.name.clone(),
            })
            .collect();
        let song = self.song_title();
        let cores = std::thread::available_parallelism().map_or(1, |n| u32::try_from(n.get()).unwrap_or(u32::MAX));
        let mut meter = engine_readings::meter(version, &song, &tracks, &readings, self.reading_device(), cores);
        // Reading the meter must not drain the device's health interval.
        let guard = self.with_guard(Default::default());
        meter.ahead_cpu_pct = 100.0 * guard.ahead_load;
        meter.ahead_short = guard.ahead_underruns;
        meter.sampler_late_reads = guard.sampler_late_reads;
        meter
    }

    /// The workers as the health reads them: how many, the priority they
    /// were given (each the same said once, with how many), the audio
    /// thread's, and their waits.
    pub(crate) fn worker_reading(&self) -> engine_readings::Workers {
        let reading = self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.workers().reading();
        let mut groups: Vec<(String, usize)> = Vec::new();
        for granted in &reading.granted {
            let said = granted
                .as_ref()
                .map_or_else(|| "normal (not asked)".to_string(), ToString::to_string);
            match groups.iter_mut().find(|(group, _)| *group == said) {
                Some((_, count)) => *count += 1,
                None => groups.push((said, 1)),
            }
        }
        engine_readings::Workers {
            count: u32::try_from(reading.workers).unwrap_or(u32::MAX),
            priority: groups
                .iter()
                .map(|(said, count)| format!("{said} ×{count}"))
                .collect::<Vec<_>>()
                .join(", "),
            audio_priority: self.device_heard().and_then(|clock| clock.granted()).map_or_else(
                || self.audio_priority.lock().unwrap_or_else(PoisonError::into_inner).clone(),
                |granted| granted.to_string(),
            ),
            waits: reading.waits,
            longest_wait_ns: reading.longest_wait_ns,
        }
    }

    /// How the real-time thread kept up since the last time this was
    /// asked (`read.get_audio_health`); `None` when no block ran since.
    pub fn audio_health(&self) -> Option<performance_meter::AudioHealth> {
        let readings = self.readings();
        let device = self.reading_device();
        let mut counts = self.readings.lock().unwrap_or_else(PoisonError::into_inner);
        let workers = self.worker_reading();
        let (health, next) = counts.1.read_with(&readings, device, &workers);
        counts.1 = next;
        health.map(|health| self.with_guard(health))
    }

    /// Why the project's graph couldn't be built whole, if it couldn't the
    /// last time it was followed: for the app to show. (It grows to fit any
    /// project, so this is a fault, not a size.)
    pub fn graph_fault(&self) -> Option<String> {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).fault.clone()
    }

    /// The tracks that play on the device's block (Buffer Guard's live
    /// set): armed with an input, sending MIDI out, holding lighting or
    /// video, kept live by the song, and everything they feed. Every other
    /// track can be rendered ahead. For the performance page.
    pub fn live_tracks(&self) -> std::collections::BTreeSet<TrackId> {
        let project = self.project.state();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).live_tracks(&project)
    }

    /// How many processors the graph has room for now (it grows as a
    /// project needs).
    pub fn graph_capacity(&self) -> usize {
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).graph.capacity()
    }

    /// Across all instruments sharing the process-wide streamer.
    pub fn sampler_late_reads(&self) -> u64 {
        sample_stream::stream::late_reads()
    }

    /// Buffer Guard's figures, all told, in the health reading.
    fn with_guard(&self, mut health: performance_meter::AudioHealth) -> performance_meter::AudioHealth {
        use std::sync::atomic::Ordering::Relaxed;
        health.sampler_late_reads = self.sampler_late_reads();
        let Some(guard) = &self.guard else { return health };
        let c = &guard.counters;
        let ms = |frames: u64| frames as f64 * 1_000.0 / f64::from(self.config.rate.hz().max(1));
        health.ahead_underruns = c.underruns.load(Relaxed);
        health.ahead_restarts = c.restarts.load(Relaxed);
        health.ahead_rewinds = c.rewinds.load(Relaxed);
        health.ahead_stale_ms = ms(c.stale_frames.load(Relaxed));
        if !guard.shared.on.load(Relaxed) {
            return health;
        }
        health.ahead_ms = ms(c.fill_frames.load(Relaxed));
        health.ahead_aim_ms = ms(c.depth_frames.load(Relaxed));
        let rendered = ms(c.frames.load(Relaxed)) * 1e6;
        health.ahead_load = if rendered > 0.0 {
            c.render_ns.load(Relaxed) as f64 / rendered
        } else {
            0.0
        };
        health
    }

    /// What every effect slot in the graph is: playing (its processor's
    /// name and latency) or unavailable (and why), in slot order.
    /// How many workers the graph runs its independent processors on
    /// beside the real-time thread (`Config::workers`, or the machine's).
    #[must_use]
    pub const fn workers(&self) -> usize {
        self.workers
    }

    /// Costs for independently metered slots. Never split an aggregate between inserts.
    pub fn insert_costs(&self) -> BTreeMap<u64, (u32, f64)> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        let ids: BTreeMap<_, _> = mix
            .nodes
            .iter()
            .filter_map(|(role, node)| match role {
                Role::Effect(Effect::Block(id)) => Some((*node, *id)),
                _ => None,
            })
            .collect();
        mix.graph
            .meters()
            .into_iter()
            .filter_map(|m| {
                let id = ids.get(&m.node?)?;
                Some((*id, (m.meter.latency_frames(), m.meter.stats().load_percent)))
            })
            .collect()
    }

    /// Every meter, in the order things run: the whole graph, each
    /// processor, how late the device woke.
    pub fn meters(&self) -> Vec<ProcessorMeter> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.graph
            .meters()
            .into_iter()
            .map(|meter| ProcessorMeter {
                name: meter.meter.name(),
                node: meter.node.map(|node| node.to_string()),
                latency_frames: meter.meter.latency_frames(),
                stats: meter.meter.stats(),
            })
            .collect()
    }

    /// What each hosted plug-in says of itself now.
    pub(crate) fn ask_plugins(&self) -> std::collections::BTreeMap<plugin_host::InstanceId, super::mix::PluginSays> {
        let (host, feed, instances) = {
            let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(hosting) = &mix.hosting else {
                return Default::default();
            };
            (
                Arc::clone(&hosting.host),
                hosting.feed.clone(),
                mix.effects.values().filter_map(|node| node.instance).collect::<Vec<_>>(),
            )
        };
        instances
            .into_iter()
            .filter_map(|instance| {
                let now = host.instance(instance).ok()?;
                let said = super::mix::PluginSays {
                    latency: now.latency.0,
                    crashed: matches!(now.lifecycle, plugin_host::Lifecycle::Crashed { .. }),
                    claims: feed.as_ref().is_some_and(|feed| feed.playback_claimed(instance).unwrap_or(false)),
                };
                Some((instance, said))
            })
            .collect()
    }

    /// Report every meter and the device's xruns as metrics, free what the
    /// real-time side has finished with, and compensate a hosted plug-in's
    /// new latency. Call it every few seconds.
    pub fn report(&self) {
        self.follow_effect_library();
        // Asked with the mix let go: a plug-in busy with itself takes seconds
        // to answer, and the set goes on meanwhile.
        let said = self.ask_plugins();
        // Making one again can take seconds: not as the set is about to go on.
        let ending = self.song_ends_within(10.0);
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.follow_hosted_latencies(&said);
        mix.claims.extend(said.iter().map(|(instance, said)| (*instance, said.claims)));
        // A plug-in that claimed (or gave back) its timeline's playback: its
        // track's notes stop (or start) going to it as events.
        let state = self.project.state();
        // And the loop the transport plays round: in every timeline.
        // Between blocks a report must not put back the previous range
        // over a newer one just sent by a ruler drag.
        let looped = mix.set_looping(looping_of(&self.transport.sent()));
        let crashed = !ending && mix.make_crashed_again(&said);
        if mix.read_claims(&state) || crashed {
            mix.follow(&state);
        } else if looped {
            mix.follow_loop(|| state.clone());
        }
        mix.graph.collect();
        mix.release_gone();
        for effect in mix.effects.values() {
            (effect.collect)();
            // Its envelopes back, and those with no room before sent.
            if let Some(controller) = &effect.controller {
                controller.collect();
            }
        }
        mix.say_silent_plugins(&state);
        mix.report_light_safety();
        mix.graph.report();
        drop(mix);
        let readings = self.readings();
        let budget = self.reading_device().block_ms() * 1000.;
        // Check the recording volume on the keeper, outside the frame loop.
        let remaining = self.space_for(&state);
        {
            let mut load = self.effect_load.lock().unwrap_or_else(PoisonError::into_inner);
            load.observe(&readings, budget);
            load.remaining = remaining;
        }
        if let Some(heard) = self.device_heard() {
            let (missed_callbacks, deadline_incidents) = heard.times().deadline_counts();
            tracing::info!(missed_callbacks, deadline_incidents, "null device deadlines");
        }
        if let Some(active) = &self.guard {
            let fallbacks = active.shared.fallbacks.swap(0, std::sync::atomic::Ordering::Relaxed);
            if fallbacks != 0 {
                tracing::warn!(fallbacks, "Buffer Guard ran dry, switching to live playback");
            }
            let guard = self.with_guard(Default::default());
            tracing::info!(
                ahead_ms = guard.ahead_ms,
                ahead_aim_ms = guard.ahead_aim_ms,
                ahead_load = guard.ahead_load,
                ahead_underruns = guard.ahead_underruns,
                ahead_rewinds = guard.ahead_rewinds,
                ahead_restarts = guard.ahead_restarts,
                "buffer guard"
            );
        }
        let status = self.device_status();
        tracing::info!(
            { telemetry::metric::DEVICE_XRUNS } = status.xruns,
            { telemetry::metric::OUTPUT_DROPOUTS } = self.dropouts(),
            frames = status.frames,
            "device report"
        );
    }

    /// Whether the song's file says all the song does. None while that's
    /// being changed (it never waits), and with no file.
    pub fn song_saved(&self) -> Option<bool> {
        // Another machine's song is saved there.
        self.session.is_saved().filter(|_| !self.is_elsewhere())
    }

    /// What the song came back with that its file doesn't say, for the
    /// window to say and ask about. Never waits.
    pub fn came_back(&self) -> Option<project_file::CameBack> {
        self.session.came_back().filter(|_| !self.is_elsewhere())
    }

    /// Whether the song's file says all it does, and what it came back
    /// with. None while it's being changed: ask again. Never waits.
    pub fn song_stands(&self) -> Option<(Option<bool>, Option<project_file::CameBack>)> {
        // Another machine's song is saved there.
        if self.is_elsewhere() {
            return Some((None, None));
        }
        self.session.stands()
    }

    /// The song is wanted as it is, with all it came back with.
    pub fn keep_came_back(&self) {
        self.session.keep_came_back();
    }

    /// Whether something else has written the song's file since, looked at
    /// on a thread of its own ([`came_back`](Self::came_back) says it): asked
    /// every moment or so by whoever shows the song.
    pub fn look_outside(&self) {
        use std::sync::atomic::Ordering::AcqRel;
        if self.is_elsewhere() || self.looking_outside.swap(true, AcqRel) {
            return;
        }
        let (session, looking) = (self.session.clone(), Looking(self.looking_outside.clone()));
        let look = move || {
            let _looking = looking;
            session.look_outside(crate::song_differences::differences);
        };
        if let Err(why) = std::thread::Builder::new().name("song file".into()).spawn(look) {
            tracing::warn!(%why, "whether the song's file was written by something else isn't known");
        }
    }

    /// What was chosen of a song's file written by something else while the
    /// song was open. Reads and writes the song's file: never on a window's
    /// thread.
    ///
    /// # Errors
    /// In words: the file doesn't read, or the copy couldn't be written.
    pub fn choose_outside(&self, choice: Outside) -> Result<(), String> {
        match choice {
            Outside::Mine => self.session.keep_mine(),
            Outside::Both => self.session.take_both().map_err(|why| why.to_string())?,
        }
        Ok(())
    }

    /// The song's file as it is on disk now, as a song.
    ///
    /// # Errors
    /// It doesn't read, in words.
    pub fn file_as_song(&self) -> Result<ProjectState, String> {
        self.session.file_as_song()
    }

    /// Time on the recording volume at the armed inputs’ current PCM rate.
    pub fn recording_seconds_left(&self) -> Option<u64> {
        self.effect_load.try_lock().ok()?.remaining
    }

    /// Last keeper sample, without consuming the audio health interval.
    pub fn audio_load(&self) -> Option<f64> {
        Some(self.effect_load.try_lock().ok()?.cpu)
    }

    /// The most expensive track if its effects alone exceeded the device
    /// deadline on average over the last reporting interval.
    pub fn overloaded_track(&self) -> Option<(TrackId, u32)> {
        self.effect_load.try_lock().ok()?.worst
    }

    /// Every hosted plug-in putting out only silence while it hears sound
    /// (for [`silence_watch::SAY_AFTER_SECONDS`] or more, never sounding):
    /// most often one with no licence on this computer. The report timer
    /// also says each once in the log.
    pub fn silent_plugins(&self) -> Vec<crate::SilentPlugin> {
        let state = self.project.state();
        self.mix.lock().unwrap_or_else(PoisonError::into_inner).silent_plugins(&state)
    }

    /// Every strip's levels after its fader (peak, hold, RMS, clips), read
    /// at the caller's pace: keep the handle and call
    /// [`Meters::levels`] (or [`Meters::track`], [`Meters::master`]) as often
    /// as it draws. Never waits on the audio thread.
    #[must_use]
    pub fn levels(&self) -> Meters {
        self.meters.clone()
    }
}

/// One processor's meter, as reported: which processor, and its numbers.
#[derive(Debug, Clone, Serialize)]
pub struct ProcessorMeter {
    /// "transport", "audio items", "track fader"; "graph" for the whole
    /// block and "wake-up lateness" for how late the device woke.
    pub name: &'static str,
    /// Which node in the graph, for names that repeat.
    pub node: Option<String>,
    pub latency_frames: u32,
    pub stats: BlockStats,
}

/// The loop `transport` plays round, in seconds; `None` while it doesn't
/// loop.
pub(crate) fn looping_of(transport: &transport::TransportState) -> Option<(f64, f64)> {
    let seconds = |samples: time::Samples| samples.0 as f64 / f64::from(transport.rate.hz());
    transport
        .loop_range
        .filter(|_| transport.looping)
        .map(|range| (seconds(range.start), seconds(range.end)))
}

/// Sample on the keeper thread, independently of audio health reads.
/// Charge sleeping inserts zero by dividing by elapsed graph blocks.
#[derive(Default)]
pub(crate) struct EffectLoad {
    blocks: u64,
    cpu: f64,
    remaining: Option<u64>,
    micros: BTreeMap<TrackId, f64>,
    worst: Option<(TrackId, u32)>,
}

impl EffectLoad {
    fn observe(&mut self, readings: &[engine_readings::Reading], budget: f64) {
        use engine_readings::Part;
        let mut blocks = 0;
        let mut micros = BTreeMap::new();
        for r in readings {
            match r.part {
                Part::Graph => {
                    blocks = r.stats.blocks;
                    self.cpu = r.stats.load_percent;
                }
                Part::Effect { track } => *micros.entry(TrackId(track)).or_insert(0.) += r.stats.mean_micros * r.stats.blocks as f64,
                _ => {}
            }
        }
        let available = blocks.saturating_sub(self.blocks) as f64 * budget;
        self.worst = micros
            .iter()
            .filter_map(|(&track, &total)| {
                let used = total - self.micros.get(&track)?;
                (available > 0. && used >= available).then(|| (track, (used / available * 100.).round() as u32))
            })
            .max_by_key(|&(_, percent)| percent);
        self.blocks = blocks;
        self.micros = micros;
    }
}

#[test]
fn identifies_overloaded_chain_and_forgets_old_spikes() {
    use engine_readings::{Part, Reading};
    let mut monitor = EffectLoad::default();
    let sample = |blocks, mean_micros| {
        let reading = |part, mean_micros| Reading {
            part,
            stats: architect::rt::BlockStats {
                blocks,
                mean_micros,
                ..Default::default()
            },
            latency_frames: 0,
        };
        [
            reading(Part::Graph, 0.),
            reading(Part::Effect { track: 4 }, mean_micros),
            reading(Part::Effect { track: 4 }, mean_micros),
            reading(Part::Media { track: 3 }, 5000.),
        ]
    };
    monitor.observe(&sample(100, 100.), 1000.);
    monitor.observe(&sample(200, 350.), 1000.);
    assert_eq!(monitor.worst, Some((TrackId(4), 120)));
    monitor.observe(&sample(300, 300.), 1000.);
    assert_eq!(monitor.worst, None);
}

/// What is wanted of a song's file written by something else meanwhile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outside {
    /// The song as it is here: the next save writes the file over.
    Mine,
    /// What each changed, together.
    Both,
}

/// One look at a time, over however it ends.
struct Looking(std::sync::Arc<std::sync::atomic::AtomicBool>);

impl Drop for Looking {
    fn drop(&mut self) {
        self.0.store(false, std::sync::atomic::Ordering::Release);
    }
}
