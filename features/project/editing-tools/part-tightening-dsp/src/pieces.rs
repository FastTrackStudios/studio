//! The moves as slices.

use super::{Move, STILL, Settings};

/// The cut is at the quietest point from this long before the attack, seconds,
const AHEAD_MOST: f64 = 0.005;
/// to this long before it.
const AHEAD_LEAST: f64 = 0.002;
/// What of a note is its attack, which no fade and no repeat touches, seconds.
const ATTACK: f64 = 0.010;
/// A crossfade, seconds: this where there is room,
const FADE: f64 = 0.008;
/// and never less than this.
const FADE_LEAST: f64 = 0.002;
/// How far back in the tail a place to repeat from is looked for, seconds.
const TAIL: f64 = 0.5;

/// A stretch of the recording, and where it plays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    /// What of the recording.
    pub from: (f64, f64),
    /// Where it plays: as long as `from`.
    pub to: (f64, f64),
    /// Its fade in, seconds: over the fade out of the piece before.
    pub fade_in: f64,
    /// Its fade out, seconds.
    pub fade_out: f64,
}

/// The slices that carry out `moves` within `span` of the recording.
///
/// Each cut is just before an attack, at the quietest point there, and the
/// two pieces overlap by their crossfade, which ends at the cut. Where a note
/// goes later than the one before, its piece starts earlier in the recording:
/// the tail of the note before is heard on, joined at its quietest point.
/// Notes that move alike stay one piece, and so do notes closer than `least_note`.
///
/// `quiet` answers the quietest point between two times of the recording.
#[must_use]
pub fn pieces(moves: &[Move], span: (f64, f64), quiet: &dyn Fn(f64, f64) -> f64, settings: &Settings) -> Vec<Piece> {
    let (start, end) = span;
    if end <= start {
        return Vec::new();
    }
    let quietest = |from: f64, to: f64| {
        let at = quiet(from, to);
        if at.is_finite() { at.clamp(from, to) } else { to }
    };
    // The piece being made: where it starts, its shift, its fade in, and
    // where the last attack in it is over (nothing before the first note).
    let mut from = start;
    let mut shift = 0.0;
    let mut fade_in = 0.0;
    let mut clear = start;
    // The last note that was parted from the one before it.
    let mut parted = f64::MIN;
    let mut out = Vec::new();

    for m in moves.iter().filter(|m| m.from >= start && m.from < end) {
        let own = m.shift();
        let flam = m.from - parted < settings.least_note;
        if !flam {
            parted = m.from;
        }
        if flam || (own - shift).abs() <= STILL {
            clear = m.from + ATTACK;
            continue;
        }
        let later = own - shift;
        // The room for a cut and its fade, in the recording and where it plays.
        let room = m.from - AHEAD_LEAST - clear + later.min(0.0);
        if room < FADE_LEAST {
            if from <= start && out.is_empty() && m.from - start < ATTACK {
                // The span starts with this note: nothing is before it.
                fade_in = (m.from - start).min(FADE_LEAST);
                shift = own;
            }
            // Else too close behind the note before to part them.
            clear = m.from + ATTACK;
            continue;
        }
        let cut = if room >= AHEAD_MOST - AHEAD_LEAST + FADE_LEAST {
            quietest(m.from - AHEAD_MOST, m.from - AHEAD_LEAST)
        } else {
            m.from - AHEAD_LEAST
        };
        // Where the piece before ends, in the recording; the next one starts
        // `later` before that, so that they meet.
        let (stop, fade) = if later <= 0.0 {
            let stop = cut + later;
            (stop, FADE.min(stop - clear).max(0.0))
        } else {
            let first = clear + later + FADE_LEAST;
            if first < cut {
                let stop = quietest((first + FADE - FADE_LEAST).max(cut - TAIL).min(cut), cut);
                (stop, FADE.min(stop - later - clear))
            } else {
                // More hole than tail: all the tail there is, and silence before it.
                let fade = FADE_LEAST.min((cut - clear) / 2.0);
                out.push(Piece {
                    from: (from, cut),
                    to: (from + shift, cut + shift),
                    fade_in,
                    fade_out: fade,
                });
                (from, shift, fade_in, clear) = (clear, own, fade, m.from + ATTACK);
                continue;
            }
        };
        // Something of the piece before is heard alone, however short it is.
        let fade = fade.min((stop - from) / 2.0);
        out.push(Piece {
            from: (from, stop),
            to: (from + shift, stop + shift),
            fade_in,
            fade_out: fade,
        });
        from = stop - later - fade;
        shift = own;
        fade_in = fade;
        clear = m.from + ATTACK;
    }
    // A last piece that went later is cut where the span ends.
    let stop = end - shift.max(0.0);
    if stop > from {
        let room = (stop - clear).max(0.0);
        let fade_out = if shift.abs() <= STILL { 0.0 } else { FADE.min(room) };
        out.push(Piece {
            from: (from, stop),
            to: (from + shift, stop + shift),
            fade_in,
            fade_out,
        });
    }
    out
}
