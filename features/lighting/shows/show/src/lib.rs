//! The show: cue lists of cues, what a cue holds, what can be done to a
//! show and when it's refused, and the cue player's contract. Values and
//! pure functions, so the cue sheet, the timeline, the engine and every
//! test agree on what a show says.
//!
//! - [`ShowDocument`], [`CueList`], [`Cue`], [`Part`]: the show as a
//!   person edits it. A cue is the old `Cue` (`light-show/src/cue.rs`)
//!   field for field, with an id, and its recipes as parts: a library
//!   effect with its parameters, a bundle, a look, or a recipe carried as
//!   the file has it ([`Json`]). `light_show::cue::{to_contract,
//!   from_contract}` turn one into the other; the round trip of a real
//!   song's cue list is lossless (its test).
//! - [`CueValue`], [`CueTiming`], [`ClassDelays`], [`ClassEase`],
//!   [`CurveName`], [`Ease`], [`AttrClass`], [`TimingOverride`], [`Mib`],
//!   [`Trig`], [`Appearance`], [`Bars`], [`Position`], [`Class`],
//!   [`Macro`], [`MacroStep`]: moved here from `light-show`, `song-map`
//!   and `light-playback`, as they were; the libraries use them from here.
//! - [`ShowAction`] and [`ShowDocument::apply`]: everything show authoring
//!   does, and when it's refused. Recording from the programmer follows
//!   the old store rule ([`store`]), which lives here once.
//! - The cue player as a processor (its ports, commands, state, how it
//!   follows the transport) is the `show-player` contract, beside this one.
//!
//! **The priority stack** (`light-playback`): playbacks of each [`Class`]
//! (show < look < movers < song); within a class the highest dimmer wins
//! (HTP) and everything else the latest (LTP); over the playbacks, the
//! programmer's layers in [`Layer`] order. Values are merged in attribute
//! space before DMX is made; DMX itself is LTP (`foundation/dmx`).
//!
//! **Hand and timeline** (the old player's rule, kept): a cue list plays two
//! ways at once. The transport's way runs on the **timeline**: each cue
//! with a place is taken when the playhead reaches it, a seek lands as if
//! played there, and stopped, it holds. The hand's way (GO, back, go to,
//! pause, resume) runs on **wall time**: its fades and effects go on while
//! the transport stands still. The hand take is a second `Song` playback
//! stacked above the transport's, so the stack above decides: it takes over
//! what it sets (LTP), the dimmer is the higher of the two (HTP), and what it
//! doesn't set is the timeline's. The first GO takes the cue after the one
//! the timeline is on; letting go of the take shows the timeline again.
//!
//! **A place on the timeline** has one state: the show as played from the
//! start to there. A positioned cue lands when the playhead reaches it (its
//! fade arrived: the old player's `seek` landed every fade, playing or
//! jumping, and that is kept); a seek shows that same state; a hit fires at
//! its own place and has decayed by any later one (the old player fired the
//! landed cue's one-shots again at the moment of a seek, which made a hit's
//! timing depend on how the playhead got there: not kept). Stopped, the
//! timeline holds: the old player's clock was set from the song every
//! frame, its fades were landed and its follows undone by the next seek, so
//! nothing on the timeline moved while stopped; what does move then is a
//! hand take, on wall time.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod declared;
mod document;
mod hand;
mod import_step;
pub mod store;
mod time;
mod timing;

use alloc::{
    string::{String, ToString},
    vec::Vec,
};

use fixture::Attribute;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use declared::{Declarations, Declared, DeclaredAction, DeclaredError};
pub use document::{Cue, CueId, CueList, CueListId, EffectPart, Finding, Json, Library, ListRestart, Part, Severity, ShowDocument};
pub use hand::{HandAction, HandError, hand_schema};
pub use import_step::ShowImportStep;
pub use store::StoreMode;
pub use time::{Bars, Position};
pub use timing::{
    Appearance, AttrClass, Class, ClassDelays, ClassEase, CueTiming, CueValue, CurveName, Ease, Macro, MacroStep, Mib, MibMode, MultiStep,
    TimingOverride, Trig,
};

/// A count as a float: cue indices are far below 2^24.
#[expect(clippy::as_conversions, clippy::cast_precision_loss, reason = "cue counts are small")]
pub(crate) const fn float_of(n: usize) -> f32 {
    n as f32
}

