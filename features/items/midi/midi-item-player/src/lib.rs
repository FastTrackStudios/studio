//! Plays one track's MIDI items, to the frame.
//!
//! A controller/processor pair, as `audio-item-player` is. The
//! **controller** follows the project: given a track's MIDI items and the
//! song ([`item::Song`]: its tempo map and timebases, as values), it works
//! out a [`Schedule`] on the control side, every message on the timeline
//! frame it plays on, and publishes it. Ticks become frames there, through
//! each item's timebase and ruler ([`timebase::Placed::time_of_content_beats`]),
//! so a tempo change inside an item is the tempo map's business and the
//! processor never counts beats. The **processor** follows the transport's
//! [`Timeline`] port and sends each message on its frame. It never reads the
//! document and never allocates, frees, locks or waits.
//!
//! **Chasing.** Starting to play, a seek and a loop going round start every
//! note under the new place on its first frame, at its own velocity, as
//! REAPER does with "chase MIDI note-ons". An edit doesn't: a note muted and
//! unmuted while the playhead is inside it waits for its next start. The
//! patch, controllers, pedal, pressure and pitch bend are sent as they are
//! there too, those that differ from what was last sent. Each of them can be
//! left out ([`midi_item::Chase`], which comes with the items).
//!
//! **No note is left hanging.** The schedule ends every note at the item's
//! end (and at the end of a looped item's content, each time round). The
//! processor keeps which notes it has started (a fixed bit set) and ends
//! every one on the first frame of a run that isn't where the last one left
//! off: a stop, a seek, a loop going round. When the schedule changes while
//! notes sound, a note the new schedule still holds under the playhead
//! carries on, and any other (muted, removed, moved away) is ended at once.
//!
//! **What fits in a 3-byte event** (`foundation/midi`): notes, controllers,
//! pitch bend, program change, channel and poly pressure. **Not carried**:
//! sysex (any length) and note expression (a note id, a dimension and an
//! `f64`), which need a wider event; text and key events, which are meta
//! events no instrument is sent. A program change and channel pressure use
//! two of the three bytes; the third is 0.
//!
//! **Played by hand.** Notes heard while an item is edited ([`ItemPlayer::hear`])
//! go out beside the song's, playing or not ([`by_hand`]).
//!
//! **Not yet:** a MIDI item's rate other than through its
//! ruler (an item played at rate 2 plays its content twice as fast, as
//! `Placed` says); pooled content.

mod by_hand;
mod timeline;
mod turns;

pub use crate::timeline::timeline;
use std::sync::{Arc, atomic::AtomicBool};

use item::{Item, ItemPlayer, KindPlayer, Song};
use midi::{Midi, MidiEvent, Turn};
use midi_item::{Body, Message, MidiItem, TICKS_PER_QUARTER};
use processor::{Inputs, Outputs, Port, Processor};
use time::{Beats, Block, SampleRate, Seconds};
use timebase::{Placed, Ruler};
use transport::{Follow, Timeline};

/// One message on a frame of the timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timed {
    /// The timeline frame it plays on.
    pub frame: i64,
    pub bytes: [u8; 3],
    /// A note-on's turn among alternate recordings.
    pub turn: Option<Turn>,
}

/// One note's place on the timeline: from its first frame to the frame its
/// note-off is sent on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: i64,
    pub end: i64,
    pub channel: u8,
    pub pitch: u8,
    /// Its note-on's velocity, for starting it partway through (chasing).
    pub velocity: u8,
    /// Which note of which item, on which lap: what a timeline names it by.
    pub source: NoteSource,
    /// Which of a drum's alternate recordings it plays: from the notes
    /// around it, so the same wherever playing starts.
    pub turn: Turn,
    /// Its start in microseconds, the same at every rate.
    pub(crate) micros: i64,
}

/// Where a scheduled note comes from: its item, its id in the item, and the
/// lap of a looped item (0 otherwise). The same note, edited, keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct NoteSource {
    pub item: u64,
    pub note: u64,
    pub lap: i64,
}

/// One note's expression on the schedule: at `frame`, on the note `source`
/// names.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduledExpression {
    pub frame: i64,
    pub source: NoteSource,
    pub dimension: midi_item::Dimension,
    pub value: f64,
}

