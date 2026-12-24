//! The drums' hits off the markers (#1149, the owner: "those should be
//! rendered as hit items … or if it's just for lighting data be inside of
//! the ignition folder").
//!
//! An old show's file holds where the drums hit (`{bar, beat, kind,
//! strength}`: Out of the Black's 877), the input its light show was made
//! from. The import wrote them as the session's markers (`snare 53%`), so
//! the arrangement drew 877 full markers across the song. They only matter
//! to the lights (`drum_hits`, the lighting lens's picks and review): they
//! go in the lighting folder, as hit items. In the Ignition folder a
//! `Drum hits` folder holds a track per drum (`Kick`, `Snare`, `Crash`,
//! `Tom`…), each with one MIDI item of the role `drum-hits`: a note a hit,
//! at its time, its pitch the drum's, its velocity the hit's strength. The
//! band's markers (`stop`, a section's name, `SONGSTART`) stay.
//!
//! [`migration`] is what the import does with its markers, and what a
//! session that has them does when it opens (one step, undone as one, its
//! report kept as the venue pairing's is). Nothing of the light show refers
//! to a marker, so what it plays is the same, byte for byte.

use std::collections::BTreeMap;

use item::{Item, ItemAction, ItemId};
use marker::{MarkId, MarkerAction};
use midi_item::{MidiItem, Note, NoteId, TICKS_PER_QUARTER};
use project::{ProjectAction, ProjectState};
use serde::Serialize;
use time::Seconds;
use track::{Track, TrackAction, TrackId};

/// The lighting folder's name, as the import makes it.
pub const IGNITION: &str = "Ignition";

/// The folder in it the drums' hit tracks are in.
pub const DRUM_HITS: &str = "Drum hits";

/// What moving the drums' markers to hit items does, and did.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Migration {
    /// The steps: the hit tracks and items made, the markers removed. One
    /// undo step.
    #[serde(skip)]
    pub actions: Vec<ProjectAction>,
    /// How many markers became hits, by drum.
    pub moved: BTreeMap<String, usize>,
    /// The tracks they're on, each `Ignition/Drum hits/<drum>`.
    pub tracks: Vec<String>,
    /// The markers kept (the band's, the song's own).
    pub kept: usize,
}

impl Migration {
    /// How many markers became hits.
    #[must_use]
    pub fn total(&self) -> usize {
        self.moved.values().sum()
    }
}

/// A hit of one drum: its time, its strength.
struct Hit {
    id: MarkId,
    at: f64,
    strength: f32,
}

/// The drums' markers of `project` moved to hit items in its Ignition
/// folder (see the module): nothing when it has none.
#[must_use]
pub fn migration(project: &ProjectState) -> Migration {
    let mut by_drum: BTreeMap<String, Vec<Hit>> = BTreeMap::new();
    let mut kept = 0;
    for marker in project.marks.markers() {
        match drum_hits::kit_hit(&marker.name) {
            Some((drum, strength)) => by_drum.entry(drum).or_default().push(Hit {
                id: marker.id,
                at: marker.at,
                strength,
            }),
            None => kept += 1,
        }
    }
    if by_drum.is_empty() {
        return Migration::default();
    }
    let mut actions = Vec::new();
    let mut next_track = project.tracks.all().iter().map(|t| t.id.0).max().unwrap_or(0) + 1;
    let mut next_item = project.items.all().iter().map(|i| i.id.0).max().unwrap_or(0) + 1;
    let mut add_track = |name: &str, parent: Option<TrackId>, actions: &mut Vec<ProjectAction>| {
        let id = TrackId(next_track);
        next_track += 1;
        actions.push(ProjectAction::Track(TrackAction::AddTrack {
            track: Track {
                parent,
                ..Track::new(id, name)
            },
        }));
        id
    };
    let named = |name: &str, parent: Option<TrackId>| {
        project
            .tracks
            .all()
            .iter()
            .find(|t| t.parent == parent && t.name.eq_ignore_ascii_case(name))
            .map(|t| t.id)
    };
    let ignition = project
        .tracks
        .all()
        .iter()
        .find(|t| t.name.eq_ignore_ascii_case(IGNITION))
        .map(|t| t.id)
        .unwrap_or_else(|| add_track(IGNITION, None, &mut actions));
    let folder = named(DRUM_HITS, Some(ignition)).unwrap_or_else(|| add_track(DRUM_HITS, Some(ignition), &mut actions));
    let tempo = &project.tempo;
    // Each drum's hits from the song's start to past its last hit: a note
    // each, its start in the project's quarter notes.
    let mut moved = BTreeMap::new();
    let mut tracks = Vec::new();
    let mut drums: Vec<(String, Vec<Hit>)> = by_drum.into_iter().collect();
    drums.sort_by_key(|(drum, _)| drum_hits::pitch_of(drum).unwrap_or(u8::MAX));
    #[expect(
        clippy::explicit_counter_loop,
        reason = "next_item numbers the items made, which is not the drum's place"
    )]
    for (drum, mut hits) in drums {
        hits.sort_by(|a, b| a.at.total_cmp(&b.at));
        let title = title(&drum);
        let track = named(&title, Some(folder)).unwrap_or_else(|| add_track(&title, Some(folder), &mut actions));
        let pitch = drum_hits::pitch_of(&drum).unwrap_or(36);
        #[expect(clippy::cast_possible_truncation, clippy::as_conversions, reason = "ticks in a song")]
        let ticks = |at: f64| (tempo.beats_at(Seconds(at)).0 * TICKS_PER_QUARTER as f64).round() as i64;
        let starts: Vec<i64> = hits.iter().map(|h| ticks(h.at)).collect();
        let mut content = MidiItem::new();
        for (n, hit) in hits.iter().enumerate() {
            let length = midi_conventions::trigger_length(starts[n], starts.get(n + 1).copied().filter(|next| *next > starts[n]));
            content.notes.insert(
                NoteId(n as u64 + 1),
                Note::new(starts[n], length, pitch, drum_hits::velocity_of(hit.strength)),
            );
        }
        let last = hits.last().map_or(0.0, |h| h.at);
        let end = tempo.seconds_at(time::Beats(tempo.beats_at(Seconds(last)).0 + 1.0)).0;
        let mut item: Item = content.item(ItemId(next_item), track, 0.0, end);
        next_item += 1;
        midi_conventions::Role::DrumHits.write_into(&mut item.data);
        actions.push(ProjectAction::Item(ItemAction::AddItem { item }));
        for hit in &hits {
            actions.push(ProjectAction::Marker(MarkerAction::RemoveMarker { id: hit.id }));
        }
        moved.insert(drum, hits.len());
        tracks.push(format!("{IGNITION}/{DRUM_HITS}/{title}"));
    }
    Migration {
        actions,
        moved,
        tracks,
        kept,
    }
}

/// `kick` as a track names it: `Kick`.
fn title(drum: &str) -> String {
    let mut chars = drum.chars();
    chars
        .next()
        .map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}