/// Where a value comes from, lowest first: what the programmer's layers
/// beat over the playbacks (`light-show/src/programmer.rs`: hand >
/// masters > flashes > faders > triggers > the cue player).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Layer {
    CuePlayer,
    Triggers,
    Faders,
    Flashes,
    Masters,
    Hand,
}

/// Everything anyone can do to a show. A cue is named by its list and id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum ShowAction {
    /// Name the show.
    RenameShow { name: String },
    /// The `.ig-profile` it uses.
    SetProfile { profile: String },
    /// The venue it's patched for.
    SetShowVenue { venue: String },
    /// Add an empty cue list.
    AddList { list: CueListId, name: String },
    /// Take a cue list away, with its cues.
    RemoveList { list: CueListId },
    /// Rename a cue list.
    RenameList { list: CueListId, name: String },
    /// Whether GO after the last cue goes to the first, and where a
    /// re-enabled list restarts.
    SetListPlayback { list: CueListId, wrap: bool, restart: ListRestart },
    /// Replace a list's triggers (positions or sound that fire it), as the
    /// file holds them.
    SetTriggers { list: CueListId, triggers: Vec<Json> },
    /// Put a cue at `index` (the end if past it). With no number it gets
    /// one halfway between its neighbours.
    AddCue { list: CueListId, index: usize, cue: Cue },
    /// Move a cue to `index`, keeping its number.
    MoveCue { list: CueListId, cue: CueId, index: usize },
    /// Take a cue out of its list.
    DeleteCue { list: CueListId, cue: CueId },
    /// Copy a cue to `index` under a new id, numbered for its new place.
    CopyCue {
        list: CueListId,
        cue: CueId,
        index: usize,
        new_id: CueId,
    },
    /// Number every cue by its place: 1, 2, 3.
    RenumberCues { list: CueListId },
    /// Name a cue.
    SetCueName { list: CueListId, cue: CueId, name: String },
    /// Number a cue, or leave it without one.
    SetCueNumber { list: CueListId, cue: CueId, number: Option<f32> },
    /// Write a cue's note.
    SetCueNote { list: CueListId, cue: CueId, note: String },
    /// How a cue is drawn in its list, or as any other.
    SetCueAppearance {
        list: CueListId,
        cue: CueId,
        appearance: Option<Appearance>,
    },
    /// The fade into the cue, in seconds, and its per-class timing.
    SetTiming {
        list: CueListId,
        cue: CueId,
        fade_secs: f32,
        timing: CueTiming,
    },
    /// What takes the cue: GO, a bar, a follow after the previous one, or
    /// a sound band.
    SetTrigger { list: CueListId, cue: CueId, trig: Trig },
    /// Where the cue sits in the song, or nowhere.
    SetPosition { list: CueListId, cue: CueId, at: Option<Position> },
    /// Whether a cue's lights move to their places while they're dark, before it's taken.
    SetMoveInBlack { list: CueListId, cue: CueId, mib: Mib },
    /// The tracking switches: block, assert, cue-only.
    SetTracking {
        list: CueListId,
        cue: CueId,
        block: bool,
        assert: bool,
        cue_only: bool,
    },
    /// Attributes the cue lets go of.
    SetRelease {
        list: CueListId,
        cue: CueId,
        release: Vec<Attribute>,
    },
    /// The commands a cue runs when it's taken, in place of what they were.
    SetCommands {
        list: CueListId,
        cue: CueId,
        commands: Vec<String>,
    },
    /// Replace the cue's direct values.
    SetValues {
        list: CueListId,
        cue: CueId,
        values: Vec<CueValue>,
    },
    /// Store what the programmer holds into a cue (`None`: a new cue at
    /// the end, with `new_id`), carried forward by `mode`.
    Record {
        list: CueListId,
        cue: Option<CueId>,
        #[serde(default)]
        new_id: Option<CueId>,
        values: Vec<CueValue>,
        mode: StoreMode,
    },
    /// Add a part (an effect, a bundle, a look) at the end of a cue's.
    AddPart { list: CueListId, cue: CueId, part: Part },
    /// Put another part in place of a cue's part `index` (from 0).
    ReplacePart {
        list: CueListId,
        cue: CueId,
        index: usize,
        part: Part,
    },
    /// Take part `index` (from 0) out of a cue.
    RemovePart { list: CueListId, cue: CueId, index: usize },
    /// Set one of an effect part's parameters (`depth`, `bars`, `duty`).
    SetEffectParam {
        list: CueListId,
        cue: CueId,
        index: usize,
        name: String,
        value: f32,
    },
    /// Replace a list's cues with generated ones (from the song map,
    /// `light-show-authoring`'s `generate`), keeping the list.
    ReplaceCues { list: CueListId, cues: Vec<Cue> },
    /// Carry the profile's playable part (and the venue's palettes) in the
    /// show: what it names, from now on, wherever it's opened. Refused when
    /// an entry has no name.
    SetLibrary { library: Library },
}

