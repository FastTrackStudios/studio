//! The chart's parts, each on a track of its own in the chart's folder
//! (#1139): the moments the Master Rhythm chart writes, part by part, in
//! the arrangement, the same chart its page shows (one chart, two ways of
//! reading it: down a page, along the song). Cut from the chart's own MIDI
//! item (`chart_midi::write`), so they say what the chart says, only where
//! it says it, and are made again whenever it changes; each is a MIDI item
//! of the role [`Role::ChartPart`], read and never sounded. A part the
//! chart writes nothing for isn't made.
//!
//! - **Hits**: the chords the chart marks (an accent, a marcato, a
//!   staccato, a fermata), on one pitch as a rhythm, with their marks.
//! - **Melodies**: the lines the chart writes (`<< … ; m{ … } >>`), each
//!   note as spelt, each voice on its own channel.
//! - **Bass**: the lines it writes in the bass clef (`\clef bass`, or a
//!   chart in it), and its cues for the bass.
//! - **An instrument's cues** (Guitar, Keys, Drums…): the chart's `@guitar
//!   "…"` lines for it, as words over its bars.
//!
//! Each in pieces: an item for every run of bars the chart writes the
//! part in (an empty bar between starts another), where they play, each
//! with the key in force there, so a part is items to move like any other.

use std::collections::BTreeMap;

use item::ItemAction;
use midi_conventions::Role;
use midi_item::{Body, Event, EventId, MidiItem, Notation, NotationKind, Note, NoteId};
use project::{ProjectAction, ProjectState};
use track::TrackId;

/// The hits' one pitch: the treble staff's middle line.
const HIT_PITCH: u8 = 71;
/// The marks that make a chord a hit.
const HIT_MARKS: [&str; 5] = ["accent", "strong-accent", "marcato", "staccato", "fermata"];

/// A part: its track's name and what's on it.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub name: String,
    pub content: MidiItem,
}

/// The parts of `chart` (the chart's MIDI, as `chart_midi::write` makes
/// it), in the order their tracks go: hits, melodies, bass, then each
/// instrument with cues, by name; `bass_at` says whether the chart writes
/// in the bass clef at a tick. A part with nothing in it isn't made.
pub fn parts(chart: &MidiItem, bass_at: &dyn Fn(i64) -> bool) -> Vec<Part> {
    let keys: Vec<Event> = chart
        .events
        .values()
        .filter(|event| matches!(event.body, Body::Key { .. }))
        .cloned()
        .collect();
    let with_keys = |mut content: MidiItem| {
        for event in &keys {
            content.events.insert(EventId(content.events.len() as u64), event.clone());
        }
        content.length = chart.length;
        content
    };
    // The chords: the chart's channel-0 notes, by where they start.
    let mut chords: BTreeMap<i64, Vec<(NoteId, &Note)>> = BTreeMap::new();
    for (id, note) in &chart.notes {
        if note.channel == 0 {
            chords.entry(note.start).or_default().push((*id, note));
        }
    }
    let mut hits = MidiItem::new();
    for notes in chords.values() {
        let Some((_, lowest)) = notes.iter().min_by_key(|(_, note)| note.pitch) else {
            continue;
        };
        let length = notes.iter().map(|(_, note)| note.length).min().unwrap_or(lowest.length).max(1);
        let marks: Vec<Notation> = notes
            .iter()
            .filter_map(|(id, _)| chart.notation.get(id))
            .flatten()
            .filter(|n| matches!(n.kind, NotationKind::Articulation | NotationKind::Ornament) && HIT_MARKS.contains(&n.name.as_str()))
            .cloned()
            .collect();
        if !marks.is_empty() {
            let id = NoteId(hits.notes.len() as u64);
            hits.notes.insert(
                id,
                Note {
                    start: lowest.start,
                    length,
                    pitch: HIT_PITCH,
                    spelling: None,
                    channel: 0,
                    ..**lowest
                },
            );
            hits.notation.insert(id, marks);
        }
    }
    // The written lines: in the bass clef the bass's, else the melodies'.
    let (mut melodies, mut bass) = (MidiItem::new(), MidiItem::new());
    for (id, note) in chart.notes.iter().filter(|(_, note)| note.channel >= chart_midi::MELODY_CHANNEL) {
        let part = if bass_at(note.start) { &mut bass } else { &mut melodies };
        part.notes.insert(*id, *note);
        if let Some(notation) = chart.notation.get(id) {
            part.notation.insert(*id, notation.clone());
        }
    }
    // Each instrument's cues, by the group the chart names (band-wide cues
    // stay on the chart's own row).
    let mut cues: BTreeMap<String, MidiItem> = BTreeMap::new();
    for event in chart.events.values() {
        if let Body::Notation { notation } = &event.body
            && notation.kind == NotationKind::Text
            && notation.values.first().map(String::as_str) == Some("cue")
            && let Some(group) = notation
                .values
                .get(1)
                .filter(|group| !matches!(group.as_str(), "" | "all" | "band"))
        {
            let content = cues.entry(title_case(group)).or_default();
            let words = Notation::new(NotationKind::Text, notation.name.clone());
            content.events.insert(
                EventId(content.events.len() as u64),
                Event {
                    at: event.at,
                    body: Body::Notation { notation: words },
                },
            );
        }
    }
    // The bass's cues on its own part.
    if let Some(cued) = cues.remove("Bass") {
        for event in cued.events.into_values() {
            bass.events.insert(EventId(bass.events.len() as u64), event);
        }
    }
    let mut out = Vec::new();
    for (name, content) in [("Hits", hits), ("Melodies", melodies), ("Bass", bass)] {
        if !content.notes.is_empty() || !content.events.is_empty() {
            out.push(Part {
                name: name.to_owned(),
                content: with_keys(content),
            });
        }
    }
    out.extend(cues.into_iter().map(|(name, content)| Part {
        name,
        content: with_keys(content),
    }));
    out
}

