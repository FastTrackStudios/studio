//! Events as MIDI notes, and which tracks are MIDI views of them (old
//! `engine-core/src/kit.rs` `hit_notes`, `velocity`, `note_for` and
//! `engine-edit/src/hits_midi.rs` `is_view` at `6985ad98f`).
//!
//! Every event that plays is a note on its class's written note (the
//! hand's map first, then the preset's: the drums preset has kick 36,
//! snare 38, toms 45/47/41/43, which `note_for` had as code), at the
//! velocity its level gives against its class's loudest. A found bleed
//! plays no note; a ghost plays its own quiet one.

use std::collections::BTreeMap;

use editing::{ClassLabel, Event, Flag, GeneratedNote, Origin};
use track::TrackId;

/// How long each written note is, quarter notes in the old writer; here
/// seconds at 120 bpm (an event's sample plays out whatever the length).
pub const NOTE_SECS: f64 = 0.125;

/// An event's velocity from its level against its class's loudest (dB, 0
/// the loudest): the loudest at 127, half the velocity every 12 dB down.
#[must_use]
pub fn velocity(relative_db: f64) -> u8 {
    let v = (127.0 * 10_f64.powf(relative_db.min(0.0) / 40.0)).round();
    v.clamp(1.0, 127.0) as u8
}

/// Whether an event's level was measured (a detector's, or placed where a
/// detector read it): only those set a class's loudest.
fn measured(event: &Event) -> bool {
    event.peak_db < 0.0
}

/// Whether `event` is a note at all: a bleed nobody checked is none.
#[must_use]
pub fn has_note(event: &Event) -> bool {
    !(event.has(Flag::Bleed) && event.origin == Origin::Auto)
}

/// Every event that plays as a note on `track`, earliest first — one at
/// each place `plays` says it does (nowhere: no note), on the note `note_of` gives
/// its class (none: no note), at the velocity its level gives. A bleed
/// nobody checked plays no note.
#[must_use]
pub fn events_to_notes<P: IntoIterator<Item = f64>>(
    events: &[Event],
    track: TrackId,
    note_of: impl Fn(&ClassLabel) -> Option<u8>,
    plays: impl Fn(&Event) -> P,
) -> Vec<GeneratedNote> {
    let kept: Vec<(&Event, u8, f64)> = events
        .iter()
        .filter(|e| has_note(e))
        .filter_map(|e| Some((e, note_of(&e.class)?)))
        .flat_map(|(e, pitch)| plays(e).into_iter().map(move |at| (e, pitch, at)))
        .collect();
    let mut loudest: BTreeMap<&ClassLabel, f64> = BTreeMap::new();
    for (e, ..) in kept.iter().filter(|(e, ..)| measured(e)) {
        let l = loudest.entry(&e.class).or_insert(f64::NEG_INFINITY);
        *l = l.max(e.peak_db);
    }
    let mut notes: Vec<GeneratedNote> = kept
        .into_iter()
        .map(|(e, pitch, at)| {
            let top = loudest.get(&e.class).copied().unwrap_or(e.peak_db);
            GeneratedNote {
                track,
                at,
                length: NOTE_SECS,
                pitch,
                // A velocity set by hand wins (old `kit.rs` `hit_notes`).
                velocity: e.velocity.unwrap_or_else(|| velocity(e.peak_db - top)),
            }
        })
        .collect();
    notes.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.pitch.cmp(&b.pitch)));
    notes
}

/// What names a MIDI view of the events: the track of every class, and
/// the suffix of a class's own (old `hits_midi.rs:32` `KIT_TRACK`, `:95`).
#[derive(Clone, Debug, PartialEq)]
pub struct ViewNames {
    /// The track that shows every class.
    pub whole: String,
    /// What a class's own view's name ends with.
    pub suffix: String,
}

impl ViewNames {
    /// The drums': `Drum Hits`, and each piece's `Sample` track.
    #[must_use]
    pub fn drums() -> ViewNames {
        ViewNames {
            whole: "Drum Hits".to_owned(),
            suffix: "sample".to_owned(),
        }
    }
}

