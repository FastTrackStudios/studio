//! **The service**: what runs a computed edit or a read against a song
//! and its audio ([`Editor`]), what it reads ([`Song`]), and what a read
//! answers ([`EditAnswer`]).
//!
//! An [`Editor`] never changes the song: [`Editor::edit`] works out an
//! [`EditOutcome`] (ordinary actions) and the caller applies it as one
//! undo step; [`Editor::read`] answers a value. `editing-engine` is the
//! one that hears audio (through the `media` contract); `editing-fake`
//! answers what the document alone says; `editing-conformance` holds the
//! promises both keep.
//!
//! What the document alone decides is here, as pure rules both use:
//! where an event plays now ([`Song::plays`]: derived from the edit
//! lane's items, never stored) and every read that needs no audio
//! ([`read_document`]).

use alloc::{
    collections::{BTreeMap, BTreeSet},
    string::String,
    vec::Vec,
};

use comping::{Comping, LaneId, Segment};
use item::{Item, ItemId, Items, KindValue};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tempo_map::{BarPosition, TempoMap};
use track::{TrackId, Tracks};

use crate::{
    ChangeList, ClassLabel, DetectSettings, EditGroup, EditGroupId, EditOutcome, EditQuery, EditRequest, Editing, EditingError, Event,
    EventId, GroupTrack, Judged, ListedEvent, NoHits, Playing, Previewed, RequestError, Settings, Span, Zone, ZoneId, ZoneKind,
    request::EventFilter,
    scope::{self, Node},
};

/// The kind-data field naming an item's recording (`audio-item`'s `source`).
pub const SOURCE: &str = "source";

/// A named stretch of the song: a section a [`Where`](crate::Where) names.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Section {
    pub name: String,
    pub span: Span,
}

/// The song as an edit reads it: the editing state, the tracks, their
/// items and lanes, the tempo map and the sections. The caller takes it
/// from the project as it is (`Song::default()` is an empty song).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub editing: Editing,
    pub tracks: Tracks,
    pub items: Items,
    /// Each track's comping (its lanes), where it has one.
    pub lanes: BTreeMap<TrackId, Comping>,
    /// Each item's own comping (its takes), where it has one.
    pub takes: BTreeMap<ItemId, Comping>,
    /// The items with an envelope of their own (volume, pan, mute, pitch):
    /// one isn't played on by another without it.
    pub ridden: BTreeSet<ItemId>,
    pub tempo: TempoMap,
    pub sections: Vec<Section>,
}

/// The recording an item plays, when its kind names one.
#[must_use]
pub fn source_of(item: &Item) -> Option<&str> {
    match item.data.get(SOURCE)? {
        KindValue::Text(source) if !source.is_empty() => Some(source),
        KindValue::Text(_) | KindValue::Flag(_) | KindValue::Number(_) => None,
    }
}

impl Song {
    /// The group, or why not.
    ///
    /// # Errors
    ///
    /// There is no such group.
    pub fn group(&self, id: EditGroupId) -> Result<&EditGroup, RequestError> {
        self.editing
            .group(id)
            .ok_or(RequestError::Editing(EditingError::NoSuchGroup { id }))
    }

    /// `track`'s items on `lane` (none: the items on no lane), in time order.
    #[must_use]
    pub fn on_lane(&self, track: TrackId, lane: Option<LaneId>) -> Vec<Item> {
        let mut items: Vec<Item> = self.items.on(track).filter(|item| item.lane == lane).cloned().collect();
        items.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
        items
    }

    /// What a group track is cut from: its source lane's items once its
    /// lanes are set up, else what it plays.
    #[must_use]
    pub fn source_items(&self, track: &GroupTrack) -> Vec<Item> {
        match track.lanes {
            Some(lanes) => self.on_lane(track.track, Some(lanes.source)),
            None => self.heard_items(track.track),
        }
    }

