//! A strip's gesture with its group: what one press or drag asks for when
//! the strip leads others (`group::Groups::ganged`, the rule), and what
//! each of them shows while a control is held.
//!
//! Every screen's mixer edit goes through [`edit`] on its way out, so a
//! fader moved in the mixer, a mute pressed in the track panel and a key
//! that solos the selected tracks all move the group alike. Held *alone*
//! (the value map's `drag.adjust_alone`, Alt on a button) only the strip
//! itself moves.

use mixer::{MixerAction, StripId};
use project::{ProjectAction, ProjectState};

use crate::Edit;
use crate::hit::Drag;
use crate::rides::{self, Ride};
use track::TrackId;

/// `action` as the project's: with what it does to the tracks that follow
/// the one it moves, when any does and it isn't meant for that one `alone`.
#[must_use]
pub fn action(project: &ProjectState, action: MixerAction, alone: bool) -> ProjectAction {
    let leads = !alone && !project.groups.is_empty() && project.groups.ganged(&project.mixer, &action).len() > 1;
    if leads {
        ProjectAction::Grouped { grouped: action }
    } else {
        action.into()
    }
}

/// `edit` with its group: a mixer's edit as [`action`] has it, any other as
/// it is.
#[must_use]
pub fn edit(project: &ProjectState, edit: Edit, alone: bool) -> Edit {
    match edit {
        Edit::Project(ProjectAction::Mixer(mixed)) => Edit::Project(action(project, mixed, alone)),
        other => other,
    }
}

/// Selected strips move together only when the hand is on one of them.
pub fn selected(project: &ProjectState, picked: &[TrackId], asked: Edit, alone: bool) -> Edit {
    if !alone
        && picked.len() > 1
        && let Edit::Project(ProjectAction::Mixer(ref mixed)) = asked
    {
        let all = moves(project, mixed, picked);
        if all.len() > 1 {
            return Edit::Together(all.into_iter().map(ProjectAction::Mixer).collect());
        }
    }
    edit(project, asked, alone)
}

/// `drag` of strip `id` put back to where it starts, as `asked` has it, and
/// of every other `picked` strip when it's one of them: each to where it
/// starts, as one step. (A drag moves the others as far as the one under the
/// hand; put back so, one raised from -9 dB would raise the rest by 9.) The
/// strips of its group that aren't `picked` go along as in a drag.
#[must_use]
pub fn put_back(project: &ProjectState, picked: &[TrackId], id: StripId, drag: Drag, asked: Edit) -> Edit {
    let start = match drag {
        Drag::Volume | Drag::Width => 1.0,
        Drag::Pan | Drag::Trim => 0.0,
        Drag::Send(_) => return asked,
    };
    let StripId::Track(track) = id else { return asked };
    if picked.len() < 2 || !picked.contains(&track) {
        return edit(project, asked, false);
    }
    // One locked refuses only when it's the one asked for.
    let moves = |other: &TrackId| drag != Drag::Volume || *other == track || !project.mixer.strip(*other).volume_locked;
    let each = picked.iter().copied().filter(moves);
    let all = each.filter_map(|other| match crate::gesture::set(drag, other.into(), start)? {
        Edit::Project(action) => Some(action),
        _ => None,
    });
    // Worked out without the other picked ones: one of them at the top would
    // stop the rest of the group, and it's put back itself.
    let others = picked.iter().filter(|other| **other != track);
    let groups = others.fold(project.groups.clone(), |groups, other| groups.without_track(*other));
    let along = match &asked {
        Edit::Project(ProjectAction::Mixer(mixed)) => groups.ganged(&project.mixer, mixed),
        _ => Vec::new(),
    };
    Edit::Together(all.chain(along.into_iter().skip(1).map(ProjectAction::Mixer)).collect())
}