/// `guitar` as a track names it: `Guitar`.
fn title_case(name: &str) -> String {
    let mut chars = name.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// `content` in pieces: each run of bars (`bars`, each bar's start in
/// ticks, in order) it has something in, from its run's first bar to the
/// end of its last, moved to start at 0, with the key in force where it
/// starts. A bar with nothing between ends a run.
pub fn pieces(content: &MidiItem, bars: &[i64]) -> Vec<(i64, i64, MidiItem)> {
    let bar_of = |tick: i64| bars.partition_point(|start| *start <= tick).saturating_sub(1);
    let end_of = |bar: usize| {
        bars.get(bar + 1)
            .copied()
            .unwrap_or_else(|| content.end().max(bars.last().copied().unwrap_or(0) + 1))
    };
    let mut used: Vec<usize> = content.notes.values().map(|note| bar_of(note.start)).collect();
    used.extend(
        content
            .events
            .values()
            .filter(|event| !matches!(event.body, Body::Key { .. }))
            .map(|event| bar_of(event.at)),
    );
    used.sort_unstable();
    used.dedup();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for bar in used {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == bar => *last = bar,
            _ => runs.push((bar, bar)),
        }
    }
    runs.into_iter()
        .map(|(first, last)| {
            let (start, end) = (bars.get(first).copied().unwrap_or(0), end_of(last));
            let mut piece = MidiItem::new();
            for (id, note) in content.notes.iter().filter(|(_, note)| note.start >= start && note.start < end) {
                piece.notes.insert(
                    *id,
                    Note {
                        start: note.start - start,
                        length: note.length.min(end - note.start).max(1),
                        ..*note
                    },
                );
                if let Some(notation) = content.notation.get(id) {
                    piece.notation.insert(*id, notation.clone());
                }
            }
            // The key in force where it starts, then its changes in it.
            let keys = content.events.values().filter(|event| matches!(event.body, Body::Key { .. }));
            if let Some(key) = keys.clone().filter(|event| event.at <= start).max_by_key(|event| event.at) {
                piece.events.insert(
                    EventId(piece.events.len() as u64),
                    Event {
                        at: 0,
                        body: key.body.clone(),
                    },
                );
            }
            for event in content
                .events
                .values()
                .filter(|event| event.at > start && event.at < end || (event.at == start && !matches!(event.body, Body::Key { .. })))
            {
                piece.events.insert(
                    EventId(piece.events.len() as u64),
                    Event {
                        at: event.at - start,
                        body: event.body.clone(),
                    },
                );
            }
            piece.length = end - start;
            (start, end, piece)
        })
        .collect()
}

/// Where the bass is, the bars' places and the seconds a place is at.
type BassGrid<'a> = (&'a dyn Fn(i64) -> bool, &'a [i64], &'a dyn Fn(i64) -> f64);

/// The chart's parts as items on their tracks in `folder` (each made when
/// missing), in pieces where they play (`bars`: each bar's start, ticks;
/// `seconds`: a tick's time on the song); a part the chart no longer has
/// taken off its track.
pub fn items(
    chart: &MidiItem,
    (bass_at, bars, seconds): BassGrid<'_>,
    state: &ProjectState,
    folder: TrackId,
    fresh: &mut dyn FnMut() -> u64,
) -> Vec<ProjectAction> {
    let parts = parts(chart, bass_at);
    let mut actions = Vec::new();
    // Parts gone from the chart: their items off their tracks.
    for track in state
        .tracks
        .all()
        .iter()
        .filter(|track| track.parent == Some(folder) && !parts.iter().any(|part| part.name == track.name))
    {
        actions.extend(
            state
                .items
                .on(track.id)
                .filter(|item| Role::of(&item.data) == Some(Role::ChartPart))
                .map(|item| ProjectAction::Item(ItemAction::RemoveItem { id: item.id })),
        );
    }
    for part in &parts {
        let now = state.apply_all(&actions).unwrap_or_else(|_| state.clone());
        let wanted: Vec<item::Item> = pieces(&part.content, bars)
            .into_iter()
            .map(|(start, end, piece)| {
                let (from, to) = (seconds(start), seconds(end));
                let mut item = piece.item(item::ItemId(0), TrackId(0), from, (to - from).max(1e-3));
                Role::ChartPart.write_into(&mut item.data);
                item
            })
            .collect();
        actions.extend(super::some_items(&now, folder, &part.name, Role::ChartPart, wanted, fresh));
    }
    actions
}
