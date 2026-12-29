//! Sample triggers follow the audible edit. Rebuild on the control thread.
//! Keep seconds until the player's final frame conversion, even for flams.
use std::collections::BTreeMap;

use editing::{EditGroup, Event, Flag, GeneratedNote, Playing, Song, events::SAME_STROKE};
use track::TrackId;

/// The player's useful dynamic range for one drum, measured in dBFS.
#[derive(Clone, Copy, Debug)]
pub struct Dynamics {
    soft: f64,
    hard: f64,
}

impl Dynamics {
    /// Ignore isolated peaks and leave at least 24 dB for soft strokes.
    #[must_use]
    pub fn measured(mut peaks: Vec<f64>) -> Option<Self> {
        peaks.retain(|level| level.is_finite());
        let last = peaks.len().checked_sub(1)?;
        peaks.sort_by(f64::total_cmp);
        let percentile = |q: f64| {
            let pos = last as f64 * q;
            let a = peaks[pos.floor() as usize];
            a + (peaks[pos.ceil() as usize] - a) * pos.fract()
        };
        let hard = percentile(0.98);
        Some(Self {
            soft: percentile(0.03).min(hard - 24.0),
            hard,
        })
    }

    /// The same mapping can be used on the live trigger's peak.
    #[must_use]
    pub fn velocity(self, peak_db: f64, ghost: bool) -> u8 {
        let position = ((peak_db - self.soft) / (self.hard - self.soft)).clamp(0.0, 1.0);
        let velocity = (20.0 + position * 107.0).round() as u8;
        if ghost { velocity.min(50) } else { velocity }
    }
}

/// One attack per audible stroke, with the group's articulation map.
/// A hand velocity wins. No notes are written to the project.
#[must_use]
pub fn strikes(song: &Song, group: &EditGroup, track: TrackId) -> Vec<GeneratedNote> {
    named_strikes(song, group, track).into_iter().map(|(_, note)| note).collect()
}

/// [`strikes`], each with a number of its own that stays when others are
/// added or taken away, or when it is moved.
fn named_strikes(song: &Song, group: &EditGroup, track: TrackId) -> Vec<(u64, GeneratedNote)> {
    let playing = Playing::of(song, group);
    let notes = group.written_notes();
    let mut pieces = BTreeMap::<u8, Vec<(f64, &Event, u64)>>::new();
    for event in &group.events {
        let Some(&key) = notes.get(&event.class) else { continue };
        if [Flag::Unsure, Flag::Bleed, Flag::FalseDouble]
            .into_iter()
            .any(|flag| event.has(flag))
            || !event.peak_db.is_finite()
        {
            continue;
        }
        // Heard more than once where its item was copied. The one nearest to
        // where it was recorded is the first: a copy before it changes
        // nothing about it.
        let mut heard = playing.heard(event);
        heard.sort_by(|a, b| (a - event.at).abs().total_cmp(&(b - event.at).abs()));
        for (time, at) in (0..).zip(heard) {
            if at.is_finite() && at >= 0.0 {
                pieces.entry(key).or_default().push((at, event, time));
            }
        }
    }
    let mut result = Vec::new();
    for (pitch, mut hits) in pieces {
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        // A slice edge can put two detections on the same frame. Retain
        // the hand edit first, then the stronger attack. A real flam stays.
        hits.dedup_by(|next, prev| {
            if next.0 - prev.0 >= SAME_STROKE {
                return false;
            }
            if (next.1.velocity.is_some(), next.1.peak_db) > (prev.1.velocity.is_some(), prev.1.peak_db) {
                *prev = *next;
            }
            true
        });
        let Some(range) = Dynamics::measured(hits.iter().map(|(_, e, _)| e.peak_db).collect()) else {
            continue;
        };
        result.extend(hits.into_iter().map(|(at, e, time)| {
            let note = GeneratedNote {
                track,
                at,
                pitch,
                length: SAME_STROKE * 0.5,
                velocity: e
                    .velocity
                    .unwrap_or_else(|| range.velocity(e.peak_db, e.has(Flag::Ghost)))
                    .clamp(1, 127),
            };
            (number(&e.id.0, time), note)
        }));
    }
    result.sort_by(|(_, a), (_, b)| a.at.total_cmp(&b.at).then(a.pitch.cmp(&b.pitch)));
    result
}

