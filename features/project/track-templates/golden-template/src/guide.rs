//! The guide added to a prepared project, as old Studio's prepare added it
//! (`engine-core/src/prepare.rs:850` calling `engine-domain/src/guide/
//! mod.rs:217` `Guide::generate` at `6985ad98f`): the Guide folder with its
//! Click, Shaker, Count and Guide tracks, each of Click, Count and Guide
//! with the guide's instrument (`fts:guide`) and the item `guide` generates
//! for the song (its sections and tempo map), the file's own click (and
//! count and guide) kept beside them as "Click Audio" (muted, as filing left
//! it), and the folder at -6 dB while it's at unity. In a song that says which
//! outputs are the players', what's generated is heard there and nowhere
//! else. Done again on a song that hasn't changed, it does nothing; on one
//! whose sections or tempo changed, it writes the items again
//! ([`regenerate`]): never by itself.

use effect_chains::BlockId;
use effect_chains::old::{EffectId, Slot};
use effect_chains::{EffectsAction, Owner};
use guide::{Options, Written};
use item::{Item, ItemAction, ItemId};
use midi_conventions::Role;
use midi_item::MidiItem;
use player_click::Every;
use project::{ProjectAction, ProjectState};
use routing::{Destination, RoutingAction, Send, SendId};
use signal::{Chain, ChainAction, MAIN};
use track::{TrackAction, TrackId};

use crate::prepare::{PrepareError, Work};

/// The folder the guide lives in (`guide/mod.rs:110` `CLICK_GUIDE_FOLDER`).
pub const FOLDER: &str = "Guide";
/// The folder's level when it's made, dB (`guide/mod.rs:112`).
pub const FOLDER_DB: f64 = -6.0;
/// The instrument on the generated tracks.
pub const INSTRUMENT: &str = "fts:guide";
/// The empty track beside the click, for a shaker loop.
pub const SHAKER: &str = "Shaker";
/// The folder's order: the generated tracks, then the file's own audio
/// (`guide/mod.rs:69` `GUIDE_FOLDER_ORDER`).
const ORDER: [&str; 7] = ["Click", SHAKER, "Count", "Guide", "Click Audio", "Guide Audio", "Count Audio"];

/// The track a role's items go on; none for the chart's, its parts' or
/// the lyrics', which are never the guide's (they're on the Keyflow
/// folder's tracks; the chart's chord notes would sound as clicks under the
/// guide's instrument).
fn track_name(role: Role) -> Option<&'static str> {
    match role {
        Role::Click => Some("Click"),
        Role::Count => Some("Count"),
        Role::Guide => Some("Guide"),
        Role::Chart | Role::Lyrics | Role::ChartPart | Role::DrumHits => None,
    }
}

fn is_audio(item: &Item) -> bool {
    item.kind == audio_item::KIND
}

/// The generated tracks of `state`: in the top-level Guide folder, named
/// Click, Shaker, Count or Guide, holding no audio. What
/// [`crate::prepare::mute_guide`] mutes.
pub fn generated(state: &ProjectState) -> Vec<TrackId> {
    let Some(folder) = state
        .tracks
        .all()
        .iter()
        .find(|t| t.parent.is_none() && t.name.trim().eq_ignore_ascii_case(FOLDER))
        .map(|t| t.id)
    else {
        return Vec::new();
    };
    state
        .tracks
        .all()
        .iter()
        .filter(|t| t.parent == Some(folder) && ORDER[..4].iter().any(|n| t.name.trim().eq_ignore_ascii_case(n)))
        .filter(|t| !state.items.on(t.id).any(is_audio))
        .map(|t| t.id)
        .collect()
}

/// The Guide folder, made at the top if there isn't one, and filed as the
/// template files it (its bus and send), as filing would have had the file
/// had a click of its own.
fn folder(work: &mut Work) -> Result<TrackId, PrepareError> {
    if let Some(id) = work.top_named(&[FOLDER]) {
        return Ok(id);
    }
    let id = TrackId((work.fresh)());
    work.run(ProjectAction::Track(TrackAction::AddTrack {
        track: track::Track::new(id, FOLDER),
    }))?;
    crate::prepare::file(work)?;
    Ok(work.top_named(&[FOLDER]).unwrap_or(id))
}

