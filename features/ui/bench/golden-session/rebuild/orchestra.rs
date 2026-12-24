//! The full orchestra: tracks in score order in an Orchestra folder
//! (Woodwinds, Brass, Percussion, Harp, Strings), and two scores laid on
//! them, each in its own region after the song with its own tempo and keys:
//!
//! 0. **Fanfare** (`fixture/scores/fanfare.musicxml`): eight bars written
//!    here, changing meter (4/4, 3/4, 2/4, 6/8, 4/4), bridging the song
//!    and the Ode.
//! 1. **Ode to Joy** (`fixture/scores/ode-to-joy.musicxml`): Beethoven's
//!    theme, public domain, orchestrated here so every instrument plays
//!    (`ode-to-joy.py` says how). 24 bars at 120: D major, then F major.
//! 2. **Going Home**: the owner's own arrangement (his `.mxl`, read from
//!    `GOLDEN_GOING_HOME` and kept without its lyrics as
//!    `fixture/scores/going-home.musicxml`), on the instruments it uses.
//!
//! Each track's notes are cut into items a phrase long (8 bars, 16 for
//! Going Home), so the MIDI editor has several items a track. Several
//! parts on one track (Trumpets 1 to 3, the Horns) share its items, each
//! note marked `score.part <its part>`.

use std::collections::BTreeMap;

use item::{ItemAction, ItemId};
use marker::{MarkId, MarkerAction, Region};
use midi_item::{Body, Event, EventId, MidiItem, Notation, Note, NoteId};
use project::ProjectAction;
use song_key::{Key, KeyChange, SongKeyAction};
use tempo_map::{TempoAction, TempoPoint, TimeSignature};
use track::{Track, TrackAction, TrackId};

use super::score::{Score, ScoreNote};
use super::{Ids, Patch, placeholder_chain};

const TPQ: f64 = midi_item::TICKS_PER_QUARTER as f64;

/// The orchestra, in score order: (folder, track name, patch).
pub const ORCHESTRA: [(&str, &str, Patch); 17] = [
    ("Woodwinds", "Flute", Patch::Flute),
    ("Woodwinds", "Oboe", Patch::Oboe),
    ("Woodwinds", "Clarinet", Patch::Clarinet),
    ("Woodwinds", "Bassoon", Patch::Bassoon),
    ("Brass", "Horns", Patch::Horns),
    ("Brass", "Trumpet", Patch::Trumpet),
    ("Brass", "Trombone", Patch::Trombone),
    ("Brass", "Bass Trombone", Patch::BassTrombone),
    ("Brass", "Tuba", Patch::Tuba),
    ("Percussion", "Timpani", Patch::Timpani),
    ("Percussion", "Orchestral Percussion", Patch::Percussion),
    ("", "Harp", Patch::Harp),
    ("Strings", "Violin 1", Patch::Violin1),
    ("Strings", "Violin 2", Patch::Violin2),
    ("Strings", "Viola", Patch::Viola),
    ("Strings", "Cello", Patch::Cello),
    ("Strings", "Contrabass", Patch::Contrabass),
];

/// The orchestra track a score's part plays on, by its name; `None` for a
/// part the orchestra doesn't have (a choir, a rhythm section).
pub fn track_for(part: &str) -> Option<&'static str> {
    let name = part.to_ascii_lowercase();
    let has = |word: &str| name.contains(word);
    Some(if has("bass trombone") {
        "Bass Trombone"
    } else if has("trombone") {
        "Trombone"
    } else if has("flute") {
        "Flute"
    } else if has("oboe") {
        "Oboe"
    } else if has("clarinet") {
        "Clarinet"
    } else if has("bassoon") {
        "Bassoon"
    } else if has("horn") {
        "Horns"
    } else if has("trumpet") {
        "Trumpet"
    } else if has("tuba") {
        "Tuba"
    } else if has("timpani") {
        "Timpani"
    } else if has("percussion") || has("drum") || has("cymbal") || has("triangle") || has("chime") || has("bell") {
        "Orchestral Percussion"
    } else if has("harp") {
        "Harp"
    } else if has("violin 1") || has("violin i") || name == "violin" {
        "Violin 1"
    } else if has("violin 2") || has("violin ii") {
        "Violin 2"
    } else if has("viola") {
        "Viola"
    } else if has("cello") {
        "Cello"
    } else if has("contrabass") || has("double bass") {
        "Contrabass"
    } else {
        return None;
    })
}

