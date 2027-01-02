//! A sampler's drums against the kits they came from: how loud each mic
//! arrives beside the drum's close mic, and how loud its own kit plays it.

use std::collections::BTreeMap;

use effect_chains::{OwnedChain, Owner};
use project::ProjectState;
use routing::Destination;
use track::TrackId;

use crate::{Finding, Kind, db, listed, name, ways::carries};

/// How far a mic is from its kit before it's said, dB.
const AWAY_DB: f64 = 6.0;
/// Less than this beside the close mic, a mic is off.
const OFF: f64 = 1e-3;

/// A mic of a drum on its way to one output of the sampler.
#[derive(Debug, Clone, PartialEq)]
pub struct Mic {
    pub port: String,
    /// The stereo output, from 1.
    pub output: u32,
    /// The gain the loaded preset gives it on the way there.
    pub plays: f64,
}

/// One drum a sampler plays.
#[derive(Debug, Clone, PartialEq)]
pub struct Drum {
    pub name: String,
    pub mics: Vec<Mic>,
    /// The kit it came from and each mic's gain in that; or why nobody can
    /// tell.
    pub kit: Result<(String, BTreeMap<String, f64>), String>,
}

/// What each sampler plays, by its block's id: read from its files by
/// whoever can.
pub type Kits = BTreeMap<String, Vec<Drum>>;

/// The samplers of `owned` that are on, and their drums.
fn samplers<'a>(owned: &'a OwnedChain, kits: &'a Kits) -> impl Iterator<Item = (&'a str, &'a [Drum])> {
    let blocks = owned
        .chain
        .lanes
        .iter()
        .flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)));
    blocks
        .filter(|(layer, block)| !owned.chain.is_block_off(layer, block))
        .filter_map(|(_, block)| Some((block.id.as_str(), kits.get(&block.id)?.as_slice())))
}

pub(crate) fn check(project: &ProjectState, kits: &Kits) -> Vec<Finding> {
    let mut found = Vec::new();
    for owned in project.effects.chains() {
        let Owner::Track(track) = owned.owner else { continue };
        let outputs = outputs(project, track);
        for (block, drums) in samplers(owned, kits) {
            found.extend(
                drums
                    .iter()
                    .enumerate()
                    .filter_map(|(at, drum)| away(project, track, (block, at), drum, &outputs)),
            );
        }
    }
    found
}

/// Where each stereo output goes and how loud it arrives; the track itself
/// plays all of them when none is sent.
fn outputs(project: &ProjectState, track: TrackId) -> BTreeMap<u32, Vec<(TrackId, f64)>> {
    let mut outputs: BTreeMap<u32, Vec<(TrackId, f64)>> = BTreeMap::new();
    for send in project.routing.sends_from(track).filter(|send| carries(project, send)) {
        if let (Destination::Track { track: to, .. }, Some(channels)) = (&send.to, send.audio) {
            let arrives = send.gain * project.mixer.strip(*to).gain;
            outputs.entry(channels.start / 2 + 1).or_default().push((*to, arrives));
        }
    }
    outputs
}

/// Whether a mic is the drum's own, not one the whole kit is in.
fn is_close(port: &str) -> bool {
    let port = port.to_lowercase();
    !["over", "room", "amb", "far"].iter().any(|word| port.contains(word)) && port != "oh"
}

/// `drum`'s mics that aren't where its kit has them beside the close one.
fn away(
    project: &ProjectState,
    track: TrackId,
    (block, at): (&str, usize),
    drum: &Drum,
    outputs: &BTreeMap<u32, Vec<(TrackId, f64)>>,
) -> Option<Finding> {
    let (kit, own) = drum.kit.as_ref().ok()?;
    let mut arrives: BTreeMap<&str, (f64, Vec<TrackId>)> = BTreeMap::new();
    for mic in &drum.mics {
        let one = arrives.entry(&mic.port).or_default();
        if outputs.is_empty() {
            one.0 += mic.plays.abs();
        }
        for (to, gain) in outputs.get(&mic.output).into_iter().flatten() {
            one.0 += mic.plays.abs() * gain;
            one.1.push(*to);
        }
    }
    // The loudest close mic in the kit that's heard here: the rest is read
    // beside it.
    let heard = |port: &str| arrives.get(port).filter(|(gain, _)| *gain > OFF);
    let close = own
        .iter()
        .filter(|(port, gain)| is_close(port) && **gain > OFF && heard(port).is_some());
    let (reference, in_kit) = close.max_by(|a, b| a.1.total_cmp(b.1))?;
    let here = heard(reference)?.0;
    let mut tracks = vec![track];
    let mut each = Vec::new();
    for (port, (gain, to)) in &arrives {
        // One left out is a choice; one the kit doesn't have can't be read.
        let Some(kit_gain) = own.get(*port).filter(|_| gain / here > OFF) else {
            continue;
        };
        let said = if kit_gain / in_kit <= OFF {
            format!("{port} is heard and is off in the kit")
        } else {
            let apart = db(gain / here) - db(kit_gain / in_kit);
            if apart.abs() < AWAY_DB - 0.05 {
                continue;
            }
            format!("{port} {apart:+.1} dB")
        };
        each.push(said);
        tracks.extend(to);
    }
    if each.is_empty() {
        return None;
    }
    let mut seen = std::collections::BTreeSet::new();
    tracks.retain(|id| seen.insert(*id));
    Some(Finding {
        key: format!("sample_level:{block}:{at}"),
        kind: Kind::SampleLevel,
        tracks,
        slot: block.parse().ok(),
        what: format!(
            "{} on {} isn't balanced as its kit has it: {}. Is that meant?",
            drum.name,
            name(project, track),
            listed(&each)
        ),
        why: format!(
            "The kit it came from, {kit}, plays its mics at other levels beside its {} mic. Read with the preset loaded, each send and the fader it arrives at; effects on the way aren't counted.",
            if reference.is_empty() { "first" } else { reference }
        ),
        fix: None,
        intended: false,
    })
}

/// The drums nobody can tell the kit of, a line for each reason.
pub(crate) fn unknown(project: &ProjectState, kits: &Kits) -> Vec<String> {
    let mut lines = Vec::new();
    for owned in project.effects.chains() {
        let Owner::Track(track) = owned.owner else { continue };
        for (_, drums) in samplers(owned, kits) {
            let mut by: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            for drum in drums {
                if let Err(why) = &drum.kit {
                    by.entry(why).or_default().push(drum.name.clone());
                }
            }
            lines.extend(by.into_iter().map(|(why, drums)| {
                format!(
                    "Can't tell which kit these on {} came from, so their mics' levels weren't compared: {} ({why})",
                    name(project, track),
                    listed(&drums)
                )
            }));
        }
    }
    lines
}
