//! Keys that do nothing: an effect listening to one nothing feeds (a gate so
//! never opens), and one fed that nothing in the effect listens to.
//!
//! Only what's sure is said. An effect switched off changes nothing whatever
//! it listens to; a hosted plug-in keeps to itself whether it listens; an EQ
//! band that moves nothing (off, or no dynamic range) hears its key in vain,
//! which matters only when the key is fed.

use core::fmt;

use effect_chains::Owner;
use parameters::{Parameter, ParameterId};
use plugin_host::Format;
use project::{ProjectAction, ProjectState};
use routing::RoutingAction;
use signal::{Block, ChainAction};
use track::{TrackAction, TrackId};

use crate::{asked::band_of, keyed};

/// A key of the effect in `slot` that does nothing, and why ([`fmt::Display`]:
/// "listens to a key from another track, and nothing is sent to it").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFault {
    pub slot: u64,
    /// What would hear it: bands, or the effect itself when none is named.
    pub listening: Vec<u32>,
    pub why: Why,
}

/// Why a key does nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// It listens, and no track sends to it.
    NothingFeeds,
    /// It listens, and every send to it is muted: these tracks'.
    Muted(Vec<String>),
    /// These tracks feed it and nothing in it is told to listen.
    NothingListens(Vec<String>),
    /// These tracks feed it, and the bands that listen move nothing.
    BandsStandStill(Vec<String>),
}

fn bands(all: &[u32]) -> String {
    let each: Vec<String> = all.iter().map(u32::to_string).collect();
    match each.len() {
        1 => format!("band {}", each[0]),
        _ => format!("bands {}", each.join(", ")),
    }
}

impl fmt::Display for KeyFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let many = self.listening.len() > 1;
        let listens = match self.listening.as_slice() {
            [] => "listens to a key from another track".to_owned(),
            all => format!("{} listen{} to a key from another track", bands(all), if many { "" } else { "s" }),
        };
        match &self.why {
            Why::NothingFeeds => write!(f, "{listens}, and nothing is sent to it"),
            Why::Muted(from) => write!(f, "{listens}, and the send from {} is muted", from.join(", ")),
            Why::NothingListens(from) => write!(f, "is sent a key from {}, and isn't set to listen to it", from.join(", ")),
            Why::BandsStandStill(from) => write!(
                f,
                "is keyed from {}, but {} that listen{} {} off or ha{} no dynamic range, so the key moves nothing",
                from.join(", "),
                bands(&self.listening),
                if many { "" } else { "s" },
                if many { "are" } else { "is" },
                if many { "ve" } else { "s" },
            ),
        }
    }
}

/// What of an effect listens to its key.
enum Listens {
    /// It can't be told from here (a hosted plug-in's own setting).
    Unknown,
    No,
    /// The effect, or these bands of it.
    Yes(Vec<u32>),
    /// These bands, and none of them can move.
    InVain(Vec<u32>),
}

/// What `block` holds for the setting called `id`, its default when unset.
fn held(block: &Block, all: &[Parameter], id: &str) -> f64 {
    let at = all.iter().position(|one| matches!(&one.id, ParameterId::Name(name) if name == id));
    at.map_or(0.0, |at| block.held(all, at).unwrap_or(all[at].default))
}

fn listens(block: &Block) -> Listens {
    let id = block.kind.processor();
    if block
        .modulation
        .iter()
        .any(|route| route.enabled && route.source.listens_to_the_key())
    {
        return Listens::Yes(Vec::new());
    }
    if id.format != Format::BuiltIn {
        return Listens::Unknown;
    }
    let on: Vec<_> = block.key_switches().into_iter().filter(|switch| switch.is_on(block)).collect();
    match id.id.as_str() {
        "eq" => {
            let told: Vec<u32> = on.iter().filter_map(band_of).collect();
            if told.is_empty() {
                return Listens::No;
            }
            let all = eq::parameters();
            let moves =
                |band: &u32| held(block, &all, &format!("on_{band}")) >= 0.5 && held(block, &all, &format!("dynrange_{band}")) != 0.0;
            let moving: Vec<u32> = told.iter().copied().filter(moves).collect();
            if moving.is_empty() {
                Listens::InVain(told)
            } else {
                Listens::Yes(moving)
            }
        }
        "comp" => {
            if on.is_empty() {
                return Listens::No;
            }
            // `bands`: one wide, or how many more than one. Wide, the
            // compressor's own switch counts; split, each band's.
            let split = held(block, &comp::parameters(), "bands").round() as u32;
            let told: Vec<u32> = on
                .iter()
                .filter_map(band_of)
                .filter(|band| split > 0 && *band <= split + 1)
                .collect();
            match (split, on.iter().any(|switch| band_of(switch).is_none())) {
                (0, true) => Listens::Yes(Vec::new()),
                (0, false) => Listens::No,
                _ if told.is_empty() => Listens::No,
                _ => Listens::Yes(told),
            }
        }
        "saturation" => {
            // Its modulation follows the key: a source of its own that
            // listens there, with a slot that has it move something.
            let all = saturation::parameters();
            let at = |name: &str, n: usize| held(block, &all, &format!("{name}_{}", n + 1));
            let follows = |n: usize| matches!(at("mod_kind", n).round() as u32, 1 | 2) && at("mod_mode", n).round() as u32 == KEY_MODE;
            let moves = |n: usize| {
                (0..saturation::multiband::MAX_MOD_SLOTS)
                    .any(|slot| at("mod_src", slot).round() as usize == n && at("mod_depth", slot) != 0.0)
            };
            let any = (0..saturation::multiband::MAX_MOD_SOURCES).any(|n| follows(n) && moves(n));
            if any { Listens::Yes(Vec::new()) } else { Listens::No }
        }
        _ if on.is_empty() => Listens::No,
        _ => Listens::Yes(Vec::new()),
    }
}

