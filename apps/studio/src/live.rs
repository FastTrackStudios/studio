//! The Signal panel, live: the levels between the blocks of the chain shown
//! (into its first, then out of each), as the slots measure them while
//! they're read; the spectrum of what leaves it, from one tap of the
//! engine's; what's coming in and how late it's heard. Read a few times a
//! second into what the chain view draws (`signal_view::Live`). Only with
//! the engine in this process.

use std::thread::JoinHandle;

use project::ProjectState;
use render::{Listening as _, ListeningRef, Point, ReadTaps, Tap};
use studio_engine::Engine;
use track::TrackId;

/// What a floating effect's slot shows of itself, without the panel's
/// chain; `None` while the engine is changing its mix (ask again).
pub fn effect(engine: &Engine, slot: u64) -> Option<signal_view::Live> {
    let mut live = signal_view::Live::default();
    if let Some(readings) = engine.compressor_meters(slot).ok()? {
        live.compressors.push((slot.to_string(), readings));
    }
    Some(live)
}

/// How much each reading of the tap measures: short, so it follows a knob.
const READ_SECONDS: f64 = 0.15;

/// Where `track`'s chain is tapped: what leaves it. One place, however the
/// chain grows.
fn leaving(track: TrackId) -> Point {
    Point { track, at: Tap::PostFx }
}

/// The levels between a chain's blocks, dB: into the first, then out of
/// each, from what each block's slot measured (in, out). A block that
/// doesn't play passes on what it was given; with none playing, what
/// `leaves` the chain is what comes in.
fn between(blocks: &[Option<(f32, f32)>], leaves: f32) -> Vec<f32> {
    let into = blocks.iter().flatten().next().map_or(leaves, |(into, _)| *into);
    let out = blocks.iter().scan(into, |level, block| {
        *level = block.map_or(*level, |(_, out)| out);
        Some(*level)
    });
    std::iter::once(into).chain(out).collect()
}

/// The slots of `track`'s chain in order; none of one the engine runs as
/// one node (more layers, modules), which the panel shows no levels in.
fn slots(project: &ProjectState, track: TrackId) -> Vec<u64> {
    let chain = project.effects.chain(effect_chains::Owner::Track(track));
    let plain = chain.filter(|chain| chain.lanes.len() == 1 && chain.lanes[0].modules.is_empty());
    let blocks = plain.into_iter().flat_map(|chain| &chain.lanes[0].blocks);
    blocks.map(|block| block.id.parse().unwrap_or_default()).collect()
}

/// What a slot measured, in and out, dB: the louder of its two sides.
fn in_and_out(feeds: &[(String, Vec<f64>)]) -> Option<(f32, f32)> {
    let level = |name: &str| {
        let (_, db) = feeds.iter().find(|(fed, _)| fed == name)?;
        db.iter().copied().reduce(f64::max).map(|db| db as f32)
    };
    Some((level("input")?, level("output")?))
}

/// The tap the panel has open, and the track it wants it on.
#[derive(Debug, Default)]
pub struct Taps {
    wanted: Option<TrackId>,
    open: Option<TrackId>,
    /// The tap being moved: the engine works its whole mix out for it, up
    /// to half a second in a big song, so never on the window's thread.
    moving: Option<JoinHandle<()>>,
    /// What was read last, shown while the engine is busy.
    last: Option<signal_view::Live>,
}

impl Taps {
    /// The panel shows `track`'s chain now (none: it's closed).
    pub fn want(&mut self, track: Option<TrackId>) {
        self.wanted = track;
    }

    /// Put the tap where it's wanted and read the chain. `wait`: until it's
    /// there (a window nobody looks at, driven frame by frame).
    pub fn follow(&mut self, engine: &Engine, project: &ProjectState, wait: bool) -> Option<signal_view::Live> {
        if self.moving.as_ref().is_some_and(|moving| !moving.is_finished()) {
            return self.last.clone();
        }
        self.moving = None;
        if self.open != self.wanted {
            let (from, to) = (self.open, self.wanted);
            self.open = to;
            self.last = None;
            self.go(&engine.listening, from, to, wait);
        }
        let track = self.open?;
        if self.moving.is_none()
            && let Some(live) = self.read(engine, project, track, wait)
        {
            self.last = Some(live);
        }
        self.last.clone()
    }

    /// Close the tap on `from`'s chain and open one on `to`'s.
    fn go(&mut self, listening: &ListeningRef, from: Option<TrackId>, to: Option<TrackId>, wait: bool) {
        let listening = listening.clone();
        let moved = move || {
            if let Some(from) = from {
                listening.close_live_tap(leaving(from));
            }
            if let Some(to) = to {
                // A track that's gone between frames: nothing to tap, said by the empty meter.
                let _ = listening.open_live_tap(leaving(to), Some(1.0));
            }
        };
        if wait {
            moved();
        } else {
            // Not started: no tap, so no spectrum, and the levels all the same.
            self.moving = std::thread::Builder::new().name("chain tap".into()).spawn(moved).ok();
        }
    }

