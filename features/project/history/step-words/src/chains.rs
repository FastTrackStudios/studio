//! What changed in the effects.

use std::sync::LazyLock;

use effect_chains::{OwnedChain, Owner};
use eq_regions::{BAND_NAME, Bands, PROFILE, Profiles};
use history::ChangeKind;
use mixer_view_model::inserts::block_name;
use project::ProjectState;
use signal::{Block, BlockKind, Chain};

use crate::{Change, On};

pub(crate) fn changes(before: &ProjectState, after: &ProjectState, changes: &mut Vec<Change>) {
    if before.effects == after.effects {
        return;
    }
    for OwnedChain { owner, chain } in after.effects.chains() {
        let was = before.effects.chain(*owner);
        if was != Some(chain) {
            owned(*owner, was, Some(chain), after, changes);
        }
    }
    for OwnedChain { owner, chain } in before.effects.chains() {
        if after.effects.chain(*owner).is_none() {
            owned(*owner, Some(chain), None, before, changes);
        }
    }
}

fn owned(owner: Owner, was: Option<&Chain>, now: Option<&Chain>, song: &ProjectState, changes: &mut Vec<Change>) {
    let (on, of) = match owner {
        Owner::Track(track) => (On::Track(track), ""),
        Owner::Input(track) => (On::Track(track), " on the input"),
        Owner::Item(item) => match song.items.get(item) {
            Some(item) => (On::Track(item.track), " on a clip"),
            None => return,
        },
        Owner::Master => (On::Named("Master"), ""),
        Owner::Monitoring => (On::Named("Monitoring"), ""),
        Owner::Mastering => (On::Named("Mastering"), ""),
    };
    let tracks = match on {
        On::Track(track) => song.tracks.names(track),
        On::Named(name) => vec![name],
        On::Song => Vec::new(),
    };
    let said = match (was, now) {
        (Some(was), Some(now)) => chain(was, now, &tracks),
        (None, Some(now)) => chain(&empty(now), now, &tracks),
        (Some(was), None) => chain(was, &empty(was), &tracks),
        (None, None) => return,
    };
    changes.extend(said.into_iter().map(|what| Change {
        on,
        what: format!("{what}{of}"),
        kind: ChangeKind::Fx,
    }));
}

/// `like` with nothing in it.
fn empty(like: &Chain) -> Chain {
    let mut chain = like.clone();
    for layer in &mut chain.lanes {
        layer.blocks.clear();
    }
    chain
}

fn blocks(chain: &Chain) -> impl Iterator<Item = &Block> {
    chain.lanes.iter().flat_map(|layer| &layer.blocks)
}

/// What changed from one chain to another, on a track called `tracks` with
/// the folders it is in.
fn chain(was: &Chain, now: &Chain, tracks: &[&str]) -> Vec<String> {
    let mut said = Vec::new();
    let find = |chain: &'_ Chain, id: &str| blocks(chain).find(|block| block.id == id).cloned();
    let (mut added, mut removed) = (Vec::new(), Vec::new());
    for block in blocks(now) {
        match find(was, &block.id) {
            None => added.push(block_name(block)),
            Some(old) if old != *block => said.push(settings(&old, block, tracks)),
            Some(_) => {}
        }
    }
    removed.extend(blocks(was).filter(|block| find(now, &block.id).is_none()).map(block_name));
    if !added.is_empty() {
        said.push(format!("{} added", counted(added)));
    }
    if !removed.is_empty() {
        said.push(format!("{} removed", counted(removed)));
    }
    if was.bypass != now.bypass {
        said.push(if now.bypass { "effects off" } else { "effects on" }.to_owned());
    }
    if said.is_empty() {
        let order = |chain| blocks(chain).map(|block| block.id.clone()).collect::<Vec<_>>();
        let moved = order(was) != order(now);
        said.push(
            if moved {
                "effects in another order"
            } else {
                "effect settings changed"
            }
            .to_owned(),
        );
    }
    said
}

/// "EQ", "EQ and Gate", "5 effects".
fn counted(names: Vec<String>) -> String {
    match names.len() {
        1..=2 => crate::listed(names),
        many => format!("{many} effects"),
    }
}

/// What happened to one effect.
fn settings(was: &Block, now: &Block, tracks: &[&str]) -> String {
    let name = block_name(now);
    if was.bypass != now.bypass {
        return format!("{name} {}", if now.bypass { "off" } else { "on" });
    }
    if was.unloaded != now.unloaded {
        return format!("{name} {}", if now.unloaded { "unloaded" } else { "loaded" });
    }
    if was.kind != now.kind {
        return format!("{} replaced by {name}", block_name(was));
    }
    if was.algorithm != now.algorithm {
        return format!("{name} in another style");
    }
    if was.wet != now.wet {
        return format!("{name} mix {:.0} \u{2192} {:.0} %", was.wet * 100.0, now.wet * 100.0);
    }
    if was.key != now.key {
        return format!("{name} listens to something else");
    }
    if was.modulation != now.modulation {
        return format!("{name} modulation");
    }
    let keys = was
        .params
        .keys()
        .chain(now.params.keys().filter(|key| !was.params.contains_key(*key)));
    let changed: Vec<&String> = keys.filter(|key| was.params.get(*key) != now.params.get(*key)).collect();
    if let Some(said) = band(&changed, was, now, tracks) {
        return format!("{name} {said}");
    }
    if let Some(said) = called(was, now, tracks).filter(|_| changed.is_empty()) {
        return format!("{name} {said}");
    }
    match changed.as_slice() {
        [] => format!("{name} settings"),
        [one] => {
            // A named setting holds its plain value; a numbered one, of a
            // plug-in nobody named it for, only a position.
            let named = one.parse::<u64>().is_err();
            match (was.params.get(*one), now.params.get(*one)) {
                (Some(old), Some(new)) if named => {
                    format!("{name} {} {} \u{2192} {}", one.replace('_', " "), number(*old), number(*new))
                }
                (None, Some(new)) if named => format!("{name} {} {}", one.replace('_', " "), number(*new)),
                _ => format!("{name}, 1 setting"),
            }
        }
        many => format!("{name}, {} settings", many.len()),
    }
}

