//! Effects nobody can hear, parked: not run, their state kept.
//!
//! A song played reference-only (every music folder muted) still ran every
//! plug-in on every muted track, a few cores' worth on voyager. A track is
//! heard when its chain's output reaches the master or a hardware output:
//! through its fader (not muted, not off under solo) to its parent (or the
//! master), or through a send that isn't muted, which a pre-fader or pre-FX
//! send does even with the fader shut. The effects on a track that isn't
//! heard (its own, and its items') are parked by `Mix` ([`QUIET_AFTER`]
//! after it goes quiet, so the fader's fade and the effects' tails finish
//! first), and taken out of the park at once when it's heard again.

use std::collections::BTreeSet;

use effect_chains::Owner;
use mixer::Pass;
use project::ProjectState;
use project_graph::effects::Effect;
use routing::{Destination, Send, Tap};
use track::TrackId;

/// How long a track has been unheard before its effects are parked.
pub(crate) const QUIET_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

/// The tracks whose chain's output reaches nothing heard.
pub(crate) fn unheard_tracks(project: &ProjectState) -> BTreeSet<TrackId> {
    let passes = project.solo_mix().passes(&project.tracks, &project.routing);
    let pass = |n: usize| passes.as_ref().map_or(Pass::On, |passes| passes[n]);
    let heard = reaching(project, None, pass, |send| match send.to {
        _ if send.audio.is_none() => None,
        Destination::Track { track, .. } => Some(Way::Track(track)),
        Destination::Hardware { .. } => Some(Way::Out),
    });
    project
        .tracks
        .all()
        .iter()
        .map(|track| track.id)
        .filter(|id| !heard.contains(id))
        .collect()
}

/// The tracks heard in the mix, whatever is soloed: the ones that reach the
/// master, with their sound or the notes they send. A click for the
/// headphones only is not one, nor is anything in a muted folder.
pub(crate) fn tracks_in_the_mix(project: &ProjectState) -> BTreeSet<TrackId> {
    let tracks = project.tracks.all();
    let pass = |n: usize| {
        if project.mixer.in_a_muted_folder(&project.tracks, tracks[n].id) {
            Pass::Off
        } else {
            Pass::On
        }
    };
    reaching(project, None, pass, |send| match send.to {
        Destination::Track { track, .. } => Some(Way::Track(track)),
        Destination::Hardware { .. } => None,
    })
}

/// The tracks heard at the master as the solo buttons have it, or in each
/// of `alone` by itself: it, and those that reach it, inside it or through
/// a send. What only the headphones get isn't.
pub(crate) fn tracks_heard(project: &ProjectState, alone: Option<&[TrackId]>) -> BTreeSet<TrackId> {
    let passes = project.solo_mix().passes(&project.tracks, &project.routing);
    let pass = |n: usize| passes.as_ref().map_or(Pass::On, |passes| passes[n]);
    reaching(project, alone, pass, |send| match send.to {
        Destination::Track { track, .. } => Some(Way::Track(track)),
        Destination::Hardware { .. } => None,
    })
}

/// The tracks a tap on any of `tapped` could hear: them, what's inside
/// them, and what's sent into those, their sound, a key or notes. Muted or
/// soloed away or not, as an envelope can open a mute: what isn't here can't
/// change a sample of what they hear.
pub(crate) fn tracks_feeding(project: &ProjectState, tapped: &[TrackId]) -> BTreeSet<TrackId> {
    let inside = project.tracks.all().iter().filter_map(|track| Some((track.id, track.parent?)));
    let sent = project.routing.sends().iter().filter_map(|send| match send.to {
        Destination::Track { track, .. } => Some((send.from, track)),
        Destination::Hardware { .. } => None,
    });
    let into: Vec<(TrackId, TrackId)> = inside.chain(sent).collect();
    let mut feeding: BTreeSet<TrackId> = tapped.iter().copied().collect();
    // It only grows: go round until nothing more feeds them.
    loop {
        let before = feeding.len();
        for (from, to) in &into {
            if feeding.contains(to) {
                feeding.insert(*from);
            }
        }
        if feeding.len() == before {
            return feeding;
        }
    }
}

/// Where a send leads.
enum Way {
    Track(TrackId),
    /// Heard there.
    Out,
}

/// The tracks that reach the master, or an [`Out`](Way::Out), with what
/// each passes (`pass`, by its place) and where each send leads (`way`); or
/// those `alone` and the ones that reach them.
fn reaching(
    project: &ProjectState,
    alone: Option<&[TrackId]>,
    pass: impl Fn(usize) -> Pass,
    way: impl Fn(&Send) -> Option<Way>,
) -> BTreeSet<TrackId> {
    let tracks = project.tracks.all();
    let mut heard: BTreeSet<TrackId> = alone.unwrap_or_default().iter().copied().collect();
    // Heard only grows: go round until nothing more is.
    loop {
        let before = heard.len();
        for (n, track) in tracks.iter().enumerate() {
            if heard.contains(&track.id) {
                continue;
            }
            if pass(n) == Pass::Off {
                // Its fader and its sends, before the fader or after.
                continue;
            }
            let fader_open = !project.mixer.strip(track.id).muted && !project.vca_muted(track.id);
            let through_fader = fader_open
                && ((pass(n) == Pass::Monitor && alone.is_none())
                    || (project.routing.parent_send(track.id)
                        && track
                            .parent
                            .filter(|parent| project.tracks.get(*parent).is_some())
                            .map_or(alone.is_none(), |parent| heard.contains(&parent))));
            let through_send = project
                .routing
                .sends()
                .iter()
                .filter(|send| send.from == track.id && !send.muted)
                .filter(|send| fader_open || send.tap != Tap::PostFader)
                .any(|send| match way(send) {
                    Some(Way::Track(to)) => heard.contains(&to),
                    Some(Way::Out) => true,
                    None => false,
                });
            if through_fader || through_send {
                heard.insert(track.id);
            }
        }
        if heard.len() == before {
            return heard;
        }
    }
}

/// Of `effects`, the ones on a track nobody hears: its own chain's, and its
/// items'. Input effects (what's recorded through) and the master's run on.
pub(crate) fn unheard_effects<'e>(project: &ProjectState, effects: impl Iterator<Item = &'e Effect>) -> BTreeSet<Effect> {
    let unheard = unheard_tracks(project);
    if unheard.is_empty() {
        return BTreeSet::new();
    }
    let track_of = |owner: Owner| match owner {
        Owner::Track(track) => Some(track),
        Owner::Item(item) => project.items.get(item).map(|item| item.track),
        _ => None,
    };
    effects
        .filter(|effect| {
            let owner = match effect {
                Effect::Block(id) => project.effects.block(*id).map(|(owner, ..)| owner),
                Effect::Chain(owner) => Some(*owner),
            };
            owner.and_then(track_of).is_some_and(|track| unheard.contains(&track))
        })
        .copied()
        .collect()
}
