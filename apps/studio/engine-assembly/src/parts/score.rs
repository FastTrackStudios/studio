//! A MIDI item's score as a file (#851): what `read.get_score` answers.

use actions::Refusal;
use item::ItemId;
use midi_item::{MidiItem, MidiItemError};
use project::ProjectState;
use serde_json::{Value, json};

/// `id`'s score in `project`, as the instrument its track is named for
/// reads it, its bars the song's.
pub(crate) fn score_of(project: &ProjectState, id: ItemId) -> Result<Value, Refusal> {
    let refused = Refusal::MidiItem;
    let item = project.items.get(id).ok_or(refused(MidiItemError::NoSuchItem { id }))?;
    let midi = MidiItem::of(item).ok_or(refused(MidiItemError::NotMidi { id }))?;
    let track = project.tracks.get(item.track).map(|track| track.name.clone()).unwrap_or_default();
    let staff = score_items::Staff::of_item(&midi, (item.position, item.length), &project.tempo, &track);
    let name = if item.name.is_empty() { &track } else { &item.name };
    Ok(json!({ "name": name, "musicxml": score_items::musicxml(&staff) }))
}
