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

mod auto;
mod overrides;
mod simple;
mod tempo;
pub use auto::{AutoPatches, Change, ChangePoint, Hold, Planned, SectionSpan, Spot, change_point, planned, section_key};
pub use overrides::{BlockOverride, Blocks, OverrideEdit, Scope, SongOverrides, Source};
pub use simple::{RUNAWAY_FEEDBACK, SLAP_MS, Simplified, check, simplify};
pub use tempo::{SyncedTimeOf, note_label, note_ms, synced_times};

/// How many switches step and pick stacks (the main row).
pub const SWITCHES: usize = 5;
/// A switch held this long is a hold (the pedalboard convention).
pub const HOLD_MS: u64 = 500;
/// The switch that steps through the sections: tap on, hold back.
pub const STEP_SWITCH: usize = 4;

/// What a set plays from the foot: the controller's port, and each song's
/// sections with the patch each plays, in order. Songs by title, patches
/// by id or name (any case).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CueSheet {
    /// Part of the foot controller's MIDI port name.
    #[serde(default = "airstep")]
    pub pedal: String,
    #[serde(default)]
    pub songs: BTreeMap<String, Vec<Cue>>,
    /// Each song's own changes to the profile's sounds, by title
    /// ([`SongOverrides`]): kept with the song, never in the profile.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, SongOverrides>,
}

impl Default for CueSheet {
    fn default() -> Self {
        CueSheet {
            pedal: airstep(),
            songs: BTreeMap::new(),
            overrides: BTreeMap::new(),
        }
    }
}

fn airstep() -> String {
    "AIRSTEP".to_owned()
}

/// A section and the patch it plays. A section's name is the song
/// document's; its second, third… of that name is `"<name> (2)"`
/// ([`section_key`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cue {
    pub section: String,
    pub patch: String,
    /// Inside the section, every `every` bars the next of `patch` and
    /// `with` plays, round and round from `patch` (She's American's verses:
    /// two bars Ambient, two Funk).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alternate: Option<Alternate>,
}

/// Patches taking turns inside a section, every so many bars.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Alternate {
    /// Bars each plays (at least 1).
    pub every: u32,
    /// The patches after the cue's own, in turn.
    pub with: Vec<String>,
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
            .or_else(|| {
                self.songs
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(title))
                    .map(|(_, cues)| cues)
            })
            .map_or(&[], Vec::as_slice)
    }
}

/// A change to one song's sections, as the setlist sidebar's menus (and
/// anything else that edits the sheet) make it. Sections by their place in
/// the song.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CueEdit {
    /// Section `section` plays `patch` (empty: keeps what plays).
    SetPatch { section: usize, patch: String },
    /// Section `section` called `name`.
    Rename { section: usize, name: String },
    /// A section `section` playing `patch`, put at `at` (the song's length:
    /// at its end).
    Add { at: usize, section: String, patch: String },
    /// Section `section` gone.
    Delete { section: usize },
    /// Section `from` moved to `to`.
    Move { from: usize, to: usize },
    /// Inside section `section`, patches taking turns every so many bars
    /// (none: its one patch throughout).
    Alternate { section: usize, alternate: Option<Alternate> },
}

impl CueEdit {
    /// Where the section at `cue` is once this is applied: a section put in,
    /// taken out or moved before it shifts it. The one taken out itself gives
    /// its place to the next.
    #[must_use]
    pub fn leaves(&self, cue: usize) -> usize {
        match *self {
            CueEdit::Add { at, .. } if at <= cue => cue + 1,
            CueEdit::Delete { section } if section < cue => cue - 1,
            CueEdit::Move { from, to } if from == cue => to,
            CueEdit::Move { from, to } => {
                let without = if from < cue { cue - 1 } else { cue };
                if to <= without { without + 1 } else { without }
            }
            _ => cue,
        }
    }
}