    /// What `track` plays now, in time order: the items of the lane chosen
    /// (of a comp, each area's part of its lane's), and those on no lane.
    #[must_use]
    pub fn heard_items(&self, track: TrackId) -> Vec<Item> {
        let segments = self.lanes.get(&track).map(Comping::segments).unwrap_or_default();
        let in_area = |s: &Segment| {
            let (start, end) = (s.start, s.end);
            let over = move |i: &Item| i.position < end && start < i.end();
            let parts = self.on_lane(track, Some(s.lane)).into_iter().filter(over);
            parts.map(move |mut item| {
                if item.position < start || end < item.end() {
                    item.cut_to(item.position.max(start), item.end().min(end));
                }
                item
            })
        };
        let mut items = self.on_lane(track, None);
        items.extend(segments.iter().flat_map(in_area));
        items.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
        items
    }

    /// What a group track plays: its edit lane's items once its lanes are
    /// set up, else its source.
    #[must_use]
    pub fn edit_items(&self, track: &GroupTrack) -> Vec<Item> {
        match track.lanes {
            Some(lanes) => self.on_lane(track.track, Some(lanes.edit)),
            None => self.source_items(track),
        }
    }

    /// The song once `outcome` is applied, as its host applies it: lanes,
    /// then items, then what the group keeps, then its tracks' locks.
    ///
    /// # Errors
    ///
    /// An action the document refuses.
    pub fn after(&self, outcome: &EditOutcome) -> Result<Song, RequestError> {
        let refused = |why: &dyn core::fmt::Display| RequestError::Refused {
            why: alloc::string::ToString::to_string(why),
        };
        let mut next = self.clone();
        for (track, action) in &outcome.comping {
            let lanes = next.lanes.entry(*track).or_default();
            *lanes = lanes.apply(action).map_err(|why| refused(&why))?;
        }
        next.items.apply_each(&outcome.items).map_err(|why| refused(&why))?;
        for action in &outcome.editing {
            next.editing = next.editing.apply(action)?;
        }
        for action in &outcome.tracks {
            next.tracks = next.tracks.apply(action).map_err(|why| refused(&why))?;
        }
        Ok(next)
    }

    /// Where every event of `group` plays now, to ask many of.
    #[must_use]
    pub fn playing(&self, group: &EditGroup) -> Playing<'_> {
        Playing::of(self, group)
    }

    /// Every time the edit plays the moment recorded at `at` for `class`
    /// ([`Playing::plays_all`]).
    #[must_use]
    pub fn plays_all(&self, group: &EditGroup, at: f64, class: &ClassLabel) -> Vec<f64> {
        Playing::for_classes(self, group, core::slice::from_ref(class)).plays_all(at, class)
    }

    /// Where `event` plays now ([`Playing::plays`]); for more than one,
    /// [`playing`](Self::playing).
    #[must_use]
    pub fn plays(&self, group: &EditGroup, event: &Event) -> Option<f64> {
        Playing::for_classes(self, group, core::slice::from_ref(&event.class)).plays(event)
    }

    /// The tracks as a tree, for [`scope::group_of`].
    #[must_use]
    pub fn tree(&self) -> Vec<Node<'_>> {
        self.tracks
            .all()
            .iter()
            .map(|t| Node {
                id: t.id,
                name: &t.name,
                parent: t.parent,
            })
            .collect()
    }

    /// The stretches a `Where` names: its spans and its sections', every one
    /// of a name (a song has more than one `Chorus`).
    ///
    /// # Errors
    ///
    /// A section the song hasn't.
    pub fn spans(&self, place: &crate::Where) -> Result<Vec<Span>, RequestError> {
        let mut out = place.spans.clone();
        for name in &place.sections {
            let before = out.len();
            out.extend(self.sections.iter().filter(|s| &s.name == name).map(|s| s.span));
            if out.len() == before {
                return Err(RequestError::NoSuchSection { name: name.clone() });
            }
        }
        Ok(out)
    }
}

/// One event as a list gives it: the event, and where it plays now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EventRow {
    #[serde(flatten)]
    pub event: Event,
    /// Project seconds; none when its sound has gone.
    pub plays: Option<f64>,
    /// How strong it plays its sample, 1 to 127: as a hand set it
    /// (`velocity`), else as measured. None when it plays no sample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strength: Option<u8>,
}

