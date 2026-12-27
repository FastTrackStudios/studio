//! A hosted plug-in's sound, whatever its format and wherever it runs: the
//! half of plug-in hosting the graph sees.
//!
//! - [`PluginSound`]: gives an instance's sound as a
//!   `processor::Processor`. Every format's host does (CLAP, VST3, Audio
//!   Units), and so does the sandbox, whose processor hands each block to a
//!   child process. The engine never asks which.
//! - **One shape in the graph.** [`ports_for`] says a plug-in's graph
//!   ports from its own ([`plugin_host::Ports`]): sound in ([`SOUND_IN`]),
//!   a sidechain in ([`KEY`], when it has an input besides its main one),
//!   notes in ([`NOTES`]), the transport's timeline ([`TIMELINE`]) and
//!   sound out ([`SOUND_OUT`]), in that order. A sandboxed instance has the
//!   same ports as the one in the engine, so moving it is invisible to the
//!   graph.
//! - **One block at a time, with the song's position.** [`song_position`]
//!   turns the block's first run of the timeline into the
//!   [`plugin_host::SongPosition`] each format tells its plug-in.
//! - **A new process call at every discontinuity.** The engine splits its
//!   blocks at a locate and at a loop wrap, so a block's first frame is
//!   exactly its song position and no block straddles a jump: what
//!   `clap-extensions`' `host-timeline/1` promises (its doc, "The
//!   transport"). Every host keeps it: the timeline reaches the plug-in
//!   whole (a sandbox carries each of the block's timeline events to its
//!   child, not only the first), and a host whose format takes one
//!   position per call (VST3's `ProcessContext`, an Audio Unit's render)
//!   splits its call at each run of the timeline. A block a sandboxed
//!   plug-in missed (late, passed dry) is a jump it sees as a locate.
//! - **FTS host extensions are CLAP's alone.** VST3 and Audio Units have
//!   nothing like `host-timeline/1`, `host-actions/1` or `host-events/1`;
//!   a plug-in that asks for one the sandbox doesn't forward runs in the
//!   engine (`plugin_host::place`).
//! - **Parameters** set through [`plugin_host::PluginHost::set_value`] go
//!   on a lock-free queue to the processor and reach the plug-in at the
//!   start of the next block; automation comes through
//!   `Processor::automate`, on its frame. Latency, tail and state are the
//!   service's.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::boxed::Box;

use audio::Audio;
use midi::Midi;
use plugin_host::{InstanceId, LoopRange, Meter, PluginError, Ports, SongPosition, TimeSignature};
use processor::{Direction, Port, Processor};
use transport::{Run, Timeline};

/// The graph's sound into the plug-in's main input.
pub const SOUND_IN: &str = "in";
/// The graph's sound into the plug-in's sidechain: its first audio input
/// that isn't the main one ([`Ports::key_input`]).
pub const KEY: &str = "key";
/// Notes and MIDI into the plug-in.
pub const NOTES: &str = "midi";
/// The transport's timeline: where the song is, each block.
pub const TIMELINE: &str = "timeline";
/// Live notes into the plug-in: a played keyboard, a monitored armed
/// track. Beside [`NOTES`] (the track's own, from its items) on a plug-in
/// that tells the two apart ([`ports_with_live`]: CLAP marks these
/// `CLAP_EVENT_IS_LIVE`, `timeline-notes.draft/1`'s rule).
pub const LIVE: &str = "live";
/// The plug-in's main output.
pub const SOUND_OUT: &str = "out";

/// A main input or output wider than a pair carries its channels past the
/// first two on ports of their own, each a pair, input and output alike:
/// `main2` is channels 3 and 4, `main3` 5 and 6, …
pub const MAIN_PAIRS: [&str; 15] = [
    "main2", "main3", "main4", "main5", "main6", "main7", "main8", "main9", "main10", "main11", "main12", "main13", "main14", "main15",
    "main16",
];

/// How many pairs past its first a port of `channels` channels carries.
#[must_use]
pub fn pairs_past_the_first(channels: u16) -> usize {
    usize::from(channels).div_ceil(2).saturating_sub(1).min(MAIN_PAIRS.len())
}