/// Where the section at `cue` of `before` is in `after`, a song's sections
/// written anew: the one of its name (of several, the same one of them),
/// else the same place.
#[must_use]
pub fn same_section(before: &[Cue], cue: usize, after: &[Cue]) -> usize {
    let last = after.len().saturating_sub(1);
    let Some(was) = before.get(cue) else { return cue.min(last) };
    let named = |each: &&Cue| each.section.eq_ignore_ascii_case(&was.section);
    // As many as there were, and this one is still here or was renamed.
    let count = |cues: &[Cue]| cues.iter().filter(named).count();
    if before.len() == after.len() && (after.get(cue).as_ref().is_some_and(named) || count(after) < count(before)) {
        return cue;
    }
    let nth = before[..cue].iter().filter(named).count();
    let mut same = after.iter().enumerate().filter(|(_, each)| named(each)).map(|(at, _)| at);
    same.clone().nth(nth).or_else(|| same.next_back()).unwrap_or(cue.min(last))
}

/// Why a cue edit is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CueError {
    /// The song has no section at this place (its count beside it).
    NoSection { song: String, section: usize, count: usize },
    /// A section needs a name.
    NoName,
    /// Patches take turns every bar at least, and there must be another.
    BadAlternate,
}

impl std::fmt::Display for CueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CueError::NoSection { song, section, count } => write!(f, "{song} has no section {} (it has {count})", section + 1),
            CueError::NoName => f.write_str("a section needs a name"),
            CueError::BadAlternate => f.write_str("an alternation needs every ≥ 1 bar and at least one other patch"),
        }
    }
}

impl std::error::Error for CueError {}

/// Song `title`'s entry in `sheet` (any case), else a new one under `title`.
fn cues_mut<'a>(sheet: &'a mut CueSheet, title: &str) -> &'a mut Vec<Cue> {
    let key = sheet
        .songs
        .keys()
        .find(|name| name.as_str() == title)
        .or_else(|| sheet.songs.keys().find(|name| name.eq_ignore_ascii_case(title)))
        .cloned()
        .unwrap_or_else(|| title.to_owned());
    sheet.songs.entry(key).or_default()
}

/// `edit` done to song `song`'s sections in `sheet`. A refused edit
/// changes nothing.
///
/// # Errors
///
/// [`CueError::NoSection`]: the section (or the place to add at) isn't
/// there; [`CueError::NoName`]: a name is empty.
pub fn apply(sheet: &mut CueSheet, song: &str, edit: &CueEdit) -> Result<(), CueError> {
    let named = |name: &str| {
        let name = name.trim();
        if name.is_empty() {
            Err(CueError::NoName)
        } else {
            Ok(name.to_owned())
        }
    };
    let count = sheet.cues(song).len();
    let missing = |section: usize| CueError::NoSection {
        song: song.to_owned(),
        section,
        count,
    };
    let within = |section: usize| if section < count { Ok(section) } else { Err(missing(section)) };
    match edit {
        CueEdit::SetPatch { section, patch } => {
            let at = within(*section)?;
            cues_mut(sheet, song)[at].patch = patch.trim().to_owned();
        }
        CueEdit::Rename { section, name } => {
            let at = within(*section)?;
            let name = named(name)?;
            cues_mut(sheet, song)[at].section = name;
        }
        CueEdit::Add { at, section, patch } => {
            if *at > count {
                return Err(missing(*at));
            }
            let name = named(section)?;
            cues_mut(sheet, song).insert(
                *at,
                Cue {
                    section: name,
                    patch: patch.trim().to_owned(),
                    alternate: None,
                },
            );
        }
        CueEdit::Delete { section } => {
            let at = within(*section)?;
            cues_mut(sheet, song).remove(at);
        }
        CueEdit::Alternate { section, alternate } => {
            let at = within(*section)?;
            let alternate = match alternate {
                Some(rule) => {
                    let with: Vec<String> = rule
                        .with
                        .iter()
                        .map(|each| each.trim().to_owned())
                        .filter(|each| !each.is_empty())
                        .collect();
                    if rule.every == 0 || with.is_empty() {
                        return Err(CueError::BadAlternate);
                    }
                    Some(Alternate { every: rule.every, with })
                }
                None => None,
            };
            cues_mut(sheet, song)[at].alternate = alternate;
        }
        CueEdit::Move { from, to } => {
            let (from, to) = (within(*from)?, within(*to)?);
            let cues = cues_mut(sheet, song);
            let cue = cues.remove(from);
            cues.insert(to, cue);
        }
    }
    Ok(())
}