/// What the processor plays: every message in the order it's sent (by
/// frame; on one frame note-offs first, then other channel messages, then
/// note-ons, so a note repeated on the frame another ends restarts), and
/// every note's span, by start.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Schedule {
    pub events: Vec<Timed>,
    pub notes: Vec<Span>,
    /// The notes' expressions, by frame (a hosted plug-in's timeline reads
    /// them; the player sends MIDI 1.0 and has no place for them).
    pub expressions: Vec<ScheduledExpression>,
    /// Each note's articulation, as its notation names it (`staccato`…):
    /// what a timeline gives as its typed articulation.
    pub articulations: std::collections::BTreeMap<(u64, u64), String>,
    /// What's sent as it is where playing starts in the middle.
    pub chase: midi_item::Chase,
}

impl Schedule {
    /// The notes under `at` that started before it: what a jump to `at`
    /// starts (chasing). Real-time safe; looks at every note that starts
    /// before `at`, so it costs what the song holds up to there, once a jump.
    fn under(&self, at: i64) -> impl Iterator<Item = &Span> {
        let started = self.notes.partition_point(|span| span.start < at);
        self.notes[..started].iter().filter(move |span| span.end > at)
    }

    /// Whether a note on `channel` and `pitch` that started before `at` is
    /// still meant to sound on `at`: one of its spans holds it, and the
    /// span's note-off is still to come.
    fn holds(&self, channel: u8, pitch: u8, at: i64) -> bool {
        let started = self.notes.partition_point(|span| span.start < at);
        self.notes[..started]
            .iter()
            .any(|span| span.channel == channel && span.pitch == pitch && span.end >= at)
    }

    /// The messages before `at`, the last first. Real-time safe.
    fn back_from(&self, at: i64) -> impl Iterator<Item = [u8; 3]> {
        let before = self.events.partition_point(|event| event.frame < at);
        self.events[..before].iter().rev().map(|event| event.bytes)
    }

    /// Whether `channel`'s sustain pedal is down on `at`.
    fn pedal_down(&self, channel: u8, at: i64) -> bool {
        self.back_from(at)
            .find(|bytes| bytes[..2] == [0xb0 | channel, SUSTAIN])
            .is_some_and(|bytes| bytes[2] > 0)
    }

    /// How the messages before `at` leave the channels. Real-time safe;
    /// costs what [`under`](Self::under) does. Only what `chase` says.
    fn left(&self, at: i64, chase: midi_item::Chase) -> Channels {
        let mut left = Channels::UNSAID;
        for [status, one, two] in self.back_from(at) {
            let channel = usize::from(status & 0x0f);
            let (said, value) = match status & 0xf0 {
                0xb0 if one == SUSTAIN && !chase.pedal => continue,
                0xb0 if one != SUSTAIN && !chase.controllers => continue,
                0xc0 if !chase.program => continue,
                0xd0 if !chase.pressure => continue,
                0xe0 if !chase.bend => continue,
                0xb0 => (&mut left.controllers[channel][usize::from(one)], two),
                0xc0 => (&mut left.programs[channel], one),
                0xd0 => (&mut left.pressures[channel], one),
                0xe0 if left.bends[channel].is_none() => {
                    left.bends[channel] = Some([one, two]);
                    continue;
                }
                _ => continue,
            };
            // Looking back, the first found is the last sent.
            if *said == UNSAID {
                *said = value;
            }
        }
        left
    }
}

/// How close together a controller's curve sends its values, ticks: about
/// 5 ms at 120 bpm.
const CURVE_STEP: i64 = 10;

/// No value: a message's are 0 to 127.
const UNSAID: u8 = 0xff;

/// What was last said on each channel: its controllers, program, pressure
/// and bend.
#[derive(Debug, Clone)]
struct Channels {
    controllers: [[u8; 128]; 16],
    programs: [u8; 16],
    pressures: [u8; 16],
    bends: [Option<[u8; 2]>; 16],
}

impl Channels {
    const UNSAID: Channels = Channels {
        controllers: [[UNSAID; 128]; 16],
        programs: [UNSAID; 16],
        pressures: [UNSAID; 16],
        bends: [None; 16],
    };

    /// `bytes` was sent.
    fn say(&mut self, bytes: [u8; 3]) {
        let channel = usize::from(bytes[0] & 0x0f);
        match bytes[0] & 0xf0 {
            0xb0 => {
                self.controllers[channel][usize::from(bytes[1])] = bytes[2];
                // A bank is taken up by the program after it.
                if matches!(bytes[1], 0 | 32) {
                    self.programs[channel] = UNSAID;
                }
            }
            0xc0 => self.programs[channel] = bytes[1],
            0xd0 => self.pressures[channel] = bytes[1],
            0xe0 => self.bends[channel] = Some([bytes[1], bytes[2]]),
            _ => {}
        }
    }

