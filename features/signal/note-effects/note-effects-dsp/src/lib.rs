//! What the MIDI effects do to notes. A [`Core`] is one effect: it takes a
//! block's events and puts out another list, each event on its own frame,
//! with nothing allocated after [`Core::new`].
//!
//! - **To the frame**: a step of the arpeggiator at a sixteenth lands on
//!   the first frame at or past that sixteenth, whatever the block's size,
//!   through a tempo change in the middle of a block.
//! - **Every note it starts, it ends** ([`Sounding`]): turning it off,
//!   changing a setting while a key is down, stopping the transport.
//! - **The same every time**: what is random is worked out from its seed
//!   and the place in the song, so a chain printed into an item
//!   ([`print`](print::print)) gives the notes it plays.
//! - No latency: an echo or a humanised note is later because it's meant
//!   to be, never because of the block.
//!
//! Two clocks run. The **song's** is where the transport is, in quarter
//! notes: it jumps at a locate and round a loop, and stands still when
//! stopped. The core's **own** never jumps and never stops: how long a note
//! lasts and how far off an echo is are counted on it, so an arpeggiator
//! plays under live keys with the transport stopped.
#![forbid(unsafe_code)]

mod arp;
mod later;
pub mod print;
mod sounding;

use midi::{MidiEvent, Turn};
use note_effects::{CHORD_VOICES, MOST_PARAMETERS, NoteEffect, Outside, Rate, ScaleKind};
use note_range::Strength;
use processor::Events;

use arp::Arp;
use later::{Due, Later, Strike};
use sounding::Sounding;

/// How many keys can be down at once. One more lets the oldest go.
pub const MOST_KEYS: usize = 128;

/// Less than this part of a frame is rounding.
const CLOSE: f64 = 1e-6;

/// An effect's settings: each parameter's plain value, by its number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Values([f64; MOST_PARAMETERS]);

impl Values {
    /// Every parameter of `effect` at its default.
    #[must_use]
    pub fn of(effect: NoteEffect) -> Values {
        let mut values = Values([0.0; MOST_PARAMETERS]);
        for (value, parameter) in values.0.iter_mut().zip(effect.parameters()) {
            *value = parameter.default;
        }
        values
    }

    /// Nothing set yet: every value 0.
    #[must_use]
    pub const fn of_nothing() -> Values {
        Values([0.0; MOST_PARAMETERS])
    }

    /// Parameter number `index` set to `plain`; one past the last is ignored.
    pub fn set(&mut self, index: usize, plain: f64) {
        if let Some(value) = self.0.get_mut(index) {
            *value = plain;
        }
    }

    fn at(&self, index: usize) -> f64 {
        self.0[index]
    }

    fn whole(&self, index: usize) -> i32 {
        self.0[index].round() as i32
    }

    fn choice(&self, index: usize) -> usize {
        self.0[index].round().max(0.0) as usize
    }

    fn on(&self, index: usize) -> bool {
        self.0[index] >= 0.5
    }
}

/// A run of a block's frames at one tempo.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    /// Its first frame in the block, and how many it has.
    pub offset: u32,
    pub frames: u32,
    /// Quarter notes from the song's start to its first frame.
    pub quarter: f64,
    /// How many quarter notes a frame is (at the tempo, playing or not).
    pub per_frame: f64,
    pub playing: bool,
}

/// A key held down.
#[derive(Debug, Clone, Copy)]
struct Key {
    channel: u8,
    key: u8,
    velocity: u8,
    turn: Option<Turn>,
    /// Let go of, and still played because of the latch.
    latched: bool,
    /// Its notes are tagged from here ([`TAGS`] of them).
    tag: u32,
    /// Counted from its strike: how late its notes end.
    late: Late,
    /// How many times it has been repeated.
    times: i32,
}

/// How late the notes of a key are.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Late {
    Not,
    Frames(u64),
    /// Struck again this many times, so many quarters apart.
    Echoes {
        repeats: u32,
        apart: f64,
    },
}

/// Tags a key's notes have: an echo's sixteen, and its own.
const TAGS: u32 = 32;

