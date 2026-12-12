//! A set played from the foot: which patch each section of each song
//! plays (the cue sheet, Signal's own file), the foot controller's MIDI
//! read as switches tapped and held (old Signal's AIRSTEP gestures), and
//! the step from one section to the next across the set.
//!
//! Pure code: messages and times come in as values, places and actions go
//! out; the assembly does the listening and the playing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use signal_performance::{PatchId, PerformAction, Profile, StackId};

/// How many switches step and pick stacks (the main row).
pub const SWITCHES: usize = 5;
/// A switch held this long is a hold (the pedalboard convention).
pub const HOLD_MS: u64 = 500;
/// The switch that steps through the sections: tap on, hold back.
pub const STEP_SWITCH: usize = 4;

/// What a set plays from the foot: the controller's port, and each song's
/// sections with the patch each plays, in order. Songs by title, patches
/// by id or name (any case).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CueSheet {
    /// Part of the foot controller's MIDI port name.
    #[serde(default = "airstep")]
    pub pedal: String,
    #[serde(default)]
    pub songs: BTreeMap<String, Vec<Cue>>,
}

impl Default for CueSheet {
    fn default() -> Self {
        CueSheet {
            pedal: airstep(),
            songs: BTreeMap::new(),
        }
    }
}

fn airstep() -> String {
    "AIRSTEP".to_owned()
}

/// A section and the patch it plays.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cue {
    pub section: String,
    pub patch: String,
}

impl CueSheet {
    /// The sheet in `text` (JSON).
    ///
    /// # Errors
    ///
    /// The text isn't a cue sheet.
    pub fn parse(text: &str) -> Result<CueSheet, String> {
        serde_json::from_str(text).map_err(|why| why.to_string())
    }

    /// Song `title`'s cues (none: one long section that changes nothing).
    #[must_use]
    pub fn cues(&self, title: &str) -> &[Cue] {
        self.songs
            .get(title)
            .or_else(|| self.songs.iter().find(|(name, _)| name.eq_ignore_ascii_case(title)).map(|(_, cues)| cues))
            .map_or(&[], Vec::as_slice)
    }
}

/// Where the set is: a song (its place in the running order) and a
/// section of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Place {
    pub song: usize,
    pub cue: usize,
}

/// The place one section on (`forward`) or back from `at`, in a set whose
/// songs have `sections[i]` sections each (0 counts as 1). Past a song's
/// last section is the next song's first; back from a first is the
/// previous song's last (so back undoes on). Either end of the set stays.
#[must_use]
pub fn step(sections: &[usize], at: Place, forward: bool) -> Place {
    let count = |song: usize| sections.get(song).copied().unwrap_or(0).max(1);
    if sections.is_empty() {
        return at;
    }
    let at = Place {
        song: at.song.min(sections.len() - 1),
        cue: at.cue.min(count(at.song.min(sections.len() - 1)) - 1),
    };
    match forward {
        true if at.cue + 1 < count(at.song) => Place { cue: at.cue + 1, ..at },
        true if at.song + 1 < sections.len() => Place { song: at.song + 1, cue: 0 },
        false if at.cue > 0 => Place { cue: at.cue - 1, ..at },
        false if at.song > 0 => Place {
            song: at.song - 1,
            cue: count(at.song - 1) - 1,
        },
        _ => at,
    }
}

/// Where a followed show puts the sheet: song `song` of the set at the
/// cue for `section` (its name, any case, spaces at either end aside), or
/// the song's first cue when no section is said (a song just come). None
/// when the section said isn't one of the song's cues: the patch playing
/// stays.
#[must_use]
pub fn followed_place(cues: &[Cue], song: usize, section: Option<&str>) -> Option<Place> {
    let Some(section) = section else { return Some(Place { song, cue: 0 }) };
    let section = section.trim();
    cues.iter().position(|cue| cue.section.trim().eq_ignore_ascii_case(section)).map(|cue| Place { song, cue })
}