/// One bar (old `DRUMS_BARS`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct BarRow {
    pub bar: i32,
    pub start: f64,
    pub end: f64,
    /// Events recorded in it, by class.
    pub events: BTreeMap<ClassLabel, u32>,
    /// Zones over it.
    pub zones: Vec<ZoneId>,
    /// Sections it is in.
    pub sections: Vec<String>,
}

/// One slice of an edit lane (old `SLICES_LIST`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SliceRow {
    pub track: TrackId,
    pub item: ItemId,
    pub start: f64,
    pub end: f64,
    pub rate: f64,
    /// Played slower or faster than recorded.
    pub flagged: bool,
}

/// How an edit plays one event of its recording (old `HITS_AUDIT`): `0`
/// nowhere, `1` once, `2` twice (a seam that sounds its attack again).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AuditRow {
    pub event: EventId,
    pub class: ClassLabel,
    pub at: f64,
    pub plays: Vec<f64>,
}

/// What each track heard around a moment (old `HITS_EXPLAIN`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Explained {
    pub event: Option<EventId>,
    /// The moment, recorded time, project seconds.
    pub at: f64,
    /// The window read, project seconds.
    pub from: f64,
    pub to: f64,
    pub tracks: Vec<Heard>,
}

/// One track's peaks over a window, dBFS, evenly spaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Heard {
    pub track: TrackId,
    pub peaks_db: Vec<f64>,
}

/// A class's fundamental (old `DRUMS_FUNDAMENTAL`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Fundamental {
    pub class: ClassLabel,
    /// Hz; none when nothing was heard in the band.
    pub hz: Option<f64>,
    /// How many of the key's events it was read after.
    pub events: u32,
    pub band_hz: (f64, f64),
}

/// What an edit would act on (old `EDIT_SCOPE`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScopeAnswer {
    pub group: EditGroupId,
    pub tracks: Vec<TrackId>,
    pub spans: Vec<Span>,
}

/// One note of the written part (old `DRUMS_REFERENCE`'s `NoteRow`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WrittenNoteRow {
    /// Project seconds.
    pub time: f64,
    pub bar: i32,
    /// The beat in the bar, from 1, and how far through it (`2.5`).
    pub beat: f64,
    pub pitch: u8,
    pub velocity: u8,
}

/// A page of the written part (old `DRUMS_REFERENCE`'s `NotesPage`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WrittenPage {
    /// The track the written part was read from.
    pub track: TrackId,
    /// How many notes there are on every page.
    pub total: u32,
    pub page: u32,
    pub notes: Vec<WrittenNoteRow>,
}

/// A written note held up to the event that plays it (old `NoteVsHit`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct NoteAgainst {
    /// The note, project seconds.
    pub time: f64,
    pub bar: i32,
    pub beat: f64,
    /// The event's offset from the note, ms (late positive); none: not played.
    pub offset_ms: Option<f64>,
}

/// One class's events against its written notes (old `DRUMS_COMPARE`'s
/// `CompareResult`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Compared {
    pub class: ClassLabel,
    pub pitches: Vec<u8>,
    pub notes: u32,
    pub events: u32,
    pub matched: u32,
    /// Written, not played.
    pub missing: u32,
    /// Played, not written.
    pub extra: u32,
    pub median_offset_ms: Option<f64>,
    pub worst_offset_ms: Option<f64>,
    /// The missing notes and the worst-placed first.
    pub detail: Vec<NoteAgainst>,
    /// Events with no note, where they were recorded.
    pub extra_events: Vec<f64>,
}

/// An event that plays off its written note (old `DRUMS_REVIEW`'s `OffNote`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct OffNote {
    pub event: EventId,
    pub class: ClassLabel,
    /// Where it plays now, project seconds, and as `bar.beat.hundredths`.
    pub plays: f64,
    pub plays_at: String,
    /// Its note, likewise.
    pub written: f64,
    pub written_at: String,
    /// How far from its note it plays, ms (late positive).
    pub off_ms: f64,
    /// Recorded inside a fill zone.
    pub in_fill: bool,
}

/// Where an edited track plays nothing between two of its slices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SliceGap {
    pub track: TrackId,
    pub from: f64,
    pub to: f64,
}

