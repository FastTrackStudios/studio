use group::{Family, GroupAction, Role};
use track::{Track, TrackAction, TrackId};
use track_template::TrackTemplate;

use super::{PrepareError, Work, drums, words};

/// File references first so a drum name never wins over "ref". Keep the
/// acoustic kit in the matching vocabulary even when it needs no row.
pub(super) fn filing(work: &mut Work, template: &mut TrackTemplate) -> Result<(), PrepareError> {
    let refs: Vec<_> = work
        .tracks()
        .iter()
        .filter(|t| {
            let name = &t.name;
            words(name).any(|w| matches!(w.as_str(), "ref" | "reference"))
                && words(name).any(|w| matches!(w.as_str(), "drum" | "drums" | "kit"))
        })
        .map(|t| t.id)
        .collect();
    if !refs.is_empty() {
        let folder = if let Some(id) = work.top_named(&["references"]) {
            id
        } else {
            let id = TrackId((work.fresh)());
            work.run(
                TrackAction::AddTrack {
                    track: Track::new(id, "REFERENCES"),
                }
                .into(),
            )?;
            id
        };
        for id in refs {
            if work.track(id).parent != Some(folder) {
                work.move_into(id, folder)?;
            }
        }
    }
    let other = work.tracks().iter().any(|t| {
        template
            .find(&t.name)
            .is_some_and(|path| path.iter().any(|k| template.tracks[k.0 as usize].name == "Electronic Kit"))
    });
    if let Some(kit) = template.tracks.iter_mut().find(|t| t.name == "Drum Kit") {
        kit.transparent = !other;
    }
    Ok(())
}

pub(super) fn layer(name: &str) -> bool {
    words(name).any(|w| matches!(w.as_str(), "sample" | "samples" | "shot" | "smp"))
}

fn sample(work: &mut Work, parent: TrackId, name: &str) -> Result<TrackId, PrepareError> {
    let layers: Vec<_> = work
        .children(Some(parent))
        .into_iter()
        .filter(|id| layer(&work.track(*id).name))
        .collect();
    if let [only] = layers.as_slice() {
        if work.track(*only).name != name {
            work.run(
                TrackAction::RenameTrack {
                    id: *only,
                    name: name.into(),
                }
                .into(),
            )?;
        }
        return Ok(*only);
    }
    let folder = work.add(name, parent)?;
    for layer in layers {
        work.move_into(layer, folder)?;
    }
    Ok(folder)
}

pub(super) fn samples(work: &mut Work) -> Result<(), PrepareError> {
    let Some(drums) = drums(work) else { return Ok(()) };
    let Some(process) = work.child_named(drums, &work.golden.mix.process.folder) else {
        return Ok(());
    };
    let kit = work.golden.mix.kit.clone();
    let acoustic = work.child_named(drums, "Drum Kit").unwrap_or(drums);
    let mut followers = Vec::new();
    for piece in &kit.pieces {
        if let Some(id) = work
            .child_named(acoustic, &piece.name)
            .and_then(|id| work.child_named(id, &kit.sum))
        {
            followers.push(sample(work, id, &kit.sample)?);
        }
    }
    if let Some(toms) = work.child_named(acoustic, "Toms") {
        for n in 1..=kit.toms.count {
            let format = |s: &str| s.replace("{n}", &n.to_string());
            let name = format(&kit.toms.folder);
            let folder = if let Some(id) = work.child_named(toms, &name).filter(|id| work.is_folder(*id)) {
                id
            } else {
                let Some(mic) = work
                    .child_named(toms, &format(&kit.toms.mic))
                    .or_else(|| work.child_named(toms, &name))
                else {
                    continue;
                };
                let id = work.add(&name, toms)?;
                work.move_into(mic, id)?;
                if let Some(trigger) = work.child_named(toms, &format(&kit.toms.trigger)) {
                    work.move_into(trigger, id)?;
                }
                if let Some(layer) = work.child_named(toms, &format("T{n} Sample")) {
                    work.move_into(layer, id)?;
                }
                id
            };
            let sum = work.child_named(folder, &kit.sum).unwrap_or(folder);
            followers.push(sample(work, sum, &format(&kit.toms.sample))?);
        }
    }
    if followers.is_empty() {
        return Ok(());
    }
    if work.child_named(process, "Samples").is_some() {
        return Ok(());
    }
    let id = work.state.groups.first_free(1, group::SLOTS).ok_or(PrepareError::NoSampleGroup)?;
    let lead = work.add("Samples", process)?;
    work.set_parent_send(lead, false)?;
    work.run(
        GroupAction::CreateGroup {
            id,
            name: "Samples".into(),
            linked: Some([Family::Vca].into_iter().collect()),
        }
        .into(),
    )?;
    work.run(
        GroupAction::AddMember {
            id,
            track: lead,
            role: Role::Lead,
        }
        .into(),
    )?;
    for track in followers {
        work.run(
            GroupAction::AddMember {
                id,
                track,
                role: Role::Follow,
            }
            .into(),
        )?;
    }
    Ok(())
}
