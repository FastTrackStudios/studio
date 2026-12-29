//! The device cannot report a block it hasn't finished. Observe it from the
//! window and the device keeper, with one incident shared by both.
use crate::{Effect, Engine, NodeId, Role, Transport as _};
use graph_engine::{Claim, SoundClock};
use project::Project as _;

#[derive(Default)]
pub(crate) struct Watch {
    since: Option<u64>,
    blocks: u64,
    incident: Option<Incident>,
}

struct Incident {
    line: String,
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
            self.incident = Some(Incident {
                line,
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

fn machine_load() -> Option<f64> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        let mut load = 0.0;
        // SAFETY: the caller supplies one writable double for one reading.
        return (unsafe { libc::getloadavg(&raw mut load, 1) } == 1).then_some(load);
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    None
}

fn exporting(label: &str) -> bool {
    label == "Rendering" || label.starts_with("Exporting ") || label.starts_with("Bouncing ")
}

impl Engine {
    /// A single warning until another device block completes. Never take a
    /// device lock behind a driver being reopened.
    pub fn sound_warning(&self, jobs: &[jobs::Job]) -> Option<String> {
        let clock = self.sound_clock.as_deref()?;
        let playing = self.transport.sent().playing
            && !jobs.iter().any(|j| exporting(&j.label))
            && self.device.try_lock().is_ok_and(|device| !device.as_device().status().lost);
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
        let Some(Role::Effect(effect)) = role else { return fallback() };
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