/// One stretch reviewed (old `DRUMS_REVIEW`'s `Reviewed`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Reviewed {
    /// The section's name, or the stretch as `from–to`.
    pub name: String,
    pub events: u32,
    /// On their own class's note.
    pub on_note: u32,
    /// On a note of another class (a figure played on other classes).
    pub on_other: u32,
    /// Near a note of their own class, off it.
    pub off_note: u32,
    /// No written note near: the player's own.
    pub unwritten: u32,
    /// The ones off their notes, worst first.
    pub off: Vec<OffNote>,
    /// The first 20 gaps between an edited track's slices.
    pub gaps: Vec<SliceGap>,
}

/// One slot of a groove (old `DRUMS_GROOVE`'s `SlotOut`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GrooveSlot {
    /// Counted as a player counts: `1`, `2e`, `3&`, `4a`, a triplet's
    /// `2t`/`2l`; `2:3&` in the second bar of a two-bar cycle.
    pub at: String,
    pub played: u32,
    pub of: u32,
    /// Where it is played against its line, ms (late positive).
    pub feel_ms: f64,
    /// How much that wanders, ms.
    pub spread_ms: f64,
}

/// One class's part in a groove.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClassGroove {
    pub class: ClassLabel,
    pub slots: Vec<GrooveSlot>,
}

/// A bar that leaves the groove: events in no slot (`Snare 3:2.62`, its
/// class, bar and beat) and slots not played (`Kick 2a`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Departure {
    pub bar: i32,
    pub extra: Vec<String>,
    pub missing: Vec<String>,
}

/// One stretch's groove (old `DRUMS_GROOVE`'s `GrooveOut`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct GrooveRead {
    pub name: String,
    /// Bars in a cycle of it: 1, or 2.
    pub cycle_bars: i32,
    pub cycles: u32,
    /// The share of the stretch's events a slot places.
    pub placed: f64,
    /// The share of the slots' cycles that play them.
    pub regular: f64,
    pub classes: Vec<ClassGroove>,
    pub departures: Vec<Departure>,
}

/// Whether a MIDI view of the events plays them where they play (old
/// `DRUMS_HITS_CHECK`'s `StandingOut`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct InStep {
    pub track: TrackId,
    /// Events that play a note (a class with a written note).
    pub events: u32,
    pub notes: u32,
    pub in_step: bool,
    /// The first 20 events with no note, where they play.
    pub unplayed: Vec<f64>,
    /// The first 20 notes with no event.
    pub stray: Vec<f64>,
    /// Notes at another velocity than their event's.
    pub velocities: u32,
}

/// What a read answers. As JSON, `{"settings": {...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EditAnswer {
    Events(Vec<EventRow>),
    Settings(Settings),
    DetectSettings(DetectSettings),
    Zones(Vec<Zone>),
    NoteMap(BTreeMap<ClassLabel, u8>),
    ChangeList(ChangeList),
    Scope(ScopeAnswer),
    Bars(Vec<BarRow>),
    Slices(Vec<SliceRow>),
    Audit(Vec<AuditRow>),
    Explain(Explained),
    Fundamental(Fundamental),
    WrittenNotes(WrittenPage),
    Compare(Compared),
    Review(Vec<Reviewed>),
    Groove(Vec<GrooveRead>),
    NotesInStep(InStep),
    Judge(Judged),
    NoHit(NoHits),
    MovedClips(crate::MovedClips),
    Preview(Previewed),
}

/// The most bars one read gives (old `DRUMS_BARS`).
pub const MOST_BARS: i32 = 64;

/// What runs computed edits and reads against a song and its audio.
#[architect::service(fake)]
pub trait Editor {
    /// What `request` comes to against `song`, as ordinary actions to
    /// apply as one undo step: nothing is changed here. Refused as
    /// [`EditRequest::check`] refuses, or as the audio decides.
    fn edit(&self, song: Song, request: EditRequest) -> Result<EditOutcome, RequestError>;

    /// The answer to `query` from `song` (and its audio, for the reads that
    /// hear it). Refused as [`EditQuery::check`] refuses.
    fn read(&self, song: Song, query: EditQuery) -> Result<EditAnswer, RequestError>;
}

