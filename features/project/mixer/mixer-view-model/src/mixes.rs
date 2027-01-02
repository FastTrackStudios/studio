//! The master's list of mixes kept: the mix as it stands kept under the
//! next name, and each kept one put back, heard against the mix as it is,
//! kept over, or taken away. A mix put back is one step to undo, and leaves
//! what was made since it was kept as it is.

use effect_chains::{BlockId, Owner};
use mix_snapshot::{Category, Missing, Newer, Snapshot, SnapshotAction, SnapshotId};
use project::ProjectState;

use crate::Edit;
use crate::list::{MOST, Row, folded};

/// The saved controls a partial recall can restore, in console order.
fn parts(id: SnapshotId, snapshot: &Snapshot) -> Vec<Row> {
    use Category::{Mute, Pan, Polarity, Sends, Solo, Volume, Width};

    let groups: &[(&str, &[Category])] = &[
        ("Faders and trims", &[Volume]),
        ("Pan and width", &[Pan, Width]),
        ("Mute and solo", &[Mute, Solo]),
        ("Polarity", &[Polarity]),
        ("Sends and outputs", &[Sends]),
        ("Automation", &[Category::Automation]),
        ("Effects", &[Category::FxEnabled, Category::FxParams, Category::FxState]),
    ];
    groups
        .iter()
        .filter_map(|(name, group)| {
            let only: std::collections::BTreeSet<_> = group.iter().copied().filter(|part| snapshot.only.contains(part)).collect();
            (!only.is_empty() && only != snapshot.only).then(|| Row::Pick {
                label: (*name).into(),
                checked: false,
                edit: Edit::Project(
                    SnapshotAction::RecallSnapshot {
                        scope: None,
                        id,
                        only: Some(only),
                    }
                    .into(),
                ),
            })
        })
        .collect()
}

/// A track's number survives in the snapshot even if its name is gone.
fn track_name(project: &ProjectState, id: track::TrackId) -> String {
    let named = project.tracks.get(id).filter(|t| !t.name.is_empty());
    named.map_or_else(|| format!("Track #{}", id.0), |t| t.name.clone())
}

/// A send as the list names it: its number and its two ends.
fn send_between(project: &ProjectState, send: &routing::Send) -> String {
    let track = |id| track_name(project, id);
    let to = match send.to {
        routing::Destination::Track { track: id, .. } => track(id),
        routing::Destination::Hardware { outputs } => format!("Out {}", crate::sends::channels(outputs)),
    };
    format!("Send #{} · {} → {to}", send.id.0, track(send.from))
}

fn missing(project: &ProjectState, snapshot: &Snapshot, gone: Missing) -> String {
    match gone {
        Missing::Track(id) => track_name(project, id),
        Missing::Send(id) => {
            let send = snapshot.sends.iter().find(|s| s.id == id);
            send_between(project, send.expect("a missing send belongs to the snapshot"))
        }
        Missing::Effect(id) => {
            let effect = &snapshot.fx[&id];
            let name = if effect.name.is_empty() {
                effect.processor.as_deref().unwrap_or("Effect")
            } else {
                &effect.name
            };
            effect_at(project, effect.chain, name, id)
        }
    }
}

/// An effect as the list names it: where it is, its name and its number.
fn effect_at(project: &ProjectState, owner: Owner, name: &str, id: BlockId) -> String {
    let track = |id| track_name(project, id);
    let place = match owner {
        Owner::Track(id) => track(id),
        Owner::Input(id) => format!("{} input", track(id)),
        Owner::Master => "Master".into(),
        Owner::Monitoring => "Monitor".into(),
        Owner::Mastering => "Mastering".into(),
        Owner::Item(id) => format!("Item #{}", id.0),
    };
    format!("{place} · {name} #{}", id.0)
}

/// Each track, send and effect made since a mix was kept, which going back to
/// it leaves as it is.
fn newer(project: &ProjectState, newer: &Newer) -> Vec<Row> {
    let tracks = newer.tracks.iter().map(|id| Row::Dim(track_name(project, *id)));
    let sends = newer.sends.iter().filter_map(|id| project.routing.send(*id));
    let sends = sends.map(|send| Row::Dim(send_between(project, send)));
    let effects = newer.effects.iter().filter_map(|&id| {
        let (owner, _, block) = project.effects.block(id.0)?;
        let name = if block.name.is_empty() {
            block.kind.processor().to_string()
        } else {
            block.name.clone()
        };
        Some(Row::Dim(effect_at(project, owner, &name, id)))
    });
    tracks.chain(sends).chain(effects).collect()
}

