//! What turning Sync on or off does to a time: it stays where it was heard.
//! Off, the note's length at the tempo becomes the free time; on, the note
//! nearest to the free time plays. Whichever skin the switch is on.

use effect_face::{Edit, Face, Held, nearest_note, note_beats, tempo};

/// A time that plays as a note while its switch says so.
struct Synced {
    when: &'static str,
    /// The switch's place for the free time, and for the note.
    free: f64,
    notes: f64,
    time: &'static str,
    note: &'static str,
    /// The time's own unit, in ms.
    unit_ms: f64,
}

/// A time in ms with a switch that is off or on.
const fn switched(when: &'static str, time: &'static str, note: &'static str) -> Synced {
    Synced {
        when,
        free: 0.0,
        notes: 1.0,
        time,
        note,
        unit_ms: 1.0,
    }
}

const DELAY: [Synced; 2] = [
    switched(delay::id::TIME_SYNC, delay::id::TIME_LEFT, delay::id::NOTE_LEFT),
    switched(delay::id::TIME_SYNC, delay::id::TIME_RIGHT, delay::id::NOTE_RIGHT),
];

const REVERB: [Synced; 3] = [
    switched(reverb::id::PREDELAY_SYNC, reverb::id::PREDELAY, reverb::id::PREDELAY_NOTE),
    switched(reverb::id::GATE_SYNC, reverb::id::GATE_HOLD, reverb::id::GATE_NOTE),
    // A share of the space (0), a time (1) or a note (2).
    Synced {
        when: reverb::id::DECAY_MODE,
        free: 1.0,
        notes: 2.0,
        time: reverb::id::DECAY_TIME,
        note: reverb::id::DECAY_NOTE,
        unit_ms: 1000.0,
    },
];

fn times(effect: &str) -> &'static [Synced] {
    match effect {
        "delay" => &DELAY,
        "reverb" => &REVERB,
        _ => &[],
    }
}

/// `edits` of a block holding `held`, with what keeps its times where a
/// switch among them would move them.
pub(crate) fn kept(face: &Face, held: &Held, mut edits: Vec<Edit>) -> Vec<Edit> {
    let schema = face.schema();
    let beat_ms = 60_000.0 / tempo(held);
    for synced in times(&schema.effect) {
        let Some((_, to)) = edits.iter().find(|(id, _)| id == synced.when) else {
            continue;
        };
        let now = |id: &str| schema.value(held, id);
        let unit = beat_ms / synced.unit_ms;
        let (from, to) = (now(synced.when).round(), to.round());
        let (id, value) = if (from, to) == (synced.free, synced.notes) {
            (synced.note, nearest_note(now(synced.time) / unit))
        } else if (from, to) == (synced.notes, synced.free) {
            (synced.time, note_beats(now(synced.note)) * unit)
        } else {
            continue;
        };
        let Some(parameter) = schema.parameter(id) else { continue };
        if edits.iter().all(|(edited, _)| edited != id) {
            edits.push((id.to_owned(), parameter.clamp(value)));
        }
    }
    edits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reverbs_times_stay_where_they_were_heard() {
        let library = crate::tests::library();
        let pro = library.pro("reverb").expect("the reverb's Pro");
        let held = |of: &[(&str, f64)]| -> Held {
            of.iter()
                .chain(&[(effect_face::TEMPO, 120.0)])
                .map(|(id, v)| ((*id).to_owned(), *v))
                .collect()
        };
        let set = |of: &[(&str, f64)], id: &str, to: f64| kept(&pro.face, &held(of), vec![(id.to_owned(), to)]);
        // An eighth at 120, and back.
        assert_eq!(
            set(&[("pre_sync", 1.0), ("pre_div", 9.0)], "pre_sync", 0.0),
            [("pre_sync".into(), 0.0), ("predelay".into(), 250.0)]
        );
        assert_eq!(
            set(&[("predelay", 260.0)], "pre_sync", 1.0),
            [("pre_sync".into(), 1.0), ("pre_div".into(), 9.0)]
        );
        // A half note's decay is a second; from a share there is no time to keep.
        assert_eq!(
            set(&[("decay_mode", 2.0), ("decay_div", 3.0)], "decay_mode", 1.0),
            [("decay_mode".into(), 1.0), ("decay_time".into(), 1.0)]
        );
        assert_eq!(
            set(&[("decay_mode", 1.0), ("decay_time", 1.9)], "decay_mode", 2.0),
            [("decay_mode".into(), 2.0), ("decay_div".into(), 0.0)]
        );
        assert_eq!(set(&[], "decay_mode", 2.0), [("decay_mode".into(), 2.0)]);
    }
}