/// Where a core is in a block: the span, and the frame in it.
#[derive(Clone, Copy)]
struct Now {
    span: Span,
    frame: u32,
}

impl Now {
    /// The frame in the block.
    fn offset(self) -> u32 {
        self.span.offset + self.frame
    }

    /// Quarters since the span began.
    fn into(self) -> f64 {
        f64::from(self.frame) * self.span.per_frame
    }
}

/// One MIDI effect, playing.
pub struct Core {
    effect: NoteEffect,
    values: Values,
    hz: f64,
    keys: Vec<Key>,
    sounding: Sounding,
    later: Later,
    arp: Arp,
    /// Its own clock at the span's first frame: frames, and quarters.
    frame: u64,
    quarter: f64,
    /// The last span: what a gap plays at, and where the song goes on.
    last: Span,
    tag: u32,
    bypassed: bool,
    /// Which keys of which channels have come down here: the end of any
    /// other is of a note begun before this was in the chain.
    known: [u128; 16],
}

impl Core {
    /// `effect` at `hz` frames a second, as `values` say.
    #[must_use]
    pub fn new(effect: NoteEffect, values: Values, hz: f64) -> Core {
        Core {
            effect,
            values,
            hz,
            keys: Vec::with_capacity(MOST_KEYS),
            sounding: Sounding::new(),
            later: Later::new(),
            arp: Arp::default(),
            frame: 0,
            quarter: 0.0,
            last: Span {
                offset: 0,
                frames: 0,
                quarter: 0.0,
                per_frame: 2.0 / hz,
                playing: false,
            },
            tag: 0,
            bypassed: false,
            known: [0; 16],
        }
    }

    #[must_use]
    pub const fn effect(&self) -> NoteEffect {
        self.effect
    }

    /// Play as `values` say from the next block on. Keys already down end as
    /// they were struck.
    pub fn set(&mut self, values: Values) {
        if values != self.values {
            self.values = values;
            self.arp.look_again();
            if !self.latches() {
                self.let_go();
            }
        }
    }

    /// Pass notes through as they are, from the next block's first frame,
    /// where everything it had sounding ends.
    pub fn bypass(&mut self, bypassed: bool, out: &mut Events<MidiEvent>) {
        if bypassed != self.bypassed {
            self.bypassed = bypassed;
            self.end_all(0, out);
        }
    }

    /// Whether nothing sounds, is held or is still to come.
    #[must_use]
    pub fn is_quiet(&self) -> bool {
        self.keys.is_empty() && self.later.is_empty() && self.sounding.is_empty()
    }

    /// Let go of what only the latch holds.
    pub fn let_go(&mut self) {
        self.keys.retain(|key| !key.latched);
    }

    /// One block of `frames`: `input` in, `out` out. `spans` say where the
    /// song is; frames none covers go on as the last did. Real-time safe.
    pub fn process(&mut self, input: &Events<MidiEvent>, spans: &[Span], frames: u32, out: &mut Events<MidiEvent>) {
        if self.bypassed {
            for event in input.iter() {
                self.through(event, out);
            }
            return;
        }
        let mut events = input.as_slice();
        let mut at = 0;
        for span in spans.iter().filter(|span| span.offset < frames) {
            if span.offset > at {
                self.gap(&mut events, at, span.offset, out);
            }
            let end = (span.offset + span.frames).min(frames);
            let span = Span {
                frames: end.saturating_sub(span.offset),
                ..*span
            };
            self.span(&mut events, span, out);
            at = at.max(end);
        }
        if at < frames {
            self.gap(&mut events, at, frames, out);
        }
    }

    /// Frames nothing said anything about: on from the last span.
    fn gap(&mut self, events: &mut &[MidiEvent], from: u32, to: u32, out: &mut Events<MidiEvent>) {
        let span = Span {
            offset: from,
            frames: to - from,
            quarter: self.expected(),
            ..self.last
        };
        self.span(events, span, out);
    }

    /// Where the song goes on after the last span.
    fn expected(&self) -> f64 {
        let moved = if self.last.playing { f64::from(self.last.frames) } else { 0.0 };
        self.last.quarter + moved * self.last.per_frame
    }