/// Patch `patch` recorded for `section` of song `title` (program mode:
/// the show at that section, a patch pressed): the section's cue changed
/// when the song has it (its name any case), else a new cue put after
/// cue `after` (the one the show was in; none: first). Which cue it is
/// now comes back.
pub fn record(sheet: &mut CueSheet, title: &str, section: &str, patch: &str, after: Option<usize>) -> usize {
    let key = sheet.songs.keys().find(|name| name.eq_ignore_ascii_case(title)).cloned().unwrap_or_else(|| title.to_owned());
    let cues = sheet.songs.entry(key).or_default();
    let section = section.trim();
    if let Some(at) = cues.iter().position(|cue| cue.section.trim().eq_ignore_ascii_case(section)) {
        cues[at].patch = patch.to_owned();
        return at;
    }
    let at = after.map_or(0, |after| (after + 1).min(cues.len()));
    cues.insert(at, Cue { section: section.to_owned(), patch: patch.to_owned() });
    at
}

/// The patch named `patch` (its id or its name, any case) in `profile`:
/// what playing it is.
#[must_use]
pub fn play(profile: &Profile, patch: &str) -> Option<PerformAction> {
    let wanted = patch.trim();
    profile.stacks.iter().find_map(|stack| {
        stack
            .patches
            .iter()
            .find(|each| each.id.0.eq_ignore_ascii_case(wanted) || each.name.eq_ignore_ascii_case(wanted))
            .map(|each| PerformAction::PlayPatch {
                stack: StackId(stack.id.0.clone()),
                patch: PatchId(each.id.0.clone()),
            })
    })
}

/// Which messages are which switches: old Signal's `midi.styx` for an
/// AIRSTEP (notes 1–5 and CC 101–105 the main row, tapped or held by
/// their timing; CC 106–110 straight to the hold row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PedalMap {
    pub tap_notes: Vec<u8>,
    pub tap_ccs: Vec<u8>,
    pub direct_ccs: Vec<u8>,
}

impl Default for PedalMap {
    fn default() -> Self {
        PedalMap {
            tap_notes: vec![1, 2, 3, 4, 5],
            tap_ccs: vec![101, 102, 103, 104, 105],
            direct_ccs: vec![106, 107, 108, 109, 110],
        }
    }
}

/// A switch going down or up, or a direct one pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// `down`: pressed (true), released (false), or a note-on at velocity
    /// 0 (`None`), which pedals send both as a press and as a release:
    /// read against the switch, a press when it's up.
    Switch { switch: usize, down: Option<bool> },
    Direct(usize),
}

impl PedalMap {
    /// The edge raw MIDI `message` is, if it's one of the pedal's.
    #[must_use]
    pub fn edge(&self, message: &[u8]) -> Option<Edge> {
        let [status, data, value, ..] = *message else { return None };
        let place = |list: &[u8]| list.iter().position(|each| *each == data);
        match status & 0xF0 {
            0x90 => place(&self.tap_notes).map(|switch| Edge::Switch {
                switch,
                down: (value > 0).then_some(true),
            }),
            0x80 => place(&self.tap_notes).map(|switch| Edge::Switch { switch, down: Some(false) }),
            0xB0 => place(&self.tap_ccs)
                .map(|switch| Edge::Switch {
                    switch,
                    down: Some(value > 0),
                })
                .or_else(|| place(&self.direct_ccs).filter(|_| value > 0).map(Edge::Direct)),
            _ => None,
        }
    }
}

/// What the foot did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    /// Switch `0` released before [`HOLD_MS`].
    Tap(usize),
    /// Switch `0` held to [`HOLD_MS`] (once a press), or a direct one.
    Hold(usize),
}

/// The switches' presses, timed: a tap on a short release, a hold at the
/// threshold. Times are milliseconds on any clock that only goes on.
#[derive(Clone, Debug, Default)]
pub struct Gestures {
    down: [Option<u64>; SWITCHES],
    held: [bool; SWITCHES],
}

