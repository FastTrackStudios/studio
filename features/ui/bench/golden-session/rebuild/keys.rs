//! Keys and synths for the golden session, written here: Unbreakable has
//! none (his sessions of it hold no keys or synth part, MIDI or audio).
//! They follow the song's sections (its regions) and its harmony
//! ([`super::harmony`]), as a keyboard player sitting in might: made-up
//! parts, said so in the README, there so the MIDI editor's notes and
//! lanes have something real-shaped to show.
//!
//! - **Piano** (folder Keys): both hands; sustained in the intro, bridge
//!   and outro, half notes in the verses, quarters in the pre-choruses,
//!   pushed quarters and eighths in the choruses; out in the solos. A
//!   sustain pedal lane (CC 64), changed each bar.
//! - **Pad** (folder Synth): the chord held, joined across bars where it
//!   repeats; a mod wheel lane (CC 1) rising through each section.
//! - **Arp** (folder Synth): eighths up and down the chord in the
//!   choruses, the solos and the outro; a filter lane (CC 74) opening.
//!
//! Every section is its own item on each track. Each track plays the
//! built-in synth with a patch named for it, marked "awaiting pack"
//! ([`super::placeholder_chain`]).

use item::{ItemAction, ItemId};
use midi_item::{Body, CurveShape, Event, EventId, Message, MidiItem, Note, NoteId};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackAction, TrackId};

use super::harmony::{self, Chord};
use super::{Ids, Patch, placeholder_chain};

const Q: i64 = midi_item::TICKS_PER_QUARTER;
const BAR: i64 = 4 * Q;

/// What a section is, by its region's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Intro,
    Verse,
    Pre,
    Chorus,
    Solo,
    Bridge,
    Outro,
}

/// A section's kind from its region's name (`VS 1`, `PRE-CH 2`, `CH 3`, `POST-CH`, `SOLO 1`, `BD`, `IN`, `OUT`).
pub fn kind(name: &str) -> Kind {
    let name = name.to_ascii_uppercase();
    if name.starts_with("PRE") {
        Kind::Pre
    } else if name.starts_with("CH") || name.starts_with("POST") {
        Kind::Chorus
    } else if name.starts_with("VS") {
        Kind::Verse
    } else if name.starts_with("SOLO") {
        Kind::Solo
    } else if name.starts_with("BD") {
        Kind::Bridge
    } else if name.starts_with("OUT") {
        Kind::Outro
    } else {
        Kind::Intro
    }
}

/// The song's sections: its regions on the section lane within the song
/// (the orchestra's scores have regions of their own after it), in time order.
pub fn sections(project: &ProjectState) -> Vec<(String, f64, f64)> {
    let mut sections: Vec<(String, f64, f64)> = project
        .marks
        .regions()
        .iter()
        .filter(|region| region.lane == Some(1) && region.end <= harmony::SONG.1 + 1e-6)
        .map(|region| (region.name.clone(), region.start, region.end))
        .collect();
    sections.sort_by(|a, b| a.1.total_cmp(&b.1));
    sections
}

/// `chord` voiced from the first of its pitches at or above `low`: root
/// position, then up.
fn voicing(chord: Chord, low: u8) -> Vec<u8> {
    let root = low + (chord.root + 12 - low % 12) % 12;
    chord.intervals().iter().map(|step| root + step).collect()
}

/// The right hand: the triad's inversion nearest middle C to G4.
fn right_hand(chord: Chord) -> Vec<u8> {
    let mut notes = voicing(chord, 60);
    while notes.iter().max().is_some_and(|top| *top > 72) {
        let top = notes.iter().copied().max().unwrap_or(60);
        notes.retain(|note| *note != top);
        notes.insert(0, top - 12);
    }
    notes.sort_unstable();
    notes
}

/// The chords under a section, bar by bar.
fn chords_in(chords: &[Chord], start: f64, end: f64) -> Vec<Chord> {
    let first = ((start - harmony::SONG.0) / harmony::BAR).round().max(0.0) as usize;
    let bars = ((end - start) / harmony::BAR).round() as usize;
    (0..bars)
        .map(|bar| chords.get(first + bar).or(chords.last()).copied().unwrap_or(harmony::in_d_minor(2)))
        .collect()
}

