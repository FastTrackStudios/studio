//! What was heard, cut into notes; and a note's pitch taken apart into its
//! centre, its drift and its vibrato.
//!
//! The cut is the one SwiftF0's author found (`segment_notes` in
//! `swift-f0` 9495fd31, MIT): of every way to cut the frames into notes and
//! gaps, the cheapest, where a note costs a little to have, each of its
//! frames costs by how far it is from the note's one pitch and how unsure or
//! quiet it is, and a gap is free. It's found exactly, by going over the
//! frames once.

use pitch_detection_dsp::swift_f0::{FRAME_SECONDS, VOICED};
use vocal_tuning::{MIN_NOTE, Note, NoteEdit, NoteId};

use crate::listen::{CURVE_HOP, Heard};
use crate::to_midi;

/// What a note costs, in frames: a new pitch a semitone away is a note once
/// it lasts this long. (Of 45 to 80 ms this and [`WOBBLE`] agreed best with
/// the 40 singers of vocadito as marked by hand: `examples/listening.rs`.)
const HOLD_SECONDS: f64 = 0.06;
/// Nearer than this to its note, in semitones, a frame costs nothing:
/// vibrato and drift aren't notes.
const WOBBLE: f64 = 0.2;
/// A frame further than this from its note, in semitones, costs no more.
const FAR: f64 = 2.0;
/// Frames either side that say whether a frame is a dip in loudness.
const DIP_FRAMES: usize = 4;
/// Drift is what's left of the pitch averaged over this long: two cycles of
/// a vibrato.
const DRIFT_SECONDS: f64 = 0.36;
/// The first and last of a note, in seconds, that are getting to it and
/// leaving it, when it's long enough to say.
const APPROACH: f64 = 0.04;

struct Cut {
    first: usize,
    /// One past its last frame.
    end: usize,
}

impl Heard {
    /// Its notes, numbered from 1 in time order, nothing asked of them.
    pub fn notes(&self) -> Vec<Note> {
        let mut notes: Vec<Note> = Vec::new();
        for cut in self.cuts() {
            let (from, to) = ((cut.first as f64 - 0.5) * FRAME_SECONDS, (cut.end as f64 - 0.5) * FRAME_SECONDS);
            let Some((start, end)) = self.fit(from.max(0.0), to) else {
                continue;
            };
            let start = notes.last().map_or(start, |before| start.max(before.end));
            if end - start < MIN_NOTE {
                continue;
            }
            let Some(sung) = self.centre(start, end) else { continue };
            let id = NoteId(notes.len() as u32 + 1);
            notes.push(Note {
                id,
                start,
                end,
                sung,
                confidence: self.confidence(start, end).clamp(0.0, 1.0),
                edit: NoteEdit::NONE,
            });
        }
        notes
    }

    /// The pitch a stretch of the take is heard at: the middle of its curve,
    /// its first and last moments left out when there's enough without them.
    pub fn centre(&self, from: f64, to: f64) -> Option<f64> {
        let edge = APPROACH.min((to - from) * 0.2);
        let inside = self.voiced_between(from + edge, to - edge);
        let mut pitches = if inside.is_empty() { self.voiced_between(from, to) } else { inside };
        if pitches.is_empty() {
            return None;
        }
        pitches.sort_by(f64::total_cmp);
        // The middle half's mean: steady like a median, finer than one.
        let quarter = pitches.len() / 4;
        let middle = &pitches[quarter..pitches.len() - quarter];
        Some(middle.iter().sum::<f64>() / middle.len() as f64)
    }

    fn voiced_between(&self, from: f64, to: f64) -> Vec<f64> {
        let (first, last) = ((from / CURVE_HOP).ceil().max(0.0) as usize, (to / CURVE_HOP) as usize);
        let end = (last + 1).min(self.curve.len());
        self.curve[first.min(end)..end]
            .iter()
            .filter(|pitch| !pitch.is_nan())
            .map(|pitch| f64::from(*pitch))
            .collect()
    }

    /// The cut's edges moved to where the voice itself starts or stops, when
    /// that's within a frame or two.
    fn fit(&self, from: f64, to: f64) -> Option<(f64, f64)> {
        let near = 2.0 * FRAME_SECONDS;
        let spans: Vec<(f64, f64)> = self
            .runs
            .iter()
            .map(|run| (run.span().0 / self.rate, run.span().1 / self.rate))
            .filter(|(a, b)| *b > from && *a < to)
            .collect();
        let (first, last) = (spans.first()?, spans.last()?);
        let start = if (first.0 - from).abs() <= near || first.0 > from {
            first.0
        } else {
            from
        };
        let end = if (last.1 - to).abs() <= near || last.1 < to { last.1 } else { to };
        Some((start, end))
    }