/// Why a show action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ShowError {
    #[error("every effect, bundle, look and trick in a library has a name")]
    UnnamedInLibrary,
    #[error("there's no cue list {}", list.0)]
    NoSuchList { list: CueListId },
    #[error("there's already a cue list {}", list.0)]
    ListTaken { list: CueListId },
    #[error("list {} has no cue {}", list.0, cue.0)]
    NoSuchCue { list: CueListId, cue: CueId },
    #[error("there's already a cue {} in the show", cue.0)]
    CueTaken { cue: CueId },
    #[error("cue number {number} is taken in this list")]
    NumberTaken { number: f32 },
    #[error("a cue number is a positive, finite number, not {number}")]
    BadNumber { number: f32 },
    #[error("a fade or delay is zero or more seconds or beats, not {value}")]
    BadTime { value: f32 },
    #[error("{value} isn't a finite number")]
    NotFinite { value: f32 },
    #[error("the cue has no part {index}")]
    NoSuchPart { index: usize },
    #[error("part {index} isn't a library effect")]
    NotAnEffect { index: usize },
    #[error("an effect, bundle or look needs a name")]
    NoName,
    #[error("recording a new cue needs its id")]
    NoNewId,
}

impl ShowDocument {
    fn list_mut(&mut self, list: CueListId) -> Result<&mut CueList, ShowError> {
        self.lists.iter_mut().find(|l| l.id == list).ok_or(ShowError::NoSuchList { list })
    }

    fn cue_mut(&mut self, list: CueListId, cue: CueId) -> Result<&mut Cue, ShowError> {
        self.list_mut(list)?
            .cues
            .iter_mut()
            .find(|c| c.id == cue)
            .ok_or(ShowError::NoSuchCue { list, cue })
    }

    fn id_taken(&self, cue: CueId) -> bool {
        self.lists.iter().flat_map(|l| &l.cues).any(|c| c.id == cue)
    }

    /// A show from what a merged document or a file holds, kept as the
    /// actions would have it: the first of two lists with one id, the first
    /// of two cues with one id anywhere in the show, and only cues whose
    /// times, values, parts and number are ones `add_cue` takes.
    pub fn from_lists(name: String, profile: String, venue: String, lists: impl IntoIterator<Item = CueList>) -> ShowDocument {
        let mut show = ShowDocument {
            name,
            profile,
            venue,
            lists: Vec::new(),
            library: Library::default(),
            palettes: palette::Palettes::default(),
            desk: playback::Desk::default(),
        };
        for mut list in lists {
            if show.list(list.id).is_some() {
                continue;
            }
            let mut kept: Vec<Cue> = Vec::new();
            for cue in core::mem::take(&mut list.cues) {
                if check_cue(&cue).is_ok() && !show.id_taken(cue.id) && kept.iter().all(|c| c.id != cue.id) {
                    kept.push(cue);
                }
            }
            list.cues = kept;
            show.lists.push(list);
        }
        show
    }

    /// The show after `action`, or why it's refused.
    /// The show carrying `library` (the profile's playable part) from now
    /// on, or why it's refused: an entry with no name. The rule of the
    /// `SetLibrary` action `features/lighting/WIRING.md` asks for.
    pub fn set_library(&self, library: &Library) -> Result<ShowDocument, ShowError> {
        let names = library
            .effects
            .keys()
            .chain(library.bundles.keys())
            .chain(library.looks.keys())
            .chain(library.tricks.keys());
        if names.into_iter().any(|name| name.trim().is_empty()) {
            return Err(ShowError::UnnamedInLibrary);
        }
        let mut next = self.clone();
        next.library.clone_from(library);
        Ok(next)
    }