/// The instruments an EQ's regions come from.
// layout:allow(static) the built-in EQ profiles, read once and never changed
static PROFILES: LazyLock<Profiles> = LazyLock::new(Profiles::factory);

/// What band `number` of an EQ is called, by hand or as its region: "Mud",
/// or else just "band".
fn name_of<'a>(block: &'a Block, number: &str, tracks: &[&str]) -> &'a str {
    let chosen = block.texts.get(PROFILE).map(String::as_str);
    let bands = Bands {
        values: &block.params,
        texts: &block.texts,
        profile: PROFILES.choose(chosen, tracks.iter().copied()),
    };
    let band = number.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
    let is_eq = matches!(&block.kind, BlockKind::Signal(kind) if kind == "eq");
    band.filter(|_| is_eq).and_then(|band| bands.name(band)).unwrap_or("band")
}

/// A name given to one band of an EQ, or an instrument chosen for its
/// regions, when it's all the words that changed.
fn called(was: &Block, now: &Block, tracks: &[&str]) -> Option<String> {
    let all = was.texts.keys().chain(now.texts.keys().filter(|key| !was.texts.contains_key(*key)));
    let mut changed = all.filter(|key| was.texts.get(*key) != now.texts.get(*key));
    let (key, None) = (changed.next()?, changed.next()) else {
        return None;
    };
    if key == PROFILE {
        let to = now.texts.get(PROFILE).and_then(|id| PROFILES.find(id));
        return Some(format!(
            "regions: {}",
            to.map_or("by the track's name", |profile| profile.name.as_str())
        ));
    }
    let number = key.strip_prefix(BAND_NAME)?.strip_prefix('_')?;
    let at = hertz(*now.params.get(&format!("freq_{number}"))?);
    let (from, to) = (name_of(was, number, tracks), name_of(now, number, tracks));
    Some(format!("{from} at {at} called {to}"))
}

/// What happened to one band of an EQ, when it's all that changed
/// (`freq_3`, `gain_3`…): a point moved sets two or more settings at once.
fn band(changed: &[&String], was: &Block, now: &Block, tracks: &[&str]) -> Option<String> {
    let (_, number_of) = changed.first()?.rsplit_once('_')?;
    number_of.parse::<u8>().ok()?;
    let what: Vec<&str> = changed
        .iter()
        .map(|key| key.rsplit_once('_').filter(|(_, band)| *band == number_of).map(|(what, _)| what))
        .collect::<Option<_>>()?;
    let value = |block: &Block, what: &str| block.params.get(&format!("{what}_{number_of}")).copied();
    let at = |block: &Block| value(block, "freq").map(hertz);
    let on = |block: &Block| value(block, "on").is_some_and(|on| on > 0.5);
    let gain = |block: &Block| value(block, "gain").unwrap_or_default();
    // One that is moved is called as it was where it came from.
    let (old, new) = (name_of(was, number_of, tracks), name_of(now, number_of, tracks));
    Some(match (what.as_slice(), on(was), on(now)) {
        (_, false, true) if gain(now) != 0.0 => format!("{new} added at {}, {} dB", at(now)?, number(gain(now))),
        (_, false, true) => format!("{new} added at {}", at(now)?),
        (_, true, false) => format!("{old} at {} removed", at(was)?),
        (["gain"], ..) => format!("{new} at {}, {} \u{2192} {} dB", at(now)?, number(gain(was)), number(gain(now))),
        (["freq"], ..) => format!("{old} {} \u{2192} {}", at(was)?, at(now)?),
        (["freq", "gain"] | ["gain", "freq"], ..) => format!("{old} moved to {}, {} dB", at(now)?, number(gain(now))),
        _ => format!("{new} at {} changed", at(now)?),
    })
}

/// "250 Hz", "1.2 kHz".
fn hertz(value: f64) -> String {
    if value >= 1_000.0 {
        format!("{} kHz", number(value / 1_000.0))
    } else {
        format!("{} Hz", number(value))
    }
}

/// A value to as many places as say something.
fn number(value: f64) -> String {
    let places = match value.abs() {
        size if size >= 100.0 => 0,
        size if size >= 1.0 => 1,
        _ => 2,
    };
    let text = format!("{value:.places$}");
    if places > 0 {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}
