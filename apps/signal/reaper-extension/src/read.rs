//! A REAPER track's MIDI items and the project's tempo markers, as read
//! through the API, to the `NotesTimeline` a plug-in reads. Pure: the values
//! come in plain, so every rule is tested without REAPER.
//!
//! What REAPER plays of a track is what the timeline holds:
//! - a muted item, a muted note or controller plays nothing;
//! - a note plays from inside its item: one starting before the item's start
//!   or at its end plays nothing, one running past its end stops there;
//! - a controller plays from inside its item;
//! - a looped item (`B_LOOPSRC`, longer than its source) plays its source's
//!   notes and controllers again every source length, as far as it reaches.

use clap_extensions::timeline::{Control, Tempo, TempoShape};
use clap_extensions::timeline_notes::{NotesTimeline, TimelineCtrl, TimelineNote, seconds_at};

/// A note of an item's active take, in project time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Note {
    pub start_qn: f64,
    pub end_qn: f64,
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// 0..15.
    pub channel: u8,
    pub key: u8,
    pub velocity: u8,
    pub muted: bool,
}

/// A channel message of an item's active take, in project time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ctrl {
    pub qn: f64,
    pub seconds: f64,
    pub channel: u8,
    pub control: Control,
    pub muted: bool,
}

/// A MIDI item on the track: where it plays, and its take's events.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub start_qn: f64,
    pub end_qn: f64,
    pub muted: bool,
    /// Looped: the source's length in project QN, its notes played again
    /// every that much. `None`: played once.
    pub repeat_qn: Option<f64>,
    pub notes: Vec<Note>,
    pub ctrls: Vec<Ctrl>,
}

/// A tempo/time-signature marker (`GetTempoTimeSigMarker`): its time
/// signature is 0 where the marker leaves it unchanged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marker {
    pub qn: f64,
    pub seconds: f64,
    pub bpm: f64,
    pub numerator: i32,
    pub denominator: i32,
    /// Ramps linearly to the next marker's tempo.
    pub linear: bool,
}

/// A channel message (`MIDI_GetCC`'s `chanmsg`, `msg2`, `msg3`) as the
/// timeline's control; `None` for what isn't one (sysex, text).
#[must_use]
pub fn control_of(chanmsg: i32, msg2: i32, msg3: i32) -> Option<Control> {
    let byte = |v: i32| u8::try_from(v.clamp(0, 127)).unwrap_or(0);
    Some(match chanmsg & 0xF0 {
        0xB0 => Control::Cc {
            controller: byte(msg2),
            value: byte(msg3),
        },
        0xE0 => Control::PitchBend((u16::from(byte(msg3)) << 7) | u16::from(byte(msg2))),
        0xD0 => Control::ChannelPressure(byte(msg2)),
        0xA0 => Control::PolyPressure {
            key: byte(msg2),
            value: byte(msg3),
        },
        0xC0 => Control::Program(byte(msg2)),
        _ => return None,
    })
}

/// The project's tempo map, as the timeline carries it: the first point at
/// QN 0 (the project's tempo, `master_bpm`, before the first marker), a
/// marker's unchanged time signature carried from the one before.
#[must_use]
pub fn tempo_of(markers: &[Marker], master_bpm: f64) -> Vec<Tempo> {
    let mut tempo: Vec<Tempo> = Vec::with_capacity(markers.len() + 1);
    let (mut numerator, mut denominator) = (4u16, 4u16);
    if markers.first().is_none_or(|m| m.qn > 1e-9) {
        tempo.push(Tempo {
            qn: 0.0,
            seconds: 0.0,
            bpm: master_bpm,
            numerator,
            denominator,
            shape: TempoShape::Step,
        });
    }
    for m in markers {
        if m.numerator > 0 && m.denominator > 0 {
            numerator = u16::try_from(m.numerator).unwrap_or(4);
            denominator = u16::try_from(m.denominator).unwrap_or(4);
        }
        tempo.push(Tempo {
            qn: m.qn,
            seconds: m.seconds,
            bpm: m.bpm,
            numerator,
            denominator,
            shape: if m.linear { TempoShape::Ramp } else { TempoShape::Step },
        });
    }
    tempo
}