/// The number of a hit's `time`th hearing, from its id alone (FNV-1a): the
/// same in every version, as what is heard goes by it.
fn number(id: &str, time: u64) -> u64 {
    let bytes = id.bytes().chain(time.to_le_bytes());
    bytes.fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Feed the existing MIDI player without adding any items to the song.
/// Each private note starts at tick zero at the strike's exact position,
/// so a tempo change cannot round the attack onto a beat subdivision. Its
/// id is the strike's own: which alternate recording it plays goes by it.
#[must_use]
pub fn for_player(items: &item::Items, group: &EditGroup, track: TrackId, params: &BTreeMap<String, f64>) -> Vec<item::Item> {
    let song = Song {
        items: items.clone(),
        ..Song::default()
    };
    named_strikes(&song, group, track)
        .into_iter()
        .enumerate()
        .map(|(index, (id, hit))| {
            let mut part = midi_item::MidiItem::new();
            part.notes
                .insert(midi_item::NoteId(id), midi_item::Note::new(0, 8, hit.pitch, hit.velocity));
            // Align a piece to its close mic without moving the source marker.
            let delay = params
                .get(&format!("align_ms_{}", hit.pitch))
                .copied()
                .filter(|ms| ms.is_finite())
                .unwrap_or_default();
            let at = (hit.at + delay / 1000.0).max(0.0);
            part.item(item::ItemId(index as u64 + 1), track, at, hit.length)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use editing::{ClassLabel, EditGroupId, EventId};

    #[test]
    fn reinforcement_keeps_a_flam_and_suppresses_seams_and_spill() {
        let mut group = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
        let kick = ClassLabel::new("Kick");
        group.note_map.insert(kick.clone(), 35);
        for (i, (at, peak, flag)) in [
            (1., -40., None),
            (1.005, -20., Some(Flag::Pair)),
            (1.022, -8., Some(Flag::Pair)),
            (2., -8., Some(Flag::Ghost)),
            (3., -1., Some(Flag::Bleed)),
            (4., 0., Some(Flag::Unsure)),
            (5., 0., Some(Flag::FalseDouble)),
        ]
        .into_iter()
        .enumerate()
        {
            let mut hit = Event::new(EventId::new(i.to_string()), kick.clone(), at);
            hit.peak_db = peak;
            hit.flags.extend(flag);
            group.events.push(hit);
        }
        let mut snare = Event::new(EventId::new("s"), ClassLabel::new("Snare"), 1.005);
        snare.peak_db = -45.;
        group.events.push(snare);
        let read = |group: &EditGroup| {
            strikes(&Song::default(), group, TrackId(9))
                .into_iter()
                .map(|hit| (hit.at, hit.pitch, hit.velocity))
                .collect::<Vec<_>>()
        };
        assert_eq!(read(&group), [(1.005, 35, 74), (1.005, 38, 127), (1.022, 35, 127), (2., 35, 50)]);
        group.events[3].velocity = Some(63);
        group.events[3].at = 2.5;
        assert_eq!(read(&group)[3], (2.5, 35, 63));
    }

    #[test]
    fn a_strikes_note_keeps_its_id_when_others_come_and_go() {
        let mut group = EditGroup::new(EditGroupId(1), "Drums", edit_classes_dsp::presets::drums());
        let kick = ClassLabel::new("Kick");
        group.note_map.insert(kick.clone(), 35);
        for (id, at) in [("a", 1.0), ("b", 2.0), ("c", 3.0)] {
            let mut hit = Event::new(EventId::new(id), kick.clone(), at);
            hit.peak_db = -10.0;
            group.events.push(hit);
        }
        let ids = |group: &EditGroup| -> Vec<u64> {
            let items = for_player(&item::Items::default(), group, TrackId(9), &BTreeMap::new());
            let notes = items.iter().filter_map(midi_item::MidiItem::of);
            notes
                .flat_map(|item| item.notes.keys().map(|id| id.0).collect::<Vec<_>>())
                .collect()
        };
        let all = ids(&group);
        assert!(all.len() == 3 && all[0] != all[1] && all[1] != all[2], "{all:?}");
        group.events.remove(0);
        group.events[0].at = 2.5;
        assert_eq!(ids(&group), all[1..]);
        assert_ne!(number("a", 0), number("a", 1));
    }
}
