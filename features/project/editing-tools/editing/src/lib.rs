//! Editing a recorded performance: a group of tracks cut as one, the
//! events found in them, the zones and settings an edit follows, and every
//! editing action with its rule. Nothing here is a drum's: the same tools
//! edit a kit, a bass DI and its amp, a vocal stack or a guitar double.
//!
//! - [`EditGroup`]: **which tracks move as one, phase-locked** — each with
//!   the classes it is a source for, whether it is a key track (a trigger,
//!   a DI: heard for detection), whether it is a timing reference, its
//!   weight, and the two lanes an edit works between (the source it is cut
//!   from, the edit lane it is cut onto). With it, everything an edit of
//!   that material keeps: its [`Preset`], [`Settings`], [`DetectSettings`],
//!   [`Event`]s, [`Zone`]s, written-note map and region plan.
//! - [`Event`]: one musical event across the group's tracks, one id,
//!   with a **class label** that is data (`events`).
//! - [`EditingAction`] and [`Editing::apply`]: what changes the document,
//!   and when each is refused.
//! - [`EditRequest`] (`request`): the edits computed from the document and
//!   the audio — quantize, apply a plan, place, stretch, delete, revert,
//!   level, detect, generate notes — and what each comes to: an
//!   [`EditOutcome`], a list of **ordinary** item, comping and editing
//!   actions, so undo, sync and the session file need nothing special.
//! - [`EditQuery`] (`request`): the reads.
//! - [`render`]: the pure rule that turns a placement's [`placement::Piece`]s
//!   into item actions on one track's edit lane.
//! - [`placement`] and [`plan`]: the old `daw.edit` wire (0.3.2), whose JSON
//!   still reads.
//!
//! Old Studio (`6985ad98f`) had this as drum editing: `daw-edit`
//! (`drums.rs` `LaneRole`, `placement.rs`, `plan.rs`, `scope.rs`), the
//! engine's `engine-edit` and the `editing` crate. The drum knowledge
//! (piece names, roles, notes, bands, leveling amounts) is the drums
//! preset's data now.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod events;
pub mod judge;
pub mod no_hit;
pub mod passes;
pub mod placement;
pub mod plan;
pub mod playing;
pub mod preset;
pub mod render;
pub mod request;
pub mod scope;
pub mod service;
pub mod settings;
pub mod standing;
pub mod strength;

#[cfg(test)]
mod tests;

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    sync::Arc,
    vec::Vec,
};

use comping::LaneId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

pub use events::{ClassLabel, Event, EventId, EventMark, Flag, Heard, Origin, Ride, RideKind, TakeKey};
pub use judge::{Accepted, Judged, Moved, Previewed, Spot, SpotKind, Timing};
pub use no_hit::{NoHit, NoHits};
pub use placement::{Cut, Fill, Filled, Piece, Stretched, Take, TakeSwitch};
pub use playing::Playing;
pub use preset::{ClassSpec, Preset};
pub use request::{
    ChangeList, EditOutcome, EditQuery, EditRequest, GeneratedNote, LevelChange, ListedEvent, Report, RequestError, Written,
};
pub use scope::{Scope, ScopeError, Span};
pub use service::{EditAnswer, Editor, Section, Song};
pub use settings::{DetectPatch, DetectSettings, Fills, Method, Patch, PlanStep, STRAIGHT, Settings, Target, Trust, Where};
pub use standing::{MovedClip, MovedClips, MovedRun};
pub use strength::StrengthChange;

/// The `daw.edit` wire's version: a provider declares it, a host asks for
/// `^0.3` (`daw-edit/src/lib.rs` at `6985ad98f`).
pub const WIRE_VERSION: &str = "0.3.2";

/// Where the events of one recorded performance (every track of a group,
/// phase locked) should play, over `span` of the recording: the old
/// `daw.edit` `PLACE` request, its JSON unchanged.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceRequest {
    /// Each event: where it was recorded and how far it moves.
    pub hits: Vec<placement::Hit>,
    /// The stretch of the recording to lay out, seconds.
    pub span: (f64, f64),
    #[serde(default)]
    pub cut: placement::Cut,
    /// How far the first and last piece may reach outside `span`.
    #[serde(default)]
    pub bounds: (Option<f64>, Option<f64>),
    /// The takes the recording over `span` is made of, in order.
    #[serde(default)]
    pub takes: Vec<placement::Take>,
    #[serde(default)]
    pub fill: placement::Fill,
}

/// The pieces of the recording to lay on the timeline, in the order they play.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlaceAnswer {
    pub pieces: Vec<placement::Piece>,
    #[serde(default)]
    pub fills: Vec<placement::Filled>,
}

/// Where a group's played events should go: the old `daw.edit` `PLAN`
/// request, its JSON unchanged (a `piece` reads as a `class`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PlanRequest {
    pub hits: Vec<plan::PlayedEvent>,
    #[serde(default)]
    pub notes: Vec<plan::Note>,
    pub bars: Vec<plan::BarLine>,
    /// When each beat of `bars` is, and the one after the last, where the
    /// tempo changes inside a bar; none: evenly from its bar's start.
    #[serde(default)]
    pub beats: Vec<f64>,
    #[serde(default)]
    pub sections: Vec<plan::Section>,
    #[serde(default)]
    pub zones: Vec<plan::Zone>,
    #[serde(default)]
    pub settings: plan::Settings,
}

// ── edit groups ─────────────────────────────────────────────────────────

/// An edit group. Chosen by whoever makes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EditGroupId(pub u64);

/// The two lanes of one track an edit works between: the comp it is cut
/// from (old `COMP`) and the lane the cut lands on (old `EDIT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct EditLanes {
    pub source: LaneId,
    pub edit: LaneId,
}

/// One track of an edit group.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GroupTrack {
    pub track: TrackId,
    /// The classes this track is a source for (a close mic: its drum's; a
    /// DI: `Note`). None: it is cut with the group and detects nothing.
    #[serde(default)]
    pub classes: Vec<ClassLabel>,
    /// A key track: a clean signal heard for detection (a trigger, a DI).
    #[serde(default)]
    pub key: bool,
    /// Whether its timing decides where a group event is: a reference.
    #[serde(default)]
    pub reference: bool,
    /// How much it counts when its events are weighed together, 0..=1.
    #[serde(default = "one")]
    pub weight: f64,
    /// Its lanes around an edit, once set up.
    #[serde(default)]
    pub lanes: Option<EditLanes>,
    /// What it is in the kit, as the template has it (old track kinds).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<KitKind>,
}