    pub fn apply(&self, action: &ShowAction) -> Result<ShowDocument, ShowError> {
        if let ShowAction::SetLibrary { library } = action {
            return self.set_library(library);
        }
        let mut next = self.clone();
        match action {
            ShowAction::SetLibrary { .. } => unreachable!("taken above"),
            ShowAction::RenameShow { name } => next.name.clone_from(name),
            ShowAction::SetProfile { profile } => next.profile.clone_from(profile),
            ShowAction::SetShowVenue { venue } => next.venue.clone_from(venue),
            ShowAction::SetTriggers { list, triggers } => next.list_mut(*list)?.triggers.clone_from(triggers),
            ShowAction::AddList { list, name } => {
                if self.list(*list).is_some() {
                    return Err(ShowError::ListTaken { list: *list });
                }
                next.lists.push(CueList::new(*list, name.clone()));
            }
            ShowAction::RemoveList { list } => {
                self.list(*list).ok_or(ShowError::NoSuchList { list: *list })?;
                next.lists.retain(|l| l.id != *list);
            }
            ShowAction::RenameList { list, name } => next.list_mut(*list)?.name.clone_from(name),
            ShowAction::SetListPlayback { list, wrap, restart } => {
                let l = next.list_mut(*list)?;
                l.wrap = *wrap;
                l.restart = *restart;
            }
            ShowAction::AddCue { list, index, cue } => {
                check_cue(cue)?;
                if self.id_taken(cue.id) {
                    return Err(ShowError::CueTaken { cue: cue.id });
                }
                let l = next.list_mut(*list)?;
                let index = (*index).min(l.cues.len());
                let mut cue = cue.clone();
                match cue.number {
                    Some(number) => check_number_free(l, number, None)?,
                    None => cue.number = Some(l.number_for_insert(index)),
                }
                l.cues.insert(index, cue);
            }
            ShowAction::MoveCue { list, cue, index } => {
                let l = next.list_mut(*list)?;
                let (at, _) = l.cue(*cue).ok_or(ShowError::NoSuchCue { list: *list, cue: *cue })?;
                let moved = l.cues.remove(at);
                l.cues.insert((*index).min(l.cues.len()), moved);
            }
            ShowAction::DeleteCue { list, cue } => {
                let l = next.list_mut(*list)?;
                let (at, _) = l.cue(*cue).ok_or(ShowError::NoSuchCue { list: *list, cue: *cue })?;
                l.cues.remove(at);
            }
            ShowAction::CopyCue { list, cue, index, new_id } => {
                if self.id_taken(*new_id) {
                    return Err(ShowError::CueTaken { cue: *new_id });
                }
                let l = next.list_mut(*list)?;
                let (_, original) = l.cue(*cue).ok_or(ShowError::NoSuchCue { list: *list, cue: *cue })?;
                let index = (*index).min(l.cues.len());
                let copy = Cue {
                    id: *new_id,
                    number: Some(l.number_for_insert(index)),
                    ..original.clone()
                };
                l.cues.insert(index, copy);
            }
            ShowAction::RenumberCues { list } => {
                for (i, cue) in next.list_mut(*list)?.cues.iter_mut().enumerate() {
                    cue.number = Some(float_of(i) + 1.0);
                }
            }
            ShowAction::SetCueName { list, cue, name } => next.cue_mut(*list, *cue)?.name.clone_from(name),
            ShowAction::SetCueNumber { list, cue, number } => {
                if let Some(number) = number {
                    let l = self.list(*list).ok_or(ShowError::NoSuchList { list: *list })?;
                    check_number_free(l, *number, Some(*cue))?;
                }
                next.cue_mut(*list, *cue)?.number = *number;
            }
            ShowAction::SetCueNote { list, cue, note } => next.cue_mut(*list, *cue)?.note.clone_from(note),
            ShowAction::SetCueAppearance { list, cue, appearance } => next.cue_mut(*list, *cue)?.appearance.clone_from(appearance),
            ShowAction::SetTiming {
                list,
                cue,
                fade_secs,
                timing,
            } => {
                check_time(*fade_secs)?;
                check_timing(timing)?;
                let c = next.cue_mut(*list, *cue)?;
                c.fade_secs = *fade_secs;
                c.timing = *timing;
            }
            ShowAction::SetTrigger { list, cue, trig } => {
                match trig {
                    Trig::Follow { beats } => check_time(*beats)?,
                    Trig::At(bars) => check_bars(*bars)?,
                    Trig::Sound { band } if band.trim().is_empty() => return Err(ShowError::NoName),
                    Trig::Go | Trig::Sound { .. } => {}
                }
                next.cue_mut(*list, *cue)?.trig = trig.clone();
            }
            ShowAction::SetPosition { list, cue, at } => {
                if let Some(Position::Absolute(bars)) = at {
                    check_bars(*bars)?;
                }
                let c = next.cue_mut(*list, *cue)?;
                c.at.clone_from(at);
                // The cache follows an absolute position and is dropped
                // for a relative one, until a song map resolves it.
                c.resolved = match at {
                    Some(Position::Absolute(bars)) => Some(*bars),
                    _ => None,
                };
            }
            ShowAction::SetMoveInBlack { list, cue, mib } => {
                check_time(mib.fade_beats)?;
                check_time(mib.delay_beats)?;
                next.cue_mut(*list, *cue)?.mib = *mib;
            }
            ShowAction::SetTracking {
                list,
                cue,
                block,
                assert,
                cue_only,
            } => {
                let c = next.cue_mut(*list, *cue)?;
                c.block = *block;
                c.assert = *assert;
                c.cue_only = *cue_only;
            }
            ShowAction::SetRelease { list, cue, release } => next.cue_mut(*list, *cue)?.release.clone_from(release),
            ShowAction::SetCommands { list, cue, commands } => next.cue_mut(*list, *cue)?.commands.clone_from(commands),
            ShowAction::SetValues { list, cue, values } => {
                check_values(values)?;
                next.cue_mut(*list, *cue)?.values.clone_from(values);
            }
            ShowAction::Record {
                list,
                cue,
                new_id,
                values,
                mode,
            } => {
                check_values(values)?;
                next = self.record(*list, *cue, *new_id, values, *mode)?;
            }
            ShowAction::AddPart { list, cue, part } => {
                check_part(part)?;
                next.cue_mut(*list, *cue)?.parts.push(part.clone());
            }
            ShowAction::ReplacePart { list, cue, index, part } => {
                check_part(part)?;
                let slot = next
                    .cue_mut(*list, *cue)?
                    .parts
                    .get_mut(*index)
                    .ok_or(ShowError::NoSuchPart { index: *index })?;
                *slot = part.clone();
            }
            ShowAction::RemovePart { list, cue, index } => {
                let parts = &mut next.cue_mut(*list, *cue)?.parts;
                if *index >= parts.len() {
                    return Err(ShowError::NoSuchPart { index: *index });
                }
                parts.remove(*index);
            }
            ShowAction::SetEffectParam {
                list,
                cue,
                index,
                name,
                value,
            } => {
                if !value.is_finite() {
                    return Err(ShowError::NotFinite { value: *value });
                }
                if name.trim().is_empty() {
                    return Err(ShowError::NoName);
                }
                match next.cue_mut(*list, *cue)?.parts.get_mut(*index) {
                    None => return Err(ShowError::NoSuchPart { index: *index }),
                    Some(Part::Effect(effect)) => {
                        effect.params.insert(name.clone(), *value);
                    }
                    Some(Part::Bundle { .. } | Part::Look { .. } | Part::Recipe { .. }) => {
                        return Err(ShowError::NotAnEffect { index: *index });
                    }
                }
            }
            ShowAction::ReplaceCues { list, cues } => {
                for (i, cue) in cues.iter().enumerate() {
                    check_cue(cue)?;
                    let elsewhere = self
                        .lists
                        .iter()
                        .filter(|l| l.id != *list)
                        .flat_map(|l| &l.cues)
                        .any(|c| c.id == cue.id);
                    if elsewhere || cues.iter().take(i).any(|c| c.id == cue.id) {
                        return Err(ShowError::CueTaken { cue: cue.id });
                    }
                }
                next.list_mut(*list)?.cues.clone_from(cues);
            }
        }
        Ok(next)
    }