/// A generated track in the folder: the plain one of that name holding no
/// audio, or a new one.
fn generated_track(work: &mut Work, folder: TrackId, name: &str) -> Result<TrackId, PrepareError> {
    let found = work.children(Some(folder)).into_iter().find(|id| {
        let track = work.track(*id);
        track.name.trim().eq_ignore_ascii_case(name) && !work.is_folder(*id) && !work.state.items.on(*id).any(is_audio)
    });
    match found {
        Some(id) => Ok(id),
        None => work.add(name, folder),
    }
}

/// The guide's instrument on `id`, unless its chain has one.
fn instrument(work: &mut Work, id: TrackId) -> Result<(), PrepareError> {
    let owner = Owner::Track(id);
    let has = work.state.effects.chain(owner).is_some_and(|chain| {
        chain
            .lanes
            .iter()
            .flat_map(|l| &l.blocks)
            .any(|b| effect_chains::slots::slot_of(b).is_ok_and(|s| s.effect.0 == INSTRUMENT))
    });
    if has {
        return Ok(());
    }
    let slot = Slot::new(BlockId((work.fresh)()), EffectId::new(INSTRUMENT), "FTS Guide");
    let block = effect_chains::slots::block_of(&slot).expect("fts:guide is format:id");
    let action = match work.state.effects.chain(owner) {
        None => ChainAction::ReplaceChain {
            chain: Chain::serial(effect_chains::owner_name(owner), vec![block]),
        },
        Some(chain) => {
            let layer = if chain.layer(MAIN).is_some() {
                MAIN.to_string()
            } else {
                chain.lanes[0].name.clone()
            };
            ChainAction::AddBlock { layer, block, at: Some(0) }
        }
    };
    work.run(ProjectAction::Effects(EffectsAction { owner, action }))
}

/// `written` on `track`: nothing if an item of its role there is it
/// already, else every item of its role there replaced by it.
fn write(work: &mut Work, track: TrackId, written: &Written) -> Result<(), PrepareError> {
    let mine: Vec<Item> = work
        .state
        .items
        .on(track)
        .filter(|item| Role::of(&item.data) == Some(written.role))
        .cloned()
        .collect();
    let same = |item: &Item| {
        (item.position - written.start).abs() < 1e-9
            && (item.length - (written.end - written.start)).abs() < 1e-9
            && MidiItem::of(item).as_ref() == Some(&written.content)
            && guide::every_of(&item.data) == written.every
    };
    if mine.len() == 1 && same(&mine[0]) {
        return Ok(());
    }
    for item in mine {
        work.run(ProjectAction::Item(ItemAction::RemoveItem { id: item.id }))?;
    }
    let item = written.item(ItemId((work.fresh)()), track);
    work.run(ProjectAction::Item(ItemAction::AddItem { item }))
}

/// The file's own click, count or guide: renamed "<name> Audio", so it's
/// never taken for the generated track (`guide/mod.rs:623` `adopt_stems`);
/// muted by filing already.
fn adopt_stems(work: &mut Work, folder: TrackId) -> Result<(), PrepareError> {
    for id in work.children(Some(folder)) {
        let name = work.track(id).name.trim().to_string();
        let stem = ["Click", "Count", "Guide"].iter().find(|n| name.eq_ignore_ascii_case(n));
        if let Some(stem) = stem
            && !work.is_folder(id)
            && work.state.items.on(id).any(is_audio)
        {
            work.set_muted(id, true)?;
            work.run(ProjectAction::Track(TrackAction::RenameTrack {
                id,
                name: format!("{stem} Audio"),
            }))?;
        }
    }
    Ok(())
}

/// The folder's tracks in the guide's order, everything else after them in
/// its own (`guide/mod.rs:282` `order_click_guide_folder`).
fn order(work: &mut Work, folder: TrackId) -> Result<(), PrepareError> {
    let rank = |work: &Work, id: TrackId| {
        ORDER
            .iter()
            .position(|n| work.track(id).name.trim().eq_ignore_ascii_case(n))
            .unwrap_or(ORDER.len())
    };
    let mut inside = work.children(Some(folder));
    inside.sort_by_key(|id| rank(work, *id));
    let mut wanted: Vec<(TrackId, Option<TrackId>)> = Vec::new();
    for top in work.children(None) {
        wanted.push((top, None));
        let within = |work: &Work, id: TrackId| -> Vec<track::Track> {
            work.tracks()
                .into_iter()
                .filter(|t| t.id != id && work.state.tracks.is_within(t.id, id))
                .collect()
        };
        if top == folder {
            for child in &inside {
                wanted.push((*child, Some(folder)));
                wanted.extend(within(work, *child).into_iter().map(|t| (t.id, t.parent)));
            }
        } else {
            wanted.extend(within(work, top).into_iter().map(|t| (t.id, t.parent)));
        }
    }
    work.reorder(&wanted)
}