/// What a track of a kit is (old `SESSION_MARK_KINDS`'s kinds).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KitKind {
    /// A drum's folder: its mics, sum, trigger, sub and sample under it.
    Piece,
    /// A drum's mics summed.
    Sum,
    Mic,
    Trigger,
    Sub,
    Sample,
    Reverb,
}

/// The kind the template's naming gives a kit track: a folder is a piece;
/// otherwise by a word of its name (`Kick Sum`, `Snare Trig`, `Kick Sub`,
/// `Tom 1 Sample`/`Smp`, `Room Verb`/`Reverb`); any other track is a mic
/// (`Kick In`, `Snare Top`).
#[must_use]
pub fn kit_kind_of(name: &str, is_folder: bool) -> KitKind {
    if is_folder {
        return KitKind::Piece;
    }
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let has = |names: &[&str]| words.iter().any(|w| names.contains(w));
    if has(&["sum"]) {
        KitKind::Sum
    } else if has(&["trig", "trigger"]) {
        KitKind::Trigger
    } else if has(&["sub"]) {
        KitKind::Sub
    } else if has(&["sample", "smp"]) {
        KitKind::Sample
    } else if has(&["verb", "reverb"]) {
        KitKind::Reverb
    } else {
        KitKind::Mic
    }
}

fn one() -> f64 {
    1.0
}

impl GroupTrack {
    /// A track of the group, source of `classes`, weighed fully, not yet set up.
    pub fn new(track: TrackId, classes: impl IntoIterator<Item = ClassLabel>) -> GroupTrack {
        GroupTrack {
            track,
            classes: classes.into_iter().collect(),
            key: false,
            reference: false,
            weight: 1.0,
            lanes: None,
            kind: None,
        }
    }
}

/// A zone. Chosen by whoever adds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ZoneId(pub u64);

/// What a zone does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum ZoneKind {
    /// The player leaves the groove: left as played by a quantize unless
    /// asked, or put on a grid of its own.
    Fill,
    /// Never quantized, whatever is asked of the fills (old `Exception`).
    #[serde(alias = "Exception")]
    Protect,
    /// A part with a grid of its own (old Grid region): its events go to it.
    Grid,
}

/// Who put a zone there, or what was decided about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub enum ZoneOrigin {
    /// Found, not yet looked at: finding again replaces it.
    #[default]
    Auto,
    Manual,
    Approved,
    /// Found and turned down: kept so finding again doesn't bring it back;
    /// holds nothing.
    Rejected,
}

/// A stretch an edit treats apart, project seconds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Zone {
    pub id: ZoneId,
    pub start: f64,
    pub end: f64,
    pub kind: ZoneKind,
    #[serde(default)]
    pub origin: ZoneOrigin,
    #[serde(default)]
    pub note: String,
    /// Its own grid (a whole note's division: 12, 16, 24); none: as played.
    #[serde(default)]
    pub grid: Option<u32>,
}

impl Zone {
    /// Whether it holds back what it covers: any zone but a rejected one.
    #[must_use]
    pub fn holds(&self) -> bool {
        self.origin != ZoneOrigin::Rejected
    }

    /// Whether finding again may replace it.
    #[must_use]
    pub fn decided(&self) -> bool {
        self.origin != ZoneOrigin::Auto
    }
}

/// What a [`EditingAction::EditZone`] changes: each given replaces what
/// was there (old `ZONES_EDIT`). A found zone becomes a hand's
/// ([`ZoneOrigin::Manual`]) unless `origin` says otherwise.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default)]
pub struct ZoneChange {
    pub origin: Option<ZoneOrigin>,
    pub kind: Option<ZoneKind>,
    pub start: Option<f64>,
    pub end: Option<f64>,
    pub note: Option<String>,
    /// `Some(None)`: back to as played.
    pub grid: Option<Option<u32>>,
}

/// Where a moment of the song is once its time has changed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moment {
    At(f64),
    /// In a stretch that went; where that was closed up.
    Gone(f64),
}

impl Moment {
    fn at(self) -> f64 {
        let (Moment::At(at) | Moment::Gone(at)) = self;
        at
    }

    fn there(self) -> Option<f64> {
        match self {
            Moment::At(at) => Some(at),
            Moment::Gone(_) => None,
        }
    }
}

/// A stroke the detector found that a hand took out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Refused {
    #[serde(default)]
    pub take: TakeKey,
    pub class: ClassLabel,
    /// Where it was heard, recorded time, project seconds.
    pub at: f64,
}

/// A group of tracks edited as one, and all an edit of it keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EditGroup {
    pub id: EditGroupId,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub tracks: Vec<GroupTrack>,
    /// The track group (`group` contract slot) whose media-edit family
    /// this edit group follows, when it is one.
    #[serde(default)]
    pub linked: Option<u32>,
    #[serde(default = "Preset::plain")]
    pub preset: Preset,
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub detect: DetectSettings,
    /// What a class is detected with instead, over [`detect`](Self::detect):
    /// a quiet tom's sensitivity raised, a leaking snare's lowered.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub class_detect: BTreeMap<ClassLabel, DetectPatch>,
    /// Strokes found and taken out by a hand: not brought back by finding
    /// again. An event added there by hand takes it off the list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub refused: Vec<Refused>,
    /// In time order (as recorded), ids unique.
    #[serde(default)]
    pub events: Vec<Event>,
    /// Source ranges analysed together and their currently unheard hits.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passes: Vec<passes::Pass>,
    /// In time order, ids unique.
    #[serde(default)]
    pub zones: Vec<Zone>,
    /// Classes set by hand to a written note number each (old
    /// `DRUMS_REFERENCE_MAP set`): read before the learned map.
    #[serde(default)]
    pub note_map: BTreeMap<ClassLabel, u8>,
    /// The last region plan given: a requantize without one uses it.
    #[serde(default)]
    pub plan: Vec<PlanStep>,
    /// Places heard and kept as they are, in time order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub accepted: Vec<Accepted>,
}

impl EditGroup {
    /// An empty group with a preset, its settings the preset's.
    pub fn new(id: EditGroupId, name: impl Into<String>, preset: Preset) -> EditGroup {
        EditGroup {
            id,
            name: name.into(),
            tracks: Vec::new(),
            linked: None,
            settings: Settings::default().with(&preset.settings),
            detect: DetectSettings::default().with(&preset.detect),
            class_detect: BTreeMap::new(),
            refused: Vec::new(),
            passes: Vec::new(),
            preset,
            events: Vec::new(),
            zones: Vec::new(),
            note_map: BTreeMap::new(),
            plan: Vec::new(),
            accepted: Vec::new(),
        }
    }