    /// `Record`: the old store rule (`CueList::store`), through [`store`].
    fn record(
        &self,
        list: CueListId,
        cue: Option<CueId>,
        new_id: Option<CueId>,
        values: &[CueValue],
        mode: StoreMode,
    ) -> Result<ShowDocument, ShowError> {
        let mut next = self.clone();
        let l = next.list_mut(list)?;
        let Some(cue) = cue else {
            let id = new_id.ok_or(ShowError::NoNewId)?;
            if self.id_taken(id) {
                return Err(ShowError::CueTaken { cue: id });
            }
            let number = l.number_for_insert(l.cues.len());
            l.cues.push(Cue {
                number: Some(number),
                values: values.to_vec(),
                ..Cue::new(id, String::new())
            });
            return Ok(next);
        };
        let (index, existing) = l.cue(cue).ok_or(ShowError::NoSuchCue { list, cue })?;
        let old = existing.values.clone();
        if let Some(slot) = l.cues.get_mut(index) {
            slot.values = values.to_vec();
        }
        let direct: Vec<store::Direct<'_>> = l
            .cues
            .iter()
            .map(|c| store::Direct {
                block: c.block,
                cue_only: c.cue_only,
                values: &c.values,
            })
            .collect();
        let restated = store::restatements(&direct, index, &old, mode);
        for (j, value) in restated {
            if let Some(later) = l.cues.get_mut(j) {
                later.values.push(value);
            }
        }
        Ok(next)
    }
}