    /// Send the controllers, programs and pressures that `said` has otherwise, a
    /// channel's controllers before its program, as a bank is chosen first;
    /// whether `send` had room for all of them. Real-time safe.
    fn catch_up(&self, said: &mut Channels, mut send: impl FnMut([u8; 3]) -> bool) -> bool {
        let mut say = |bytes, said: &mut Channels| {
            let sent = send(bytes);
            if sent {
                said.say(bytes);
            }
            sent
        };
        for channel in 0..16_u8 {
            let at = usize::from(channel);
            for controller in (0..128_u8).filter(|controller| stays(*controller)) {
                let value = self.controllers[at][usize::from(controller)];
                let other = value != UNSAID && value != said.controllers[at][usize::from(controller)];
                if other && !say([0xb0 | channel, controller, value], said) {
                    return false;
                }
            }
            let other = self.programs[at] != UNSAID && self.programs[at] != said.programs[at];
            if other && !say([0xc0 | channel, self.programs[at], 0], said) {
                return false;
            }
            let other = self.pressures[at] != UNSAID && self.pressures[at] != said.pressures[at];
            if other && !say([0xd0 | channel, self.pressures[at], 0], said) {
                return false;
            }
        }
        true
    }
}

/// Whether `controller` is a value that stays: not one that acts as it's
/// sent, or means something only after another (parameter numbers and their
/// data, and the channel modes), nor the pedal, which has its own.
fn stays(controller: u8) -> bool {
    !matches!(controller, 6 | 38 | SUSTAIN | 96..=101 | 120..)
}

/// The order of messages on one frame.
fn rank(bytes: [u8; 3]) -> u8 {
    match bytes[0] & 0xf0 {
        0x80 => 0,
        0x90 => 2,
        _ => 1,
    }
}

/// The three bytes of a channel message.
fn message_bytes(channel: u8, message: Message) -> [u8; 3] {
    let channel = channel & 0x0f;
    match message {
        Message::Controller { controller, value } => [0xb0 | channel, controller & 0x7f, value & 0x7f],
        Message::PitchBend { value } => {
            let bend = (i32::from(value) + 8192).clamp(0, 16_383) as u16;
            [0xe0 | channel, (bend & 0x7f) as u8, (bend >> 7) as u8]
        }
        Message::Program { program } => [0xc0 | channel, program & 0x7f, 0],
        Message::ChannelPressure { pressure } => [0xd0 | channel, pressure & 0x7f, 0],
        Message::PolyPressure { note, pressure } => [0xa0 | channel, note & 0x7f, pressure & 0x7f],
    }
}

/// The schedule for one track's MIDI items, on `song` at `rate`. Muted items
/// and muted notes play nothing; anything outside its item is cut at the
/// item's edges (a note that starts before its item isn't played; one that
/// runs past it ends with it).
pub fn schedule(items: &[&Item], song: &Song<'_>, rate: SampleRate) -> Schedule {
    schedule_with(items, song, rate, |item| MidiItem::of(item).map(std::sync::Arc::new))
}

/// [`schedule`], each item's content as `content` gives it (decoded, or
/// kept from before).
fn schedule_with(
    items: &[&Item],
    song: &Song<'_>,
    rate: SampleRate,
    mut content: impl FnMut(&Item) -> Option<std::sync::Arc<MidiItem>>,
) -> Schedule {
    let mut schedule = Schedule {
        chase: items.first().map_or_else(Default::default, |item| midi_item::Chase::of(&item.data)),
        ..Schedule::default()
    };
    let mut left_down = Vec::new();
    for item in items.iter().filter(|item| !item.muted) {
        if let Some(content) = content(item) {
            add_item(&mut schedule, item, &content, song, rate, &mut left_down);
        }
    }
    lift_left_down(&mut schedule, items, rate, &left_down);
    schedule.notes.sort_by_key(|span| span.start);
    turns::give(&mut schedule.notes);
    schedule.events.extend(schedule.notes.iter().map(|note| Timed {
        frame: note.start,
        bytes: MidiEvent::note_on(0, note.channel, note.pitch, note.velocity).bytes,
        turn: Some(note.turn),
    }));
    schedule.events.sort_by_key(|event| (event.frame, rank(event.bytes)));
    schedule.expressions.sort_by_key(|expression| expression.frame);
    schedule
}