    /// What `class` is detected with: the group's settings, `patch` over
    /// them, the class's own over both.
    #[must_use]
    pub fn detect_for(&self, class: &ClassLabel, patch: &DetectPatch) -> DetectSettings {
        let group = self.detect.with(patch);
        self.class_detect.get(class).map_or(group, |own| group.with(own))
    }

    /// What was refused and accepted, by time, each once: one order, however
    /// a merge brought them together.
    pub fn sort_judged(&mut self) {
        self.refused
            .sort_by(|a, b| a.at.total_cmp(&b.at).then_with(|| a.class.cmp(&b.class)));
        self.refused.dedup();
        self.accepted.sort_by(|a, b| a.at.total_cmp(&b.at).then(a.kind.cmp(&b.kind)));
        self.accepted.dedup();
    }

    /// The group with the song's time changed under it: where each moment
    /// is now on the source lane (`recorded`: the events, the zones, what
    /// was refused) and on the edit lane (`played`: where a hand put an
    /// event, what was accepted). What was in a stretch that went goes.
    #[must_use]
    pub fn retimed(&self, recorded: impl Fn(f64) -> Moment, played: impl Fn(f64) -> Moment) -> EditGroup {
        // A stretch lasts from where its start is now to where its end is.
        let span = |from: f64, to: f64| {
            let (from, to) = (recorded(from).at(), recorded(to).at());
            (to - from >= events::SAME_STROKE).then_some((from, to))
        };
        self.retimed_with(&recorded, played, span)
    }

    /// [`retimed`](Self::retimed), where a recorded stretch is now said by
    /// `span`; none where it went.
    #[must_use]
    pub fn retimed_with(
        &self,
        recorded: impl Fn(f64) -> Moment,
        played: impl Fn(f64) -> Moment,
        span: impl Fn(f64, f64) -> Option<(f64, f64)>,
    ) -> EditGroup {
        let events: Vec<Event> = self
            .events
            .iter()
            .filter_map(|event| {
                Some(Event {
                    at: recorded(event.at).there()?,
                    placed: event.placed.and_then(|at| played(at).there()),
                    found_at: event.found_at.and_then(|at| recorded(at).there()),
                    ..event.clone()
                })
            })
            .collect();
        let left: BTreeSet<&EventId> = events.iter().map(|event| &event.id).collect();
        let stays = |ride: &Ride| left.contains(&ride.leader);
        let rides: Vec<Option<Ride>> = events.iter().map(|event| event.ride.clone().filter(stays)).collect();
        let mut next = EditGroup {
            events: events.into_iter().zip(rides).map(|(event, ride)| Event { ride, ..event }).collect(),
            zones: self
                .zones
                .iter()
                .filter_map(|zone| {
                    let (start, end) = span(zone.start, zone.end)?;
                    Some(Zone {
                        start,
                        end,
                        ..zone.clone()
                    })
                })
                .collect(),
            refused: self
                .refused
                .iter()
                .filter_map(|refused| {
                    Some(Refused {
                        at: recorded(refused.at).there()?,
                        ..refused.clone()
                    })
                })
                .collect(),
            accepted: self
                .accepted
                .iter()
                .filter_map(|accepted| {
                    Some(Accepted {
                        at: played(accepted.at).there()?,
                        ..*accepted
                    })
                })
                .collect(),
            plan: self
                .plan
                .iter()
                .filter_map(|step| {
                    let mut step = step.clone();
                    let had = !step.place.spans.is_empty();
                    step.place.spans = step
                        .place
                        .spans
                        .iter()
                        .filter_map(|was| span(was.from, was.to).map(|(from, to)| Span { from, to }))
                        .collect();
                    // With no stretch left it would mean the whole song.
                    (!had || !step.place.is_everywhere()).then_some(step)
                })
                .collect(),
            ..self.clone()
        };
        next.sort();
        next.sort_judged();
        next
    }

    /// Whether `track` is one of its tracks.
    #[must_use]
    pub fn has(&self, track: TrackId) -> bool {
        self.tracks.iter().any(|t| t.track == track)
    }

    #[must_use]
    pub fn event(&self, id: &EventId) -> Option<&Event> {
        self.events.iter().find(|e| &e.id == id)
    }

    /// The event `id` and all that ride it, one on another too: each after
    /// what it rides.
    #[must_use]
    pub fn with_riders(&self, id: &EventId) -> Vec<&Event> {
        let mut along: Vec<&Event> = self.event(id).into_iter().collect();
        let mut next = 0;
        while let Some(leader) = along.get(next).copied() {
            let riders = self.events.iter().filter(|event| event.rides(&leader.id));
            for rider in riders {
                if along.iter().all(|had| had.id != rider.id) {
                    along.push(rider);
                }
            }
            next += 1;
        }
        along
    }

    /// The event `id` with its marker at `to` (recorded time), and what
    /// rides it as far from it as it was: each after what it rides. How loud
    /// they are there is for who hears it to say.
    ///
    /// # Errors
    ///
    /// No such event or time, or another of its class has its marker there.
    pub fn marker_moved(&self, id: &EventId, to: f64) -> Result<Vec<Event>, EditingError> {
        check_time(to)?;
        let main = self.event(id).ok_or_else(|| EditingError::NoSuchEvent { id: id.clone() })?;
        let by = to - main.at;
        let along = self.with_riders(id);
        let goes_along = |other: &EventId| along.iter().any(|event| event.id == *other);
        let mut moved: Vec<Event> = along
            .iter()
            .map(|event| event.marked_at(if event.id == *id { to } else { event.at + by }))
            .collect();
        // Of two that ride each other, the one moved leads.
        if let Some(main) = moved.first_mut() {
            main.ride.take_if(|ride| goes_along(&ride.leader));
        }
        let in_the_way = |event: &&Event| {
            let there = |marker: &Event| marker.class == event.class && (marker.at - event.at).abs() < events::SAME_STROKE;
            !goes_along(&event.id) && moved.iter().any(there)
        };
        if let Some(event) = self.events.iter().find(in_the_way) {
            return Err(EditingError::EventExists { id: event.id.clone() });
        }
        Ok(moved)
    }

