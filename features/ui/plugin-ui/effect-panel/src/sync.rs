//! What turning Sync on or off does to a time: it stays where it was heard.
//! Off, the note's length at the tempo becomes the free time; on, the note
//! nearest to the free time plays. Whichever skin the switch is on.

use effect_face::{Edit, Face, Held, nearest_note, note_beats, tempo};

/// A time in ms that plays as a note while its switch is on.
struct Synced {
    when: &'static str,
    time: &'static str,
    note: &'static str,
}

const DELAY: [Synced; 2] = [
    Synced {
        when: delay::id::TIME_SYNC,
        time: delay::id::TIME_LEFT,
        note: delay::id::NOTE_LEFT,
    },
    Synced {
        when: delay::id::TIME_SYNC,
        time: delay::id::TIME_RIGHT,
        note: delay::id::NOTE_RIGHT,
    },
];

fn times(effect: &str) -> &'static [Synced] {
    match effect {
        "delay" => &DELAY,
        _ => &[],
    }
}

/// `edits` of a block holding `held`, with what keeps its times where a
/// switch among them would move them.
pub(crate) fn kept(face: &Face, held: &Held, mut edits: Vec<Edit>) -> Vec<Edit> {
    let schema = face.schema();
    let beat_ms = 60_000.0 / tempo(held);
    for synced in times(&schema.effect) {
        let Some(on) = edits.iter().find(|(id, _)| id == synced.when).map(|(_, to)| *to >= 0.5) else {
            continue;
        };
        let now = |id: &str| schema.value(held, id);
        if on == (now(synced.when) >= 0.5) {
            continue;
        }
        let (id, value) = if on {
            (synced.note, nearest_note(now(synced.time) / beat_ms))
        } else {
            (synced.time, note_beats(now(synced.note)) * beat_ms)
        };
        let Some(parameter) = schema.parameter(id) else { continue };
        if edits.iter().all(|(edited, _)| edited != id) {
            edits.push((id.to_owned(), parameter.clamp(value)));
        }
    }
    edits
}