/// The pedals `left_down` at their item's end (channel, frame) lifted: there,
/// or, where other items go on (one cut in two holds it over the cut), where
/// the last of them ends, unless one of them moves it first.
fn lift_left_down(schedule: &mut Schedule, items: &[&Item], rate: SampleRate, left_down: &[(u8, i64)]) {
    let frame = |seconds: f64| rate.samples(Seconds(seconds)).0;
    let mut spans: Vec<(i64, i64)> = items
        .iter()
        .filter(|item| !item.muted)
        .map(|item| (frame(item.position), frame(item.end())))
        .collect();
    spans.sort_unstable();
    for &(channel, from) in left_down {
        // A frame apart is a cut's rounding.
        let over = spans
            .iter()
            .fold(from, |over, (start, end)| if *start <= over + 1 { over.max(*end) } else { over });
        let pedal = [0xb0 | channel, SUSTAIN];
        let moved = |event: &Timed| (from..over).contains(&event.frame) && event.bytes[..2] == pedal;
        if !schedule.events.iter().any(moved) {
            schedule.events.push(Timed {
                frame: over,
                bytes: [pedal[0], pedal[1], 0],
                turn: None,
            });
        }
    }
}

/// Where `item` is. MIDI counts in beats: content stored with a time ruler
/// (as an import may leave it) is the project's beats.
fn placed(item: &Item, song: &Song<'_>) -> Placed {
    Placed {
        ruler: match item.ruler {
            Ruler::Time => Ruler::Project,
            ruler => ruler,
        },
        ..song.placed(item)
    }
}

/// `piece`, cut from `whole` by the seconds, playing the notes `whole` plays
/// there: the beats between are not the same number of seconds where the
/// tempo changed.
#[must_use]
pub fn piece_of(whole: &Item, piece: Item, song: &Song<'_>) -> Item {
    if (piece.position, piece.end()) == (whole.position, whole.end()) {
        return piece;
    }
    // Its take's offset, before it was cut.
    let uncut = Item {
        offset: piece.offset - (piece.position - whole.position) * whole.rate,
        ..whole.clone()
    };
    let part = placed(&uncut, song).part(song.tempo, piece.position, piece.end());
    Item {
        offset: part.offset,
        rate: part.rate,
        beats: part.beats,
        ..piece
    }
}