/// The answer to `query` from the document alone, when the document alone
/// answers it (every read but `explain` and `fundamental`, which hear the
/// audio, and the ones an editor works out from the written part and the
/// events: `review`, `compare`, `groove`, `notes_in_step`,
/// `written_notes`). `None`: it needs more than the document.
///
/// # Errors
///
/// As [`EditQuery::check`]; a scope's tracks in no group, or in two.
pub fn read_document(song: &Song, query: &EditQuery) -> Option<Result<EditAnswer, RequestError>> {
    if let Err(why) = query.check(&song.editing) {
        return Some(Err(why));
    }
    let group = |id: &EditGroupId| song.editing.group(*id).expect("checked");
    Some(Ok(match query {
        EditQuery::Settings { group: id } => EditAnswer::Settings(group(id).settings.clone()),
        EditQuery::DetectSettings { group: id } => EditAnswer::DetectSettings(group(id).detect),
        EditQuery::Zones { group: id } => {
            let mut zones = group(id).zones.clone();
            // Protect zones first, as before; each kind in time order.
            zones.sort_by_key(|z| z.kind != ZoneKind::Protect);
            EditAnswer::Zones(zones)
        }
        EditQuery::NoteMap { group: id } => EditAnswer::NoteMap(group(id).written_notes()),
        EditQuery::ChangeList { group: id } => {
            let g = group(id);
            let playing = song.playing(g);
            EditAnswer::ChangeList(ChangeList {
                format: String::from(crate::request::LIST_FORMATS[0]),
                events: g
                    .events
                    .iter()
                    .map(|e| ListedEvent {
                        class: e.class.clone(),
                        take: e.take.0.clone(),
                        recorded: e.at,
                        to: playing.plays(e).unwrap_or(e.at),
                    })
                    .collect(),
            })
        }
        EditQuery::Events { group: id, filter } => EditAnswer::Events(events(song, group(id), filter)),
        EditQuery::Scope { scope } => {
            let tree = song.tree();
            match scope::group_of(&tree, song.editing.groups(), scope) {
                Ok(id) => EditAnswer::Scope(ScopeAnswer {
                    group: id,
                    tracks: group(&id).tracks.iter().map(|t| t.track).collect(),
                    spans: scope.spans.clone(),
                }),
                Err(why) => {
                    return Some(Err(RequestError::Scope {
                        why: alloc::string::ToString::to_string(&why),
                    }));
                }
            }
        }
        EditQuery::Bars {
            group: id,
            from_bar,
            to_bar,
        } => EditAnswer::Bars(bars(song, group(id), *from_bar, *to_bar)),
        EditQuery::Slices {
            group: id,
            span,
            track,
            flagged,
        } => EditAnswer::Slices(slices(song, group(id), *span, *track, *flagged)),
        EditQuery::Audit { group: id, span } => {
            let g = group(id);
            let playing = song.playing(g);
            EditAnswer::Audit(
                g.events
                    .iter()
                    .filter(|e| span.is_none_or(|s| s.contains(e.at)))
                    .map(|e| AuditRow {
                        event: e.id.clone(),
                        class: e.class.clone(),
                        at: e.at,
                        plays: playing.plays_all(e.at, &e.class),
                    })
                    .collect(),
            )
        }
        EditQuery::MovedClips { group: id, span, limit } => {
            EditAnswer::MovedClips(crate::standing::moved_clips(song, group(id), *span, *limit))
        }
        EditQuery::Explain { .. }
        | EditQuery::Fundamental { .. }
        | EditQuery::Review { .. }
        | EditQuery::Compare { .. }
        | EditQuery::Groove { .. }
        | EditQuery::NotesInStep { .. }
        | EditQuery::WrittenNotes { .. }
        | EditQuery::Judge { .. }
        | EditQuery::NoHit { .. }
        | EditQuery::Preview { .. } => return None,
    }))
}

