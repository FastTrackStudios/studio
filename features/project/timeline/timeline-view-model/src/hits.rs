//! Hits where they play now, on the rows that show them (old Studio's hit
//! overlay): each edit group's events, mapped through its edit lanes to
//! where they're heard after an edit, on the track that's their class's
//! source and on every folder over it (a shut kit folder shows every
//! drum's; a drum's folder its own).

use std::collections::HashSet;

use editing::{Flag, Origin};
use project::ProjectState;
use track::TrackId;

/// A hit on a row: where it plays now, project seconds; its class (`Kick`);
/// whether it was placed by hand, is a ghost (half height) or is in doubt.
#[derive(Debug, Clone, PartialEq)]
pub struct HitMark {
    pub track: TrackId,
    pub group: editing::EditGroupId,
    pub id: editing::EventId,
    pub quantized: bool,
    pub at: f64,
    pub class: String,
    /// Found and not yet looked at (its flag outlined), or decided.
    pub auto: bool,
    pub hand: bool,
    pub ghost: bool,
    pub unsure: bool,
}

/// Every hit of every edit group, on its source tracks' rows and their
/// folders', in order of row then time. A hit whose sound has gone (cut
/// away by an edit) plays nowhere and isn't shown.
#[must_use]
pub fn hit_marks(project: &ProjectState) -> Vec<HitMark> {
    let song = editing::service::Song {
        editing: project.editing.clone(),
        items: project.items.clone(),
        ..editing::service::Song::default()
    };
    let mut out = Vec::new();

    for group in project.editing.groups() {
        let playing = song.playing(group);
        let mut seen = HashSet::new();
        for event in &group.events {
            let Some(at) = playing.plays(event) else { continue };
            let mark = |track: TrackId| HitMark {
                track,
                group: group.id,
                id: event.id.clone(),
                quantized: event.placed.is_none() && (event.at - at).abs() > 1e-6,
                at,
                class: event.class.as_str().to_owned(),
                auto: event.origin == Origin::Auto && event.placed.is_none(),
                hand: event.placed.is_some(),
                ghost: event.flags.contains(&Flag::Ghost),
                unsure: event.flags.contains(&Flag::Unsure) || event.flags.contains(&Flag::Bleed),
            };
            for source in group.sources(&event.class) {
                // Its source's row, and each folder over it.
                let mut at_track = Some(source.track);
                for _ in 0..64 {
                    let Some(track) = at_track else { break };
                    if seen.insert((track, &event.id)) {
                        out.push(mark(track));
                    }
                    at_track = project.tracks.get(track).and_then(|track| track.parent);
                }
            }
        }
    }
    out.sort_by(|a, b| a.track.cmp(&b.track).then(a.at.total_cmp(&b.at)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroup, EditGroupId, Event, EventId, GroupTrack, Preset};

    fn event(id: &str, class: &str, at: f64) -> Event {
        Event {
            id: EventId::new(id),
            class: ClassLabel::new(class),
            at,
            take: Default::default(),
            peak_db: -6.0,
            confidence: 1.0,
            heard: Default::default(),
            flags: Default::default(),
            origin: Origin::Auto,
            found_at: None,
            note: String::new(),
            ride: None,
            placed: None,
            velocity: None,
        }
    }

    #[test]
    fn a_hit_shows_on_its_source_and_every_folder_over_it() {
        let mut project = ProjectState::default();
        let (drums, kick, snare) = (TrackId(1), TrackId(2), TrackId(3));
        let under = |id, name: &str| track::Track {
            parent: Some(drums),
            ..track::Track::new(id, name)
        };
        project.tracks = track::Tracks::from_tracks(vec![track::Track::new(drums, "Drums"), under(kick, "Kick"), under(snare, "Snare")]);
        let mut group = EditGroup::new(EditGroupId(1), "Drums", Preset::plain());
        group.tracks = vec![
            GroupTrack::new(kick, [ClassLabel::new("Kick")]),
            GroupTrack::new(snare, [ClassLabel::new("Snare")]),
        ];
        group.events = vec![event("k1", "Kick", 1.0), event("s1", "Snare", 1.5)];
        project.editing = editing::Editing::from_groups([group]);
        let marks = hit_marks(&project);
        let on = |track: TrackId| {
            marks
                .iter()
                .filter(|mark| mark.track == track)
                .map(|mark| (mark.class.as_str(), mark.at))
                .collect::<Vec<_>>()
        };
        assert_eq!(on(kick), [("Kick", 1.0)], "a kick on the kick's row");
        assert_eq!(on(snare), [("Snare", 1.5)]);
        assert_eq!(on(drums), [("Kick", 1.0), ("Snare", 1.5)], "and both on the kit's folder");
    }

    #[test]
    fn a_bass_and_a_kit_can_share_an_event_name_on_their_parent() {
        let mut project = ProjectState::default();
        let parent = TrackId(3);
        let child = |id| track::Track {
            parent: Some(parent),
            ..track::Track::new(TrackId(id), "source")
        };
        project.tracks = track::Tracks::from_tracks(vec![track::Track::new(parent, "Tracks"), child(1), child(2)]);
        let group = |id, name: &str, event| {
            let mut group = EditGroup::new(EditGroupId(id), name, Preset::plain());
            group.tracks = vec![GroupTrack::new(TrackId(id), [ClassLabel::new(name)])];
            group.events = vec![event];
            group
        };
        let mut bass = event("one", "Bass", 1.0);
        bass.flags.insert(Flag::Bleed);
        let mut kick = event("one", "Kick", 2.0);
        kick.placed = Some(2.0);
        project.editing = editing::Editing::from_groups([group(1, "Bass", bass), group(2, "Kick", kick)]);
        let marks: Vec<_> = hit_marks(&project).into_iter().filter(|m| m.track == parent).collect();
        assert_eq!(marks.len(), 2);
        assert!(marks[0].unsure && marks[0].auto);
        assert!(marks[1].hand && !marks[1].auto);
    }
}