/// `ports` (a processor's, from [`ports_for`] or [`ports_with_live`]), with
/// a port for each pair past the first of the plug-in's main input and its
/// main output ([`MAIN_PAIRS`]).
#[must_use]
pub fn with_main_pairs(ports: &[Port], of: &Ports) -> alloc::vec::Vec<Port> {
    let mut all = ports.to_vec();
    let main_in = of
        .main_input()
        .and_then(|at| of.audio_in.get(at))
        .map_or(0, |port| pairs_past_the_first(port.channels));
    let main_out = of
        .audio_out
        .iter()
        .find(|port| port.main)
        .or(of.audio_out.first())
        .map_or(0, |port| pairs_past_the_first(port.channels));
    all.extend(MAIN_PAIRS[..main_in].iter().map(|name| Port::input::<Audio>(name)));
    all.extend(MAIN_PAIRS[..main_out].iter().map(|name| Port::output::<Audio>(name)));
    all
}

/// VST3 outputs in graph order. Keep the main bus first and place
/// each remaining bus on fresh stereo pairs. The engine has 32 lanes.
#[must_use]
pub fn output_pairs(of: &Ports) -> alloc::vec::Vec<(usize, usize)> {
    let main = of.audio_out.iter().position(|bus| bus.main).unwrap_or(0);
    core::iter::once(main)
        .chain((0..of.audio_out.len()).filter(|&bus| bus != main))
        .filter_map(|bus| of.audio_out.get(bus).map(|port| (bus, port)))
        .flat_map(|(bus, port)| (0..usize::from(port.channels)).step_by(2).map(move |channel| (bus, channel)))
        .take(MAIN_PAIRS.len() + 1)
        .collect()
}

/// The graph needs the same output ports on both sides of the sandbox.
#[must_use]
pub fn vst3_ports(of: &Ports) -> alloc::vec::Vec<Port> {
    let mut all = with_main_pairs(ports_for(of), of);
    let count = main_pair_ports(&all, Direction::Output).len();
    let total = output_pairs(of).len();
    all.extend(
        MAIN_PAIRS
            .iter()
            .take(total.saturating_sub(1))
            .skip(count.saturating_sub(1))
            .map(|name| Port::output::<Audio>(name)),
    );
    all
}

/// Where a processor's main pairs are among its `direction` ports, in
/// order: its sound (`in` or `out`), then `main2`, `main3`, … as far as it
/// has them. Channel `c` of its main is side `c % 2` of the pair `c / 2`.
#[must_use]
pub fn main_pair_ports(ports: &[Port], direction: Direction) -> alloc::vec::Vec<usize> {
    let at = |name: &str| {
        ports
            .iter()
            .filter(|port| port.direction == direction)
            .position(|port| port.name == name)
    };
    let first = if direction == Direction::Input { SOUND_IN } else { SOUND_OUT };
    let Some(head) = at(first) else { return alloc::vec::Vec::new() };
    core::iter::once(head).chain(MAIN_PAIRS.iter().map_while(|name| at(name))).collect()
}

const EFFECT: &[Port] = &[
    Port::input::<Audio>(SOUND_IN),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
];
const EFFECT_WITH_NOTES: &[Port] = &[
    Port::input::<Audio>(SOUND_IN),
    Port::input::<Midi>(NOTES),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
];
const KEYED: &[Port] = &[
    Port::input::<Audio>(SOUND_IN),
    Port::input::<Audio>(KEY),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
];
const KEYED_WITH_NOTES: &[Port] = &[
    Port::input::<Audio>(SOUND_IN),
    Port::input::<Audio>(KEY),
    Port::input::<Midi>(NOTES),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
];
const INSTRUMENT: &[Port] = &[
    Port::input::<Midi>(NOTES),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
];
const EFFECT_WITH_NOTES_AND_LIVE: &[Port] = &[
    Port::input::<Audio>(SOUND_IN),
    Port::input::<Midi>(NOTES),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
    Port::input::<Midi>(LIVE),
];
const KEYED_WITH_NOTES_AND_LIVE: &[Port] = &[
    Port::input::<Audio>(SOUND_IN),
    Port::input::<Audio>(KEY),
    Port::input::<Midi>(NOTES),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
    Port::input::<Midi>(LIVE),
];
const INSTRUMENT_WITH_LIVE: &[Port] = &[
    Port::input::<Midi>(NOTES),
    Port::input::<Timeline>(TIMELINE),
    Port::output::<Audio>(SOUND_OUT),
    Port::input::<Midi>(LIVE),
];

