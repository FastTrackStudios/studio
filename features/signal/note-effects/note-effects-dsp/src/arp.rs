//! Held notes played in time: the arpeggiator, and note repeat.

use midi::MidiEvent;
use note_effects::{NoteEffect, Pattern, Rate, STEPS};
use processor::Events;

use crate::{
    CLOSE, Core, Dice, Key, MOST_KEYS, Now,
    later::{Due, Strike, frame_of},
    loud,
};

/// Where the pattern is.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Arp {
    running: bool,
    /// Its first key has just come down.
    first: bool,
    /// Steps are counted on the song's clock, not the core's own.
    song: bool,
    /// Where step 0 is on that clock.
    origin: f64,
    /// The next step's number and place, once worked out.
    next: Option<(i64, f64)>,
    last: Option<i64>,
    /// How many steps have played a note.
    count: usize,
}

/// How far apart steps are, and how late every second one is.
#[derive(Clone, Copy)]
struct Timing {
    every: f64,
    late: f64,
    gate: f64,
}

impl Arp {
    pub(crate) fn is_running(&self) -> bool {
        self.running
    }

    pub(crate) fn on_the_song(&self) -> bool {
        self.song
    }

    /// The first key is down.
    pub(crate) fn begin(&mut self) {
        *self = Arp {
            running: true,
            first: true,
            last: self.last,
            song: self.song,
            ..Arp::default()
        };
    }

    /// Work out the next step again: its timing has changed.
    pub(crate) fn look_again(&mut self) {
        self.next = None;
    }

    /// The song is somewhere else.
    pub(crate) fn elsewhere(&mut self) {
        if self.song {
            self.next = None;
            self.last = None;
        }
    }

    /// The next step's frame in a span whose first is at `clock`.
    pub(crate) fn frame(&self, clock: f64, per_frame: f64) -> Option<u32> {
        self.next.map(|(_, at)| frame_of(at - clock, per_frame))
    }
}

impl Core {
    fn timing(&self) -> Timing {
        let v = &self.values;
        let [rate, gate, swing] = if self.effect == NoteEffect::Repeat { [0, 1, 2] } else { [1, 3, 4] };
        let every = Rate::from_index(v.choice(rate)).quarters();
        Timing {
            every,
            late: v.at(swing).clamp(0.0, 1.0) * every / 3.0,
            gate: v.at(gate) * every,
        }
    }

    /// Work out the next step, if there are keys to play and it isn't yet.
    pub(crate) fn aim(&mut self, now: Now) {
        if !self.arp.running {
            return;
        }
        if self.keys.is_empty() {
            self.arp = Arp::default();
            return;
        }
        let song = now.span.playing && self.effect == NoteEffect::Arpeggiator && self.values.choice(6) == 0;
        let moved = song != self.arp.song;
        if !moved && self.arp.next.is_some() {
            return;
        }
        let clock = self.clock(now.span, song) + now.into();
        let Timing { every, late, .. } = self.timing();
        let arp = &mut self.arp;
        if moved {
            arp.last = None;
        }
        if song {
            arp.origin = 0.0;
        } else if moved || arp.first {
            arp.origin = clock;
            arp.last = None;
        }
        // A note written on a step comes in on the frame nearest it, which
        // can be the one after.
        let from = clock
            - if arp.first {
                now.span.per_frame
            } else {
                CLOSE * now.span.per_frame
            };
        (arp.song, arp.first) = (song, false);
        let place = |n: i64| arp.origin + n as f64 * every + if n.rem_euclid(2) == 1 { late } else { 0.0 };
        let mut n = ((from - arp.origin) / every).floor() as i64 - 1;
        while place(n) < from || arp.last.is_some_and(|last| n <= last) {
            n += 1;
        }
        arp.next = Some((n, place(n)));
    }

    /// The step that's due.
    pub(crate) fn step(&mut self, now: Now, out: &mut Events<MidiEvent>) {
        let Some((n, at)) = self.arp.next.take() else { return };
        self.arp.last = Some(n);
        let v = self.values;
        // The gate is counted from the step, not from the frame it's on.
        let begins = self.quarter + at - self.clock(now.span, self.arp.song);
        let next_frame = self.quarter + now.into() + now.span.per_frame;
        let ends = Due::Quarter((begins + self.timing().gate).max(next_frame));
        if self.effect == NoteEffect::Repeat {
            for held in 0..self.keys.len() {
                let key = self.keys[held];
                let velocity = f64::from(key.velocity) * (1.0 - v.at(3).clamp(0.0, 1.0)).powi(key.times);
                if velocity < 1.0 {
                    continue;
                }
                self.keys[held].times += 1;
                self.play(key, i32::from(key.key), velocity, ends, now, out);
            }
            return;
        }
        let steps = v.whole(8).clamp(1, STEPS as i32);
        let level = v.at(9 + n.rem_euclid(i64::from(steps)) as usize);
        if level <= 0.0 {
            return;
        }
        let count = self.arp.count;
        self.arp.count += 1;
        let octaves = v.whole(2).clamp(1, 4) as usize;
        let pattern = Pattern::from_index(v.choice(0));
        if pattern == Pattern::Chord {
            let up = 12 * (count % octaves) as i32;
            for held in 0..self.keys.len() {
                let key = self.keys[held];
                self.play(key, i32::from(key.key) + up, f64::from(key.velocity) * level, ends, now, out);
            }
            return;
        }
        let most = self.keys.len() * octaves;
        let which = match pattern {
            Pattern::Down => most - 1 - count % most,
            Pattern::UpDown => {
                let around = count % (2 * most - 2).max(1);
                if around < most { around } else { 2 * most - 2 - around }
            }
            Pattern::Random => {
                let throw = Dice::new(v.whole(7) as u64, n, 0).throw();
                ((throw * most as f64) as usize).min(most - 1)
            }
            Pattern::Up | Pattern::AsPlayed | Pattern::Chord => count % most,
        };
        let (nth, up) = (which % self.keys.len(), 12 * (which / self.keys.len()) as i32);
        let key = if pattern == Pattern::AsPlayed {
            self.keys[nth]
        } else {
            self.nth_up(nth)
        };
        self.play(key, i32::from(key.key) + up, f64::from(key.velocity) * level, ends, now, out);
    }

    /// The held key with `n` below it.
    fn nth_up(&self, n: usize) -> Key {
        let mut order = [0u8; MOST_KEYS];
        let order = &mut order[..self.keys.len()];
        for (at, place) in order.iter_mut().enumerate() {
            *place = at as u8;
        }
        order.sort_unstable_by_key(|at| {
            let key = &self.keys[usize::from(*at)];
            (key.key, key.channel)
        });
        self.keys[usize::from(order[n])]
    }

    /// `key` struck by a step, until `ends`: played as `pitch`, brought down
    /// by octaves when there's no key that high.
    fn play(&mut self, key: Key, mut pitch: i32, velocity: f64, ends: Due, now: Now, out: &mut Events<MidiEvent>) {
        while pitch > 127 {
            pitch -= 12;
        }
        let tag = self.tag();
        let strike = Strike {
            tag,
            channel: key.channel,
            key: pitch as u8,
            velocity: loud(velocity),
            turn: key.turn,
        };
        self.sounding.start(strike, now.offset(), out);
        self.end_later(ends, tag, now, out);
    }
}