/// The next section a song's form suggests (Intro → Verse 1 → Chorus 1
/// …): old Studio's `perform-ui` `colors::suggest_section`, as it was.
#[must_use]
pub fn suggest_section(names: &[String]) -> String {
    if names.is_empty() {
        return "Intro".into();
    }
    let count = |base: &str| names.iter().filter(|n| n.to_lowercase().starts_with(&base.to_lowercase())).count();
    let (verses, choruses) = (count("Verse"), count("Chorus"));
    if verses <= choruses {
        format!("Verse {}", verses + 1)
    } else {
        format!("Chorus {}", choruses + 1)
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
    let Some(section) = section else {
        return Some(Place { song, cue: 0 });
    };
    let section = section.trim();
    cues.iter()
        .position(|cue| cue.section.trim().eq_ignore_ascii_case(section))
        .map(|cue| Place { song, cue })
}

/// Program mode's edit: the show in section `section` of a song whose
/// cues are `cues`, patch `patch` pressed. The section's cue plays it when
/// the song has the section (its name any case); else the section is
/// added, playing it, after cue `after` (the one the show was in; none:
/// first). Done with [`apply`], as every edit is.
#[must_use]
pub fn programmed(cues: &[Cue], section: &str, patch: &str, after: Option<usize>) -> CueEdit {
    let section = section.trim();
    match cues.iter().position(|cue| cue.section.trim().eq_ignore_ascii_case(section)) {
        Some(at) => CueEdit::SetPatch {
            section: at,
            patch: patch.to_owned(),
        },
        None => CueEdit::Add {
            at: after.map_or(0, |after| (after + 1).min(cues.len())),
            section: section.to_owned(),
            patch: patch.to_owned(),
        },
    }
}

/// The patch named `patch` (its id or its name, any case, or `stack/patch`
/// by their ids) in `profile`: what playing it is.
#[must_use]
pub fn play(profile: &Profile, patch: &str) -> Option<PerformAction> {
    let wanted = patch.trim();
    // As the rig knows it: the one of several stacks' patches of an id.
    if let Some((stack, id)) = wanted.split_once('/')
        && let Some(stack) = profile.stacks.iter().find(|each| each.id.0 == stack)
        && let Some(patch) = stack.patches.iter().find(|each| each.id.0 == id)
    {
        return Some(PerformAction::PlayPatch {
            stack: stack.id.clone(),
            patch: patch.id.clone(),
        });
    }
    let found = |is: &dyn Fn(&signal_performance::Patch) -> bool| {
        profile.stacks.iter().find_map(|stack| {
            stack.patches.iter().find(|each| is(each)).map(|each| PerformAction::PlayPatch {
                stack: StackId(stack.id.0.clone()),
                patch: PatchId(each.id.0.clone()),
            })
        })
    };
    found(&|each| each.id.0.eq_ignore_ascii_case(wanted) || each.name.eq_ignore_ascii_case(wanted)).or_else(|| {
        // Renamed since the cue was written: its id is still what it was
        // first called.
        let first = signal_performance::slug(wanted);
        found(&|each| each.id.0 == first)
    })
}

/// What a cue picked for the patch `picked` says: the patch's name, as the
/// sheet shows it, or [`called`] where the name would play another.
#[must_use]
pub fn picked(profile: &Profile, picked: &signal_performance::Playing) -> String {
    let name = profile
        .stacks
        .iter()
        .find(|stack| stack.id == picked.stack)
        .and_then(|stack| stack.patches.iter().find(|patch| patch.id == picked.patch))
        .map(|patch| patch.name.clone());
    match name {
        Some(name) if is_played(profile, &name, picked) => name,
        _ => called(profile, picked),
    }
}

/// Whether a cue saying `patch` plays `playing`.
#[must_use]
pub fn is_played(profile: &Profile, patch: &str, playing: &signal_performance::Playing) -> bool {
    matches!(play(profile, patch), Some(PerformAction::PlayPatch { stack, patch }) if stack == playing.stack && patch == playing.patch)
}

/// What a cue calls the patch `playing`, so that [`play`] finds it: its id,
/// or `stack/patch` where another stack's patch would be found by that.
#[must_use]
pub fn called(profile: &Profile, playing: &signal_performance::Playing) -> String {
    let plain = playing.patch.0.clone();
    match play(profile, &plain) {
        Some(PerformAction::PlayPatch { stack, patch }) if stack == playing.stack && patch == playing.patch => plain,
        _ => signal_performance::patch_id(&playing.stack.0, &playing.patch.0),
    }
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
    Switch {
        switch: usize,
        down: Option<bool>,
    },
    Direct(usize),
    /// The pedal is gone: what was down won't come up.
    Lost,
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
            Edge::Lost => {
                *self = Gestures::default();
                return None;
            }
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

    fn sheet() -> CueSheet {
        CueSheet::parse(r#"{"songs":{"Washed":[{"section":"Verse","patch":"Clean"},{"section":"Chorus","patch":"Drive"}]}}"#)
            .expect("a sheet")
    }

    fn names(sheet: &CueSheet, title: &str) -> Vec<String> {
        sheet
            .cues(title)
            .iter()
            .map(|cue| format!("{}={}", cue.section, cue.patch))
            .collect()
    }

    fn edited(edit: CueEdit) -> Vec<String> {
        let mut s = sheet();
        apply(&mut s, "washed", &edit).expect("the edit");
        assert_eq!(s.songs.len(), 1, "edited under the song's own entry, any case");
        names(&s, "Washed")
    }

    fn refused(edit: CueEdit) -> CueError {
        let mut s = sheet();
        let why = apply(&mut s, "Washed", &edit).expect_err("refused");
        assert_eq!(s, sheet(), "a refused edit changes nothing");
        why
    }

    #[test]
    fn set_patch_gives_a_section_its_patch() {
        assert_eq!(
            edited(CueEdit::SetPatch {
                section: 1,
                patch: "Lead".into()
            }),
            ["Verse=Clean", "Chorus=Lead"]
        );
    }

    /// Two stacks with a patch of one id: each is called so that it's the
    /// one played.
    #[test]
    fn a_patch_is_called_what_plays_it() {
        let mut profile = signal_performance::worship_guitar("/c");
        let mut copy = profile.stacks[0].clone();
        copy.id = StackId("copy".into());
        profile.stacks.push(copy);
        let of = |stack: usize| signal_performance::Playing {
            stack: profile.stacks[stack].id.clone(),
            patch: profile.stacks[stack].patches[0].id.clone(),
        };
        let (first, second) = (of(0), of(profile.stacks.len() - 1));
        assert_eq!(called(&profile, &first), first.patch.0, "as cues always had it");
        for playing in [first, second] {
            assert_eq!(
                play(&profile, &called(&profile, &playing)),
                Some(PerformAction::PlayPatch {
                    stack: playing.stack,
                    patch: playing.patch
                })
            );
        }
    }

    #[test]
    fn rename_names_a_section() {
        assert_eq!(
            edited(CueEdit::Rename {
                section: 0,
                name: " Verse 1 ".into()
            }),
            ["Verse 1=Clean", "Chorus=Drive"]
        );
    }

    #[test]
    fn add_puts_a_section_at_its_place() {
        assert_eq!(
            edited(CueEdit::Add {
                at: 2,
                section: "Bridge".into(),
                patch: String::new()
            }),
            ["Verse=Clean", "Chorus=Drive", "Bridge="]
        );
        assert_eq!(
            edited(CueEdit::Add {
                at: 0,
                section: "Intro".into(),
                patch: "Swell".into()
            }),
            ["Intro=Swell", "Verse=Clean", "Chorus=Drive"]
        );
        let mut s = sheet();
        apply(
            &mut s,
            "New Song",
            &CueEdit::Add {
                at: 0,
                section: "Intro".into(),
                patch: String::new(),
            },
        )
        .expect("a song with none gets its first");
        assert_eq!(names(&s, "New Song"), ["Intro="]);
    }

    #[test]
    fn delete_removes_a_section() {
        assert_eq!(edited(CueEdit::Delete { section: 0 }), ["Chorus=Drive"]);
    }

    #[test]
    fn move_takes_a_section_to_another_place() {
        assert_eq!(edited(CueEdit::Move { from: 1, to: 0 }), ["Chorus=Drive", "Verse=Clean"]);
    }

    /// The section on stays the one on, wherever an edit leaves it.
    #[test]
    fn the_section_on_is_followed_through_every_edit() {
        let song = "Song";
        let cues: Vec<Cue> = ["Intro", "Verse", "Chorus", "Bridge"]
            .into_iter()
            .map(|section| Cue {
                section: section.into(),
                patch: String::new(),
                alternate: None,
            })
            .collect();
        let mut edits = vec![CueEdit::SetPatch {
            section: 1,
            patch: "x".into(),
        }];
        edits.extend((0..=4).map(|at| CueEdit::Add {
            at,
            section: "New".into(),
            patch: String::new(),
        }));
        edits.extend((0..4).map(|section| CueEdit::Delete { section }));
        edits.extend((0..4).flat_map(|from| (0..4).map(move |to| CueEdit::Move { from, to })));
        for edit in edits {
            let mut sheet = CueSheet::default();
            sheet.songs.insert(song.into(), cues.clone());
            apply(&mut sheet, song, &edit).expect("applied");
            let after = sheet.cues(song);
            for (at, cue) in cues.iter().enumerate() {
                if edit == (CueEdit::Delete { section: at }) {
                    continue;
                }
                assert_eq!(after[edit.leaves(at)].section, cue.section, "{edit:?} from {at}");
                assert_eq!(after[same_section(&cues, at, after)].section, cue.section, "{edit:?} from {at}");
            }
        }
    }

    #[test]
    fn an_edit_of_a_section_not_there_is_refused() {
        let none = |section| CueError::NoSection {
            song: "Washed".into(),
            section,
            count: 2,
        };
        assert_eq!(
            refused(CueEdit::SetPatch {
                section: 2,
                patch: "Lead".into()
            }),
            none(2)
        );
        assert_eq!(
            refused(CueEdit::Rename {
                section: 5,
                name: "Tag".into()
            }),
            none(5)
        );
        assert_eq!(
            refused(CueEdit::Add {
                at: 3,
                section: "Tag".into(),
                patch: String::new()
            }),
            none(3)
        );
        assert_eq!(refused(CueEdit::Delete { section: 2 }), none(2));
        assert_eq!(refused(CueEdit::Move { from: 0, to: 2 }), none(2));
        assert_eq!(refused(CueEdit::Move { from: 4, to: 0 }), none(4));
    }

    #[test]
    fn a_section_with_no_name_is_refused() {
        assert_eq!(
            refused(CueEdit::Rename {
                section: 0,
                name: "  ".into()
            }),
            CueError::NoName
        );
        assert_eq!(
            refused(CueEdit::Add {
                at: 0,
                section: String::new(),
                patch: String::new()
            }),
            CueError::NoName
        );
    }

    #[test]
    fn a_new_section_is_named_the_next_of_the_usual_run() {
        assert_eq!(suggest_section(&[]), "Intro");
        assert_eq!(suggest_section(&["Intro".into(), "Verse 1".into()]), "Chorus 1");
        assert_eq!(suggest_section(&["Intro".into()]), "Verse 1");
    }

    #[test]
    fn programming_a_patch_changes_the_sections_cue_or_adds_it_after_where_the_show_was() {
        let mut sheet = CueSheet::default();
        let mut program = |section: &str, patch: &str, after: Option<usize>| {
            let edit = programmed(sheet.cues("Fire"), section, patch, after);
            apply(&mut sheet, "Fire", &edit).expect("applies");
            edit
        };
        program("Intro", "Clean", None);
        program("Chorus", "Drive", Some(0));
        program("Verse", "Crunch", Some(0));
        assert_eq!(
            program(" chorus ", "Lead", Some(1)),
            CueEdit::SetPatch {
                section: 2,
                patch: "Lead".into()
            },
            "changed, not added"
        );
        let order: Vec<(&str, &str)> = sheet
            .cues("Fire")
            .iter()
            .map(|cue| (cue.section.as_str(), cue.patch.as_str()))
            .collect();
        assert_eq!(order, [("Intro", "Clean"), ("Verse", "Crunch"), ("Chorus", "Lead")]);
    }

    #[test]
    fn a_followed_section_finds_its_cue_and_an_unknown_one_keeps_the_patch() {
        let cues = [
            Cue {
                section: "Intro".into(),
                patch: "Clean".into(),
                alternate: None,
            },
            Cue {
                section: "Chorus 1".into(),
                patch: "Drive".into(),
                alternate: None,
            },
        ];
        assert_eq!(
            followed_place(&cues, 3, None),
            Some(Place { song: 3, cue: 0 }),
            "a song come: its first"
        );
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
        assert_eq!(
            on(Place { song: 1, cue: 0 }),
            Place { song: 2, cue: 0 },
            "a song with no sections is one"
        );
        assert_eq!(on(Place { song: 2, cue: 1 }), Place { song: 2, cue: 1 }, "the set's end stays");
        assert_eq!(back(Place { song: 2, cue: 0 }), Place { song: 1, cue: 0 });
        assert_eq!(back(Place { song: 1, cue: 0 }), Place { song: 0, cue: 2 }, "back undoes on");
        assert_eq!(back(Place { song: 0, cue: 0 }), Place { song: 0, cue: 0 });
        assert_eq!(
            on(Place { song: 9, cue: 9 }),
            Place { song: 2, cue: 1 },
            "a place past the set is its end"
        );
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
        // The pedal gone with a switch down: no hold, and its next press is one.
        assert_eq!(gestures.feed(down(2), 4_000), None);
        assert_eq!(gestures.feed(Edge::Lost, 4_100), None);
        assert_eq!(gestures.due(5_000), []);
        assert_eq!(gestures.feed(down(2), 6_000), None);
        assert_eq!(gestures.feed(up(2), 6_100), Some(Gesture::Tap(2)));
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
        assert_eq!(
            map.edge(&[0x90, 5, 100]),
            Some(Edge::Switch {
                switch: 4,
                down: Some(true)
            })
        );
        assert_eq!(map.edge(&[0x90, 5, 0]), Some(Edge::Switch { switch: 4, down: None }));
        assert_eq!(
            map.edge(&[0x80, 1, 0]),
            Some(Edge::Switch {
                switch: 0,
                down: Some(false)
            })
        );
        assert_eq!(
            map.edge(&[0xB0, 103, 127]),
            Some(Edge::Switch {
                switch: 2,
                down: Some(true)
            })
        );
        assert_eq!(
            map.edge(&[0xB0, 103, 0]),
            Some(Edge::Switch {
                switch: 2,
                down: Some(false)
            })
        );
        assert_eq!(map.edge(&[0xB0, 107, 127]), Some(Edge::Direct(1)));
        assert_eq!(map.edge(&[0xB0, 107, 0]), None);
        assert_eq!(map.edge(&[0xB0, 7, 127]), None);
        assert_eq!(map.edge(&[0xF8]), None);
    }

    #[test]
    fn a_sheet_reads_and_finds_songs_and_patches() {
        let sheet =
            CueSheet::parse(r#"{"songs": {"Fire": [{"section": "Intro", "patch": "Crunch"}, {"section": "Solo", "patch": "lead"}]}}"#)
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