/// A plug-in's ports in the graph, from its own: sound in if it has a main
/// input (or only one), a key in if it also has a sidechain
/// ([`Ports::key_input`]), notes in if it takes notes; always the timeline and
/// sound out.
#[must_use]
pub fn ports_for(ports: &Ports) -> &'static [Port] {
    match (ports.main_input().is_some(), ports.key_input().is_some(), ports.midi_in) {
        (true, false, false) => EFFECT,
        (true, false, true) => EFFECT_WITH_NOTES,
        (true, true, false) => KEYED,
        (true, true, true) => KEYED_WITH_NOTES,
        (false, ..) => INSTRUMENT,
    }
}

/// [`ports_for`], with live notes in ([`LIVE`]) on a plug-in that takes
/// notes: what a host that tells live notes from the track's gives (CLAP's,
/// and the sandbox's for a CLAP). Its ports come in the same order as
/// [`ports_for`]'s, the live one last.
#[must_use]
pub fn ports_with_live(ports: &Ports) -> &'static [Port] {
    match (ports.main_input().is_some(), ports.key_input().is_some(), ports.midi_in) {
        (true, false, true) => EFFECT_WITH_NOTES_AND_LIVE,
        (true, true, true) => KEYED_WITH_NOTES_AND_LIVE,
        (false, _, true) => INSTRUMENT_WITH_LIVE,
        (_, _, false) => ports_for(ports),
    }
}

/// Where the song is for a block whose first run of the timeline is `run`,
/// at `rate` samples a second: its place, tempo, meter (its bars counted
/// from the song's start: the transport's meter has no pickup) and the
/// loop being played round, in quarter notes at the run's tempo.
#[must_use]
pub fn song_position(run: &Run, rate: f64) -> SongPosition {
    let quarters = |at: i64| run.quarters_at(at as f64, rate);
    SongPosition {
        frame: run.position.0,
        rate,
        tempo: run.bpm,
        quarters_past: run.quarters_past,
        playing: run.playing,
        meter: Some(Meter {
            signature: TimeSignature {
                numerator: run.meter.numerator,
                denominator: run.meter.denominator,
            },
            origin: 0.0,
        }),
        looping: run.looping.map(|range| LoopRange {
            start: quarters(range.start.0),
            end: quarters(range.end.0),
        }),
    }
}

// conformance:none. A factory beside `plugin_host::PluginHost`: what it
// gives is a processor, and each host runs `processor-conformance` on it;
// its refusals are the instance's lifecycle, which `plugin-host-conformance`
// checks.
/// Gives hosted instances' sound to the graph. The assembly holds one per
/// host and puts what it gives in the graph.
pub trait PluginSound: Send + Sync {
    /// First block passed dry during export, as its clock frame plus one.
    /// Zero means the instance has delivered every block so far.
    fn offline_failure(&self, _instance: InstanceId) -> Option<alloc::sync::Arc<core::sync::atomic::AtomicU64>> {
        None
    }

    /// The sound of `instance`, an active instance this host made, at
    /// `rate`: refused unless it's active and no other processor holds it.
    /// Its ports are [`ports_for`] its plug-in's.
    ///
    /// # Errors
    ///
    /// [`PluginError::NoSuchInstance`], [`PluginError::NotActive`], or
    /// [`PluginError::Crashed`] when its plug-in has died.
    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError>;