    fn cuts(&self) -> Vec<Cut> {
        let frames = &self.frames_16ms;
        let count = frames.len();
        let pitch: Vec<f64> = frames
            .iter()
            .enumerate()
            .map(|(n, frame)| self.pitch_at(n as f64 * FRAME_SECONDS).unwrap_or(to_midi(f64::from(frame.hz))))
            .collect();
        let weight: Vec<f64> = frames.iter().map(|frame| f64::from(frame.confidence)).collect();
        let level: Vec<f64> = (0..count)
            .map(|n| f64::from(self.loudness[((n as f64 * FRAME_SECONDS / CURVE_HOP).round() as usize).min(self.loudness.len() - 1)]))
            .collect();
        let loudest = |from: usize, to: usize| level[from..to].iter().copied().fold(f64::MIN, f64::max);
        // What a frame costs a note whatever its pitch: being unsure, or a
        // dip (the same pitch sung again).
        let own: Vec<f64> = (0..count)
            .map(|n| {
                let sure = weight[n].clamp(0.01, 0.99);
                let around = loudest(n.saturating_sub(DIP_FRAMES), n + 1).min(loudest(n, (n + DIP_FRAMES + 1).min(count)));
                -(sure / (1.0 - sure)).ln() + (around - level[n] - 3.0).max(0.0)
            })
            .collect();
        let mut centres: Vec<f64> = (0..count)
            .filter(|n| weight[*n] >= f64::from(VOICED))
            .map(|n| (pitch[n] * 20.0).round() / 20.0)
            .collect();
        centres.sort_by(f64::total_cmp);
        centres.dedup();
        if centres.is_empty() {
            return Vec::new();
        }
        // The cheapest way to be in a note of each centre after each frame,
        // where that note began, and the cheapest way to be in none.
        let new_note = HOLD_SECONDS / FRAME_SECONDS;
        let mut costs = vec![f64::INFINITY; centres.len()];
        let mut began = vec![0usize; centres.len()];
        let mut cheapest = 0.0;
        let mut back: Vec<Option<usize>> = Vec::with_capacity(count);
        for n in 0..count {
            let fresh = cheapest + new_note;
            let mut best = (f64::INFINITY, 0);
            for ((cost, began), centre) in costs.iter_mut().zip(&mut began).zip(&centres) {
                if fresh < *cost {
                    (*cost, *began) = (fresh, n);
                }
                *cost += weight[n] * ((pitch[n] - centre).abs() - WOBBLE).clamp(0.0, FAR) + own[n];
                if *cost < best.0 {
                    best = (*cost, *began);
                }
            }
            back.push((best.0 < cheapest).then_some(best.1));
            cheapest = best.0.min(cheapest);
        }
        let mut cuts = Vec::new();
        let mut end = count;
        while end > 0 {
            match back[end - 1] {
                Some(first) => {
                    cuts.push(Cut { first, end });
                    end = first;
                }
                None => end -= 1,
            }
        }
        cuts.reverse();
        cuts
    }
}

/// A note's pitch taken apart: at every point of the curve inside it, its
/// distance from the note's centre as slow drift and as vibrato, in
/// semitones.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Shape {
    /// The curve's first point inside the note.
    pub first: usize,
    pub drift: Vec<f32>,
    pub vibrato: Vec<f32>,
}

impl Shape {
    /// Drift and vibrato at a second of the take; none outside the note.
    pub fn at(&self, seconds: f64) -> (f64, f64) {
        let point = (seconds / CURVE_HOP - self.first as f64).round().max(0.0) as usize;
        match (self.drift.get(point), self.vibrato.get(point)) {
            (Some(drift), Some(vibrato)) => (f64::from(*drift), f64::from(*vibrato)),
            _ => (0.0, 0.0),
        }
    }
}

/// Take apart the pitch of `note`, sung in a take of this pitch curve
/// ([`Heard::curve`]).
pub fn shape(curve: &[f32], note: &Note) -> Shape {
    let first = (note.start / CURVE_HOP).ceil() as usize;
    let end = ((note.end / CURVE_HOP) as usize + 1).min(curve.len());
    if first >= end {
        return Shape::default();
    }
    let mut off: Vec<f64> = curve[first..end].iter().map(|pitch| f64::from(*pitch) - note.sung).collect();
    // Across a break in the voice the last pitch is held.
    let mut held = off.iter().copied().find(|x| !x.is_nan()).unwrap_or(0.0);
    for x in &mut off {
        if x.is_nan() {
            *x = held;
        }
        held = *x;
    }
    let drift = slow(&off);
    Shape {
        first,
        vibrato: off.iter().zip(&drift).map(|(off, drift)| (off - drift) as f32).collect(),
        drift: drift.iter().map(|drift| *drift as f32).collect(),
    }
}

/// `values` with the vibrato averaged out: each the mean of what's within
/// half a [`DRIFT_SECONDS`], the nearest counting most (a Hann window, which
/// passes nothing at all of 5.6 Hz), the ends mirrored so they aren't pulled
/// in.
fn slow(values: &[f64]) -> Vec<f64> {
    let count = values.len() as i64;
    let half = (DRIFT_SECONDS / CURVE_HOP / 2.0) as i64;
    let at = |n: i64| -> f64 {
        let last = count - 1;
        // Mirrored through the end point, so a slope goes on.
        let (end, mirrored) = match n {
            n if n < 0 => (0, -n),
            n if n > last => (last, 2 * last - n),
            n => return values[n as usize],
        };
        2.0 * values[end as usize] - values[mirrored.clamp(0, last) as usize]
    };
    let window: Vec<f64> = (-half..=half)
        .map(|k| 0.5 + 0.5 * (core::f64::consts::PI * k as f64 / (half + 1) as f64).cos())
        .collect();
    let whole: f64 = window.iter().sum();
    (0..count)
        .map(|n| (-half..=half).zip(&window).map(|(k, weight)| at(n + k) * weight).sum::<f64>() / whole)
        .collect()
}