fn events(song: &Song, group: &EditGroup, filter: &EventFilter) -> Vec<EventRow> {
    let bar_of = |t: f64| song.tempo.bar_at(time::Seconds(t)).bar;
    let playing = song.playing(group);
    let strengths = crate::strength::by_hit(&playing, group);
    group
        .events
        .iter()
        .map(|e| EventRow {
            event: e.clone(),
            plays: playing.plays(e),
            strength: strengths.get(&e.id).map(crate::strength::Strike::strength),
        })
        .filter(|row| {
            let e = &row.event;
            (filter.classes.is_empty() || filter.classes.contains(&e.class))
                && filter.span.is_none_or(|s| row.plays.is_some_and(|t| s.contains(t)))
                && (!filter.playing || row.plays.is_some())
                && filter.bars.is_none_or(|(from, to)| (from..=to).contains(&bar_of(e.at)))
                && filter.take.as_ref().is_none_or(|take| &e.take.0 == take)
                && filter.flag.is_none_or(|flag| e.has(flag))
                && filter.origin.is_none_or(|origin| e.origin == origin)
                && filter.heard.is_none_or(|heard| e.heard == heard)
        })
        .skip(filter.offset as usize)
        .take(filter.limit.map_or(usize::MAX, |n| n as usize))
        .collect()
}

fn bars(song: &Song, group: &EditGroup, from: i32, to: Option<i32>) -> Vec<BarRow> {
    let to = to.unwrap_or(from).clamp(from, from.saturating_add(MOST_BARS - 1));
    let at = |bar: i32| {
        song.tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0
    };
    (from..=to)
        .map(|bar| {
            let (start, end) = (at(bar), at(bar + 1));
            let mut events = BTreeMap::new();
            for e in group.events.iter().filter(|e| e.at >= start && e.at < end) {
                *events.entry(e.class.clone()).or_insert(0) += 1;
            }
            BarRow {
                bar,
                start,
                end,
                events,
                zones: group
                    .zones
                    .iter()
                    .filter(|z| z.start < end && z.end > start)
                    .map(|z| z.id)
                    .collect(),
                sections: song
                    .sections
                    .iter()
                    .filter(|s| s.span.from < end && s.span.to > start)
                    .map(|s| s.name.clone())
                    .collect(),
            }
        })
        .collect()
}

fn slices(song: &Song, group: &EditGroup, span: Option<Span>, track: Option<TrackId>, flagged: bool) -> Vec<SliceRow> {
    group
        .tracks
        .iter()
        .filter(|t| track.is_none_or(|only| only == t.track) && t.lanes.is_some())
        .flat_map(|t| song.edit_items(t))
        .filter(|item| span.is_none_or(|s| item.position < s.to && item.end() > s.from))
        .map(|item| SliceRow {
            track: item.track,
            item: item.id,
            start: item.position,
            end: item.end(),
            rate: item.rate,
            flagged: (item.rate - 1.0).abs() > 1e-3,
        })
        .filter(|row| !flagged || row.flagged)
        .collect()
}

/// The JSON Schema of [`EditAnswer`].
pub fn answer_schema() -> schemars::Schema {
    schemars::schema_for!(EditAnswer)
}

/// Whether `request` is one an editor works out from the document alone
/// (no audio heard, no cut made).
#[must_use]
pub fn needs_no_audio(request: &EditRequest) -> bool {
    matches!(
        request,
        EditRequest::RenewIds { .. }
            | EditRequest::SetUpLanes { .. }
            | EditRequest::MarkKinds { .. }
            | EditRequest::SetStrength { .. }
            | EditRequest::PutBack { .. }
            | EditRequest::LockInPlace { .. }
            | EditRequest::AddSnappedEvent { snap: false, .. }
    )
}

/// What `MarkKinds` comes to: each track of the group marked with the kind
/// its name gives ([`crate::kit_kind_of`]), where that changes it.
#[must_use]
pub fn kinds_marked(song: &Song, group: &EditGroup) -> Vec<crate::EditingAction> {
    group
        .tracks
        .iter()
        .filter_map(|t| {
            let named = song.tracks.get(t.track)?;
            let is_folder = song.tracks.all().iter().any(|other| other.parent == Some(t.track));
            let kind = Some(crate::kit_kind_of(&named.name, is_folder));
            (kind != t.kind).then_some(crate::EditingAction::SetTrackKind {
                id: group.id,
                track: t.track,
                kind,
            })
        })
        .collect()
}