    #[must_use]
    pub fn zone(&self, id: ZoneId) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    /// The zone that says how `at` (recorded time) is edited: a protect zone
    /// before any other over it, whichever is the longer.
    #[must_use]
    pub fn zone_over(&self, at: f64) -> Option<&Zone> {
        let over = || self.zones.iter().filter(|z| z.holds() && z.start <= at && at < z.end);
        over().find(|z| z.kind == ZoneKind::Protect).or_else(|| over().next())
    }

    /// The tracks that are a source for `class`.
    pub fn sources<'a>(&'a self, class: &'a ClassLabel) -> impl Iterator<Item = &'a GroupTrack> + 'a {
        self.tracks.iter().filter(move |t| t.classes.contains(class))
    }

    /// The written note for `class`: the hand's, else the preset's.
    #[must_use]
    pub fn note_of(&self, class: &ClassLabel) -> Option<u8> {
        self.note_map.get(class).copied().or_else(|| self.preset.class(class)?.note)
    }

    /// Every class with a written note, and its note: the preset's, with
    /// the hand's over them (a note the hand gives one class is no other
    /// class's). What [`EditQuery::NoteMap`] answers and what the written
    /// part is read through.
    #[must_use]
    pub fn written_notes(&self) -> BTreeMap<ClassLabel, u8> {
        let mut map: BTreeMap<ClassLabel, u8> = self
            .preset
            .classes
            .iter()
            .filter_map(|c| Some((c.label.clone(), c.note?)))
            .collect();
        for (class, note) in &self.note_map {
            map.retain(|_, n| n != note);
            map.insert(class.clone(), *note);
        }
        map
    }

    fn event_mut(&mut self, id: &EventId) -> Result<&mut Event, EditingError> {
        self.events
            .iter_mut()
            .find(|e| &e.id == id)
            .ok_or_else(|| EditingError::NoSuchEvent { id: id.clone() })
    }

    fn sort(&mut self) {
        self.events.sort_by(|a, b| a.at.total_cmp(&b.at).then_with(|| a.id.cmp(&b.id)));
        self.zones.sort_by(|a, b| a.start.total_cmp(&b.start).then_with(|| a.id.cmp(&b.id)));
    }
}

// ── the document state and its actions ───────────────────────────────────

/// Every edit group of a song.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Editing {
    #[serde(default)]
    // A project snapshot shares the detections until a group changes.
    groups: Arc<Vec<EditGroup>>,
}

/// How far a move goes: to a time, or by some milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Shift {
    /// To this time, project seconds.
    To { seconds: f64 },
    /// By this much, milliseconds (later positive).
    By { ms: f64 },
}

impl Shift {
    /// Where something at `at` goes.
    #[must_use]
    pub fn from(self, at: f64) -> f64 {
        match self {
            Shift::To { seconds } => seconds,
            Shift::By { ms } => at + ms / 1000.0,
        }
    }

    fn check(self) -> Result<(), EditingError> {
        let value = match self {
            Shift::To { seconds } => seconds,
            Shift::By { ms } => ms,
        };
        check_time(value)
    }
}

/// Everything that changes what the document keeps about editing. As JSON
/// `{"action": "remove_events", "group": 1, "ids": ["k1"]}`.
///
/// The computed edits ([`EditRequest`]) come down to these plus ordinary
/// item and comping actions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "an action is built once and sent; boxing a variant would change every caller"
)]
pub enum EditingAction {
    /// Make an edit group.
    AddEditGroup { group: EditGroup },
    /// Forget an edit group, its events and zones (its tracks and items stay).
    RemoveEditGroup { id: EditGroupId },
    /// Rename an edit group.
    RenameEditGroup { id: EditGroupId, name: String },
    /// Set which tracks the group cuts as one, and each one's part.
    SetGroupTracks { id: EditGroupId, tracks: Vec<GroupTrack> },
    /// Record a track's lanes around an edit, or forget them.
    SetTrackLanes {
        id: EditGroupId,
        track: TrackId,
        #[serde(default)]
        lanes: Option<EditLanes>,
    },
    /// What a track of the group is in the kit, or nothing.
    SetTrackKind {
        id: EditGroupId,
        track: TrackId,
        #[serde(default)]
        kind: Option<KitKind>,
    },
    /// Follow a track group's media-edit family, or none.
    LinkGroup {
        id: EditGroupId,
        #[serde(default)]
        slot: Option<u32>,
    },
    /// Edit the group as another material.
    SetPreset { id: EditGroupId, preset: Preset },
    /// Change edit settings (`reset` first goes back to the preset's).
    SetSettings {
        id: EditGroupId,
        #[serde(default)]
        patch: Patch,
        #[serde(default)]
        reset: bool,
    },
    /// Change how events are found: the group's settings, or (`classes`
    /// named) each of those classes' own over the group's. `reset` first
    /// goes back: the group's to its preset's, a class's to the group's.
    SetDetectSettings {
        id: EditGroupId,
        #[serde(default)]
        patch: DetectPatch,
        #[serde(default)]
        classes: Vec<ClassLabel>,
        #[serde(default)]
        reset: bool,
    },
    /// Set classes to written note numbers by hand (0 takes one out);
    /// `clear` lets go of the hand's map first.
    SetNoteMap {
        id: EditGroupId,
        #[serde(default)]
        set: BTreeMap<ClassLabel, u8>,
        #[serde(default)]
        clear: bool,
    },
    /// Keep a region plan with the song.
    SetPlan { id: EditGroupId, steps: Vec<PlanStep> },
    /// Keep places with no hit of their own (a gap, a slice drawn out) as
    /// they are: they aren't listed to be heard again. `again`: list them
    /// after all.
    AcceptPlaces {
        id: EditGroupId,
        places: Vec<Accepted>,
        #[serde(default)]
        again: bool,
    },
    /// Add one event (placed by hand: [`Origin::Manual`] unless said).
    AddEvent { id: EditGroupId, event: Event },
    /// Forget events: their markers go, their sound stays.
    RemoveEditEvents { id: EditGroupId, ids: Vec<EventId> },
    /// Forget all that is known of what was recorded in `spans`, of `classes`
    /// (all when empty): another recording is there now. Every event marked
    /// there goes, a hand's too, with what was refused there (and accepted,
    /// for all classes), and none is refused for it.
    ForgetEvents {
        id: EditGroupId,
        spans: Vec<Span>,
        #[serde(default)]
        classes: Vec<ClassLabel>,
    },
    /// Move an event's recorded time; it becomes hand-placed.
    MoveEvent { id: EditGroupId, event: EventId, to: Shift },
    /// Set what is known about some events.
    MarkEvents {
        id: EditGroupId,
        ids: Vec<EventId>,
        mark: EventMark,
    },
    /// Give events new ids, keeping everything else (old `HITS_RENEW_IDS`).
    RenameEvents {
        id: EditGroupId,
        renames: BTreeMap<EventId, EventId>,
    },
    /// A detection's result: the found ([`Origin::Auto`]) events of
    /// `classes` (all when empty) inside `span` (everywhere when none)
    /// replaced by `events`; hand-placed and approved ones kept, and any
    /// found event landing on one of those (same class, within 1 ms)
    /// dropped.
    ReplaceFound {
        /// A complete partition of cached and currently playing events.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        passes: Option<Vec<passes::Pass>>,
        id: EditGroupId,
        #[serde(default)]
        span: Option<Span>,
        #[serde(default)]
        classes: Vec<ClassLabel>,
        events: Vec<Event>,
    },
    /// Remember (or forget, `None`) where a hand placed events to play.
    SetPlaced {
        id: EditGroupId,
        placed: BTreeMap<EventId, Option<f64>>,
    },
    /// Add a zone to an edit group.
    AddZone { id: EditGroupId, zone: Zone },
    /// Change one thing of a zone.
    EditZone { id: EditGroupId, zone: ZoneId, change: ZoneChange },
    /// Take a zone out of an edit group.
    RemoveZone { id: EditGroupId, zone: ZoneId },
    /// What finding found: the [`ZoneOrigin::Auto`] zones of `kind` inside
    /// `span` replaced by `zones`, none laid over a decided zone.
    ReplaceFoundZones {
        id: EditGroupId,
        kind: ZoneKind,
        #[serde(default)]
        span: Option<Span>,
        zones: Vec<Zone>,
    },
}