/// `item`'s content into `schedule`, and the pedals it has `left_down` at its
/// end (channel, frame).
fn add_item(schedule: &mut Schedule, item: &Item, content: &MidiItem, song: &Song<'_>, rate: SampleRate, left_down: &mut Vec<(u8, i64)>) {
    let placed = placed(item, song);
    let tempo = song.tempo;
    let frame = |seconds: Seconds| rate.samples(seconds).0;
    let (first, end) = (frame(Seconds(item.position)), frame(Seconds(item.end())));
    let beat_of = |ticks: f64| Beats(ticks / TICKS_PER_QUARTER as f64);
    let click = item.data.get(midi_item::ON_OR_AFTER_BEAT) == Some(&item::KindValue::Flag(true));
    let time = |ticks: f64| placed.time_of_content_beats(tempo, beat_of(ticks));
    let sounded = |time: Seconds| {
        if click {
            // REAPER treats a beat within half a microsecond of a frame
            // as on that frame (0.024 samples at 48 kHz).
            ((time.0 - 0.5e-6) * f64::from(rate.hz())).ceil() as i64
        } else {
            frame(time)
        }
    };
    let at = |ticks: f64| time(ticks).map(sounded);
    let content_ticks = |seconds: f64| {
        placed
            .content_beats_at(tempo, Seconds(seconds))
            .map_or(0.0, |beats| beats.0 * TICKS_PER_QUARTER as f64)
    };

    // Each time round the content: once, or for a looped item every lap
    // that overlaps the item.
    let lap = if content.length > 0 { content.length } else { content.end() };
    let laps = if item.loop_source && lap > 0 {
        let from = (content_ticks(item.position) / lap as f64).floor() as i64;
        let to = (content_ticks(item.end()) / lap as f64).ceil() as i64;
        from.max(0)..to.max(from.max(0) + 1)
    } else {
        0..1
    };
    let lapping = item.loop_source && lap > 0;
    let laps_from = laps.start;
    for n in laps {
        let base = (n * lap) as f64;
        for (id, note) in content.notes.iter().filter(|(_, note)| !note.muted) {
            if lapping && note.start >= lap {
                continue;
            }
            let Some(start) = time(base + note.start as f64) else {
                continue;
            };
            let on = sounded(start);
            if !(first..end).contains(&on) {
                continue;
            }
            let until = if lapping { note.end().min(lap) } else { note.end() };
            // At least a frame long, so its note-off never comes before its note-on.
            let off = at(base + until as f64).unwrap_or(end).min(end).max(on + 1);
            let (channel, pitch) = (note.channel, note.pitch);
            schedule.events.push(Timed {
                frame: off,
                bytes: MidiEvent::note_off(0, channel, pitch).bytes,
                turn: None,
            });
            schedule.notes.push(Span {
                start: on,
                end: off,
                channel: channel & 0x0f,
                pitch: pitch & 0x7f,
                velocity: note.velocity & 0x7f,
                source: NoteSource {
                    item: item.id.0,
                    note: id.0,
                    lap: n,
                },
                // Given once every item's notes are in.
                turn: Turn::default(),
                micros: (start.0 * 1e6).round() as i64,
            });
            if n == laps_from
                && let Some(articulation) = content
                    .notation
                    .get(id)
                    .and_then(|marks| marks.iter().find(|mark| mark.kind == midi_item::NotationKind::Articulation))
            {
                schedule.articulations.insert((item.id.0, id.0), articulation.name.clone());
            }
        }
        // The notes' expressions, each on its note's lap.
        for event in content.events.values() {
            let Body::Expression { note, dimension, value } = event.body else {
                continue;
            };
            if lapping && event.at >= lap {
                continue;
            }
            if let Some(frame) = at(base + event.at as f64).filter(|frame| (first..end).contains(frame)) {
                schedule.expressions.push(ScheduledExpression {
                    frame,
                    source: NoteSource {
                        item: item.id.0,
                        note: note.0,
                        lap: n,
                    },
                    dimension,
                    value,
                });
            }
        }
        // Where each channel's sustain pedal was last moved, and to what.
        let mut pedals = [(i64::MIN, 0_u8); 16];
        for event in content.events.values() {
            let Body::Channel { channel, message, .. } = event.body else {
                continue;
            };
            if lapping && event.at >= lap {
                continue;
            }
            if let Some(frame) = at(base + event.at as f64).filter(|frame| (first..end).contains(frame)) {
                let bytes = message_bytes(channel, message);
                schedule.events.push(Timed { frame, bytes, turn: None });
                let pedal = &mut pedals[usize::from(channel & 0x0f)];
                if bytes[..2] == [0xb0 | (channel & 0x0f), SUSTAIN] && frame >= pedal.0 {
                    *pedal = (frame, bytes[2]);
                }
            }
        }
        // What its curves pass through: a sustain pedal is only ever moved.
        for (tick, channel, message) in content.curved(CURVE_STEP) {
            if lapping && tick >= lap {
                continue;
            }
            if let Some(frame) = at(base + tick as f64).filter(|frame| (first..end).contains(frame)) {
                let bytes = message_bytes(channel, message);
                if bytes[..2] != [0xb0 | (channel & 0x0f), SUSTAIN] {
                    schedule.events.push(Timed { frame, bytes, turn: None });
                }
            }
        }
        // One left down is lifted where the notes it holds end: at the lap's
        // end, or the item's.
        let over = if lapping {
            at(base + lap as f64).unwrap_or(end).min(end)
        } else {
            end
        };
        for (channel, _) in (0..16_u8).zip(pedals).filter(|(_, (_, value))| *value > 0) {
            if over >= end {
                left_down.push((channel, end));
            } else {
                schedule.events.push(Timed {
                    frame: over,
                    bytes: [0xb0 | channel, SUSTAIN, 0],
                    turn: None,
                });
            }
        }
    }
}

/// Which notes are sounding: a bit per pitch, per channel.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sounding([u128; 16]);

impl Sounding {
    fn note_on(&mut self, channel: u8, pitch: u8) {
        self.0[usize::from(channel & 0x0f)] |= 1 << (pitch & 0x7f);
    }

    fn note_off(&mut self, channel: u8, pitch: u8) {
        self.0[usize::from(channel & 0x0f)] &= !(1 << (pitch & 0x7f));
    }

    fn is_on(&self, channel: u8, pitch: u8) -> bool {
        self.0[usize::from(channel & 0x0f)] & (1 << (pitch & 0x7f)) != 0
    }

    /// How many notes are sounding.
    pub fn count(&self) -> u32 {
        self.0.iter().map(|bits| bits.count_ones()).sum()
    }