/// `made`, a generated track that's new, in the players' ears and never in
/// the house: heard at the folder's level on the first outputs the song says
/// are theirs. A song that says it of none keeps its guide in the mix.
fn for_the_players(work: &mut Work, made: TrackId) -> Result<(), PrepareError> {
    let Some(outputs) = work.state.routing.ears().outputs.first().copied() else {
        return Ok(());
    };
    let heard = Send {
        gain: 10f64.powf(FOLDER_DB / 20.0),
        ..Send::new(SendId((work.fresh)()), made, Destination::Hardware { outputs })
    };
    // Filing may have sent it on already.
    let filed: Vec<SendId> = work.state.routing.sends_from(made).map(|send| send.id).collect();
    let filed = filed.into_iter().map(|id| RoutingAction::RemoveSend { id });
    for action in filed.chain([
        RoutingAction::SetParentSend { track: made, on: false },
        RoutingAction::AddSend { send: heard },
        RoutingAction::SetEarsOnly { track: made, on: true },
    ]) {
        work.run(ProjectAction::Routing(action))?;
    }
    Ok(())
}

/// 6. The guide: the folder, its tracks and instruments, the items for the
///    song as it is now. A project with no sections gets none (noted).
pub(crate) fn add(work: &mut Work) -> Result<(), PrepareError> {
    let Some(song) = guide::song_of(work.state.marks.regions(), work.state.marks.markers()) else {
        work.notes.push("no sections: no guide".into());
        return Ok(());
    };
    // Filing may make the first of them, so what's new is what wasn't there.
    let had: Vec<TrackId> = work.tracks().iter().map(|track| track.id).collect();
    let folder = folder(work)?;
    adopt_stems(work, folder)?;
    // A click goes as finely as it was said to, and so does each player's own.
    let clicks: Vec<(TrackId, Every)> = work
        .state
        .items
        .all()
        .iter()
        .filter(|item| Role::of(&item.data) == Some(Role::Click))
        .map(|item| (item.track, guide::every_of(&item.data)))
        .collect();
    let generated = generated(&work.state);
    let is_the_guides = |track: TrackId| generated.contains(&track) && work.track(track).name.trim().eq_ignore_ascii_case("Click");
    let every = clicks
        .iter()
        .find(|(track, _)| is_the_guides(*track))
        .map_or(work.guide.every, |(_, every)| *every);
    let own: Vec<(TrackId, Every)> = clicks.iter().copied().filter(|(track, _)| !is_the_guides(*track)).collect();
    let written = guide::items(&song, &work.state.tempo, &Options { every, ..work.guide });
    for name in ORDER[..4].iter() {
        let id = generated_track(work, folder, name)?;
        if *name != SHAKER {
            instrument(work, id)?;
            if !had.contains(&id) {
                for_the_players(work, id)?;
            }
        }
    }
    for each in &written {
        let Some(name) = track_name(each.role) else { continue };
        let id = generated_track(work, folder, name)?;
        write(work, id, each)?;
    }
    for (track, every) in own {
        if let Some(click) = guide::click_over(song.start, song.end, &work.state.tempo, every) {
            write(work, track, &click)?;
        }
    }
    if work.state.mixer.strip(folder).gain == 1.0 {
        work.set_gain(folder, 10f64.powf(FOLDER_DB / 20.0))?;
    }
    order(work, folder)
}

/// The guide's items written again for the song as it is now (after its
/// sections or tempo changed): the actions, as one step. Tracks, folder and
/// instruments as [`add`] makes them if they're missing.
pub fn regenerate(
    state: &ProjectState,
    fresh: &mut dyn FnMut() -> u64,
    golden: &crate::Golden,
    heard: &dyn crate::Heard,
) -> Result<Vec<ProjectAction>, PrepareError> {
    let mut work = Work {
        state: state.clone(),
        actions: Vec::new(),
        notes: Vec::new(),
        fresh,
        golden,
        heard,
        guide: Options::default(),
    };
    add(&mut work)?;
    Ok(work.actions)
}