impl EditingAction {
    /// The group it edits.
    #[must_use]
    pub fn group(&self) -> EditGroupId {
        match self {
            EditingAction::AddEditGroup { group } => group.id,
            EditingAction::RemoveEditGroup { id }
            | EditingAction::RenameEditGroup { id, .. }
            | EditingAction::SetGroupTracks { id, .. }
            | EditingAction::SetTrackLanes { id, .. }
            | EditingAction::SetTrackKind { id, .. }
            | EditingAction::LinkGroup { id, .. }
            | EditingAction::SetPreset { id, .. }
            | EditingAction::SetSettings { id, .. }
            | EditingAction::SetDetectSettings { id, .. }
            | EditingAction::SetNoteMap { id, .. }
            | EditingAction::SetPlan { id, .. }
            | EditingAction::AcceptPlaces { id, .. }
            | EditingAction::AddEvent { id, .. }
            | EditingAction::RemoveEditEvents { id, .. }
            | EditingAction::MoveEvent { id, .. }
            | EditingAction::MarkEvents { id, .. }
            | EditingAction::RenameEvents { id, .. }
            | EditingAction::ReplaceFound { id, .. }
            | EditingAction::SetPlaced { id, .. }
            | EditingAction::ForgetEvents { id, .. }
            | EditingAction::AddZone { id, .. }
            | EditingAction::EditZone { id, .. }
            | EditingAction::RemoveZone { id, .. }
            | EditingAction::ReplaceFoundZones { id, .. } => *id,
        }
    }
}

/// Why an editing action was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum EditingError {
    #[error("there's no edit group {}", id.0)]
    NoSuchGroup { id: EditGroupId },
    #[error("edit group {} already exists", id.0)]
    GroupExists { id: EditGroupId },
    #[error("track {} is in edit group {} already", track.0, group.0)]
    TrackInAnotherGroup { track: TrackId, group: EditGroupId },
    #[error("track {} is listed twice", track.0)]
    TrackTwice { track: TrackId },
    #[error("track {} isn't in the edit group", track.0)]
    NotInGroup { track: TrackId },
    #[error("a weight of {weight} isn't between 0 and 1")]
    BadWeight { weight: f64 },
    #[error("there's no event {}", id.0)]
    NoSuchEvent { id: EventId },
    #[error("event {} already exists", id.0)]
    EventExists { id: EventId },
    #[error("event {} can't ride itself", id.0)]
    RidesItself { id: EventId },
    #[error("{at} isn't a time")]
    NotATime { at: f64 },
    #[error("from {from} to {to} is no stretch of time")]
    EmptySpan { from: f64, to: f64 },
    #[error("there's no zone {}", id.0)]
    NoSuchZone { id: ZoneId },
    #[error("zone {} already exists", id.0)]
    ZoneExists { id: ZoneId },
    #[error("a grid of {grid} isn't a division of a whole note")]
    BadGrid { grid: u32 },
    #[error("note {note} isn't a MIDI note")]
    BadNote { note: u8 },
    #[error("a confidence of {confidence} isn't between 0 and 1")]
    BadConfidence { confidence: f64 },
    #[error("a strength of {velocity} isn't between 1 and 127")]
    BadStrength { velocity: u8 },
}

fn check_time(at: f64) -> Result<(), EditingError> {
    if at.is_finite() {
        Ok(())
    } else {
        Err(EditingError::NotATime { at })
    }
}

pub(crate) fn check_velocity(velocity: u8) -> Result<(), EditingError> {
    if (1..=127).contains(&velocity) {
        Ok(())
    } else {
        Err(EditingError::BadStrength { velocity })
    }
}

fn check_span(from: f64, to: f64) -> Result<(), EditingError> {
    check_time(from)?;
    check_time(to)?;
    if to > from {
        Ok(())
    } else {
        Err(EditingError::EmptySpan { from, to })
    }
}

fn check_grid(grid: Option<u32>) -> Result<(), EditingError> {
    match grid {
        Some(0) => Err(EditingError::BadGrid { grid: 0 }),
        _ => Ok(()),
    }
}

fn check_event(event: &Event) -> Result<(), EditingError> {
    check_time(event.at)?;
    if !(0.0..=1.0).contains(&event.confidence) {
        return Err(EditingError::BadConfidence {
            confidence: event.confidence,
        });
    }
    if let Some(ride) = &event.ride
        && ride.leader == event.id
    {
        return Err(EditingError::RidesItself { id: event.id.clone() });
    }
    Ok(())
}

fn check_zone(zone: &Zone) -> Result<(), EditingError> {
    check_span(zone.start, zone.end)?;
    check_grid(zone.grid)
}