/// The saturation's detector mode that hears the key (`Side chain`).
const KEY_MODE: u32 = 8;

/// The keys on `owner`'s chain that do nothing.
#[must_use]
pub fn faults(project: &ProjectState, owner: Owner) -> Vec<KeyFault> {
    let Some(chain) = project.effects.chain(owner) else {
        return Vec::new();
    };
    let on: Vec<&Block> = chain
        .lanes
        .iter()
        .flat_map(|layer| layer.blocks.iter().map(move |block| (layer, block)))
        .filter(|(layer, block)| !chain.is_block_off(layer, block))
        .map(|(_, block)| block)
        .filter(|block| concerned(block))
        .collect();
    if on.is_empty() {
        return Vec::new();
    }
    let fed = match owner {
        Owner::Track(track) => keyed(project, track),
        // Nothing sends to another chain: what listens there hears nothing.
        _ => Vec::new(),
    };
    let names = |from: &mut dyn Iterator<Item = TrackId>| -> Vec<String> {
        let mut names = Vec::new();
        for name in from.filter_map(|id| project.tracks.get(id)).map(|track| track.name.clone()) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };
    on.into_iter()
        .filter_map(|block| {
            let hears = fed
                .iter()
                .find(|each| each.block.id == block.id)
                .map_or(&[][..], |each| &each.hears);
            let sounding = names(&mut hears.iter().filter(|aside| !aside.muted).map(|aside| aside.from));
            let (listening, why) = match listens(block) {
                Listens::Unknown => return None,
                Listens::Yes(bands) if hears.is_empty() => (bands, Why::NothingFeeds),
                Listens::Yes(bands) if sounding.is_empty() => (bands, Why::Muted(names(&mut hears.iter().map(|aside| aside.from)))),
                Listens::Yes(_) => return None,
                _ if sounding.is_empty() => return None,
                Listens::No if block.key.is_some() => (Vec::new(), Why::NothingListens(sounding)),
                Listens::No => return None,
                Listens::InVain(bands) => (bands, Why::BandsStandStill(sounding)),
            };
            Some(KeyFault {
                slot: block.id.parse().ok()?,
                listening,
                why,
            })
        })
        .collect()
}

/// Whether `block` may have to do with a key at all: asked first, as most
/// don't and reading their settings takes longer.
fn concerned(block: &Block) -> bool {
    let follows = |(id, value): (&String, &f64)| id.starts_with("mod_mode_") && value.round() as u32 == KEY_MODE;
    block.takes_a_key()
        && !block.keyed_by_a_layer()
        && (crate::is_keyed(block)
            || block
                .modulation
                .iter()
                .any(|route| route.enabled && route.source.listens_to_the_key())
            || (block.kind.processor().id == "saturation" && block.params.iter().any(follows)))
}

/// Every chain's.
fn all(project: &ProjectState) -> Vec<KeyFault> {
    let owners = project.effects.chains().iter().map(|owned| owned.owner);
    owners.flat_map(|owner| faults(project, owner)).collect()
}

/// Whether `action` can leave a key with nothing to do: what's asked before
/// the whole song is looked at, for a fader moved isn't.
fn may_leave_one(project: &ProjectState, action: &ProjectAction) -> bool {
    match action {
        ProjectAction::Routing(action) => !matches!(
            action,
            RoutingAction::SetSendLevel { .. }
                | RoutingAction::SetSendPan { .. }
                | RoutingAction::SetSendMono { .. }
                | RoutingAction::SetSendPolarity { .. }
                | RoutingAction::SetParentSend { .. }
                | RoutingAction::SetEarsOnly { .. }
                | RoutingAction::SetOutputAudience { .. }
        ),
        ProjectAction::Track(TrackAction::RemoveTrack { .. }) => true,
        ProjectAction::Effects(asked) => {
            let switch = |block: &str, id: &str| {
                let block = block.parse().ok().and_then(|id| project.effects.block(id));
                block.is_some_and(|(.., block)| block.key_switches().iter().any(|switch| switch.name == id))
            };
            match &asked.action {
                ChainAction::SetBlockKey { .. } | ChainAction::AddBlock { .. } | ChainAction::ReplaceBlock { .. } => true,
                ChainAction::SetBlockParameter { block, parameter, .. } => switch(block, parameter),
                ChainAction::EditBlock { block, changes, .. } => changes.iter().any(|(id, _)| switch(block, id)),
                _ => false,
            }
        }
        _ => false,
    }
}

/// The keys `actions` leave with nothing to do that had something before:
/// what whoever asks for them is told.
#[must_use]
pub fn caused(project: &ProjectState, actions: &[ProjectAction]) -> Vec<KeyFault> {
    if !actions.iter().any(|action| may_leave_one(project, action)) {
        return Vec::new();
    }
    // Refused, it causes nothing, and says why itself.
    let Ok(now) = project.apply_all(actions) else { return Vec::new() };
    let before = all(project);
    let mut caused = all(&now);
    caused.retain(|fault| !before.contains(fault));
    caused
}
