//! The session as the owner lays it out, once the parts added here are in:
//! one guide (the Guide folder at the top; the separate click-and-guide bus
//! his session carried goes, with what fed it), the band, then the keys and
//! synths after the electric guitars, the orchestra after them, and the
//! references and buses last; the added tracks in the golden template's
//! colours (its Keys, Synths and Orchestra groups, each part by its group).

use golden_template::file::{Golden, Group};
use mixer::MixerAction;
use project::{ProjectAction, ProjectState};
use routing::{Destination, RoutingAction};
use track::{TrackAction, TrackId};

/// The top level, in order: the first names first, then anything not
/// named, as it was, then the last names.
const FIRST: [&str; 7] = ["Guide", "Drums", "Bass", "Electric GTR", "Keys", "Synth", "Orchestra"];
const LAST: [&str; 3] = ["REFERENCES", "UTILITY BUS", "MIX BUS"];

/// The references folder: one at the top. A `Reference` folder the source
/// carried beside it (old Studio's) is folded into it.
const REFERENCES: &str = "REFERENCES";
const OLD_REFERENCE: &str = "Reference";

/// The guide's second track, made beside the Guide folder: not wanted.
const SECOND_GUIDE: &str = "CLICK + GUIDE BUS";

/// Each added track's group in the golden template, by its path there.
const COLOURED: [(&str, &str); 23] = [
    ("Keys", "Keys"),
    ("Piano", "Keys/Piano"),
    ("Synth", "Synths"),
    ("Pad", "Synths/Pad"),
    ("Arp", "Synths/Arp"),
    ("Orchestra", "Orchestra"),
    ("Woodwinds", "Orchestra/Woodwinds"),
    ("Flute", "Orchestra/Woodwinds/Flutes"),
    ("Oboe", "Orchestra/Woodwinds/Oboes"),
    ("Clarinet", "Orchestra/Woodwinds/Clarinets"),
    ("Bassoon", "Orchestra/Woodwinds/Bassoons"),
    ("Brass", "Orchestra/Brass"),
    ("Horns", "Orchestra/Brass/Horns"),
    ("Trumpet", "Orchestra/Brass/Trumpets"),
    ("Trombone", "Orchestra/Brass/Trombones/Trombone"),
    ("Bass Trombone", "Orchestra/Brass/Trombones/Bass Trombone"),
    ("Tuba", "Orchestra/Brass/Tuba"),
    ("Percussion", "Orchestra/Percussion"),
    ("Timpani", "Orchestra/Percussion"),
    ("Orchestral Percussion", "Orchestra/Percussion"),
    ("Harp", "Orchestra/Harp"),
    ("Strings", "Orchestra/Strings"),
    ("Contrabass", "Orchestra/Strings/Contrabass"),
];

/// The strings' players, each by its section in the template.
const STRINGS: [(&str, &str); 4] = [
    ("Violin 1", "Orchestra/Strings/Violins/First Violin"),
    ("Violin 2", "Orchestra/Strings/Violins/Second Violin"),
    ("Viola", "Orchestra/Strings/Viola"),
    ("Cello", "Orchestra/Strings/Cello"),
];

/// The group at `path` (names joined by `/`) in `golden`.
fn group<'a>(golden: &'a Golden, path: &str) -> Option<&'a Group> {
    let mut names = path.split('/');
    let first = names.next()?;
    let mut at = golden.groups.iter().find(|group| group.name == first)?;
    for name in names {
        at = at.groups.iter().find(|group| group.name == name)?;
    }
    Some(at)
}

/// The actions that tidy `project` (with the keys, synths and orchestra
/// in): the second guide gone, the added tracks coloured, the top level in
/// order.
pub fn actions(project: &ProjectState, golden: &Golden) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = Vec::new();
    let tracks = project.tracks.all();
    let top = |name: &str| {
        tracks
            .iter()
            .find(|track| track.parent.is_none() && track.name == name)
            .map(|track| track.id)
    };
    let has_children = |id: TrackId| tracks.iter().any(|track| track.parent == Some(id));
    // One guide: what fed the second goes with it.
    let gone = top(SECOND_GUIDE).filter(|id| !has_children(*id));
    if let Some(gone) = gone {
        let fed = project
            .routing
            .sends()
            .iter()
            .filter(|send| send.from == gone || matches!(send.to, Destination::Track { track, .. } if track == gone));
        actions.extend(fed.map(|send| RoutingAction::RemoveSend { id: send.id }.into()));
        actions.push(TrackAction::RemoveTrack { id: gone }.into());
    }
    // The added tracks in the template's colours.
    for (name, path) in COLOURED.iter().chain(STRINGS.iter()) {
        let Some(color) = group(golden, path).and_then(|group| group.color) else {
            continue;
        };
        for track in tracks.iter().filter(|track| track.name == *name) {
            actions.push(
                MixerAction::SetColor {
                    id: track.id,
                    color: Some(color),
                }
                .into(),
            );
        }
    }
    actions.extend(golden_template::prepare::family_colours(project, golden));
    // One references folder: the old `Reference` folder's tracks into
    // REFERENCES, after its own; the empty folder goes once they're out.
    let folded = top(OLD_REFERENCE).zip(top(REFERENCES));
    // The top level in order, each with everything inside it after it.
    let rank = |name: &str| match (
        FIRST.iter().position(|first| *first == name),
        LAST.iter().position(|last| *last == name),
    ) {
        (Some(at), _) => (0, at),
        (None, Some(at)) => (2, at),
        (None, None) => (1, 0),
    };
    let old = folded.map(|(old, _)| old);
    let mut tops: Vec<&track::Track> = tracks
        .iter()
        .filter(|track| track.parent.is_none() && Some(track.id) != gone && Some(track.id) != old)
        .collect();
    tops.sort_by_key(|track| rank(&track.name));
    // Each track, and the folder it's to be in.
    let mut wanted: Vec<(&track::Track, Option<TrackId>)> = Vec::with_capacity(tracks.len());
    let within = |folder: TrackId| {
        tracks
            .iter()
            .filter(move |track| track.id != folder && project.tracks.is_within(track.id, folder))
    };
    for top in tops {
        wanted.push((top, top.parent));
        wanted.extend(within(top.id).map(|track| (track, track.parent)));
        if let Some((old, into)) = folded.filter(|(_, into)| *into == top.id) {
            wanted.extend(within(old).map(|track| (track, if track.parent == Some(old) { Some(into) } else { track.parent })));
        }
    }
    actions.extend(wanted.iter().enumerate().map(|(to, (track, parent))| {
        TrackAction::MoveTrack {
            id: track.id,
            to: to as u32,
            parent: *parent,
        }
        .into()
    }));
    if let Some(old) = old {
        actions.push(TrackAction::RemoveTrack { id: old }.into());
    }
    actions
}