    /// [`sound`](Self::sound) for an engine that renders offline, whatever
    /// this host was made for: a render's copy of the song shares the host
    /// of the engine that plays it. A host whose sound may miss a block's
    /// deadline (a sandbox) waits for every block here instead.
    ///
    /// # Errors
    ///
    /// As [`sound`](Self::sound).
    fn offline_sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn Processor>, PluginError> {
        self.sound(instance, rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{string::ToString, vec};
    use plugin_host::AudioPort;
    use time::Samples;

    fn port(main: bool) -> AudioPort {
        AudioPort {
            name: "main".to_string(),
            channels: 2,
            main,
        }
    }

    #[test]
    fn instrument_returns_have_separate_pairs_in_bus_order() {
        let mut kit = Ports {
            midi_in: true,
            audio_out: vec![port(false); 16],
            ..Ports::default()
        };
        kit.audio_out[0].main = true;
        let pairs = output_pairs(&kit);
        assert_eq!(pairs, (0..16).map(|n| (n, 0)).collect::<alloc::vec::Vec<_>>());
        assert_eq!(main_pair_ports(&vst3_ports(&kit), Direction::Output).len(), 16);
        kit.audio_out[0].main = false;
        kit.audio_out[0].channels = 1;
        kit.audio_out[1].main = true;
        kit.audio_out[1].channels = 4;
        let pairs = output_pairs(&kit);
        assert_eq!(&pairs[..4], &[(1, 0), (1, 2), (0, 0), (2, 0)]);
        assert_eq!(pairs.len(), 16);
    }

    #[test]
    fn an_effect_takes_sound_an_instrument_takes_notes_and_both_take_the_timeline() {
        let effect = Ports {
            audio_in: vec![port(true), port(false)],
            audio_out: vec![port(true)],
            ..Ports::default()
        };
        assert_eq!(ports_for(&effect), KEYED, "a second input is its sidechain");
        assert_eq!((effect.main_input(), effect.key_input()), (Some(0), Some(1)));
        let with_notes = Ports {
            midi_in: true,
            ..effect.clone()
        };
        assert_eq!(ports_for(&with_notes), KEYED_WITH_NOTES);
        let plain = Ports {
            audio_in: vec![port(true)],
            ..effect.clone()
        };
        assert_eq!(ports_for(&plain), EFFECT);
        assert_eq!(ports_for(&Ports { midi_in: true, ..plain }), EFFECT_WITH_NOTES);
        let key_first = Ports {
            audio_in: vec![port(false), port(true)],
            ..effect
        };
        assert_eq!((key_first.main_input(), key_first.key_input()), (Some(1), Some(0)));
        let instrument = Ports {
            audio_out: vec![port(true)],
            midi_in: true,
            ..Ports::default()
        };
        assert_eq!(ports_for(&instrument), INSTRUMENT);
        let lone_input = Ports {
            audio_in: vec![port(false)],
            ..Ports::default()
        };
        assert_eq!(ports_for(&lone_input), EFFECT, "one input is the main one");
        assert_eq!(instrument.key_input(), None);
        for ports in [EFFECT, EFFECT_WITH_NOTES, KEYED, KEYED_WITH_NOTES, INSTRUMENT] {
            assert!(ports.iter().any(|port| port.name == TIMELINE));
            assert_eq!(ports.last().map(|port| port.name), Some(SOUND_OUT));
        }
    }

    #[test]
    fn a_run_of_the_timeline_is_the_song_position() {
        let run = Run {
            offset: 0,
            frames: 64,
            position: Samples(96_000),
            playing: true,
            bpm: 90.0,
            quarters_past: 0.0,
            metronome: false,
            rate: 1.0,
            fraction: 0.0,
            meter: transport::Meter {
                numerator: 6,
                denominator: 8,
            },
            looping: Some(transport::LoopRange {
                start: Samples(48_000),
                end: Samples(144_000),
            }),
        };
        let position = song_position(&run, 48_000.0);
        assert_eq!(position.seconds(), 2.0);
        assert_eq!(position.beats(), 3.0);
        assert!(position.playing);
        let six_eight = TimeSignature {
            numerator: 6,
            denominator: 8,
        };
        assert_eq!(
            position.meter,
            Some(Meter {
                signature: six_eight,
                origin: 0.0
            })
        );
        // One to three seconds at 90 bpm: quarter notes 1.5 to 4.5.
        assert_eq!(position.looping, Some(LoopRange { start: 1.5, end: 4.5 }));
        assert_eq!(
            position.bar().map(|bar| (bar.number, bar.start)),
            Some((1, 3.0)),
            "6/8 bars are 3 quarters"
        );
    }
}