    /// Send a note-off on `offset` for every sounding note `keep` doesn't
    /// keep. One that doesn't fit in `out` stays sounding, to be ended at the
    /// next chance. Whether every one that had to end did. Real-time safe.
    fn release(&mut self, out: &mut processor::Events<MidiEvent>, offset: u32, keep: impl Fn(u8, u8) -> bool) -> bool {
        let mut all = true;
        for channel in 0..16_u8 {
            let mut bits = self.0[usize::from(channel)];
            while bits != 0 {
                let pitch = bits.trailing_zeros() as u8;
                bits &= bits - 1;
                if keep(channel, pitch) {
                    continue;
                }
                if out.push(MidiEvent::note_off(offset, channel, pitch)) {
                    self.note_off(channel, pitch);
                } else {
                    all = false;
                }
            }
        }
        all
    }
}

/// A pitch bend of nothing, as it's sent.
const STRAIGHT: [u8; 2] = [0, 0x40];

/// The controllers and programs sent in one block after a jump: the rest of
/// its room is for the notes, and what's left goes in the next.
const CAUGHT_UP_AT_ONCE: usize = 32;

/// The sustain pedal's controller.
const SUSTAIN: u8 = 64;

/// The channels `bent` as they are in `left`, or straight; whether there was
/// room. Real-time safe.
fn bend_to(left: &Channels, bent: &mut u16, out: &mut processor::Events<MidiEvent>, offset: u32) -> bool {
    let mut all = true;
    for (channel, bend) in (0..16_u8).zip(left.bends) {
        let bend = bend.unwrap_or(STRAIGHT);
        let bit = 1 << channel;
        if bend == STRAIGHT && *bent & bit == 0 {
            continue;
        }
        let bytes = [0xe0 | channel, bend[0], bend[1]];
        if !out.push(MidiEvent { offset, bytes, turn: None }) {
            all = false;
        } else if bend == STRAIGHT {
            *bent &= !bit;
        } else {
            *bent |= bit;
        }
    }
    all
}

/// Put down every pedal that's down in `left`. Real-time safe.
fn press(left: &Channels, pedals: &mut u16, out: &mut processor::Events<MidiEvent>, offset: u32) {
    for channel in 0..16_u8 {
        let value = left.controllers[usize::from(channel)][usize::from(SUSTAIN)];
        let down = value != UNSAID && value > 0;
        let bytes = [0xb0 | channel, SUSTAIN, value];
        if down && out.push(MidiEvent { offset, bytes, turn: None }) {
            *pedals |= 1 << channel;
        }
    }
}

/// `said` caught up with `left` on `offset`, as far as a block has room for;
/// whether it was. Real-time safe.
fn catch_up(left: &Channels, said: &mut Channels, out: &mut processor::Events<MidiEvent>, offset: u32) -> bool {
    let mut room = CAUGHT_UP_AT_ONCE;
    left.catch_up(said, |bytes| {
        let sent = room > 0 && out.push(MidiEvent { offset, bytes, turn: None });
        room = room.saturating_sub(1);
        sent
    })
}

/// Lift every pedal in `pedals` on `offset`; one that doesn't fit in `out`
/// stays down, to be lifted at the next chance. Whether all were.
/// Real-time safe.
fn lift(pedals: &mut u16, out: &mut processor::Events<MidiEvent>, offset: u32) -> bool {
    for channel in 0..16_u8 {
        let bytes = [0xb0 | channel, SUSTAIN, 0];
        if *pedals & (1 << channel) != 0 && out.push(MidiEvent { offset, bytes, turn: None }) {
            *pedals &= !(1 << channel);
        }
    }
    *pedals == 0
}

/// The MIDI items of one track, played.
#[architect::processor(name = "midi items")]
pub struct MidiItemPlayer {
    /// What to play: published by the controller, read by the processor.
    #[value]
    #[init(Schedule::default())]
    schedule: Schedule,
    /// The notes heard by hand: only the latest matters, as it says all of
    /// them.
    #[value]
    #[init(by_hand::Asked::default())]
    asked: by_hand::Asked,
    #[init(by_hand::ByHand::default())]
    by_hand: by_hand::ByHand,
    /// Where the transport was, carried from block to block.
    #[init(Follow::default())]
    follow: Follow,
    /// The notes it has started and not ended.
    #[init(Sounding::default())]
    playing: Sounding,
    /// The channels whose sustain pedal it has left down, a bit each.
    #[init(0)]
    pedals: u16,
    /// The channels it has left bent, a bit each.
    #[init(0)]
    bent: u16,
    /// What it last sent on each channel.
    #[init(Channels::UNSAID)]
    said: Channels,
    /// Whether the channels aren't yet as they are where it jumped to.
    #[init(false)]
    behind: bool,
    /// The timeline frame the next run starts on if the playhead moves on
    /// without a jump; `None` while stopped.
    #[init(None)]
    next: Option<i64>,
    /// Notes that had to end and found no room in the block: ended first
    /// thing in the next.
    #[init(false)]
    owed: bool,
    /// What it has sounding, for what ends it once this has left the graph.
    #[init(Arc::default())]
    held: Arc<held_notes::Shared>,
    #[init(held_notes::Held::default())]
    told: held_notes::Held,
    /// How many notes were sounding at the end of the last block.
    #[measure]
    pub sounding: u32,
}

