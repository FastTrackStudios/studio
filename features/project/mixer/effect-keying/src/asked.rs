//! Keying an effect asked for by its slot (`effect_settings.key_from`,
//! `effect_settings.release_key`): the insert's own rule ([`Keying`]), for a
//! whole effect or for one of its bands.

use effect_chains::Owner;
use effect_settings::SettingRefused;
use project::{ProjectAction, ProjectState};
use signal::{Block, KeySwitch};
use track::TrackId;

use crate::{Keying, keyed_from, listening_to, switched_off, switched_on};

/// What an effect is called where it's refused.
fn called(block: &Block) -> String {
    if block.name.is_empty() {
        block.kind.processor().to_string()
    } else {
        block.name.clone()
    }
}

/// The effect in `slot` that takes a key, on a track.
fn keying(project: &ProjectState, slot: u64) -> Result<Keying<'_>, SettingRefused> {
    let (owner, _, block) = project.effects.block(slot).ok_or(SettingRefused::NoSuchEffect { slot })?;
    if !matches!(owner, Owner::Track(_)) {
        return Err(SettingRefused::NotOnATrack { effect: called(block) });
    }
    Keying::of(project, slot).ok_or_else(|| SettingRefused::TakesNoKey { effect: called(block) })
}

/// The band a switch is of (`dynkey_3`: 3); none for one of the whole effect.
pub(crate) fn band_of(switch: &KeySwitch) -> Option<u32> {
    switch.name.rsplit_once('_')?.1.parse().ok()
}

/// `block`'s switch for `band`, from 1.
fn switch_of(block: &Block, band: u32) -> Result<KeySwitch, SettingRefused> {
    let switches = block.key_switches();
    let bands = switches.iter().filter(|switch| band_of(switch).is_some()).count();
    switches
        .into_iter()
        .find(|switch| band_of(switch) == Some(band))
        .ok_or_else(|| SettingRefused::NoSuchBand {
            effect: called(block),
            band,
            bands: bands as u32,
        })
}

/// The effect in `slot`, or one `band` of it, keyed from track `from`: a send
/// from it before its fader onto channels nothing else uses, and the effect
/// told to listen there. One source at a time: another takes the first's
/// place. Already keyed from there, only what has to listen is switched.
///
/// # Errors
/// No such effect or track, one that takes no key, no such band, another band
/// listening to another track's key, or no channels left.
pub fn key_from(project: &ProjectState, slot: u64, from: TrackId, band: Option<u32>) -> Result<Vec<ProjectAction>, SettingRefused> {
    let keying = keying(project, slot)?;
    if project.tracks.get(from).is_none() {
        return Err(SettingRefused::NoSuchTrack { track: from.0 });
    }
    let of = keying.this();
    let owner = Owner::Track(keying.track);
    let switch = band.map(|band| switch_of(of.block, band)).transpose()?;
    let feeds = !of.hears.is_empty() && of.hears.iter().all(|aside| aside.from == from && !aside.muted) && of.block.key.is_some();
    let Some(switch) = switch else {
        // Keyed from there and not listening, it's told to. Listening, it's
        // as asked already.
        if feeds {
            return Ok(crate::told(owner, of.layer, of.block).into_iter().collect());
        }
        return some_left(keying.from(from));
    };
    let mut actions = Vec::new();
    if !feeds {
        let listening = |other: &KeySwitch| *other != switch && other.is_on(of.block);
        let others: Vec<u32> = of
            .block
            .key_switches()
            .iter()
            .filter(|other| listening(other))
            .filter_map(band_of)
            .collect();
        let sources: Vec<TrackId> = listening_to(of).into_iter().filter(|source| *source != from).collect();
        if !others.is_empty() && !sources.is_empty() {
            return Err(SettingRefused::KeyedElsewhere {
                effect: called(of.block),
                bands: others,
                from: sources.into_iter().map(|track| track.0).collect(),
            });
        }
        actions = some_left(keyed_from(project, keying.track, &keying.all, of, from))?;
    }
    if !switch.is_on(of.block) {
        actions.push(switched_on(owner, of.layer, of.block, vec![switch]));
    }
    Ok(actions)
}

fn some_left(actions: Vec<ProjectAction>) -> Result<Vec<ProjectAction>, SettingRefused> {
    if actions.is_empty() {
        return Err(SettingRefused::NoChannelsLeft);
    }
    Ok(actions)
}

/// The effect in `slot` listening to itself again, its key's send taken off
/// when nothing else hears it; or only `band`, the key kept while another
/// band listens.
///
/// # Errors
/// No such effect, one that takes no key, or no such band.
pub fn let_go(project: &ProjectState, slot: u64, band: Option<u32>) -> Result<Vec<ProjectAction>, SettingRefused> {
    let keying = keying(project, slot)?;
    let of = keying.this();
    let Some(band) = band else {
        return Ok(if crate::is_keyed(of.block) { keying.off() } else { Vec::new() });
    };
    let switch = switch_of(of.block, band)?;
    let on = |each: &KeySwitch| each.is_on(of.block);
    if !on(&switch) {
        return Ok(Vec::new());
    }
    if of.block.key_switches().iter().any(|other| *other != switch && on(other)) {
        return Ok(vec![switched_off(Owner::Track(keying.track), of.layer, of.block, switch)]);
    }
    Ok(keying.off())
}