/// What the track plays: its items' notes and controllers, sorted, with the
/// tempo map and the loop. `revision` is the caller's.
#[must_use]
pub fn timeline_of(items: &[Item], tempo: Vec<Tempo>, loop_qn: Option<(f64, f64)>, revision: u64) -> NotesTimeline {
    let mut notes = Vec::new();
    let mut ctrls = Vec::new();
    for item in items.iter().filter(|i| !i.muted) {
        let inside = |qn: f64| qn >= item.start_qn - 1e-9 && qn < item.end_qn - 1e-9;
        // Each pass of a looped item: the source's events shifted by whole
        // periods, from the one that reaches the item's start to its end.
        let passes: Vec<f64> = match item.repeat_qn.filter(|p| *p > 1e-9) {
            Some(period) => {
                let earliest = item
                    .notes
                    .iter()
                    .map(|n| n.start_qn)
                    .chain(item.ctrls.iter().map(|c| c.qn))
                    .fold(item.start_qn, f64::min);
                let count = ((item.end_qn - earliest) / period).ceil().max(1.0) as usize;
                (0..count).map(|k| k as f64 * period).collect()
            }
            None => vec![0.0],
        };
        for &shift in &passes {
            let at = |qn: f64, seconds: f64| if shift == 0.0 { seconds } else { seconds_at(&tempo, qn) };
            for n in item.notes.iter().filter(|n| !n.muted && inside(n.start_qn + shift)) {
                let (start_qn, end_qn) = (n.start_qn + shift, n.end_qn + shift);
                let cut = end_qn > item.end_qn;
                let end = end_qn.min(item.end_qn);
                notes.push(TimelineNote {
                    start_qn,
                    end_qn: end,
                    start_seconds: at(start_qn, n.start_seconds),
                    end_seconds: if cut || shift != 0.0 {
                        seconds_at_or(&tempo, end, n, start_qn)
                    } else {
                        n.end_seconds
                    },
                    note_id: -1,
                    port: 0,
                    channel: n.channel & 0x0F,
                    key: n.key & 0x7F,
                    velocity: n.velocity.clamp(1, 127),
                    release_velocity: 64,
                    articulation: None,
                });
            }
            for c in item.ctrls.iter().filter(|c| !c.muted && inside(c.qn + shift)) {
                let qn = c.qn + shift;
                ctrls.push(TimelineCtrl {
                    qn,
                    seconds: at(qn, c.seconds),
                    port: 0,
                    channel: c.channel & 0x0F,
                    control: c.control,
                });
            }
        }
    }
    notes.sort_by(|a, b| {
        a.start_qn
            .total_cmp(&b.start_qn)
            .then(a.key.cmp(&b.key))
            .then(a.channel.cmp(&b.channel))
    });
    ctrls.sort_by(|a, b| a.qn.total_cmp(&b.qn));
    let end_qn = notes.iter().map(|n| n.end_qn).fold(0.0, f64::max);
    NotesTimeline {
        revision,
        from_qn: f64::NEG_INFINITY,
        to_qn: f64::INFINITY,
        end_qn,
        loop_qn,
        processed: true,
        notes,
        ctrls,
        expressions: Vec::new(),
        tempo,
        regions: Vec::new(),
        articulations: Vec::new(),
    }
}

/// Seconds at `qn` on the tempo map; with no map, from the note's own rate
/// (its seconds per QN as REAPER gave them).
fn seconds_at_or(tempo: &[Tempo], qn: f64, note: &Note, start_qn: f64) -> f64 {
    if tempo.is_empty() {
        let per_qn = (note.end_seconds - note.start_seconds) / (note.end_qn - note.start_qn).max(1e-12);
        note.start_seconds + (qn - start_qn) * per_qn
    } else {
        seconds_at(tempo, qn)
    }
}