const PORTS: &[Port] = &[Port::input::<Timeline>("timeline"), Port::output::<Midi>("out")];

impl Processor for MidiItemPlayerProcessor {
    fn name(&self) -> &'static str {
        "midi items"
    }

    fn ports(&self) -> &[Port] {
        PORTS
    }

    /// One block. Real-time safe.
    fn process(&mut self, block: &Block, inputs: &Inputs<'_>, outputs: &mut Outputs<'_>) {
        let (Some(timeline), Some(out)) = (inputs.get::<Timeline>(0), outputs.get_mut::<Midi>(0)) else {
            return;
        };
        let mut changed = self.schedule.updated();
        if self.asked.updated() {
            self.by_hand.ask(self.asked.read());
        }
        self.by_hand
            .block(block.frames, out, |channel, pitch| self.playing.is_on(channel, pitch));
        let schedule: &Schedule = self.schedule.read();
        let (playing, next, owed) = (&mut self.playing, &mut self.next, &mut self.owed);
        let (pedals, bent, said) = (&mut self.pedals, &mut self.bent, &mut self.said);
        let behind = &mut self.behind;
        self.follow.block(timeline, block.frames, |run| {
            // The first sample the run reaches (its position, at rate 1).
            let position = run.reach(0);
            let jumped = !run.playing || *next != Some(position);
            // Started again, whoever plays may have moved the controllers.
            if jumped && next.is_none() {
                *said = Channels::UNSAID;
            }
            *behind = run.playing && (jumped || *behind);
            // An edit goes on from what sounds: only a new place is chased.
            let chase = if jumped || *owed || *behind {
                schedule.chase
            } else {
                midi_item::Chase::default()
            };
            let left = if run.playing && (jumped || changed || *owed || *behind) {
                schedule.left(position, chase)
            } else {
                Channels::UNSAID
            };
            if jumped || *owed {
                // Stopped, sought, gone round a loop: everything ends here…
                // (a pedal left down would ring what's ended for good)
                *owed = !(playing.release(out, run.offset, |_, _| false) & lift(pedals, out, run.offset));
                // …with the bends, pedals, patches and controllers of the new
                // place…
                *owed |= !bend_to(&left, bent, out, run.offset);
                if *behind && jumped {
                    press(&left, pedals, out, run.offset);
                    *behind = !catch_up(&left, said, out, run.offset);
                }
                // …and, playing, every note under the playhead starts here.
                if jumped && run.playing && schedule.chase.notes {
                    for span in schedule.under(position) {
                        let on = MidiEvent {
                            turn: Some(span.turn),
                            ..MidiEvent::note_on(run.offset, span.channel, span.pitch, span.velocity)
                        };
                        if out.push(on) {
                            playing.note_on(span.channel, span.pitch);
                        }
                    }
                }
            } else if changed {
                *owed = !playing.release(out, run.offset, |channel, pitch| schedule.holds(channel, pitch, position));
                let mut up = (0..16_u8)
                    .filter(|channel| *pedals & (1 << channel) != 0 && !schedule.pedal_down(*channel, position))
                    .fold(0, |up, channel| up | 1 << channel);
                *pedals &= !up;
                *owed |= !lift(&mut up, out, run.offset);
                // What found no room is still down.
                *pedals |= up;
                *owed |= !bend_to(&left, bent, out, run.offset);
            }
            if *behind && !jumped {
                *behind = !catch_up(&left, said, out, run.offset);
            }
            changed = false;
            if !run.playing {
                *next = None;
                return;
            }
            // Every sample the run passes, at any rate (varispeed
            // reaches some samples a frame early or late, never twice).
            let until = run.reach(run.frames);
            let from = schedule.events.partition_point(|event| event.frame < position);
            for event in schedule.events[from..].iter().take_while(|event| event.frame < until) {
                let midi = MidiEvent {
                    offset: run.offset + run.frame_reaching(event.frame),
                    bytes: event.bytes,
                    turn: event.turn,
                };
                let (status, channel, pitch) = (event.bytes[0] & 0xf0, event.bytes[0] & 0x0f, event.bytes[1]);
                if status == 0x80 && !playing.is_on(channel, pitch) {
                    continue; // already ended by a jump or an edit
                }
                if out.push(midi) {
                    said.say(event.bytes);
                    match status {
                        0x90 => playing.note_on(channel, pitch),
                        0x80 => playing.note_off(channel, pitch),
                        0xb0 if pitch == SUSTAIN && event.bytes[2] > 0 => *pedals |= 1 << channel,
                        0xb0 if pitch == SUSTAIN => *pedals &= !(1 << channel),
                        0xe0 if event.bytes[1..] == STRAIGHT => *bent &= !(1 << channel),
                        0xe0 => *bent |= 1 << channel,
                        _ => {}
                    }
                }
            }
            *next = Some(until);
        });
        let by_hand = self.by_hand.sounding();
        self.sounding.set(self.playing.count() + by_hand.count());
        let held = held_notes::Held {
            notes: std::array::from_fn(|channel| self.playing.0[channel] | by_hand.0[channel]),
            leaned: held_notes::LEANED_ON.map(|controller| if controller == SUSTAIN { self.pedals } else { 0 }),
            bent: self.bent,
        };
        if held != self.told {
            self.told = held;
            self.held.store(&held);
        }
    }
}