/// A score to lay on the orchestra: its region's name, how many bars an
/// item holds, and where it starts (seconds).
pub struct Placement<'s> {
    pub score: &'s Score,
    pub region: &'s str,
    pub bars_per_item: usize,
    pub at: f64,
}

/// What laying a score down left: where it ends (seconds), and the parts
/// it had no track for.
pub struct Laid {
    pub end: f64,
    pub left_out: Vec<String>,
}

/// The orchestra's folders and tracks, with their instruments.
pub fn tracks(ids: &mut Ids) -> (Vec<ProjectAction>, BTreeMap<&'static str, TrackId>) {
    let mut actions = Vec::new();
    let mut tracks = BTreeMap::new();
    let orchestra = ids.track();
    actions.push(
        TrackAction::AddTrack {
            track: Track::new(orchestra, "Orchestra"),
        }
        .into(),
    );
    let mut folders: BTreeMap<&str, TrackId> = BTreeMap::new();
    for (folder, name, patch) in ORCHESTRA {
        let parent = if folder.is_empty() {
            orchestra
        } else {
            *folders.entry(folder).or_insert_with(|| {
                let id = ids.track();
                actions.push(
                    TrackAction::AddTrack {
                        track: Track {
                            parent: Some(orchestra),
                            ..Track::new(id, folder)
                        },
                    }
                    .into(),
                );
                id
            })
        };
        let id = ids.track();
        actions.push(
            TrackAction::AddTrack {
                track: Track {
                    parent: Some(parent),
                    ..Track::new(id, name)
                },
            }
            .into(),
        );
        actions.push(placeholder_chain(id, patch, ids.block()));
        tracks.insert(name, id);
    }
    (actions, tracks)
}

/// The seconds a quarter lasts at `bpm`.
fn quarter(bpm: f64) -> f64 {
    60.0 / bpm
}

