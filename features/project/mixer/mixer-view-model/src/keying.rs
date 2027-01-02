//! "Key from" on an insert, as a list: every other track, the one keying it
//! checked. What picking one does is [`effect_keying`]'s rule, the same an
//! agent's `effect_settings.key_from` runs.

use effect_chains::Owner;
use effect_keying::Keying;
use project::ProjectState;
use routing::{Destination, Send, SendId};
use signal::Block;
use track::TrackId;

use crate::{
    Edit,
    inserts::Ask,
    list::Row,
    sends::{self, Target},
};

/// What listens to send `id` into `track`, by name.
pub(crate) fn listeners(project: &ProjectState, track: TrackId, id: SendId) -> Vec<String> {
    let blocks = effect_keying::listeners(project, track, id);
    blocks.into_iter().map(crate::inserts::block_name).collect()
}

/// The closed picker needs the sources already connected, without
/// checking a proposed routing change for every track in the project.
pub fn key_title(project: &ProjectState, slot: u64) -> Option<String> {
    Some(source_title(project, &Keying::of(project, slot)?.sources()))
}

fn source_title(project: &ProjectState, sources: &[TrackId]) -> String {
    let names: Vec<&str> = sources
        .iter()
        .filter_map(|from| project.tracks.get(*from))
        .map(|track| track.name.as_str())
        .collect();
    if names.is_empty() {
        "Key from".to_owned()
    } else {
        format!("Key from: {}", names.join(", "))
    }
}

/// An insert's "Key from" list: every other track, the one keying it
/// checked, those that would feed back dim. None on an effect that takes no
/// key, or on the master, which nothing sends to.
pub(crate) fn rows(project: &ProjectState, owner: Owner, block: &Block) -> Option<Row<Ask>> {
    let Owner::Track(track) = owner else { return None };
    let of = Keying::of(project, block.id.parse().ok()?)?;
    let sources = of.sources();
    let label = source_title(project, &sources);
    let id = project.next_send();
    let to = Destination::Track {
        track,
        channels: sends::ASIDE,
    };
    let targets: Vec<Target> = sends::others(project, track, |from| Send::new(id, from, to));
    let mut list = sends::track_rows(project, &targets, &|from| match sources.contains(&from) {
        true => (true, Edit::Together(of.off())),
        false => (false, Edit::Together(of.from(from))),
    });
    if !sources.is_empty() {
        list.insert(
            0,
            Row::Pick {
                label: "Nothing".into(),
                checked: false,
                edit: Edit::Together(of.off()),
            },
        );
    }
    Some(Row::Sub(label, list.into_iter().map(|row| row.map(&Ask::Edit)).collect()))
}

#[cfg(test)]
#[path = "tests/keying.rs"]
mod tests;