fn moves(project: &ProjectState, asked: &MixerAction, picked: &[TrackId]) -> Vec<MixerAction> {
    if let MixerAction::SetTrim { id, db } = *asked
        && picked.contains(&id)
    {
        let delta = db - project.mixer.strip(id).trim;
        let mut all = vec![asked.clone()];
        all.extend(
            picked
                .iter()
                .copied()
                .filter(|other| *other != id)
                .map(|other| MixerAction::SetTrim {
                    id: other,
                    db: (project.mixer.strip(other).trim + delta).clamp(mixer::MIN_TRIM, mixer::MAX_TRIM),
                }),
        );
        return all;
    }
    project.groups.ganged_selection(&project.mixer, asked, picked)
}

/// One strip a held control moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    pub id: StripId,
    /// What it shows.
    pub seen: f64,
    /// Its own value there: none where only its envelope can say it.
    pub own: Option<f64>,
    /// What's written to its envelope, on one being written. None where the
    /// strip's own level is silent: no envelope is heard through that, so
    /// its own is what the hand moves.
    pub told: Option<f64>,
}

/// [`held`] where `rides` played as it was taken hold of: `drag` on strip
/// `id` now showing `seen`. An envelope that moves on under the hand moves
/// neither what the hand says nor how far the group goes with it.
#[must_use]
pub fn held_riding(project: &ProjectState, rides: &[Ride], id: StripId, drag: Drag, seen: f64, alone: bool) -> Vec<Moved> {
    held_selection(project, rides, id, drag, seen, alone, &[])
}

/// What the whole selection previews and writes, including envelope rides.
pub fn held_selection(
    project: &ProjectState,
    rides: &[Ride],
    id: StripId,
    drag: Drag,
    seen: f64,
    alone: bool,
    picked: &[TrackId],
) -> Vec<Moved> {
    let held = |project, id, drag, value, alone| held_for(project, id, drag, value, alone, picked);
    let strip = |id: StripId| match id {
        StripId::Track(track) => project.mixer.strip(track),
        StripId::Master(_) => project.mixer.master,
    };
    let envelope = |id: StripId| rides::riding(rides, id, drag);
    // In read nothing a hand does is kept: it's back on its curve when it's
    // let go of (trim is the mode that moves the whole curve).
    let reads = |id: StripId| project.automation.mode_of(crate::modes::owner(id)) == automation::Mode::Read;
    let plain = |id: StripId, value: f64| Moved {
        id,
        seen: value,
        own: Some(value),
        told: Some(value),
    };
    // No temporary gain, control touch or group preview. On release
    // send the edit as usual so the document reports the refusal.
    if drag == Drag::Volume && strip(id).volume_locked {
        return vec![Moved {
            id,
            seen: strip(id).gain,
            own: Some(seen),
            told: None,
        }];
    }
    match (drag, envelope(id)) {
        (Drag::Volume, lead) => {
            // A fader is played times its envelope, so its own level is what
            // the envelope leaves of what it shows.
            let moved = |id: StripId, own: f64| match envelope(id) {
                Some(envelope) => {
                    let level = strip(id).gain;
                    let seen = own * envelope;
                    Moved {
                        id,
                        seen,
                        own: (!reads(id)).then(|| own.min(mixer::MAX_GAIN)),
                        told: (level > 0.0).then(|| seen / level),
                    }
                }
                None => plain(id, own),
            };
            let Some(asked) = rides::own(rides, id, drag, seen) else {
                // Up from an envelope at silence: no level of its own is
                // heard through that, and nothing says how far the rest go.
                let level = strip(id).gain;
                return vec![Moved {
                    id,
                    seen,
                    own: None,
                    told: (level > 0.0).then(|| seen / level),
                }];
            };
            // A ride may be lifted past where the strip's own level ends.
            let within = asked.min(mixer::MAX_GAIN);
            let all = held(project, id, drag, within, alone);
            let stopped = all.first().is_none_or(|(_, own)| *own != within);
            let leads = |each: StripId| each == id && lead.is_some() && !stopped;
            all.into_iter()
                .map(|(each, own)| moved(each, if leads(each) { asked } else { own }))
                .collect()
        }
        (Drag::Pan, lead) => {
            // As far as the hand moved it, from wherever each is.
            // The rest go all of it, whatever's left of the way for its own.
            let asked = lead.map_or(seen, |from| strip(id).pan + seen - from);
            let all = held(project, id, drag, asked, alone).into_iter();
            all.map(|(each, own)| match envelope(each) {
                Some(envelope) => {
                    let to = if each == id { seen } else { envelope + own - strip(each).pan };
                    let to = to.clamp(-1.0, 1.0);
                    // Its envelope is its pan: it has none of its own.
                    Moved {
                        id: each,
                        seen: to,
                        own: None,
                        told: Some(to),
                    }
                }
                None => plain(each, own.clamp(-1.0, 1.0)),
            })
            .collect()
        }
        // Played times its envelope as a fader is; no group goes with it.
        (Drag::Send(send), Some(_)) => {
            let level = project.routing.send(send).map_or(0.0, |send| send.gain);
            let own = rides::own(rides, id, drag, seen).filter(|_| !reads(id));
            vec![Moved {
                id,
                seen,
                own: own.map(|own| own.min(routing::MAX_GAIN)),
                told: (level > 0.0).then(|| seen / level),
            }]
        }
        (Drag::Width | Drag::Trim | Drag::Send(_), _) => held(project, id, drag, seen, alone)
            .into_iter()
            .map(|(id, value)| plain(id, value))
            .collect(),
    }
}