impl Editing {
    /// The editing state from whatever a merged document or an importer
    /// holds, made valid by the rules the actions keep: a repeated group,
    /// a track twice or in an earlier group, a weight out of range, an
    /// event or zone that isn't one or repeats an id, each dropped; events
    /// and zones in their order.
    #[must_use]
    pub fn from_groups(groups: impl IntoIterator<Item = EditGroup>) -> Editing {
        let mut kept = Editing::default();
        for mut group in groups {
            if kept.group(group.id).is_some() {
                continue;
            }
            let mut seen = BTreeSet::new();
            group
                .tracks
                .retain(|t| seen.insert(t.track) && (0.0..=1.0).contains(&t.weight) && kept.group_of(t.track).is_none());
            let mut ids = BTreeSet::new();
            group
                .events
                .retain(|event| check_event(event).is_ok() && ids.insert(event.id.clone()));
            let mut zones = BTreeSet::new();
            group.zones.retain(|zone| check_zone(zone).is_ok() && zones.insert(zone.id));
            group.sort();
            Arc::make_mut(&mut kept.groups).push(group);
        }
        kept
    }

    /// Without `track`: what removing it from the project does here.
    #[must_use]
    pub fn without_track(&self, track: TrackId) -> Editing {
        let mut next = self.clone();
        for group in Arc::make_mut(&mut next.groups) {
            group.tracks.retain(|t| t.track != track);
        }
        next
    }

    /// Each group track's lanes kept only where `keep(track, lanes)` says
    /// they're still there: what removing a lane does here.
    #[must_use]
    pub fn retain_lanes(&self, keep: impl Fn(TrackId, &EditLanes) -> bool) -> Editing {
        let mut next = self.clone();
        for t in Arc::make_mut(&mut next.groups).iter_mut().flat_map(|group| group.tracks.iter_mut()) {
            if t.lanes.as_ref().is_some_and(|lanes| !keep(t.track, lanes)) {
                t.lanes = None;
            }
        }
        next
    }

    /// The groups, in the order they were made.
    #[must_use]
    pub fn groups(&self) -> &[EditGroup] {
        &self.groups
    }

    #[must_use]
    pub fn group(&self, id: EditGroupId) -> Option<&EditGroup> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// The group `track` is in.
    #[must_use]
    pub fn group_of(&self, track: TrackId) -> Option<&EditGroup> {
        self.groups.iter().find(|g| g.has(track))
    }

    fn group_mut(&mut self, id: EditGroupId) -> Result<&mut EditGroup, EditingError> {
        Arc::make_mut(&mut self.groups)
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or(EditingError::NoSuchGroup { id })
    }

    fn check_tracks(&self, id: EditGroupId, tracks: &[GroupTrack]) -> Result<(), EditingError> {
        let mut seen = BTreeSet::new();
        for t in tracks {
            if !seen.insert(t.track) {
                return Err(EditingError::TrackTwice { track: t.track });
            }
            if !(0.0..=1.0).contains(&t.weight) {
                return Err(EditingError::BadWeight { weight: t.weight });
            }
            if let Some(other) = self.groups.iter().find(|g| g.id != id && g.has(t.track)) {
                return Err(EditingError::TrackInAnotherGroup {
                    track: t.track,
                    group: other.id,
                });
            }
        }
        Ok(())
    }

    /// [`EditingAction::MoveEvent`], in place; refused, nothing changed.
    ///
    /// # Errors
    ///
    /// No such group or event, or a time before the song.
    pub fn move_event(&mut self, id: EditGroupId, event: &EventId, to: &Shift) -> Result<(), EditingError> {
        to.check()?;
        let group = self.group_mut(id)?;
        let e = group.event_mut(event)?;
        let at = to.from(e.at);
        check_time(at)?;
        e.found_at.get_or_insert(e.at);
        e.at = at;
        // One approved stays so: moved, it's still held.
        if e.origin != Origin::Approved {
            e.origin = Origin::Manual;
        }
        group.sort();
        Ok(())
    }

