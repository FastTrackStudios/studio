//! The template browser: the golden template's instrument groups (Drums,
//! Bass, Guitars, Keys, Vocals), each its own track template, and one
//! dragged onto the track panel inserted at the bottom as one step.

use project::{ProjectAction, ProjectState};
use track_template::{Change, Song, TemplateKey, TrackTemplate};

use crate::Edit;

/// The groups the browser offers, in its order.
pub const OFFERED: [&str; 5] = ["Drums", "Bass", "Guitars", "Keys", "Vocals"];

/// The golden template's group `name` (a top-level track and everything
/// under it) as a template of its own. None when there's no such group.
pub fn group(name: &str) -> Option<TrackTemplate> {
    let golden = golden_template::golden().template().ok()?;
    subtree(&golden, name)
}

/// `template`'s top-level track `name` and everything under it, as a
/// template of its own (keys renumbered; routes to outside it dropped).
pub fn subtree(template: &TrackTemplate, name: &str) -> Option<TrackTemplate> {
    let top = template
        .tracks
        .iter()
        .position(|track| track.parent.is_none() && track.name == name)?;
    let inside = |mut key: usize| loop {
        if key == top {
            return true;
        }
        match template.tracks[key].parent {
            Some(parent) => key = parent.0 as usize,
            None => return false,
        }
    };
    let kept: Vec<usize> = (0..template.tracks.len()).filter(|key| inside(*key)).collect();
    let renumber = |key: TemplateKey| {
        kept.iter()
            .position(|kept| *kept == key.0 as usize)
            .map(|at| TemplateKey(at as u32))
    };
    let tracks = kept
        .iter()
        .map(|key| {
            let mut track = template.tracks[*key].clone();
            track.parent = track.parent.and_then(renumber);
            track.routes_to = track.routes_to.and_then(renumber);
            track
        })
        .collect();
    Some(TrackTemplate {
        name: name.to_owned(),
        tracks,
        metadata: Vec::new(),
    })
}

/// `template` inserted into `project` at the bottom, new track ids after
/// the highest: one step. Refused (with why) when the project already has
/// a top-level track called what the template's top track is.
pub fn insert(project: &ProjectState, template: &TrackTemplate) -> Result<Edit, String> {
    let mut next = project.tracks.all().iter().map(|track| track.id.0).max().unwrap_or(0);
    let mut fresh = || {
        next += 1;
        next
    };
    let song = Song {
        tracks: &project.tracks,
        mixer: &project.mixer,
        routing: &project.routing,
        effects: &project.effects,
    };
    let changes = track_template::insert(template, song, None, &mut fresh).map_err(|why| why.to_string())?;
    let actions = changes
        .into_iter()
        .map(|change| match change {
            Change::Track(action) => ProjectAction::Track(action),
            Change::Mixer(action) => ProjectAction::Mixer(action),
            Change::Routing(action) => ProjectAction::Routing(action),
            Change::Effects(action) => ProjectAction::Effects(action),
            Change::Item(action) => ProjectAction::Item(action),
        })
        .collect();
    Ok(Edit::Together(actions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_group_is_a_template_of_its_own() {
        for name in OFFERED {
            let template = group(name).unwrap_or_else(|| panic!("{name} is a group"));
            assert_eq!(template.tracks[0].name, name);
            assert!(
                template.tracks.iter().skip(1).all(|track| track.parent.is_some()),
                "{name}: one top track"
            );
            template.check().unwrap_or_else(|why| panic!("{name}: {why}"));
        }
    }

    #[test]
    fn the_drums_go_in_at_the_bottom_coloured_as_one_step() {
        let song = ProjectState::from_parts([track::Track::new(track::TrackId(1), "Guitar")], []);
        let Ok(Edit::Together(actions)) = insert(&song, &group("Drums").unwrap()) else {
            panic!("one step")
        };
        let after = song.apply_all(&actions).expect("the project takes it");
        let names: Vec<&str> = after.tracks.all().iter().map(|track| track.name.as_str()).collect();
        assert_eq!(names[0], "Guitar", "at the bottom");
        assert!(names.contains(&"Kick") && names.contains(&"Snare"), "{names:?}");
        let kick = after.tracks.all().iter().find(|track| track.name == "Kick").unwrap().id;
        assert!(after.mixer.look(kick).color.is_some(), "coloured by the template");
        assert!(insert(&after, &group("Drums").unwrap()).is_err(), "not twice at the top");
    }
}