fn check_number_free(list: &CueList, number: f32, except: Option<CueId>) -> Result<(), ShowError> {
    if !number.is_finite() || number <= 0.0 {
        return Err(ShowError::BadNumber { number });
    }
    let taken = list
        .cues
        .iter()
        .enumerate()
        .any(|(i, c)| Some(c.id) != except && (list.number_of(i) - number).abs() < 1e-4);
    if taken { Err(ShowError::NumberTaken { number }) } else { Ok(()) }
}

fn check_time(value: f32) -> Result<(), ShowError> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(ShowError::BadTime { value })
    }
}

fn check_bars(bars: Bars) -> Result<(), ShowError> {
    if bars.beat.is_finite() && bars.beat >= 1.0 && bars.bar >= 1 {
        Ok(())
    } else {
        // An f64 beat reported as an f32 is only for the message.
        #[expect(clippy::as_conversions, clippy::cast_possible_truncation, reason = "the message only")]
        Err(ShowError::BadTime { value: bars.beat as f32 })
    }
}

fn check_timing(timing: &CueTiming) -> Result<(), ShowError> {
    let delays = [
        timing.delay.intensity,
        timing.delay.colour,
        timing.delay.position,
        timing.delay.beam,
    ];
    let fades = [timing.dimmer_in, timing.dimmer_out, timing.color, timing.position, timing.beam];
    delays.into_iter().chain(fades.into_iter().flatten()).try_for_each(check_time)
}

fn check_values(values: &[CueValue]) -> Result<(), ShowError> {
    match values.iter().find(|v| !v.value.is_finite()) {
        Some(v) => Err(ShowError::NotFinite { value: v.value }),
        None => Ok(()),
    }
}

fn check_part(part: &Part) -> Result<(), ShowError> {
    let name = match part {
        Part::Effect(effect) => {
            if let Some(value) = effect.params.values().chain(effect.bars.iter()).find(|v| !v.is_finite()) {
                return Err(ShowError::NotFinite { value: *value });
            }
            &effect.effect
        }
        Part::Bundle { bundle, .. } => bundle,
        Part::Look { look } => look,
        Part::Recipe { recipe } => &recipe.0,
    };
    if name.trim().is_empty() { Err(ShowError::NoName) } else { Ok(()) }
}

fn check_cue(cue: &Cue) -> Result<(), ShowError> {
    check_time(cue.fade_secs)?;
    check_timing(&cue.timing)?;
    check_values(&cue.values)?;
    cue.parts.iter().try_for_each(check_part)?;
    if let Some(number) = cue.number
        && (!number.is_finite() || number <= 0.0)
    {
        return Err(ShowError::BadNumber { number });
    }
    Ok(())
}

/// The JSON Schema of [`ShowAction`], for the command line's and MCP's lists.
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ShowAction)
}

/// An effect part naming `effect` on `target`, for tests and screens.
pub fn effect_part(effect: &str) -> Part {
    Part::Effect(EffectPart::named(effect.to_string()))
}

#[cfg(test)]
mod tests;