    fn span(&mut self, events: &mut &[MidiEvent], span: Span, out: &mut Events<MidiEvent>) {
        let mut now = Now { span, frame: 0 };
        if self.last.playing && !span.playing {
            self.stopped(now, out);
        }
        // Two frames off is a jump; less is a tempo's rounding.
        let jumped = span.playing && (self.expected() - span.quarter).abs() > 2.0 * span.per_frame;
        if jumped || span.playing != self.last.playing {
            self.arp.elsewhere();
        }
        self.last = span;
        loop {
            self.aim(now);
            let next = [
                events.first().map(|event| event.offset.saturating_sub(span.offset)),
                self.later.next(self.frame, self.quarter, span.per_frame),
                self.arp.frame(self.clock(span, self.arp.on_the_song()), span.per_frame),
            ];
            let Some(next) = next.into_iter().flatten().min().filter(|next| *next < span.frames) else {
                break;
            };
            now.frame = now.frame.max(next);
            let due = Due::by(self.frame, self.quarter, now.frame, span.per_frame);
            // What ends on a frame ends before what starts on it.
            while let Some(tag) = self.later.take_end(due) {
                self.sounding.end(tag, now.offset(), out);
            }
            while let Some((event, rest)) = events.split_first()
                && event.offset <= now.offset()
            {
                *events = rest;
                self.event(event, now, out);
            }
            self.aim(now);
            if self
                .arp
                .frame(self.clock(span, self.arp.on_the_song()), span.per_frame)
                .is_some_and(|step| step <= now.frame)
            {
                self.step(now, out);
            }
            while let Some(strike) = self.later.take_start(due) {
                self.sounding.start(strike, now.offset(), out);
            }
        }
        self.frame += u64::from(span.frames);
        self.quarter += f64::from(span.frames) * span.per_frame;
        if self.is_quiet() {
            // Counted from nothing again: a sum of small steps drifts.
            self.quarter = 0.0;
            self.frame = 0;
        }
    }

    /// The song's clock or its own at the span's first frame.
    fn clock(&self, span: Span, song: bool) -> f64 {
        if song { span.quarter } else { self.quarter }
    }

    /// The transport stopped: what it had still to play isn't played, and
    /// what was only waiting to end ends. Keys held down play on.
    fn stopped(&mut self, now: Now, out: &mut Events<MidiEvent>) {
        self.let_go();
        self.later.forget_starts();
        while let Some(tag) = self.later.take_any_end() {
            self.sounding.end(tag, now.offset(), out);
        }
        self.arp.elsewhere();
    }

    fn end_all(&mut self, at: u32, out: &mut Events<MidiEvent>) {
        self.keys.clear();
        self.later.clear();
        self.sounding.end_all(at, out);
        self.arp = Arp::default();
    }

    /// An event passed on as it came, its note ended when this is turned on
    /// again.
    fn through(&mut self, event: &MidiEvent, out: &mut Events<MidiEvent>) {
        if self.is_older(event) {
            let _full = !out.push(*event);
            return;
        }
        let [status, key, velocity] = event.bytes;
        // Tags past any a key is given: one for each key of each channel.
        let tag = u32::MAX - (u32::from(status & 0x0f) * 128 + u32::from(key & 0x7f));
        match status & 0xf0 {
            0x90 if velocity > 0 => {
                self.sounding.end(tag, event.offset, out);
                let strike = Strike {
                    tag,
                    channel: status & 0x0f,
                    key,
                    velocity,
                    turn: event.turn,
                };
                self.sounding.start(strike, event.offset, out);
            }
            0x80 | 0x90 => self.sounding.end(tag, event.offset, out),
            _ => {
                let _full = !out.push(*event);
            }
        }
    }

    /// Whether `event` ends a note begun before this was in the chain (which
    /// has to be ended as it was started).
    fn is_older(&mut self, event: &MidiEvent) -> bool {
        let [status, key, velocity] = event.bytes;
        if !matches!(status & 0xf0, 0x80 | 0x90) {
            return false;
        }
        let known = &mut self.known[usize::from(status & 0x0f)];
        let bit = 1u128 << (key & 0x7f);
        let ends = status & 0xf0 == 0x80 || velocity == 0;
        let older = ends && *known & bit == 0;
        *known |= bit;
        older
    }