/// What a control let go of writes to the strips themselves, of those it
/// `moved`: none on one whose envelope was `written`.
#[must_use]
pub fn let_go(project: &ProjectState, moved: &[Moved], drag: Drag, written: &[StripId], alone: bool) -> Option<Edit> {
    release(project, moved, drag, written, alone, &[])
}

/// Commit the same selection as the preview.
pub fn release(project: &ProjectState, moved: &[Moved], drag: Drag, written: &[StripId], alone: bool, picked: &[TrackId]) -> Option<Edit> {
    let first = moved.first()?;
    if written.is_empty() && moved.iter().all(|moved| moved.own.is_some()) {
        return Some(selected(project, picked, crate::gesture::set(drag, first.id, first.own?)?, alone));
    }
    // Some of the group are their envelopes': each of the others its own.
    let own = moved.iter().filter(|moved| !written.contains(&moved.id));
    let actions: Vec<ProjectAction> = own
        .filter_map(|moved| match crate::gesture::set(drag, moved.id, moved.own?)? {
            Edit::Project(action) => Some(action),
            _ => None,
        })
        .collect();
    (!actions.is_empty()).then_some(Edit::Together(actions))
}

/// `drag` on strip `id` held at `value`: every strip that shows it move and
/// what each shows, the held one first (stopped where its group stops).
#[must_use]
pub fn held(project: &ProjectState, id: StripId, drag: Drag, value: f64, alone: bool) -> Vec<(StripId, f64)> {
    held_for(project, id, drag, value, alone, &[])
}
fn held_for(project: &ProjectState, id: StripId, drag: Drag, value: f64, alone: bool, picked: &[TrackId]) -> Vec<(StripId, f64)> {
    let asked = match drag {
        Drag::Volume => MixerAction::SetVolume { id, gain: value },
        Drag::Pan => MixerAction::SetPan { id, pan: value },
        Drag::Width => MixerAction::SetWidth { id, width: value },
        Drag::Trim => match id {
            StripId::Track(id) => MixerAction::SetTrim { id, db: value },
            _ => return vec![(id, value)],
        },
        // One track's own: its group has other sends, or none.
        Drag::Send(_) => return vec![(id, value)],
    };
    if alone {
        return vec![(id, value)];
    }
    let shown = |action: MixerAction| match action {
        MixerAction::SetVolume { id, gain } => Some((id, gain)),
        MixerAction::SetPan { id, pan } => Some((id, pan)),
        MixerAction::SetWidth { id, width } => Some((id, width)),
        MixerAction::SetTrim { id, db } => Some((id.into(), db)),
        _ => None,
    };
    moves(project, &asked, picked).into_iter().filter_map(shown).collect()
}
