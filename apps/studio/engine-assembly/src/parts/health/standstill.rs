//! The device cannot report a block it hasn't finished. Observe it from the
//! window and the device keeper, with one incident shared by both.
use crate::{Effect, Engine, NodeId, Role, Transport as _};
use graph_engine::{Claim, SoundClock};
use project::Project as _;

mod recovery;

#[derive(Default)]
pub(crate) struct Watch {
    since: Option<u64>,
    blocks: u64,
    incident: Option<Incident>,
    retry_after: u64,
    recovering: bool,
    watching: bool,
}

struct Incident {
    line: String,
    attempted: bool,
    claims: Vec<Claim>,
    unwoken: Vec<usize>,
    callback_since: Option<u64>,
    load: Option<f64>,
    since: u64,
}

impl Watch {
    fn observe(&mut self, clock: &SoundClock, playing: bool, now: u64, name: impl FnOnce(NodeId) -> Option<String>) -> Option<Incident> {
        let (blocks, last) = clock.progress();
        if !playing || self.since.is_none() || self.blocks != blocks {
            self.blocks = blocks;
            self.since = playing.then_some(if self.since.is_none() { now } else { last });
            return self.incident.take();
        }
        let since = self.since.unwrap_or(now);
        if now.saturating_sub(since) >= 1000 && self.incident.is_none() {
            let claims = clock.claims();
            let waiting = claims.first().and_then(|claim| name(claim.node));
            let mut line = "Sound is standing still".to_owned();
            if let Some(label) = waiting {
                line.push_str(": waiting for ");
                line.push_str(&label);
            }
            // The local journal may identify a strip. Keep names out of OTLP.
            eprintln!("Session audio: {line:?} jobs={claims:?}");
            #[cfg(target_os = "linux")]
            for claim in &claims {
                if let Some(tid) = claim.worker.and_then(|worker| clock.worker_tid(worker)) {
                    log_wait(tid);
                }
            }
            self.incident = Some(Incident {
                line,
                attempted: false,
                claims,
                unwoken: clock.unwoken(),
                callback_since: clock.callback_since(),
                load: machine_load(),
                since,
            });
        }
        None
    }
}

// Read only a stalled worker, from the observer. Classify blocked I/O,
// mutex waits and runnable work without logging paths or process names.
#[cfg(target_os = "linux")]
fn log_wait(tid: usize) {
    let read = |file: &str| std::fs::read_to_string(format!("/proc/self/task/{tid}/{file}")).unwrap_or_default();
    let stat = read("stat");
    let Some((_, fields)) = stat.rsplit_once(") ") else { return };
    let field = |n: usize| fields.split_whitespace().nth(n - 3).unwrap_or("?");
    eprintln!(
        "Session audio: tid={tid} state={} major_faults={} cpu={} rt_priority={} policy={} wait={} schedstat={}",
        field(3),
        field(12),
        field(39),
        field(40),
        field(41),
        read("wchan").trim(),
        read("schedstat").trim()
    );
}

fn machine_load() -> Option<f64> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let mut load = 0.0;
        // SAFETY: the caller supplies one writable double for one reading.
        (unsafe { libc::getloadavg(&raw mut load, 1) } == 1).then_some(load)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

fn exporting(label: &str) -> bool {
    label == "Rendering" || label.starts_with("Exporting ") || label.starts_with("Bouncing ")
}

fn device_available<T>(device: &std::sync::Mutex<T>, lost: impl FnOnce(&T) -> bool) -> bool {
    match device.try_lock() {
        Ok(device) => !lost(&device),
        // The keeper can be reading the same device. Contention says
        // nothing about recovery. Only progress or a real stop ends it.
        Err(std::sync::TryLockError::WouldBlock) => true,
        Err(std::sync::TryLockError::Poisoned(_)) => false,
    }
}

