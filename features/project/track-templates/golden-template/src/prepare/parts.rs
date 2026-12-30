use super::{PrepareError, Work, drums, words};
use track::TrackAction;
/// A single mic fills the template slot. It still needs a folder for its
/// sample and its parallel paths. Existing folders keep their own strips.
pub(super) fn organize(work: &mut Work) -> Result<(), PrepareError> {
    let template = work.golden.template()?;
    if let Some(drums) = drums(work) {
        let kit = work.child_named(drums, "Drum Kit").unwrap_or(drums);
        for id in work.children(Some(kit)) {
            if work.is_folder(id) {
                continue;
            }
            let Some(path) = template.find(&work.track(id).name) else {
                continue;
            };
            let Some(name) = path
                .iter()
                .map(|k| template.tracks[k.0 as usize].name.as_str())
                .find(|n| matches!(*n, "Kick" | "Snare" | "Toms" | "Cymbals" | "Rooms"))
            else {
                continue;
            };
            let folder = match work.child_named(kit, name).filter(|i| work.is_folder(*i)) {
                Some(folder) => folder,
                None => work.add(name, kit)?,
            };
            if let Some(icon) = template.tracks.iter().find(|t| t.name == name).and_then(|t| t.look.icon.clone()) {
                work.run(
                    mixer::MixerAction::SetIcon {
                        id: folder,
                        icon: Some(icon),
                    }
                    .into(),
                )?;
            }
            work.move_into(id, folder)?;
        }
    }
    vocal_sources(work)?;
    guitars(work)
}

fn vocal_sources(work: &mut Work) -> Result<(), PrepareError> {
    if let Some(vocals) = work.top_named(&["Vocals"]) {
        let sources: Vec<_> =
            work.tracks()
                .iter()
                .filter(|t| {
                    t.name.to_lowercase().ends_with(" source")
                        && !work.state.routing.parent_send(t.id)
                        && !work.state.tracks.is_within(t.id, vocals)
                        && work.state.routing.sends_from(t.id).any(
                            |send| matches!(send.to,routing::Destination::Track{track,..} if work.state.tracks.is_within(track,vocals)),
                        )
                })
                .map(|t| t.id)
                .collect();
        if !sources.is_empty() {
            let folder = match work.child_named(vocals, "Sources") {
                Some(id) => id,
                None => work.add("Sources", vocals)?,
            };
            for source in sources {
                work.move_into(source, folder)?;
            }
        }
    }
    Ok(())
}

fn guitars(work: &mut Work) -> Result<(), PrepareError> {
    let Some(guitars) = work.top_named(&["Guitars", "Electric GTR"]) else {
        return Ok(());
    };
    let electric = work
        .child_named(guitars, "Electric")
        .or_else(|| work.child_named(guitars, "Electric GTR"))
        .unwrap_or(guitars);
    if !work.is_folder(electric) || work.track(electric).name == "Guitars" {
        return Ok(());
    }
    if let Some(fx) = work.child_named(electric, "Guitar FX").filter(|id| work.is_folder(*id)) {
        work.run(TrackAction::RenameTrack { id: fx, name: "FX".into() }.into())?;
    }
    for role in ["Clean", "Rhythm", "Lead", "Solo", "FX"] {
        let tracks: Vec<_> = work
            .children(Some(electric))
            .into_iter()
            .filter(|id| {
                let name = &work.track(*id).name;
                !work.is_folder(*id) && words(name).any(|word| word.eq_ignore_ascii_case(role)) && !name.eq_ignore_ascii_case("Lead Harm")
            })
            .collect();
        if tracks.is_empty() {
            continue;
        }
        let folder = match work.child_named(electric, role).filter(|id| work.is_folder(*id)) {
            Some(id) => id,
            None => work.add(role, electric)?,
        };
        for id in tracks {
            work.move_into(id, folder)?;
        }
    }

    if let (Some(main), Some(harm)) = (work.child_named(electric, "Lead"), work.child_named(electric, "Lead Harm")) {
        work.run(
            TrackAction::RenameTrack {
                id: main,
                name: "Lead Main".into(),
            }
            .into(),
        )?;
        let lead = work.add("Lead", electric)?;
        work.move_into(main, lead)?;
        work.move_into(harm, lead)?;
    }
    let mut parts = work.children(Some(electric));
    parts.sort_by_key(|id| {
        ["Clean", "Rhythm", "Lead", "Solo", "FX"]
            .iter()
            .position(|r| work.track(*id).name.eq_ignore_ascii_case(r))
            .unwrap_or(5)
    });
    for part in parts {
        work.move_into(part, electric)?;
    }
    Ok(())
}