impl MidiItemPlayerController {
    /// Play `schedule` from the next block on. Never waits; the schedule
    /// it replaces is freed here, on the control side.
    pub fn play(&self, schedule: Schedule) {
        self.set_schedule_with(|playing| *playing = schedule);
    }
}

/// The MIDI kind's player part, registered in the engine's
/// [`item::ItemKinds`]: a player per track, into the track's MIDI.
pub struct MidiItems {
    pub rate: SampleRate,
}

impl KindPlayer for MidiItems {
    fn kind(&self) -> &'static str {
        midi_item::KIND
    }

    /// MIDI, into its track's MIDI outlet and instrument.
    fn outputs(&self) -> &'static [Port] {
        &PORTS[1..]
    }

    fn player(&self) -> (Box<dyn Processor>, Box<dyn ItemPlayer>) {
        let (controller, processor) = MidiItemPlayer::pair();
        let held = processor.held.clone();
        (
            Box::new(processor),
            Box::new(Follower {
                controller,
                rate: self.rate,
                held,
                asked: std::sync::Mutex::default(),
                decoded: std::sync::Mutex::default(),
            }),
        )
    }
}

/// Follows one track's MIDI items.
struct Follower {
    controller: MidiItemPlayerController,
    rate: SampleRate,
    held: Arc<held_notes::Shared>,
    /// What's heard by hand, as last asked.
    asked: std::sync::Mutex<by_hand::Asked>,
    /// Each item's content decoded, by its data's shared map (the copy kept
    /// so the address stays its own): decoded once a map, not on every
    /// follow (going to another song of a setlist and back decoded every
    /// item each time).
    decoded: std::sync::Mutex<std::collections::HashMap<usize, (item::KindData, std::sync::Arc<MidiItem>)>>,
}

/// Decoded contents kept at most, then begun again.
const DECODED_AT_MOST: usize = 50_000;

impl ItemPlayer for Follower {
    fn follow(&self, items: &[&Item], song: &Song<'_>) {
        let mut decoded = self.decoded.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let content = |item: &Item| {
            let key = item.data.address();
            if let Some((data, content)) = decoded.get(&key)
                && data.shares(&item.data)
            {
                return Some(content.clone());
            }
            let content = std::sync::Arc::new(MidiItem::of(item)?);
            if decoded.len() >= DECODED_AT_MOST {
                decoded.clear();
            }
            decoded.insert(key, (item.data.clone(), content.clone()));
            Some(content)
        };
        let schedule = schedule_with(items, song, self.rate, content);
        drop(decoded);
        self.controller.play(schedule);
    }

    fn hear(&self, notes: &[[u8; 3]], frames: u64, afresh: bool) -> bool {
        let mut asked = self.asked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        asked.hear(notes, frames, afresh);
        self.controller.set_asked(*asked);
        true
    }

    fn let_go(&self) -> Option<(Box<dyn Processor>, Arc<AtomicBool>)> {
        let (node, done) = held_notes::LetGo::new(self.held.clone());
        Some((Box::new(node), done))
    }
}

#[cfg(test)]
mod tests;