    /// `track`'s chain as it's heard now; `None` while the engine is
    /// changing its mix.
    fn read(&mut self, engine: &Engine, project: &ProjectState, track: TrackId, wait: bool) -> Option<signal_view::Live> {
        let blocks = slots(project, track)
            .into_iter()
            .map(|slot| Some(engine.effect_feeds(slot).ok()?.as_deref().and_then(in_and_out)))
            .collect::<Option<Vec<_>>>()?;
        let compressors = project
            .effects
            .chain(effect_chains::Owner::Track(track))
            .into_iter()
            .flat_map(|chain| &chain.lanes)
            .flat_map(|lane| &lane.blocks)
            .filter(|block| matches!(block.kind.processor().to_string().as_str(), "fts:comp" | "fts:de-esser"))
            .filter_map(|block| Some((block.id.clone(), engine.compressor_meters(block.id.parse().ok()?).ok()??)))
            .collect();
        let tapped = engine.listening.read_live_taps(ReadTaps {
            point: Some(leaving(track)),
            seconds: Some(READ_SECONDS),
        });
        if tapped.is_empty() {
            // Closed by another window on the same chain: open again, read next time.
            self.go(&engine.listening, None, Some(track), wait);
        }
        let figures = tapped.into_iter().next().and_then(|read| read.figures);
        let leaves = figures.as_ref().map_or(-120.0, |figures| figures.rms_dbfs.max(-120.0) as f32);
        let spectrum = figures
            .map(|figures| figures.bands_db.iter().map(|db| (*db).max(-120.0) as f32).collect())
            .unwrap_or_default();
        let (status, note) = heard(engine, project, track);
        Some(signal_view::Live {
            levels: between(&blocks, leaves),
            spectrum,
            status,
            note,
            compressors,
        })
    }
}

/// What's coming into `track` and how late it's heard (the device's round
/// trip, and the mix's delay compensation with the live rig's patch where
/// the track holds one, as the engine reports them), or
/// why nothing is heard.
fn heard(engine: &Engine, project: &ProjectState, track: TrackId) -> (String, Option<String>) {
    let strip = project.mixer.strip(track);
    let name = project
        .tracks
        .get(track)
        .map_or_else(|| format!("Track {}", track.0), |track| track.name.clone());
    let rate = f64::from(engine.config.rate.hz());
    let device = engine.device_status().latency;
    let round_trip = f64::from(device.input_frames + device.output_frames) / rate * 1_000.0;
    let patch = engine.rig_on(track).map_or(0, |rig| rig.latency());
    let mix = f64::from(engine.latency().unwrap_or(0) + patch) / rate * 1_000.0;
    let port = project.mixer.ports(track).input.as_ref();
    let missing = engine
        .listed_midi_ports()
        .is_some_and(|listed| listed.misses_input(strip.input, port));
    let input = match strip.input {
        Some(mixer::Input::Audio { channel }) => format!("input {}", channel + 1),
        Some(mixer::Input::Stereo { channel }) => format!("inputs {}/{}", channel + 1, channel + 2),
        Some(mixer::Input::Midi { .. }) => port.map_or_else(|| "MIDI in".to_owned(), |port| port.called().to_owned()),
        None => "no input".to_owned(),
    };
    let status = format!(
        "{name}: {input} · heard {:.1} ms late (device {round_trip:.1} + mix {mix:.1})",
        round_trip + mix
    );
    let note = match (strip.input, strip.armed, strip.monitoring) {
        (None, _, _) => Some("Give the track an input to play through its chain".to_owned()),
        _ if missing => Some(format!("{input} isn't connected")),
        (_, false, _) => Some("Arm the track to hear its input through the chain".to_owned()),
        (_, true, mixer::Monitoring::Off) => Some("Turn monitoring on to hear its input through the chain".to_owned()),
        _ => None,
    };
    (status, note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chains_levels_are_into_its_first_block_and_out_of_each() {
        let loud = Some((-20.0, -6.0));
        assert_eq!(between(&[loud, Some((-6.0, -9.0))], -9.5), [-20.0, -6.0, -9.0]);
        assert_eq!(
            between(&[None, loud, None], -7.0),
            [-20.0, -20.0, -6.0, -6.0],
            "one that doesn't play passes on"
        );
        assert_eq!(between(&[], -12.0), [-12.0], "no block: what comes in leaves");
    }
}
