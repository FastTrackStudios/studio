//! How often what someone does is said to the others: at once when it's the
//! first in a while, then no more often than their eyes need, and never
//! without the last of it. A pointer that stops ends where it stopped.
//!
//! What moves (the pointer, a drag, a held fader, the view) has a pace of its own that
//! falls as more people come, for each of them hears everybody. What stands
//! (a selection, a cursor, an open effect) has a slower one. The playhead is said the moment
//! it does anything else than was foreseen.

use crate::Presence;

/// How often what stands is said at most.
pub const STANDS_EVERY_MS: f64 = 150.0;

/// How often what moves is said at most, `people` being here.
#[must_use]
pub const fn moves_every_ms(people: usize) -> f64 {
    match people {
        0..=8 => 33.0,
        9..=16 => 66.0,
        _ => 200.0,
    }
}

/// Presence on its way to the others.
#[derive(Debug, Clone, Default)]
pub struct Pace {
    /// What they have.
    said: Option<Presence>,
    moved_ms: f64,
    stood_ms: f64,
}

impl Pace {
    /// What to say at `now_ms` of `ours`: nothing while they have it, or
    /// while it isn't its turn. Asked again and again, it gives the last of
    /// everything.
    pub fn next(&mut self, ours: &Presence, people: usize, now_ms: f64) -> Option<Presence> {
        let Some(said) = &self.said else {
            return Some(self.all(ours, now_ms));
        };
        // Taken apart whole: a field added later has to be given its pace.
        let Presence {
            mixer,
            timeline,
            pointer,
            playhead,
            gesture,
            midi,
            chart,
            looking,
            in_midi,
            open,
            seat,
            claims,
        } = ours;
        let has_moved =
            (&said.pointer, &said.gesture, &said.mixer, &said.looking, &said.in_midi) != (pointer, gesture, mixer, looking, in_midi);
        let has_changed = (&said.timeline, &said.midi, &said.chart, &said.open, &said.seat) != (timeline, midi, chart, open, seat);
        let moves = has_moved && now_ms - self.moved_ms >= moves_every_ms(people);
        let stands = has_changed && now_ms - self.stood_ms >= STANDS_EVERY_MS;
        // What's claimed is said at once too: the others' next edit asks.
        let plays = (&said.playhead, &said.claims) != (playhead, claims);
        if !(moves || stands || plays) {
            return None;
        }
        let mut next = said.clone();
        next.playhead = *playhead;
        next.claims = claims.clone();
        if moves {
            self.moved_ms = now_ms;
            next.pointer = *pointer;
            next.gesture = gesture.clone();
            next.mixer = mixer.clone();
            next.looking = *looking;
            next.in_midi = in_midi.clone();
        }
        if stands {
            self.stood_ms = now_ms;
            next.timeline = timeline.clone();
            next.midi = midi.clone();
            next.chart = chart.clone();
            next.open = open.clone();
            next.seat.clone_from(seat);
        }
        self.said = Some(next.clone());
        Some(next)
    }

    /// Whether they have all of `ours`.
    #[must_use]
    pub fn has_said(&self, ours: &Presence) -> bool {
        self.said.as_ref() == Some(ours)
    }

    /// All of `ours`, whoever's turn it is: to a newcomer, at a heartbeat.
    pub fn all(&mut self, ours: &Presence, now_ms: f64) -> Presence {
        self.moved_ms = now_ms;
        self.stood_ms = now_ms;
        self.said = Some(ours.clone());
        ours.clone()
    }
}