/// A loudness for a beat: the section's, with the downbeat leaning in.
fn velocity(base: u8, at: i64) -> u8 {
    let beat = (at % BAR) / Q;
    let lean: u8 = match beat {
        0 => 10,
        2 => 5,
        _ => 0,
    };
    // A small, repeatable unevenness, as a hand plays.
    let wobble = ((at / (Q / 2)) * 7 % 5) as u8;
    (base + lean + wobble).min(127)
}

struct Content {
    item: MidiItem,
    next_note: u64,
    next_event: u64,
}

impl Content {
    fn new(bars: usize) -> Content {
        let mut item = MidiItem {
            length: bars as i64 * BAR,
            ..MidiItem::new()
        };
        // D minor: one flat.
        item.events.insert(
            EventId(1),
            Event {
                at: 0,
                body: Body::Key { sharps: -1, minor: true },
            },
        );
        Content {
            item,
            next_note: 1,
            next_event: 2,
        }
    }

    fn note(&mut self, start: i64, length: i64, pitch: u8, velocity: u8) {
        self.item
            .notes
            .insert(NoteId(self.next_note), Note::new(start, length.max(1), pitch, velocity.max(1)));
        self.next_note += 1;
    }

    fn controller(&mut self, at: i64, controller: u8, value: u8, shape: CurveShape) {
        let body = Body::Channel {
            channel: 0,
            message: Message::Controller { controller, value },
            shape,
        };
        self.item.events.insert(EventId(self.next_event), Event { at, body });
        self.next_event += 1;
    }
}

fn piano(kind: Kind, chords: &[Chord]) -> Option<Content> {
    let base = match kind {
        Kind::Solo => return None,
        Kind::Intro | Kind::Outro => 62,
        Kind::Bridge => 56,
        Kind::Verse => 66,
        Kind::Pre => 74,
        Kind::Chorus => 88,
    };
    let mut content = Content::new(chords.len());
    for (bar, chord) in chords.iter().enumerate() {
        let at = bar as i64 * BAR;
        let bass = voicing(*chord, 36)[0];
        let hand = right_hand(*chord);
        // The left hand: the root and its octave, held the bar.
        content.note(at, BAR - Q / 8, bass, velocity(base, at));
        content.note(at, BAR - Q / 8, bass + 12, velocity(base.saturating_sub(8), at));
        let hits: Vec<(i64, i64)> = match kind {
            Kind::Intro | Kind::Outro | Kind::Bridge => vec![(0, BAR - Q / 8)],
            Kind::Verse => vec![(0, 2 * Q - Q / 8), (2 * Q, 2 * Q - Q / 8)],
            Kind::Pre => (0..4).map(|beat| (beat * Q, Q - Q / 6)).collect(),
            // On the beat, then pushed: the "and" of two and of four.
            Kind::Chorus => vec![
                (0, Q),
                (Q, Q / 2),
                (3 * Q / 2, Q),
                (5 * Q / 2, Q / 2),
                (3 * Q, Q / 2),
                (7 * Q / 2, Q / 2),
            ],
            Kind::Solo => Vec::new(),
        };
        for (offset, length) in hits {
            for pitch in &hand {
                content.note(at + offset, length, *pitch, velocity(base, at + offset));
            }
        }
        // The pedal: up at the bar line, down just after (a change a bar).
        if bar > 0 {
            content.controller(at, 64, 0, CurveShape::Square);
        }
        content.controller(at + Q / 16, 64, 127, CurveShape::Square);
    }
    content.controller(chords.len() as i64 * BAR - Q / 8, 64, 0, CurveShape::Square);
    Some(content)
}

