//! Fixtures with signal chains: a guitar rig, a vocal chain, a synth with
//! effects. Each is one track whose effects are the chain (a track's
//! effects are a signal chain), so the chain editor opens on it.

use effect_chains::EffectsAction;
use project::ProjectAction;
use signal::{Block, BlockKind, Chain, ChainAction, Layer, LayerSend, Macro};
use timeline::Timeline;
use track::{Track, TrackAction, TrackId};

use crate::{Fixture, built};

/// The track each chain fixture's chain is on.
pub const TRACK: TrackId = TrackId(1);

fn block(id: &str, processor: &str, name: &str) -> Block {
    Block {
        name: name.into(),
        ..Block::new(id, BlockKind::Signal(processor.into()))
    }
}

fn layer(name: &str, form: Option<&str>, to: Option<&str>, blocks: Vec<Block>) -> Layer {
    Layer {
        name: name.into(),
        form: form.map(Into::into),
        to: to.map(Into::into),
        blocks,
        ..Layer::default()
    }
}

fn on_track(name: &'static str, track: &str, chain: Chain) -> Fixture {
    built(
        name,
        &[
            TrackAction::AddTrack {
                track: Track::new(TRACK, track),
            }
            .into(),
            ProjectAction::Effects(EffectsAction {
                owner: effect_chains::Owner::Track(TRACK),
                action: ChainAction::ReplaceChain { chain },
            }),
        ],
        Timeline::default(),
    )
}

/// A guitar rig: a pedal board (a drive, an echo) into an amp head (the amp model,
/// then the cabinet) into a rack (a reverb), each lane in its own form; a
/// "Push" macro, not yet assigned.
pub fn guitar() -> Fixture {
    let chain = Chain {
        name: "Guitar rig".into(),
        lanes: vec![
            layer(
                "Board",
                Some("pedal"),
                Some("Amp"),
                vec![block("1", "saturation", "Drive"), block("5", "delay", "Echo")],
            ),
            layer(
                "Amp",
                Some("amp_head"),
                Some("Rack"),
                vec![block("2", "amp-sim", "Amp"), block("3", "cab", "Cab")],
            ),
            layer("Rack", Some("rack_2u"), None, vec![block("4", "reverb", "Room")]),
        ],
        macros: vec![Macro {
            name: "Push".into(),
            targets: Vec::new(),
            value: Default::default(),
        }],
        ..Chain::serial("Guitar rig", Vec::new())
    };
    on_track("guitar", "Guitar", chain)
}

/// A vocal chain: EQ, compressor, saturation and a delay in the view's own
/// form, with a send into a reverb lane.
pub fn vocal() -> Fixture {
    let mut vocal = layer(
        "Vocal",
        None,
        None,
        vec![
            block("5", "eq", "EQ"),
            block("6", "comp", "Comp"),
            block("7", "saturation", "Warmth"),
            block("8", "delay", "Slap"),
        ],
    );
    vocal.sends = vec![LayerSend::to("Verb", -12.0)];
    let chain = Chain {
        name: "Vocal".into(),
        lanes: vec![vocal, layer("Verb", Some("rack_2u"), None, vec![block("9", "reverb", "Plate")])],
        ..Chain::serial("Vocal", Vec::new())
    };
    on_track("vocal", "Vocal", chain)
}

/// The vocal chain with its compressor on the LA-2A's face (the LA-2A
/// profile, Peak Reduction dialled up, a lookahead set in Pro and kept).
pub fn vocal_la2a() -> Fixture {
    let mut comp = block("6", "comp", "Comp");
    comp.face = Some("fts.comp.la2a-gray".into());
    comp.params.insert("profile".into(), 2.0);
    comp.params.insert("la2a_peak_reduction".into(), 0.62);
    comp.params.insert("la2a_gain".into(), 0.48);
    comp.params.insert("lookahead".into(), 4.0);
    let mut vocal = layer(
        "Vocal",
        None,
        None,
        vec![
            block("5", "eq", "EQ"),
            comp,
            block("7", "saturation", "Warmth"),
            block("8", "delay", "Slap"),
        ],
    );
    vocal.sends = vec![LayerSend::to("Verb", -12.0)];
    let chain = Chain {
        name: "Vocal".into(),
        lanes: vec![vocal, layer("Verb", Some("rack_2u"), None, vec![block("9", "reverb", "Plate")])],
        ..Chain::serial("Vocal", Vec::new())
    };
    on_track("vocal-la2a", "Vocal", chain)
}

/// A synth with its effects after it: modulation, delay, reverb.
pub fn synth() -> Fixture {
    let chain = Chain {
        name: "Synth".into(),
        lanes: vec![layer(
            "Synth",
            None,
            None,
            vec![
                block("10", "synth", "Synth"),
                block("11", "modulation", "Chorus"),
                block("12", "delay", "Echo"),
                block("13", "reverb", "Hall"),
            ],
        )],
        ..Chain::serial("Synth", Vec::new())
    };
    on_track("synth", "Synth", chain)
}