    fn event(&mut self, event: &MidiEvent, now: Now, out: &mut Events<MidiEvent>) {
        if self.is_older(event) {
            let _full = !out.push(MidiEvent {
                offset: now.offset(),
                ..*event
            });
            return;
        }
        let [status, key, velocity] = event.bytes;
        let channel = status & 0x0f;
        match status & 0xf0 {
            0x90 if velocity > 0 => {
                // Struck again without being let go: the first one ends.
                self.release(channel, key, now, out);
                self.strike(channel, key, velocity, event.turn, now, out);
            }
            0x80 | 0x90 => self.release(channel, key, now, out),
            _ => {
                // All sound off, all notes off: its own notes too.
                if status & 0xf0 == 0xb0 && matches!(key, 120 | 123) {
                    self.end_all(now.offset(), out);
                }
                if let Some(channel) = self.channel_of(channel) {
                    let bytes = [(status & 0xf0) | channel, key, velocity];
                    // A full buffer drops it: no worse than one never sent.
                    let _full = !out.push(MidiEvent {
                        offset: now.offset(),
                        bytes,
                        turn: None,
                    });
                }
            }
        }
    }

    /// The channel what comes on `channel` goes out on, if it does.
    fn channel_of(&self, channel: u8) -> Option<u8> {
        if self.effect != NoteEffect::Filter {
            return Some(channel);
        }
        let v = &self.values;
        let number = i32::from(channel) + 1;
        let to = v.whole(2);
        (v.whole(0)..=v.whole(1))
            .contains(&number)
            .then_some(if to == 0 { channel } else { (to - 1).clamp(0, 15) as u8 })
    }

    /// Room for a key, the oldest let go if there's none; its first tag.
    fn hold(&mut self, channel: u8, key: u8, velocity: u8, turn: Option<Turn>, late: Late, now: Now, out: &mut Events<MidiEvent>) -> u32 {
        if self.keys.len() == MOST_KEYS {
            let oldest = self.keys[0];
            self.release(oldest.channel, oldest.key, now, out);
            // A latched one stays when it's let go of.
            if self.keys.len() == MOST_KEYS {
                self.keys.remove(0);
            }
        }
        let tag = self.tag();
        self.keys.push(Key {
            channel,
            key,
            velocity,
            turn,
            latched: false,
            tag,
            late,
            times: 0,
        });
        tag
    }

    /// The next [`TAGS`] tags, below the ones notes passed through have.
    fn tag(&mut self) -> u32 {
        self.tag = (self.tag + TAGS) % (u32::MAX / 2 / TAGS * TAGS);
        self.tag
    }