/// Whether a track (its name, whether it is a folder) is one of the
/// events' MIDI views: notes written from the events after every edit,
/// never a recording an edit cuts — cut with the recordings, a view's
/// notes moved under the sync, which read them as edited by hand.
#[must_use]
pub fn is_view(names: &ViewNames, name: &str, is_folder: bool) -> bool {
    let name = name.trim();
    !is_folder && (name.eq_ignore_ascii_case(&names.whole) || name.to_ascii_lowercase().ends_with(&names.suffix.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use edit_classes_dsp::presets::drums;
    use editing::{EventId, Preset};

    use super::*;

    /// The hits' MIDI views are the kit's track and each piece's Sample —
    /// never a recording, never a folder (old `the_views_are_the_kit_and_the_samples`).
    #[test]
    fn the_views_are_the_kit_and_the_samples() {
        let names = ViewNames::drums();
        assert!(is_view(&names, "Drum Hits", false));
        assert!(is_view(&names, "Sample", false));
        assert!(is_view(&names, "T1 Sample", false));
        assert!(!is_view(&names, "In", false));
        assert!(!is_view(&names, "Trig", false));
        assert!(!is_view(&names, "Sample", true));
    }

    fn event(class: &str, at: f64, peak_db: f64) -> Event {
        let mut e = Event::new(EventId::new(format!("{class}{at}")), ClassLabel::new(class), at);
        e.peak_db = peak_db;
        e
    }

    /// The drums preset's notes are old `note_for`'s, and the velocity law
    /// is the old one.
    #[test]
    fn drum_events_land_on_the_drum_notes() {
        let preset = drums();
        let note_of = |c: &ClassLabel| preset.class(c).and_then(|s| s.note);
        let mut bleed = event("Snare", 3.0, -30.0);
        bleed.flags.insert(Flag::Bleed);
        let events = [
            event("Kick", 1.0, -6.0),
            event("Kick", 2.0, -18.0),
            event("Tom 3", 2.5, -10.0),
            bleed,
            event("Ride", 4.0, -10.0),
        ];
        let notes = events_to_notes(&events, TrackId(1), note_of, |e| Some(e.at));
        let got: Vec<(f64, u8, u8)> = notes.iter().map(|n| (n.at, n.pitch, n.velocity)).collect();
        assert_eq!(got, [(1.0, 36, 127), (2.0, 36, 64), (2.5, 41, 127)]);
    }

    /// One that plays nowhere (deleted from the edit) has no note, and says
    /// nothing of how loud its class gets.
    #[test]
    fn a_hit_that_plays_nowhere_has_no_note() {
        let events = [event("Kick", 1.0, 0.0), event("Kick", 2.0, -18.0)];
        let notes = events_to_notes(&events, TrackId(1), |_| Some(36), |e| (e.at > 1.5).then_some(e.at + 0.1));
        assert_eq!(notes.iter().map(|n| (n.at, n.velocity)).collect::<Vec<_>>(), [(2.1, 127)]);
    }

    /// A velocity set by hand wins over the one its level gives.
    #[test]
    fn a_hand_set_velocity_wins() {
        let mut quiet = event("Click", 2.0, -24.0);
        quiet.velocity = Some(100);
        let notes = events_to_notes(&[event("Click", 1.0, 0.0), quiet], TrackId(1), |_| Some(60), |e| Some(e.at));
        assert_eq!(notes.iter().map(|n| n.velocity).collect::<Vec<_>>(), [127, 100]);
    }

    /// Two click classes on a plain preset with notes set by hand: no drum word.
    #[test]
    fn click_events_land_on_the_notes_they_are_given() {
        let map: BTreeMap<ClassLabel, u8> = [(ClassLabel::new("Click A"), 60), (ClassLabel::new("Click B"), 62)].into();
        let preset = Preset::plain();
        let note_of = |c: &ClassLabel| map.get(c).copied().or_else(|| preset.class(c).and_then(|s| s.note));
        let events = [event("Click B", 0.5, -3.0), event("Click A", 0.25, -3.0), event("Event", 1.0, -3.0)];
        let notes = events_to_notes(&events, TrackId(2), note_of, |e| Some(e.at + 0.01));
        let got: Vec<(f64, u8)> = notes.iter().map(|n| (n.at, n.pitch)).collect();
        assert_eq!(got, [(0.26, 60), (0.51, 62)]);
        let names = ViewNames {
            whole: "Clicks".into(),
            suffix: "notes".into(),
        };
        assert!(is_view(&names, "Left Notes", false) && !is_view(&names, "Left", false));
    }
}