impl Engine {
    /// A single warning until another device block completes. Never take a
    /// device lock behind a driver being reopened.
    pub fn sound_warning(&self, jobs: &[jobs::Job]) -> Option<String> {
        let clock = self.sound_clock.as_deref()?;
        let playing = self.transport.sent().playing
            && !jobs.iter().any(|j| exporting(&j.label))
            && device_available(&self.device, |device| device.as_device().status().lost);
        let mut watch = self.sound_watch.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let now = clock.now_ms();
        if let Some(event) = watch.observe(clock, playing, now, |node| self.waiting_for(node)) {
            // No project or track names in telemetry.
            tracing::warn!(target: "studio::audio", duration_ms = now.saturating_sub(event.since),
                blocks = watch.blocks, jobs = ?event.claims, unwoken = ?event.unwoken,
                callback_missing = event.callback_since.is_none(),
                callback_ms = ?event.callback_since.map(|t| now.saturating_sub(t)),
                load_1m = ?event.load, "sound standstill");
        }
        watch.incident.as_ref().map(|event| event.line.clone())
    }

    fn waiting_for(&self, node: NodeId) -> Option<String> {
        let state = self.project.state();
        let mix = self.mix.try_lock().ok()?;
        let role = mix.nodes.iter().find_map(|(role, &id)| (node == id).then_some(role));
        let fallback = || {
            mix.graph
                .meters()
                .into_iter()
                .find(|m| m.node == Some(node))
                .map(|m| m.meter.name().to_string())
        };
        let Some(Role::Effect(effect)) = role else {
            let name = fallback()?;
            let Some(role) = role else { return Some(name) };
            let track = match role {
                Role::Player { track, .. }
                | Role::Fader(track)
                | Role::PreFx(track)
                | Role::Trim(track)
                | Role::MidiInput(track)
                | Role::Input(track)
                | Role::MidiOutput(track)
                | Role::MidiOutlet(track)
                | Role::Click(track)
                | Role::VideoOutlet(track)
                | Role::Meter(track) => state.tracks.get(*track),
                _ => None,
            };
            return Some(track.map_or_else(|| name.clone(), |track| format!("{name} on {}", track.name)));
        };
        let Some(effect_node) = mix.effects.get(effect) else {
            return fallback();
        };
        let made = &effect_node.made;
        let name = if made.name.is_empty() {
            made.kind.to_string()
        } else {
            made.name.clone()
        };
        let owner = match effect {
            Effect::Block(id) => state.effects.block(*id).map(|(owner, ..)| owner),
            Effect::Chain(owner) => Some(*owner),
        };
        use effect_chains::Owner;
        let track = match owner {
            Some(Owner::Track(track) | Owner::Input(track)) => Some(track),
            Some(Owner::Item(item)) => state.items.get(item).map(|item| item.track),
            Some(Owner::Master) => return Some(format!("{name} on Master")),
            _ => None,
        };
        Some(match track.and_then(|id| state.tracks.get(id)) {
            Some(track) => format!("{name} on {}", track.name),
            None => name,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::Audio;
    use processor::{Format, Inputs, Outputs, Port, Processor};
    use std::sync::mpsc;
    use time::{Block, SampleRate};

    // The processor sleeps until the observer releases it. Advancing only
    // the observer's time keeps the test independent of scheduler delays.
    struct Sleeper(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl Processor for Sleeper {
        fn name(&self) -> &'static str {
            "Sleeping compressor"
        }
        fn ports(&self) -> &[Port] {
            const PORTS: &[Port] = &[Port::output::<Audio>("out")];
            PORTS
        }
        fn process(&mut self, _: &Block, _: &Inputs<'_>, _: &mut Outputs<'_>) {
            self.0.send(()).unwrap();
            self.1.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        }
    }

    fn graph() -> (graph_engine::GraphController, graph_engine::GraphProcessor) {
        graph_engine::graph_with_workers(
            Format {
                max_frames: 128,
                channels: 2,
                events: 8,
            },
            8,
            2,
        )
    }

    #[test]
    fn sound_standstill_names_a_sleeping_processor_and_reports_once_on_recovery() {
        let (mut graph, mut player) = graph();
        let clock = player.watch_sound();
        let (started, waiting) = mpsc::channel();
        let (release, sleep) = mpsc::channel();
        let (release_peer, sleep_peer) = mpsc::channel();
        let peer = graph.add(Sleeper(started.clone(), sleep_peer)).unwrap();
        let effect = graph.add(Sleeper(started, sleep)).unwrap();
        let master = graph.add_outlet::<Audio>().unwrap();
        graph.connect(effect, "out", master, "in").unwrap();
        graph.connect(peer, "out", master, "in").unwrap();
        graph.commit().unwrap();
        let mut watch = Watch::default();
        let name = |node| {
            graph
                .meters()
                .into_iter()
                .find(|meter| meter.node == Some(node))
                .map(|meter| meter.meter.name().to_string())
        };
        let start = clock.now_ms();
        watch.observe(&clock, true, start, name);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                clock.enter();
                player.process(&Block::new(0, 128, SampleRate::constant(48_000))).unwrap();
                clock.finish();
            });
            for _ in 0..2 {
                waiting.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
            }
            assert!(watch.observe(&clock, true, start + 999, name).is_none());
            assert!(watch.incident.is_none());
            assert!(watch.observe(&clock, true, start + 1000, name).is_none());
            let incident = watch.incident.as_ref().unwrap();
            assert_eq!(incident.line, "Sound is standing still: waiting for Sleeping compressor");
            assert_eq!(incident.claims.len(), 2);
            assert!(incident.claims.iter().any(|job| job.worker.is_some()));
            assert!(incident.claims.iter().any(|job| job.node == effect));
            assert!(incident.callback_since.is_some());
            assert!(watch.observe(&clock, true, start + 1400, name).is_none());
            release.send(()).unwrap();
            release_peer.send(()).unwrap();
        });
        let event = watch.observe(&clock, true, start + 1500, name).unwrap();
        assert_eq!(event.since, start);
        assert!(watch.incident.is_none());
        assert!(clock.claims().is_empty());
        assert_eq!(clock.progress().0, 1);
    }

    #[test]
    fn sound_standstill_survives_a_busy_device_lock() {
        let device = std::sync::Mutex::new(false);
        let mut held = device.lock().unwrap();
        assert!(device_available(&device, |lost| *lost));
        *held = true;
        drop(held);
        assert!(!device_available(&device, |lost| *lost));
    }

    #[test]
    fn sound_standstill_excludes_exports() {
        for label in ["Rendering", "Exporting mix", "Bouncing 3 songs"] {
            assert!(exporting(label));
        }
        assert!(!exporting("Loading waveforms"));
    }

    #[test]
    fn sound_standstill_ignores_stopped_time_and_distinguishes_an_absent_callback() {
        let (_, mut player) = graph();
        let clock = player.watch_sound();
        let mut watch = Watch::default();
        for time in [0, 5000, 8000] {
            assert!(watch.observe(&clock, false, time, |_| None).is_none());
            assert!(watch.incident.is_none());
        }
        watch.observe(&clock, true, 8001, |_| None);
        assert!(watch.incident.is_none());
        watch.observe(&clock, true, 9001, |_| None);
        let event = watch.observe(&clock, false, 9300, |_| None).unwrap();
        assert!(event.callback_since.is_none());
        assert!(event.claims.is_empty());
        assert_eq!(event.line, "Sound is standing still");
        assert!(watch.observe(&clock, false, 9400, |_| None).is_none());
    }
}

#[cfg(test)]
#[test]
fn sound_standstill_never_restarts_a_slow_but_advancing_graph() {
    let (_, mut player) = graph_engine::graph_with_workers(
        processor::Format {
            max_frames: 128,
            channels: 2,
            events: 8,
        },
        8,
        0,
    );
    let clock = player.watch_sound();
    let mut watch = Watch::default();
    watch.observe(&clock, true, 1, |_| None);
    for _ in 0..500 {
        clock.enter();
        clock.finish();
        let (_, last) = clock.progress();
        watch.observe(&clock, true, last + 999, |_| None);
        watch.observe(&clock, true, last + 999, |_| None);
        assert!(watch.incident.is_none());
    }
}