    fn strike(&mut self, channel: u8, key: u8, velocity: u8, turn: Option<Turn>, now: Now, out: &mut Events<MidiEvent>) {
        let at = now.offset();
        let strike = |tag, key: i32, velocity: u8| {
            (0..=127).contains(&key).then_some(Strike {
                tag,
                channel,
                key: key as u8,
                velocity,
                turn,
            })
        };
        let pitch = i32::from(key);
        let v = self.values;
        match self.effect {
            NoteEffect::Transpose => {
                let tag = self.hold(channel, key, velocity, turn, Late::Not, now, out);
                if let Some(strike) = strike(tag, pitch + v.whole(0), velocity) {
                    self.sounding.start(strike, at, out);
                }
            }
            NoteEffect::Velocity => {
                let tag = self.hold(channel, key, velocity, turn, Late::Not, now, out);
                let strength = Strength {
                    bend: v.at(0) as f32,
                    softest: v.whole(1).clamp(1, 127) as u8,
                    hardest: v.whole(2).clamp(1, 127) as u8,
                };
                let played = loud(f64::from(strength.played(velocity)));
                self.sounding
                    .start(strike(tag, pitch, played).expect("a key that came in"), at, out);
            }
            NoteEffect::Scale => {
                let tag = self.hold(channel, key, velocity, turn, Late::Not, now, out);
                let into = into_scale(
                    key,
                    v.choice(0) as u8,
                    ScaleKind::from_index(v.choice(1)),
                    Outside::from_index(v.choice(2)),
                );
                if let Some(strike) = into.and_then(|key| strike(tag, key, velocity)) {
                    self.sounding.start(strike, at, out);
                }
            }
            NoteEffect::Chord => {
                let tag = self.hold(channel, key, velocity, turn, Late::Not, now, out);
                self.sounding
                    .start(strike(tag, pitch, velocity).expect("a key that came in"), at, out);
                let apart = v.at(CHORD_VOICES) * 0.001 * self.hz;
                let share = 1.0 - v.at(CHORD_VOICES + 1).clamp(0.0, 1.0);
                let mut after = 0;
                for n in 0..CHORD_VOICES {
                    let above = v.whole(n);
                    // 0 is no note: the key itself plays already.
                    let Some(strike) =
                        strike(tag + n as u32 + 1, pitch + above, loud(f64::from(velocity) * share.powi(after + 1))).filter(|_| above != 0)
                    else {
                        continue;
                    };
                    after += 1;
                    let wait = (f64::from(after) * apart).round() as u64;
                    if wait == 0 {
                        self.sounding.start(strike, at, out);
                    } else {
                        self.later.start(Due::Frame(self.frame + u64::from(now.frame) + wait), strike);
                    }
                }
            }
            NoteEffect::Length => {
                let tag = self.tag();
                self.sounding
                    .start(strike(tag, pitch, velocity).expect("a key that came in"), at, out);
                let due = if v.on(0) {
                    Due::Quarter(self.quarter + now.into() + Rate::from_index(v.choice(2)).quarters())
                } else {
                    Due::Frame(self.frame + u64::from(now.frame) + ((v.at(1) * 0.001 * self.hz).round() as u64).max(1))
                };
                self.end_later(due, tag, now, out);
            }
            NoteEffect::Arpeggiator | NoteEffect::Repeat => {
                // A new chord under the latch replaces the one it held.
                if self.keys.iter().all(|key| key.latched) {
                    self.keys.clear();
                    self.arp.begin();
                }
                // Struck again while the latch holds it.
                self.keys.retain(|held| (held.channel, held.key) != (channel, key));
                self.hold(channel, key, velocity, turn, Late::Not, now, out);
            }
            NoteEffect::Echo => {
                let apart = Rate::from_index(v.choice(0)).quarters();
                let repeats = v.whole(1).clamp(1, 16) as u32;
                let tag = self.hold(channel, key, velocity, turn, Late::Echoes { repeats, apart }, now, out);
                self.sounding
                    .start(strike(tag, pitch, velocity).expect("a key that came in"), at, out);
                let share = 1.0 - v.at(2).clamp(0.0, 1.0);
                for n in 1..=repeats {
                    let softer = f64::from(velocity) * share.powi(n as i32);
                    // Faded away.
                    if softer < 1.0 {
                        break;
                    }
                    if let Some(strike) = strike(tag + n, pitch + n as i32 * v.whole(3), loud(softer)) {
                        let due = Due::Quarter(self.quarter + now.into() + f64::from(n) * apart);
                        self.later.start(due, strike);
                    }
                }
            }
            NoteEffect::Random => {
                let place = if now.span.playing { now.span.quarter } else { self.quarter } + now.into();
                let mut dice = Dice::new(
                    v.whole(3) as u64,
                    (place * 960.0).round() as i64,
                    u32::from(channel) * 128 + u32::from(key),
                );
                let (chance, wait, louder) = (dice.throw(), dice.throw(), dice.throw());
                if chance >= v.at(2) {
                    return;
                }
                let wait = (wait * v.at(0) * 0.001 * self.hz).round() as u64;
                let tag = self.hold(channel, key, velocity, turn, Late::Frames(wait), now, out);
                let velocity = loud(f64::from(velocity) + (louder * 2.0 - 1.0) * v.at(1));
                let strike = strike(tag, pitch, velocity).expect("a key that came in");
                if wait == 0 {
                    self.sounding.start(strike, at, out);
                } else {
                    self.later.start(Due::Frame(self.frame + u64::from(now.frame) + wait), strike);
                }
            }
            NoteEffect::Filter => {
                let within = |value: u8, low: usize, high: usize| (v.whole(low)..=v.whole(high)).contains(&i32::from(value));
                let Some(to) = self.channel_of(channel).filter(|_| within(key, 3, 4) && within(velocity, 5, 6)) else {
                    return;
                };
                // Held by the channel it came on, which its end comes on too.
                let tag = self.hold(channel, key, velocity, turn, Late::Not, now, out);
                let strike = Strike {
                    channel: to,
                    ..strike(tag, pitch, velocity).expect("a key that came in")
                };
                self.sounding.start(strike, at, out);
            }
        }
    }