/// `score` laid on the orchestra's `tracks` from `place.at`: its region, its
/// tempo (the first it marks, else 100) and its keys, its notes as items.
pub fn lay(place: &Placement<'_>, tracks: &BTreeMap<&'static str, TrackId>, ids: &mut Ids, marks: &mut u64) -> (Vec<ProjectAction>, Laid) {
    let score = place.score;
    let bpm = score.measures.iter().find_map(|m| m.tempo).unwrap_or(100.0);
    let seconds = |q: f64| place.at + q * quarter(bpm);
    let total_q: f64 = score.measures.iter().map(|m| m.length).sum();
    let end = seconds(total_q);
    let mut actions: Vec<ProjectAction> = Vec::new();
    // The region, on the section lane.
    *marks += 1;
    actions.push(
        MarkerAction::AddRegion {
            region: Region {
                id: MarkId(*marks),
                start: place.at,
                end,
                name: place.region.into(),
                color: None,
                lane: Some(1),
                number: None,
            },
        }
        .into(),
    );
    // Its tempo and meter, from where it starts.
    let first = score.measures.first().map_or((4, 4), |m| m.time);
    let meter = TimeSignature {
        numerator: first.0,
        denominator: first.1,
    };
    actions.push(
        TempoAction::AddTempoPoint {
            point: TempoPoint {
                signature: Some(meter),
                ..TempoPoint::new(place.at, bpm)
            },
        }
        .into(),
    );
    // Each change of meter, a point of the tempo map at its bar, the tempo kept.
    for pair in score.measures.windows(2) {
        let (before, now) = (&pair[0], &pair[1]);
        if now.time != before.time {
            let meter = TimeSignature {
                numerator: now.time.0,
                denominator: now.time.1,
            };
            actions.push(
                TempoAction::AddTempoPoint {
                    point: TempoPoint {
                        signature: Some(meter),
                        ..TempoPoint::new(seconds(now.start), bpm)
                    },
                }
                .into(),
            );
        }
    }
    // Its keys, where they change.
    let mut key_now = None;
    for measure in &score.measures {
        if let Some((fifths, minor)) = measure.key.filter(|key| Some(*key) != key_now) {
            key_now = Some((fifths, minor));
            let root = ((fifths * 7).rem_euclid(12) as u8 + if minor { 9 } else { 0 }) % 12;
            actions.push(
                SongKeyAction::SetKeyChange {
                    change: KeyChange {
                        at: seconds(measure.start),
                        key: Key {
                            root,
                            minor,
                            sharps: fifths > 0,
                        },
                    },
                }
                .into(),
            );
        }
    }
    // Each track's notes, by the parts that play on it.
    let mut by_track: BTreeMap<&'static str, Vec<(String, &ScoreNote)>> = BTreeMap::new();
    let mut places: BTreeMap<&'static str, Vec<(f64, Notation)>> = BTreeMap::new();
    let mut left_out = Vec::new();
    for part in &score.parts {
        let Some(track) = track_for(&part.name) else {
            left_out.push(part.name.clone());
            continue;
        };
        by_track
            .entry(track)
            .or_default()
            .extend(part.notes.iter().map(|note| (part.name.clone(), note)));
        // A track's places once, from its first part.
        places.entry(track).or_insert_with(|| part.places.clone());
    }
    // The items: a phrase each, where the track plays in it.
    let phrases: Vec<(f64, f64, usize)> = score
        .measures
        .chunks(place.bars_per_item)
        .enumerate()
        .map(|(n, chunk)| {
            (
                chunk[0].start,
                chunk.iter().map(|m| m.length).sum::<f64>(),
                n * place.bars_per_item + 1,
            )
        })
        .collect();
    let several_parts = |track: &str| score.parts.iter().filter(|part| track_for(&part.name) == Some(track)).count() > 1;
    for (track_name, notes) in &by_track {
        let Some(track) = tracks.get(track_name) else { continue };
        for (start_q, length_q, first_bar) in &phrases {
            let end_q = start_q + length_q;
            let inside: Vec<&(String, &ScoreNote)> = notes
                .iter()
                .filter(|(_, note)| note.start >= *start_q - 1e-9 && note.start < end_q - 1e-9)
                .collect();
            if inside.is_empty() {
                continue;
            }
            let ticks = |q: f64| ((q - start_q) * TPQ).round() as i64;
            let mut content = MidiItem {
                length: ticks(end_q),
                ..MidiItem::new()
            };
            let mut next_event = 1;
            let mut event = |content: &mut MidiItem, at: i64, body: Body| {
                content.events.insert(EventId(next_event), Event { at, body });
                next_event += 1;
            };
            // The key in force at the item's start, and where it changes inside.
            for measure in &score.measures {
                let key_here = score
                    .measures
                    .iter()
                    .take_while(|m| m.start <= measure.start)
                    .filter_map(|m| m.key)
                    .last();
                let at_start = (measure.start - start_q).abs() < 1e-9;
                let changes = measure.key.is_some() && measure.start > *start_q && measure.start < end_q;
                if let Some((fifths, minor)) = key_here.filter(|_| at_start || changes) {
                    event(
                        &mut content,
                        ticks(measure.start),
                        Body::Key {
                            sharps: fifths.clamp(-7, 7) as i8,
                            minor,
                        },
                    );
                }
            }
            for (at, notation) in places
                .get(track_name)
                .into_iter()
                .flatten()
                .filter(|(at, _)| *at >= *start_q - 1e-9 && *at < end_q - 1e-9)
            {
                event(
                    &mut content,
                    ticks(*at),
                    Body::Notation {
                        notation: notation.clone(),
                    },
                );
            }
            for (n, (part, note)) in inside.iter().enumerate() {
                let id = NoteId(n as u64 + 1);
                let start = ticks(note.start);
                let length = (ticks(note.start + note.length) - start).min(content.length - start).max(1);
                content.notes.insert(
                    id,
                    Note {
                        spelling: note.spelling,
                        ..Note::new(start, length, note.pitch, note.velocity)
                    },
                );
                let mut notation = note.notation.clone();
                if several_parts(track_name) {
                    notation.push(Notation::custom("score.part", [part.as_str()]));
                }
                if !notation.is_empty() {
                    content.notation.insert(id, notation);
                }
            }
            let id: ItemId = ids.item();
            let last_bar = first_bar + ((length_q / 4.0).round() as usize).max(1) - 1;
            let mut item = content.item(id, *track, seconds(*start_q), length_q * quarter(bpm));
            item.notes = format!("{}, bars {first_bar} to {last_bar}", place.region);
            actions.push(ItemAction::AddItem { item }.into());
        }
    }
    (actions, Laid { end, left_out })
}