impl Gestures {
    /// `edge` at `now`: the gesture it ends, if any.
    pub fn feed(&mut self, edge: Edge, now: u64) -> Option<Gesture> {
        let (switch, down) = match edge {
            Edge::Direct(slot) => return (slot < SWITCHES).then_some(Gesture::Hold(slot)),
            Edge::Switch { switch, down } if switch < SWITCHES => (switch, down.unwrap_or(self.down[switch].is_none())),
            Edge::Switch { .. } => return None,
        };
        match (down, self.down[switch]) {
            (true, None) => {
                self.down[switch] = Some(now);
                self.held[switch] = false;
                None
            }
            (false, Some(_)) => {
                self.down[switch] = None;
                (!self.held[switch]).then_some(Gesture::Tap(switch))
            }
            // A repeat of the state it's in: not an edge.
            _ => None,
        }
    }

    /// The holds due at `now` (each press's once).
    pub fn due(&mut self, now: u64) -> Vec<Gesture> {
        let mut due = Vec::new();
        for switch in 0..SWITCHES {
            if let Some(since) = self.down[switch]
                && !self.held[switch]
                && now.saturating_sub(since) >= HOLD_MS
            {
                self.held[switch] = true;
                due.push(Gesture::Hold(switch));
            }
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recorded_patch_changes_the_sections_cue_or_puts_a_new_one_after_where_the_show_was() {
        let mut sheet = CueSheet::default();
        assert_eq!(record(&mut sheet, "Fire", "Intro", "Clean", None), 0, "a song not on the sheet: its first");
        assert_eq!(record(&mut sheet, "fire", "Chorus", "Drive", Some(0)), 1, "after the intro, the song's own title kept");
        assert_eq!(record(&mut sheet, "Fire", "Verse", "Crunch", Some(0)), 1, "between");
        assert_eq!(record(&mut sheet, "Fire", " chorus ", "Lead", Some(0)), 2, "the chorus changed, not added");
        let order: Vec<(&str, &str)> = sheet.cues("Fire").iter().map(|cue| (cue.section.as_str(), cue.patch.as_str())).collect();
        assert_eq!(order, [("Intro", "Clean"), ("Verse", "Crunch"), ("Chorus", "Lead")]);
        assert_eq!(sheet.songs.len(), 1);
    }

    #[test]
    fn a_followed_section_finds_its_cue_and_an_unknown_one_keeps_the_patch() {
        let cues = [
            Cue { section: "Intro".into(), patch: "Clean".into() },
            Cue { section: "Chorus 1".into(), patch: "Drive".into() },
        ];
        assert_eq!(followed_place(&cues, 3, None), Some(Place { song: 3, cue: 0 }), "a song come: its first");
        assert_eq!(followed_place(&cues, 3, Some(" chorus 1 ")), Some(Place { song: 3, cue: 1 }));
        assert_eq!(followed_place(&cues, 3, Some("Bridge")), None, "not on the sheet");
        assert_eq!(followed_place(&[], 0, Some("Intro")), None);
    }

    #[test]
    fn steps_through_sections_and_on_into_the_next_song() {
        let set = [3, 0, 2];
        let on = |at| step(&set, at, true);
        let back = |at| step(&set, at, false);
        assert_eq!(on(Place { song: 0, cue: 0 }), Place { song: 0, cue: 1 });
        assert_eq!(on(Place { song: 0, cue: 2 }), Place { song: 1, cue: 0 });
        assert_eq!(on(Place { song: 1, cue: 0 }), Place { song: 2, cue: 0 }, "a song with no sections is one");
        assert_eq!(on(Place { song: 2, cue: 1 }), Place { song: 2, cue: 1 }, "the set's end stays");
        assert_eq!(back(Place { song: 2, cue: 0 }), Place { song: 1, cue: 0 });
        assert_eq!(back(Place { song: 1, cue: 0 }), Place { song: 0, cue: 2 }, "back undoes on");
        assert_eq!(back(Place { song: 0, cue: 0 }), Place { song: 0, cue: 0 });
        assert_eq!(on(Place { song: 9, cue: 9 }), Place { song: 2, cue: 1 }, "a place past the set is its end");
        assert_eq!(step(&[], Place::default(), true), Place::default());
    }

    #[test]
    fn a_short_press_taps_and_a_long_one_holds_once() {
        let mut gestures = Gestures::default();
        let down = |switch| Edge::Switch { switch, down: Some(true) };
        let up = |switch| Edge::Switch { switch, down: Some(false) };
        assert_eq!(gestures.feed(down(4), 0), None);
        assert_eq!(gestures.feed(up(4), 120), Some(Gesture::Tap(4)));
        assert_eq!(gestures.feed(down(4), 1_000), None);
        assert!(gestures.due(1_400).is_empty());
        assert_eq!(gestures.due(1_500), [Gesture::Hold(4)]);
        assert!(gestures.due(2_500).is_empty(), "once a press");
        assert_eq!(gestures.feed(up(4), 2_600), None, "a hold's release is no tap");
        assert_eq!(gestures.feed(up(4), 2_700), None, "a repeat is no edge");
        assert_eq!(gestures.feed(Edge::Direct(1), 3_000), Some(Gesture::Hold(1)));
        assert_eq!(gestures.feed(Edge::Direct(7), 3_000), None);
    }

    #[test]
    fn a_velocity_zero_note_on_presses_when_up_and_releases_when_down() {
        let mut gestures = Gestures::default();
        let zero = Edge::Switch { switch: 0, down: None };
        assert_eq!(gestures.feed(zero, 0), None);
        assert_eq!(gestures.feed(zero, 50), Some(Gesture::Tap(0)));
    }

    #[test]
    fn the_airstep_messages_are_its_switches() {
        let map = PedalMap::default();
        assert_eq!(map.edge(&[0x90, 5, 100]), Some(Edge::Switch { switch: 4, down: Some(true) }));
        assert_eq!(map.edge(&[0x90, 5, 0]), Some(Edge::Switch { switch: 4, down: None }));
        assert_eq!(map.edge(&[0x80, 1, 0]), Some(Edge::Switch { switch: 0, down: Some(false) }));
        assert_eq!(map.edge(&[0xB0, 103, 127]), Some(Edge::Switch { switch: 2, down: Some(true) }));
        assert_eq!(map.edge(&[0xB0, 103, 0]), Some(Edge::Switch { switch: 2, down: Some(false) }));
        assert_eq!(map.edge(&[0xB0, 107, 127]), Some(Edge::Direct(1)));
        assert_eq!(map.edge(&[0xB0, 107, 0]), None);
        assert_eq!(map.edge(&[0xB0, 7, 127]), None);
        assert_eq!(map.edge(&[0xF8]), None);
    }

    #[test]
    fn a_sheet_reads_and_finds_songs_and_patches() {
        let sheet = CueSheet::parse(r#"{"songs": {"Fire": [{"section": "Intro", "patch": "Crunch"}, {"section": "Solo", "patch": "lead"}]}}"#)
            .expect("a sheet");
        assert_eq!(sheet.pedal, "AIRSTEP");
        assert_eq!(sheet.cues("fire").len(), 2);
        assert!(sheet.cues("Nothing").is_empty());
        let profile = signal_performance::worship_guitar("captures");
        let crunch = play(&profile, &sheet.cues("Fire")[0].patch);
        assert_eq!(
            crunch,
            Some(PerformAction::PlayPatch {
                stack: StackId("crunch".into()),
                patch: PatchId("crunch".into())
            })
        );
        assert!(play(&profile, "Clean Verb").is_some());
        assert!(play(&profile, "Swells").is_some());
        assert_eq!(play(&profile, "No Such"), None);
        assert!(CueSheet::parse("nope").is_err());
    }
}