    /// Key `key` let go of: its notes end, each as late as it began.
    fn release(&mut self, channel: u8, key: u8, now: Now, out: &mut Events<MidiEvent>) {
        let Some(n) = self
            .keys
            .iter()
            .position(|held| held.channel == channel && held.key == key && !held.latched)
        else {
            return;
        };
        if self.latches() {
            self.keys[n].latched = true;
            return;
        }
        let held = self.keys.remove(n);
        match held.late {
            Late::Not => {
                for tag in held.tag..held.tag + TAGS {
                    if !self.later.forget_start(tag) {
                        self.sounding.end(tag, now.offset(), out);
                    }
                }
            }
            Late::Frames(wait) => {
                self.end_later(Due::Frame(self.frame + u64::from(now.frame) + wait), held.tag, now, out);
            }
            Late::Echoes { repeats, apart } => {
                self.sounding.end(held.tag, now.offset(), out);
                for n in 1..=repeats {
                    let due = Due::Quarter(self.quarter + now.into() + f64::from(n) * apart);
                    self.end_later(due, held.tag + n, now, out);
                }
            }
        }
        if self.arp.is_running() && self.keys.is_empty() {
            self.end_all(now.offset(), out);
        }
    }

    /// End `tag` at `due`; with no room to remember it, now.
    fn end_later(&mut self, due: Due, tag: u32, now: Now, out: &mut Events<MidiEvent>) {
        if !self.sounding.has(tag) && !self.later.will_start(tag) {
            return;
        }
        if !self.later.end(due, tag, now.span.per_frame) {
            self.later.forget_start(tag);
            self.sounding.end(tag, now.offset(), out);
        }
    }

    fn latches(&self) -> bool {
        self.effect == NoteEffect::Arpeggiator && self.values.on(5)
    }
}

/// A velocity as a note has one, to the nearest.
fn loud(velocity: f64) -> u8 {
    velocity.round().clamp(1.0, 127.0) as u8
}

/// Where `key` goes in `scale` on `root`.
fn into_scale(key: u8, root: u8, scale: ScaleKind, outside: Outside) -> Option<i32> {
    let holds = |key: i32| (0..=127).contains(&key) && scale.holds(root, key as u8);
    let key = i32::from(key);
    if holds(key) {
        return Some(key);
    }
    let mut away = 1..12;
    match outside {
        Outside::Nearest => away.find_map(|n| [key - n, key + n].into_iter().find(|key| holds(*key))),
        Outside::Down => away.map(|n| key - n).find(|key| holds(*key)),
        Outside::Up => away.map(|n| key + n).find(|key| holds(*key)),
        Outside::LeftOut => None,
    }
}

/// Numbers from 0 up to 1, the same for the same seed and place.
struct Dice(u64);

impl Dice {
    fn new(seed: u64, place: i64, what: u32) -> Dice {
        Dice(
            seed.wrapping_mul(0x9e37_79b9_7f4a_7c15)
                ^ (place as u64).wrapping_mul(0xbf58_476d_1ce4_e5b9)
                ^ u64::from(what).wrapping_mul(0x94d0_49bb_1331_11eb),
        )
    }

    fn throw(&mut self) -> f64 {
        // SplitMix64.
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests;
