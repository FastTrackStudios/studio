//! What a track's MIDI came to: the notes and controllers played in one
//! pass, in project seconds, and the content they make, moved to the grid
//! when the song says so.

use std::collections::BTreeMap;

use midi_item::{Body, Event, EventId, Lane, Message, MidiItem, Note, NoteId, TICKS_PER_QUARTER, tools, tools::Grid};
use mixer::Input;
use recording::{InputQuantize, Take};
use tempo_map::TempoMap;
use time::{Beats, Seconds};

use crate::{Armed, StopContext, writer::Written};

/// A note as it was played.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Struck {
    start: f64,
    end: f64,
    channel: u8,
    pitch: u8,
    velocity: u8,
}

/// What was played in one pass, project seconds.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Played {
    notes: Vec<Struck>,
    /// Controllers, bends, pressure and programs: the channel, and what.
    messages: Vec<(f64, u8, Message)>,
}

/// The project's tick at `seconds`.
pub(crate) fn tick_at(tempo: &TempoMap, seconds: f64) -> i64 {
    (tempo.beats_at(Seconds(seconds)).0 * TICKS_PER_QUARTER as f64).round() as i64
}

/// When the project's `tick` is.
fn seconds_of(tempo: &TempoMap, tick: i64) -> f64 {
    tempo.seconds_at(Beats(tick as f64 / TICKS_PER_QUARTER as f64)).0
}

/// A channel message other than a note's, as a MIDI item holds it.
fn message([status, first, second]: [u8; 3]) -> Option<Message> {
    let (lane, value) = match status & 0xf0 {
        0xa0 => (Lane::PolyPressure(first), i32::from(second)),
        // Channel mode messages (all notes off…) aren't playing.
        0xb0 if first < 120 => (Lane::Controller(first), i32::from(second)),
        0xc0 => (Lane::Program, i32::from(first)),
        0xd0 => (Lane::ChannelPressure, i32::from(first)),
        0xe0 => (Lane::PitchBend, (i32::from(second) << 7 | i32::from(first)) - 8192),
        _ => return None,
    };
    lane.message(value)
}

impl Played {
    /// What `take`'s track heard in its pass: each note-on ended by its
    /// note-off (or the pass's end, or the same key struck again), from the
    /// device and on the channel (1 to 16) the track listens to. Played to
    /// what was heard, it's moved earlier by how late that came out, as
    /// audio is.
    pub fn of(written: &Written, take: &Take, context: &StopContext<'_>, rate: u32, midi: &[Armed]) -> Played {
        let listens = midi.iter().find(|armed| armed.track == take.track);
        let (device, channel) = match listens.map(|armed| armed.input) {
            Some(Input::Midi { device, channel }) => (device, channel),
            _ => (None, None),
        };
        // The slot the take is of: its device's as it started, or since it came.
        let from_slot = device.and_then(|device| {
            let armed = listens?;
            armed.midi_slot.or_else(|| (context.midi_slot)(device, armed.port.as_ref()))
        });
        let wanted = |slot: u16, status: u8| {
            (device.is_none() || from_slot == Some(slot)) && channel.is_none_or(|channel| (status & 0x0f) + 1 == channel)
        };
        // The pass's frames among all that were recorded.
        let pass = (take.pass as usize).saturating_sub(1);
        let before: u64 = written.passes.iter().take(pass).map(|run| run.frames).sum();
        let lasts = written.passes.get(pass).map_or(0, |run| run.frames) as i64;
        let late = i64::from(context.compensation.output_frames) + i64::from(context.compensation.manual_frames);
        let into = |frame: i64| {
            let into = frame - late - before as i64;
            // Struck a little before the first pass began, for its first beat.
            let into = if pass == 0 { into.max(0) } else { into };
            (0..lasts).contains(&into).then_some(into)
        };
        let mut played = Played::default();
        let mut held: BTreeMap<(u8, u8), (f64, u8)> = BTreeMap::new();
        let struck = |(channel, pitch): (u8, u8), (start, velocity): (f64, u8), end: f64| Struck {
            start,
            end,
            channel,
            pitch,
            velocity,
        };
        for (frame, slot, bytes) in written.midi.iter().copied() {
            let [status, pitch, velocity] = bytes;
            let Some(into) = into(frame).filter(|_| wanted(slot, status)) else {
                continue;
            };
            let at = take.position + into as f64 / f64::from(rate.max(1));
            let key = (status & 0x0f, pitch);
            match status & 0xf0 {
                0x90 if velocity > 0 => {
                    if let Some(started) = held.insert(key, (at, velocity)) {
                        played.notes.push(struck(key, started, at));
                    }
                }
                0x80 | 0x90 => {
                    if let Some(started) = held.remove(&key) {
                        played.notes.push(struck(key, started, at));
                    }
                }
                _ => played.messages.extend(message(bytes).map(|message| (at, status & 0x0f, message))),
            }
        }
        for (key, started) in held {
            played.notes.push(struck(key, started, take.position + take.length));
        }
        played
    }

    /// It as an item's content: `place` is the content's tick at one of the
    /// project's. With `quantize`, each note starts on that grid of the
    /// project's bars, as long as it was, and says when it was played. One
    /// the grid puts at `end` or after isn't heard there: it goes round to
    /// `again` (a loop's start), or stays where it was played.
    pub fn content(
        &self,
        tempo: &TempoMap,
        place: &dyn Fn(i64) -> i64,
        quantize: Option<InputQuantize>,
        (end, again): (i64, Option<i64>),
    ) -> MidiItem {
        let mut content = MidiItem::new();
        for (n, note) in self.notes.iter().enumerate() {
            let id = NoteId(n as u64);
            let (from, to) = (tick_at(tempo, note.start), tick_at(tempo, note.end));
            let written = quantize.map_or(from, |quantize| {
                let grid = Grid {
                    division: quantize.grid.max(1),
                    offset: 0,
                    swing: quantize.swing,
                };
                let on = tools::pulled(from, grid.nearest(from).0, quantize.strength, 0, 0);
                if on >= end { again.unwrap_or(from) } else { on }
            });
            let (played, written) = (place(from), place(written).max(0));
            let mut made = Note::new(written, (place(to) - played).max(1), note.pitch, note.velocity);
            made.channel = note.channel;
            content.notes.insert(id, made);
            let by = played - written;
            content.mark_played(id, (by != 0).then_some((by, by)));
        }
        for (n, (at, channel, message)) in self.messages.iter().enumerate() {
            let body = Body::Channel {
                channel: *channel,
                message: *message,
                shape: midi_item::CurveShape::Square,
            };
            let at = place(tick_at(tempo, *at)).max(0);
            content.events.insert(EventId(n as u64), Event { at, body });
        }
        content
    }
}

/// The content tick of `item` at one of the project's; none for an item
/// measured in seconds.
pub(crate) fn ticks_in(item: &item::Item, tempo: &TempoMap) -> Option<impl Fn(i64) -> i64> {
    let placed = item.placed(timebase::Timebase::Time);
    placed.content_beats_at(tempo, Seconds(item.position))?;
    let tempo = tempo.clone();
    Some(move |tick: i64| {
        let beats = placed.content_beats_at(&tempo, Seconds(seconds_of(&tempo, tick)));
        (beats.map_or(0.0, |beats| beats.0) * TICKS_PER_QUARTER as f64).round() as i64
    })
}