    /// The editing state after `action`, or why it's refused.
    pub fn apply(&self, action: &EditingAction) -> Result<Editing, EditingError> {
        let mut next = self.clone();
        match action {
            EditingAction::AddEditGroup { group } => {
                if self.group(group.id).is_some() {
                    return Err(EditingError::GroupExists { id: group.id });
                }
                self.check_tracks(group.id, &group.tracks)?;
                let mut ids = BTreeSet::new();
                for event in &group.events {
                    check_event(event)?;
                    if !ids.insert(&event.id) {
                        return Err(EditingError::EventExists { id: event.id.clone() });
                    }
                }
                let mut zones = BTreeSet::new();
                for zone in &group.zones {
                    check_zone(zone)?;
                    if !zones.insert(zone.id) {
                        return Err(EditingError::ZoneExists { id: zone.id });
                    }
                }
                let mut group = group.clone();
                group.sort();
                group.sort_judged();
                Arc::make_mut(&mut next.groups).push(group);
            }
            EditingAction::RemoveEditGroup { id } => {
                next.group_mut(*id)?;
                Arc::make_mut(&mut next.groups).retain(|g| g.id != *id);
            }
            EditingAction::RenameEditGroup { id, name } => next.group_mut(*id)?.name.clone_from(name),
            EditingAction::SetGroupTracks { id, tracks } => {
                next.group_mut(*id)?;
                self.check_tracks(*id, tracks)?;
                next.group_mut(*id)?.tracks.clone_from(tracks);
            }
            EditingAction::SetTrackLanes { id, track, lanes } => {
                let group = next.group_mut(*id)?;
                let at = group
                    .tracks
                    .iter_mut()
                    .find(|t| t.track == *track)
                    .ok_or(EditingError::NotInGroup { track: *track })?;
                at.lanes = *lanes;
            }
            EditingAction::SetTrackKind { id, track, kind } => {
                let group = next.group_mut(*id)?;
                let at = group
                    .tracks
                    .iter_mut()
                    .find(|t| t.track == *track)
                    .ok_or(EditingError::NotInGroup { track: *track })?;
                at.kind = *kind;
            }
            EditingAction::LinkGroup { id, slot } => next.group_mut(*id)?.linked = *slot,
            EditingAction::SetPreset { id, preset } => next.group_mut(*id)?.preset = preset.clone(),
            EditingAction::SetSettings { id, patch, reset } => {
                let group = next.group_mut(*id)?;
                let base = if *reset {
                    Settings::default().with(&group.preset.settings)
                } else {
                    group.settings.clone()
                };
                group.settings = base.with(patch);
            }
            EditingAction::SetDetectSettings { id, patch, classes, reset } => {
                let group = next.group_mut(*id)?;
                if classes.is_empty() {
                    let from = if *reset {
                        DetectSettings::default().with(&group.preset.detect)
                    } else {
                        group.detect
                    };
                    group.detect = from.with(patch);
                }
                for class in classes {
                    let from = if *reset {
                        DetectPatch::default()
                    } else {
                        group.class_detect.get(class).copied().unwrap_or_default()
                    };
                    let own = from.over(patch);
                    if own == DetectPatch::default() {
                        group.class_detect.remove(class);
                    } else {
                        group.class_detect.insert(class.clone(), own);
                    }
                }
            }
            EditingAction::SetNoteMap { id, set, clear } => {
                if let Some(note) = set.values().find(|n| **n > 127) {
                    return Err(EditingError::BadNote { note: *note });
                }
                let group = next.group_mut(*id)?;
                if *clear {
                    group.note_map.clear();
                }
                for (class, note) in set {
                    if *note == 0 {
                        group.note_map.remove(class);
                    } else {
                        // A note is one class's (old `drum_map_set.rs` `merged`).
                        group.note_map.retain(|other, n| other == class || n != note);
                        group.note_map.insert(class.clone(), *note);
                    }
                }
            }
            EditingAction::SetPlan { id, steps } => {
                for step in steps {
                    for span in &step.place.spans {
                        check_span(span.from, span.to)?;
                    }
                    check_grid(step.settings.grid)?;
                }
                next.group_mut(*id)?.plan.clone_from(steps);
            }
            EditingAction::AcceptPlaces { id, places, again } => {
                for place in places {
                    check_time(place.at)?;
                }
                let group = next.group_mut(*id)?;
                group.accepted.retain(|had| !places.iter().any(|place| place.same(had)));
                if !again {
                    group.accepted.extend(places);
                    group.sort_judged();
                }
            }
            EditingAction::AddEvent { id, event } => {
                check_event(event)?;
                let group = next.group_mut(*id)?;
                if group.event(&event.id).is_some() {
                    return Err(EditingError::EventExists { id: event.id.clone() });
                }
                if let Some(ride) = &event.ride {
                    group
                        .event(&ride.leader)
                        .ok_or_else(|| EditingError::NoSuchEvent { id: ride.leader.clone() })?;
                }
                group
                    .refused
                    .retain(|r| (!r.take.0.is_empty() && r.take != event.take) || !event.is_heard_at(&r.class, r.at));
                group.events.push(event.clone());
                group.sort();
            }
            EditingAction::RemoveEditEvents { id, ids } => {
                let group = next.group_mut(*id)?;
                for event in ids {
                    let gone = group.event_mut(event)?;
                    // One a detector heard stays gone when it hears it again;
                    // one a hand added was never heard.
                    let heard = if gone.origin == Origin::Manual {
                        gone.found_at.filter(|_| gone.heard != Heard::Unknown)
                    } else {
                        Some(gone.found_at.unwrap_or(gone.at))
                    };
                    let refused = heard.map(|at| Refused {
                        class: gone.class.clone(),
                        take: gone.take.clone(),
                        at,
                    });
                    group.refused.extend(refused);
                }
                group.sort_judged();
                group.events.retain(|e| !ids.contains(&e.id));
                // What rode a removed event rides nothing now.
                for e in &mut group.events {
                    if e.ride.as_ref().is_some_and(|r| ids.contains(&r.leader)) {
                        e.ride = None;
                    }
                }
            }
            EditingAction::ForgetEvents { id, spans, classes } => {
                for span in spans {
                    check_span(span.from, span.to)?;
                }
                let inside = |at: f64| spans.iter().any(|span| span.contains(at));
                let group = next.group_mut(*id)?;
                let of = |class: &ClassLabel| classes.is_empty() || classes.contains(class);
                group.events.retain(|event| !(inside(event.at) && of(&event.class)));
                group.refused.retain(|refused| !(inside(refused.at) && of(&refused.class)));
                group.accepted.retain(|place| !(inside(place.at) && classes.is_empty()));
                let left: BTreeSet<EventId> = group.events.iter().map(|event| event.id.clone()).collect();
                for event in &mut group.events {
                    event.ride.take_if(|ride| !left.contains(&ride.leader));
                }
            }
            EditingAction::MoveEvent { id, event, to } => {
                next.move_event(*id, event, to)?;
            }
            EditingAction::MarkEvents { id, ids, mark } => {
                if let Some(velocity) = mark.velocity {
                    check_velocity(velocity)?;
                }
                let group = next.group_mut(*id)?;
                if let Some(ride) = &mark.ride {
                    if ids.contains(&ride.leader) {
                        return Err(EditingError::RidesItself { id: ride.leader.clone() });
                    }
                    group
                        .event(&ride.leader)
                        .ok_or_else(|| EditingError::NoSuchEvent { id: ride.leader.clone() })?;
                }
                for event in ids {
                    let e = group.event_mut(event)?;
                    if let Some(approve) = mark.approve {
                        // One a hand added or moved is the hand's again
                        // after: the next detection would take a found one.
                        if approve && e.origin == Origin::Manual {
                            e.found_at.get_or_insert(e.at);
                        }
                        e.origin = match (approve, e.origin, e.found_at) {
                            (true, ..) => Origin::Approved,
                            (false, Origin::Manual, _) | (false, _, Some(_)) => Origin::Manual,
                            (false, ..) => Origin::Auto,
                        };
                    }
                    set_flag(&mut e.flags, Flag::Ghost, mark.ghost);
                    set_flag(&mut e.flags, Flag::Bleed, mark.bleed);
                    if let Some(note) = &mark.note {
                        e.note.clone_from(note);
                    }
                    if mark.measured {
                        e.velocity = None;
                    }
                    if mark.velocity.is_some() {
                        e.velocity = mark.velocity;
                    }
                    if mark.no_ride {
                        e.ride = None;
                        e.flags.remove(&Flag::Pair);
                    }
                    if let Some(ride) = &mark.ride {
                        e.ride = Some(ride.clone());
                        if ride.kind == RideKind::Pair {
                            e.flags.insert(Flag::Pair);
                        }
                    }
                }
            }
            EditingAction::RenameEvents { id, renames } => {
                let group = next.group_mut(*id)?;
                for old in renames.keys() {
                    group.event_mut(old)?;
                }
                let renamed = |id: &EventId| renames.get(id).cloned().unwrap_or_else(|| id.clone());
                let mut seen = BTreeSet::new();
                for e in &mut group.events {
                    e.id = renamed(&e.id);
                    if !seen.insert(e.id.clone()) {
                        return Err(EditingError::EventExists { id: e.id.clone() });
                    }
                    if let Some(ride) = &mut e.ride {
                        ride.leader = renamed(&ride.leader);
                    }
                }
                group.sort();
            }
            EditingAction::ReplaceFound {
                id,
                span,
                classes,
                events,
                passes,
            } => {
                if let Some(span) = span {
                    check_span(span.from, span.to)?;
                }
                let mut ids = BTreeSet::new();
                for event in events {
                    check_event(event)?;
                    if !ids.insert(&event.id) {
                        return Err(EditingError::EventExists { id: event.id.clone() });
                    }
                }
                let group = next.group_mut(*id)?;
                if let Some(passes) = passes {
                    for event in passes.iter().flat_map(|pass| pass.waiting.iter()) {
                        check_event(event)?;
                        if !ids.insert(&event.id) {
                            return Err(EditingError::EventExists { id: event.id.clone() });
                        }
                    }
                    group.events.clone_from(events);
                    group.passes.clone_from(passes);
                    group.sort();
                    return Ok(next);
                }
                let covered = |e: &Event| span.is_none_or(|s| s.contains(e.at)) && (classes.is_empty() || classes.contains(&e.class));
                let (gone, stay) = group.events.drain(..).partition(|e| e.replaceable() && covered(e));
                let gone: Vec<Event> = gone;
                group.events = stay;
                let mut renamed: BTreeMap<EventId, EventId> = BTreeMap::new();
                let mut heard = Vec::new();
                for event in events {
                    if !covered(event) {
                        continue;
                    }
                    let kept = group
                        .events
                        .iter()
                        .any(|k| !k.replaceable() && k.is_heard_at(&event.class, event.at));
                    let refused = group.refused.iter().any(|r| {
                        (r.take.0.is_empty() || r.take == event.take)
                            && r.class == event.class
                            && (r.at - event.at).abs() < events::SAME_STROKE
                    });
                    if kept || refused {
                        continue;
                    }
                    // One that stays may have the id this has now: it was
                    // there before it was moved.
                    if group.event(&event.id).is_some() {
                        let free = event.id.beside(|id| group.event(id).is_some() || ids.contains(&id));
                        renamed.insert(event.id.clone(), free);
                    }
                    let was = gone.iter().find(|was| was.is_heard_at(&event.class, event.at));
                    heard.push(was.map_or_else(|| event.clone(), |was| event.heard_again(was)));
                }
                for mut event in heard {
                    let named = |id: &mut EventId| {
                        if let Some(free) = renamed.get(id) {
                            *id = free.clone();
                        }
                    };
                    named(&mut event.id);
                    if let Some(ride) = &mut event.ride {
                        named(&mut ride.leader);
                    }
                    group.events.push(event);
                }
                let ids: BTreeSet<EventId> = group.events.iter().map(|e| e.id.clone()).collect();
                for e in &mut group.events {
                    if e.ride.as_ref().is_some_and(|r| !ids.contains(&r.leader)) {
                        e.ride = None;
                    }
                }
                group.sort();
            }
            EditingAction::SetPlaced { id, placed } => {
                let group = next.group_mut(*id)?;
                for (event, at) in placed {
                    if let Some(at) = at {
                        check_time(*at)?;
                    }
                    group.event_mut(event)?.placed = *at;
                }
            }
            EditingAction::AddZone { id, zone } => {
                check_zone(zone)?;
                let group = next.group_mut(*id)?;
                if group.zone(zone.id).is_some() {
                    return Err(EditingError::ZoneExists { id: zone.id });
                }
                group.zones.push(zone.clone());
                group.sort();
            }
            EditingAction::EditZone { id, zone, change } => {
                let group = next.group_mut(*id)?;
                let at = group
                    .zones
                    .iter_mut()
                    .find(|z| z.id == *zone)
                    .ok_or(EditingError::NoSuchZone { id: *zone })?;
                let mut changed = at.clone();
                // A found zone a hand has changed is the hand's: the next
                // search leaves it.
                changed.origin = change.origin.unwrap_or(if at.decided() { at.origin } else { ZoneOrigin::Manual });
                if let Some(kind) = change.kind {
                    changed.kind = kind;
                }
                changed.start = change.start.unwrap_or(changed.start);
                changed.end = change.end.unwrap_or(changed.end);
                if let Some(note) = &change.note {
                    changed.note.clone_from(note);
                }
                if let Some(grid) = change.grid {
                    changed.grid = grid;
                }
                check_zone(&changed)?;
                *at = changed;
                group.sort();
            }
            EditingAction::RemoveZone { id, zone } => {
                let group = next.group_mut(*id)?;
                group.zone(*zone).ok_or(EditingError::NoSuchZone { id: *zone })?;
                group.zones.retain(|z| z.id != *zone);
            }
            EditingAction::ReplaceFoundZones { id, kind, span, zones } => {
                if let Some(span) = span {
                    check_span(span.from, span.to)?;
                }
                for zone in zones {
                    check_zone(zone)?;
                }
                let group = next.group_mut(*id)?;
                let inside = |z: &Zone| span.is_none_or(|s| z.start >= s.from && z.end <= s.to);
                group.zones.retain(|z| !(z.kind == *kind && !z.decided() && inside(z)));
                for zone in zones {
                    if zone.kind != *kind || !inside(zone) {
                        continue;
                    }
                    let over_decided = group.zones.iter().any(|z| z.decided() && z.start < zone.end && zone.start < z.end);
                    if over_decided {
                        continue;
                    }
                    if group.zone(zone.id).is_some() {
                        return Err(EditingError::ZoneExists { id: zone.id });
                    }
                    group.zones.push(Zone {
                        origin: ZoneOrigin::Auto,
                        ..zone.clone()
                    });
                }
                group.sort();
            }
        }
        Ok(next)
    }
}

fn set_flag(flags: &mut BTreeSet<Flag>, flag: Flag, to: Option<bool>) {
    match to {
        Some(true) => {
            flags.insert(flag);
        }
        Some(false) => {
            flags.remove(&flag);
        }
        None => {}
    }
}

/// The JSON Schema of [`EditingAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(EditingAction)
}

#[cfg(test)]
mod service_tests;
