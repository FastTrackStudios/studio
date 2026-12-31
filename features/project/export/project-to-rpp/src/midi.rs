//! A MIDI item's content as REAPER's `<SOURCE MIDI>`, the way the import
//! (`rpp_to_project`'s `midi`) reads one: `E` lines of channel messages,
//! each its ticks after the one before, `<X>` blocks of text, key
//! signatures, system messages and notation, and an all-notes-off where the
//! content ends.
//!
//! What such a source has no place for, listed: a note's own expression
//! (its volume, pan, tuning… by note), and the shape between two
//! controllers. The shape is still heard: the messages it passes through
//! are written.

use std::fmt::Write as _;

use base64::Engine as _;
use midi_item::{Body, CurveShape, Message, MidiItem, TICKS_PER_QUARTER, TextKind};
use timebase::Ruler;

/// How finely a curve between two controllers is written, in ticks.
const CURVE_STEP: i64 = TICKS_PER_QUARTER / 32;

/// One line of the source: where, its order among those there (a note ends
/// before the next begins), and what follows the ticks.
struct Line {
    at: i64,
    order: u8,
    what: What,
}

enum What {
    Message { bytes: [u8; 3], length: usize, muted: bool },
    Block(Vec<u8>),
}

fn channel(status: u8, channel: u8, data: &[u8]) -> What {
    let mut bytes = [status | (channel & 0x0f), 0, 0];
    for (to, from) in bytes[1..].iter_mut().zip(data) {
        *to = from & 0x7f;
    }
    What::Message {
        bytes,
        length: 1 + data.len(),
        muted: false,
    }
}

fn message(on: u8, message: Message) -> What {
    match message {
        Message::Controller { controller, value } => channel(0xb0, on, &[controller, value]),
        Message::Program { program } => channel(0xc0, on, &[program]),
        Message::ChannelPressure { pressure } => channel(0xd0, on, &[pressure]),
        Message::PolyPressure { note, pressure } => channel(0xa0, on, &[note, pressure]),
        Message::PitchBend { value } => {
            let raw = (i32::from(value) + 8192).clamp(0, 16383);
            channel(0xe0, on, &[(raw & 0x7f) as u8, (raw >> 7) as u8])
        }
    }
}

/// What a MIDI source has no place for, in `content`: how many notes'
/// expressions, and how many shaped controllers.
pub(crate) fn unwritten(content: &MidiItem) -> (usize, usize) {
    let count = |of: fn(&Body) -> bool| content.events.values().filter(|event| of(&event.body)).count();
    (
        count(|body| matches!(body, Body::Expression { .. })),
        count(|body| matches!(body, Body::Channel { shape, .. } if *shape != CurveShape::Square)),
    )
}

/// `content` as a `<SOURCE MIDI>` block, sharing its events with whatever
/// has the same `pool`.
pub(crate) fn source(content: &MidiItem, ruler: Ruler, pool: Option<&str>) -> String {
    let mut lines: Vec<Line> = Vec::new();
    let mut add = |at: i64, order: u8, what: What| lines.push(Line { at, order, what });
    for note in content.notes.values() {
        for (at, order, status, value) in [(note.start, 3, 0x90, note.velocity), (note.end(), 0, 0x80, note.release)] {
            let mut on_or_off = channel(status, note.channel, &[note.pitch, value]);
            if let What::Message { muted, .. } = &mut on_or_off {
                *muted = note.muted;
            }
            add(at, order, on_or_off);
        }
    }
    for event in content.events.values() {
        let what = match &event.body {
            Body::Channel { channel, message: of, .. } => message(*channel, *of),
            Body::Sysex { bytes } => What::Block(bytes.clone()),
            Body::Text { kind, text } => What::Block([&[0xff, kind.meta_type()], text.as_bytes()].concat()),
            Body::Key { sharps, minor } => What::Block(vec![0xff, 0x59, *sharps as u8, u8::from(*minor)]),
            // Notation is written with the notes' own, below.
            Body::Expression { .. } | Body::Notation { .. } => continue,
        };
        add(event.at, 1, what);
    }
    for (at, on, of) in content.curved(CURVE_STEP) {
        add(at, 1, message(on, of));
    }
    for (at, text) in rpp_to_project::reaper_notation(content) {
        let kind = TextKind::Notation.meta_type();
        add(at, 2, What::Block([&[0xff, kind], text.as_bytes()].concat()));
    }
    lines.sort_by_key(|line| (line.at, line.order));
    if content.length > 0 {
        let last = lines.last().map_or(0, |line| line.at);
        lines.push(Line {
            at: content.length.max(last),
            order: 4,
            what: channel(0xb0, 0, &[0x7b, 0]),
        });
    }

    let mut text = format!("      <SOURCE MIDI\n        HASDATA 1 {TICKS_PER_QUARTER} QN\n");
    if let Some(pool) = pool {
        let _ = writeln!(text, "        POOLEDEVTS {pool}");
    }
    let mut at = 0;
    for line in lines {
        let delta = line.at - at;
        at = line.at;
        match line.what {
            What::Message { bytes, length, muted } => {
                let _ = write!(text, "        {} {delta}", if muted { "Em" } else { "E" });
                for byte in &bytes[..length] {
                    let _ = write!(text, " {byte:02x}");
                }
                text.push('\n');
            }
            What::Block(bytes) => {
                let _ = writeln!(text, "        <X {delta} 0");
                let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
                for line in encoded.as_bytes().chunks(crate::effects::LINE) {
                    let _ = writeln!(text, "          {}", String::from_utf8_lossy(line));
                }
                text.push_str("        >\n");
            }
        }
    }
    if let Ruler::Own { bpm, signature } = ruler {
        let _ = writeln!(text, "        IGNTEMPO 1 {bpm} {} {}", signature.numerator, signature.denominator);
    }
    text.push_str("      >\n");
    text
}