/// What the master's strip offers for the song's kept mixes.
#[must_use]
pub fn menu(project: &ProjectState) -> Vec<Row> {
    let kept = &project.snapshots;
    let pick = |label: &str, checked, action: SnapshotAction| Row::Pick {
        label: label.into(),
        checked,
        edit: Edit::Project(action.into()),
    };
    let id = SnapshotId(kept.all().map(|(id, _)| id.0).max().unwrap_or(0) + 1);
    let name = (1u32..)
        .map(|n| format!("Mix {n}"))
        .find(|name| kept.named(name).is_none())
        .unwrap_or_default();
    let keep = SnapshotAction::TakeSnapshot {
        id,
        name: name.clone(),
        scope: None,
        only: None,
        parent: None,
    };
    let heard = kept.comparing.as_ref().map(|(id, _)| *id);
    let mut list = vec![pick(&format!("Keep as {name}"), false, keep)];
    if kept.all().next().is_some() {
        list.push(Row::Separator);
    }
    // Going back ends a compare first: what it leaves and what's missing is
    // worked out on the mix that's there then.
    let own = heard.and_then(|id| project.apply(&SnapshotAction::CompareSnapshot { id }.into()).ok());
    let own = own.as_ref().unwrap_or(project);
    // The newest first.
    let mut mixes: Vec<_> = kept.all().collect();
    mixes.reverse();
    let versions = mixes
        .into_iter()
        .map(|(id, snapshot)| {
            let mut rows = vec![
                pick(
                    "Go back to it",
                    false,
                    SnapshotAction::RecallSnapshot {
                        scope: None,
                        id,
                        only: None,
                    },
                ),
                pick("Compare", heard == Some(id), SnapshotAction::CompareSnapshot { id }),
                pick("Keep the mix as it is now", false, SnapshotAction::UpdateSnapshot { id }),
                Row::Separator,
                pick("Delete", false, SnapshotAction::DeleteSnapshot { id }),
            ];
            let choices = parts(id, snapshot);
            if !choices.is_empty() {
                rows.insert(1, Row::Sub("Recall only".into(), choices));
            }
            let recall = mix_snapshot::go_back(snapshot, None, None, own.mix());
            let since = newer(own, &recall.newer);
            if !since.is_empty() {
                rows.insert(0, Row::Sub(format!("Newer, left as it is ({})", since.len()), folded(since, MOST)));
            }
            let gone = recall.missing;
            if !gone.is_empty() {
                let label = format!("Missing ({})", gone.len());
                let details = gone.into_iter().map(|part| Row::Dim(missing(own, snapshot, part))).collect();
                rows.insert(0, Row::Sub(label, folded(details, MOST)));
            }
            Row::Sub(snapshot.name.clone(), rows)
        })
        .collect();
    list.extend(folded(versions, MOST - 2));
    list
}

#[cfg(test)]
mod tests {
    use mixer::{MixerAction, StripId};
    use track::{Track, TrackAction, TrackId};

    use super::*;

    const VOX: TrackId = TrackId(1);

    /// The edit of the choice at `path`, the labels from the list down.
    fn picked(project: &ProjectState, path: &[&str]) -> ProjectState {
        let mut rows = menu(project);
        for name in path {
            match rows.into_iter().find(|row| row.label() == *name) {
                Some(Row::Sub(_, inside)) => rows = inside,
                Some(Row::Pick {
                    edit: Edit::Project(action),
                    ..
                }) => return project.apply(&action).expect("applies"),
                other => panic!("{name}: {other:?}"),
            }
        }
        panic!("{path:?} is a list")
    }

    #[test]
    fn a_mix_is_kept_heard_against_and_gone_back_to() {
        let volume = |project: &ProjectState| project.mixer.strip(VOX).gain;
        let at = |project: &ProjectState, gain| {
            let set = MixerAction::SetVolume {
                id: StripId::Track(VOX),
                gain,
            };
            project.apply(&set.into()).unwrap()
        };
        let song = ProjectState::from_parts([Track::new(VOX, "Vox")], []);
        assert_eq!(menu(&song).len(), 1, "nothing kept yet");
        let kept = picked(&at(&song, 0.5), &["Keep as Mix 1"]);
        let two = picked(&at(&kept, 0.25), &["Keep as Mix 2"]);
        let names: Vec<String> = menu(&two).iter().skip(2).map(|row| row.label().to_owned()).collect();
        assert_eq!(names, ["Mix 2", "Mix 1"], "the newest first");

        let heard = picked(&two, &["Mix 1", "Compare"]);
        assert_eq!(volume(&heard), 0.5);
        assert_eq!(volume(&picked(&heard, &["Mix 1", "Compare"])), 0.25, "and back");
        let back = picked(&two, &["Mix 1", "Go back to it"]);
        assert_eq!(volume(&back), 0.5);
        let over = picked(&at(&two, 0.75), &["Mix 1", "Keep the mix as it is now"]);
        assert_eq!(volume(&picked(&at(&over, 0.1), &["Mix 1", "Go back to it"])), 0.75);
        assert_eq!(menu(&picked(&two, &["Mix 2", "Delete"])).len(), 3);

        // What a kept mix has and the song no longer does is said.
        let gone = two.apply(&TrackAction::RemoveTrack { id: VOX }.into()).unwrap();
        let Some(Row::Sub(_, rows)) = menu(&gone).pop() else {
            panic!("Mix 1's list")
        };
        let Row::Sub(label, missing) = &rows[0] else {
            panic!("missing list")
        };
        assert_eq!(label, "Missing (1)");
        assert_eq!(missing[0].label(), "Track #1");
    }