fn pad(kind: Kind, chords: &[Chord]) -> Option<Content> {
    let base = match kind {
        Kind::Intro | Kind::Bridge => 58,
        Kind::Verse => 52,
        Kind::Pre => 64,
        Kind::Chorus | Kind::Solo | Kind::Outro => 72,
    };
    let mut content = Content::new(chords.len());
    let mut bar = 0;
    while bar < chords.len() {
        let chord = chords[bar];
        let mut until = bar + 1;
        while until < chords.len() && chords[until] == chord {
            until += 1;
        }
        let (at, length) = (bar as i64 * BAR, (until - bar) as i64 * BAR - Q / 16);
        let mut notes = voicing(chord, 50);
        notes.push(notes[0] + 12);
        for pitch in notes {
            content.note(at, length, pitch, base);
        }
        bar = until;
    }
    // The mod wheel: from low to high through the section, a ramp.
    let end = chords.len() as i64 * BAR;
    content.controller(0, 1, 24, CurveShape::Linear);
    content.controller(end / 2, 1, 64, CurveShape::SlowStartEnd);
    content.controller(end - Q, 1, 110, CurveShape::Square);
    Some(content)
}

fn arp(kind: Kind, chords: &[Chord]) -> Option<Content> {
    let base = match kind {
        Kind::Chorus => 84,
        Kind::Solo => 76,
        Kind::Outro => 70,
        Kind::Intro | Kind::Verse | Kind::Pre | Kind::Bridge => return None,
    };
    let mut content = Content::new(chords.len());
    for (bar, chord) in chords.iter().enumerate() {
        let tones = voicing(*chord, 62);
        // Up and back: root, third, fifth, octave, fifth, third, then again.
        let pattern = [tones[0], tones[1], tones[2], tones[0] + 12, tones[2], tones[1], tones[0], tones[1]];
        for (step, pitch) in pattern.iter().enumerate() {
            let at = bar as i64 * BAR + step as i64 * Q / 2;
            content.note(at, Q / 2 - Q / 12, *pitch, velocity(base, at));
        }
    }
    // The filter opening over the section, then closing for the next.
    let end = chords.len() as i64 * BAR;
    content.controller(0, 74, 30, CurveShape::Linear);
    content.controller(end - BAR, 74, 115, CurveShape::FastEnd);
    content.controller(end - Q / 2, 74, 60, CurveShape::Square);
    Some(content)
}

/// The keys and synth tracks and their items, as the project's own actions.
pub fn actions(project: &ProjectState, chords: &[Chord], ids: &mut Ids) -> Vec<ProjectAction> {
    let mut actions: Vec<ProjectAction> = Vec::new();
    let keys = ids.track();
    actions.push(
        TrackAction::AddTrack {
            track: Track::new(keys, "Keys"),
        }
        .into(),
    );
    let piano_track = ids.track();
    actions.push(
        TrackAction::AddTrack {
            track: Track {
                parent: Some(keys),
                ..Track::new(piano_track, "Piano")
            },
        }
        .into(),
    );
    let synth = ids.track();
    actions.push(
        TrackAction::AddTrack {
            track: Track::new(synth, "Synth"),
        }
        .into(),
    );
    let pad_track = ids.track();
    actions.push(
        TrackAction::AddTrack {
            track: Track {
                parent: Some(synth),
                ..Track::new(pad_track, "Pad")
            },
        }
        .into(),
    );
    let arp_track = ids.track();
    actions.push(
        TrackAction::AddTrack {
            track: Track {
                parent: Some(synth),
                ..Track::new(arp_track, "Arp")
            },
        }
        .into(),
    );
    for (track, patch) in [(piano_track, Patch::Piano), (pad_track, Patch::Pad), (arp_track, Patch::Arp)] {
        actions.push(placeholder_chain(track, patch, ids.block()));
    }
    type Maker = fn(Kind, &[Chord]) -> Option<Content>;
    let parts: [(TrackId, Maker); 3] = [(piano_track, piano), (pad_track, pad), (arp_track, arp)];
    for (name, start, end) in sections(project) {
        let under = chords_in(chords, start, end);
        if under.is_empty() {
            continue;
        }
        for (track, part) in parts {
            if let Some(content) = part(kind(&name), &under) {
                let id: ItemId = ids.item();
                let mut item = content.item.item(id, track, start, end - start);
                item.notes = name.clone();
                actions.push(ItemAction::AddItem { item }.into());
            }
        }
    }
    actions
}
