//! Notes heard while they're edited, and an editor's items heard alone
//! (#850): live, none of it in the project.
//!
//! Part of [`Engine`] (see the crate's README for what goes where).

use std::collections::BTreeMap;
use std::sync::PoisonError;

use item::ItemId;
use midi_audition::{HeardNote, LONGEST_MS, MidiAuditionAction, MidiAuditionError};
use project::{Project, ProjectState};
use track::TrackId;

use super::mix::Mix;
use crate::Engine;

/// What's held on each track, by the item it's an edit of: two editors may
/// have two items of a track open.
pub(crate) type Held = BTreeMap<TrackId, BTreeMap<ItemId, Vec<[u8; 3]>>>;

impl Engine {
    /// Sound or end notes on an item's instrument, or hear items alone.
    /// Waits while the mix is being changed: not for a screen's thread.
    ///
    /// # Errors
    /// An item that isn't here or holds no notes, or a note no instrument
    /// can be sent.
    pub fn audition(&self, action: &MidiAuditionAction) -> Result<(), MidiAuditionError> {
        action.check()?;
        let project = self.project.state();
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        match action {
            MidiAuditionAction::HearNotes { item, notes, ms } => mix.hear_notes(&project, *item, notes, *ms)?,
            MidiAuditionAction::SoloItems { items } => mix.solo_items(items, &project),
        }
        drop(mix);
        self.wake.struck();
        Ok(())
    }
}

impl Mix {
    fn hear_notes(&mut self, project: &ProjectState, id: ItemId, notes: &[HeardNote], ms: Option<u32>) -> Result<(), MidiAuditionError> {
        // Its item may be gone or on another track by now: what it held is
        // let go where it was.
        let track = project.items.get(id).map(|item| item.track);
        let left: Vec<TrackId> = self
            .held
            .iter_mut()
            .filter_map(|(on, items)| (items.remove(&id).is_some() && Some(*on) != track).then_some(*on))
            .collect();
        for left in left {
            self.sound_held(left);
        }
        let Some(item) = project.items.get(id) else {
            return if notes.is_empty() {
                Ok(())
            } else {
                Err(MidiAuditionError::NoSuchItem { item: id })
            };
        };
        if item.kind != midi_item::KIND {
            return Err(MidiAuditionError::NotMidi { item: id });
        }
        let map = project.note_maps.resolve(item.id, item.track, None);
        let played = |note: &HeardNote| {
            let row = map.and_then(|(_, map)| Some(&map.rows[map.row_of(note.pitch, note.channel, |_| None)?]));
            [row.and_then(|row| row.plays).unwrap_or(note.pitch), note.velocity, note.channel]
        };
        let notes: Vec<[u8; 3]> = notes.iter().map(played).collect();
        match ms {
            None => {
                self.held.entry(item.track).or_default().insert(id, notes);
                self.sound_held(item.track);
            }
            Some(ms) => {
                let frames = self.frames_of(ms);
                if let Some(player) = self.players.get(&(item.track, midi_item::KIND)) {
                    player.hear(&notes, frames, true);
                }
            }
        }
        Ok(())
    }

    /// All that's held on `track`, and nothing else by hand.
    fn sound_held(&mut self, track: TrackId) {
        let Some(items) = self.held.get_mut(&track) else { return };
        items.retain(|_, notes| !notes.is_empty());
        let notes: Vec<[u8; 3]> = items.values().flatten().copied().collect();
        if items.is_empty() {
            self.held.remove(&track);
        }
        let frames = self.frames_of(LONGEST_MS);
        if let Some(player) = self.players.get(&(track, midi_item::KIND)) {
            player.hear(&notes, frames, false);
        }
    }

    fn frames_of(&self, ms: u32) -> u64 {
        (u64::from(ms) * u64::from(self.rate.hz())).div_ceil(1000)
    }

    /// Hear `items` alone from now (everything again with none).
    fn solo_items(&mut self, items: &[ItemId], project: &ProjectState) {
        if self.alone == items {
            return;
        }
        self.alone = items.to_vec();
        self.heard = None;
        self.follow(project);
    }

    /// Whether items of `project` are heard alone: another song's aren't.
    pub(crate) fn hears_alone(&self, project: &ProjectState) -> bool {
        self.alone.iter().any(|id| project.items.get(*id).is_some())
    }

    /// `project` with every item muted that sounds and isn't heard alone.
    pub(crate) fn with_alone(&self, mut project: ProjectState) -> ProjectState {
        let kinds = &self.kinds;
        project.items.update(|item| {
            let silenced = !item.muted && !self.alone.contains(&item.id) && Mix::sounds(kinds, &item.kind);
            silenced.then(|| item::Item {
                muted: true,
                ..item.clone()
            })
        });
        project
    }
}