    #[test]
    fn recall_names_the_lost_send_and_effect_on_a_removed_return() {
        let bus = TrackId(2);
        let song = ProjectState::from_parts([Track::new(VOX, "Vox"), Track::new(bus, "Hall")], []);
        let Edit::Project(send) = crate::sends::add(&song, VOX, bus) else {
            panic!("send")
        };
        let Some((id, Edit::Project(add))) = crate::inserts::add(&song, Owner::Track(bus), "fts:reverb") else {
            panic!("reverb")
        };
        let kept = picked(&song.apply_all(&[send, add]).unwrap(), &["Keep as Mix 1"]);
        let gone = kept.apply(&TrackAction::RemoveTrack { id: bus }.into()).unwrap();
        let Some(Row::Sub(_, rows)) = menu(&gone).pop() else {
            panic!("Mix 1")
        };
        let Row::Sub(label, missing) = &rows[0] else {
            panic!("missing list")
        };
        assert_eq!(label, "Missing (3)");
        let names = missing.iter().map(Row::label).collect::<Vec<_>>();
        assert!(names.contains(&"Send #1 · Vox → Track #2"), "{names:?}");
        assert!(
            names
                .iter()
                .any(|name| name.contains("Track #2") && name.to_lowercase().contains("reverb") && name.ends_with(&format!("#{}", id.0))),
            "{names:?}"
        );
    }

    #[test]
    fn a_mix_names_what_was_made_since_and_leaves_it() {
        let kept = picked(&ProjectState::from_parts([Track::new(VOX, "Vox")], []), &["Keep as Mix 1"]);
        let Some((id, Edit::Project(add))) = crate::inserts::add(&kept, Owner::Track(VOX), "fts:reverb") else {
            panic!("reverb")
        };
        let bus = Track::new(TrackId(2), "Hall");
        let since = kept.apply_all(&[add, TrackAction::AddTrack { track: bus }.into()]).unwrap();
        let Edit::Project(send) = crate::sends::add(&since, VOX, TrackId(2)) else {
            panic!("send")
        };
        let louder = MixerAction::SetVolume { id: VOX.into(), gain: 0.2 };
        let since = since.apply_all(&[send, louder.into()]).unwrap();
        let said = |project: &ProjectState| {
            let Some(Row::Sub(_, rows)) = menu(project).pop() else {
                panic!("Mix 1")
            };
            let Row::Sub(label, newer) = &rows[0] else { panic!("what's newer") };
            assert_eq!(label, "Newer, left as it is (3)");
            newer.iter().map(|row| row.label().to_owned()).collect::<Vec<_>>()
        };
        let names = said(&since);
        assert_eq!(names[..2], ["Hall", "Send #1 · Vox → Hall"]);
        assert!(
            names[2].starts_with("Vox · ") && names[2].ends_with(&format!("#{}", id.0)),
            "{names:?}"
        );
        let back = picked(&since, &["Mix 1", "Go back to it"]);
        assert_eq!(back.mixer.strip(VOX).gain, 1.0, "the fader is back");
        assert_eq!((&back.routing, &back.effects), (&since.routing, &since.effects));
        assert_eq!(said(&back), names, "and they are still newer");
    }

    #[test]
    fn recalling_only_levels_leaves_the_new_pan() {
        let song = ProjectState::from_parts([Track::new(VOX, "Vox")], []);
        let kept = picked(&song, &["Keep as Mix 1"]);
        let moved = kept
            .apply_all(&[
                MixerAction::SetVolume { id: VOX.into(), gain: 0.2 }.into(),
                MixerAction::SetPan {
                    id: VOX.into(),
                    pan: -0.75,
                }
                .into(),
            ])
            .unwrap();
        let back = picked(&moved, &["Mix 1", "Recall only", "Faders and trims"]);
        assert_eq!(back.mixer.strip(VOX).gain, 1.0);
        assert_eq!(back.mixer.strip(VOX).pan, -0.75);
        let panned = picked(&moved, &["Mix 1", "Recall only", "Pan and width"]);
        assert_eq!(panned.mixer.strip(VOX).gain, 0.2);
        assert_eq!(panned.mixer.strip(VOX).pan, 0.0);
    }
}
