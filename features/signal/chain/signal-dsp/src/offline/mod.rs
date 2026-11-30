//! Offline blocks: DSP that runs once over a track's whole audio, like
//! ARA, and leaves raw automation behind.
//!
//! A block kind is [`Mode::Realtime`] (it processes what arrives, live)
//! or [`Mode::Offline`]. An offline block has two halves:
//!
//! - **analysis** (control thread, once): reads the audio arriving at the
//!   block over the song or a range of it, and makes either **lanes**
//!   (curves on the block's own parameters: [`Curve`]) or static
//!   **values** (an alignment). Kept in the block's spec as an
//!   [`Analysis`], with what it was made from, so an edit upstream marks
//!   it stale.
//! - **apply** (audio thread, every block): a cheap stage that plays those
//!   parameters — a gain, a band's gain, a delay, a polarity, an all-pass.
//!   It sits in the chain like any block: bypassed, moved, removed.
//!
//! Who plays the lanes ([`Playback`]):
//!
//! - **the host**: written as its ordinary automation of the Signal FX's
//!   own parameters through `com.fasttrackstudio.host-automation/1`
//!   (Studio), then shown, edited, undone and carried with edits there;
//! - **Signal itself**: where the host offers no such extension (another
//!   DAW), the graph plays them against the transport ([`SelfPlay`] in the
//!   graph), exactly as host automation would set them; a "print" writes
//!   them into the host's automation while it records.
//!
//! The kinds: [`level`] (the vocal leveler: gate, breath, ride and de-ess
//! lanes) and [`align`] (delay, polarity and phase rotation, as values).

use alloc::vec::Vec;

pub mod align;
pub mod capture;
pub mod level;

pub(crate) use signal::offline::{Curve, EDGE_S, Mode, Playback, Range, State, mode_of};

/// Reading a [`Curve`] at a time: the maths a contract can't hold (a
/// fused multiply-add).
pub trait CurveAt {
    /// The value at `t`.
    fn value_at(&self, t: f64) -> Option<f32>;

    /// The points inside `range`, and the value at each end (so a part of
    /// a lane can be written back over the same range).
    fn within(&self, range: Range) -> Curve;
}

impl CurveAt for Curve {
    fn value_at(&self, t: f64) -> Option<f32> {
        let at = self.0.partition_point(|p| p.0 <= t);
        segment_value(&self.0, at, t)
    }

    fn within(&self, range: Range) -> Curve {
        let mut out: Vec<(f64, f32)> = Vec::new();
        if let Some(v) = self.value_at(range.from) {
            out.push((range.from, v));
        }
        out.extend(self.0.iter().filter(|p| p.0 > range.from && p.0 < range.to).copied());
        Curve(out)
    }
}

/// The value at `t` given `at`, the index of the first point after it.
fn segment_value(points: &[(f64, f32)], at: usize, t: f64) -> Option<f32> {
    let after = points.get(at);
    let before = at.checked_sub(1).and_then(|i| points.get(i));
    Some(match (before, after) {
        (Some(a), Some(b)) if b.0 > a.0 => {
            let k = (t - a.0) / (b.0 - a.0);
            #[allow(clippy::cast_possible_truncation)]
            let v = k.mul_add(f64::from(b.1) - f64::from(a.1), f64::from(a.1)) as f32;
            v
        }
        (Some(a), _) => a.1,
        (None, Some(b)) => b.1,
        (None, None) => return None,
    })
}

/// Reads a [`Curve`] forwards without searching: what the audio thread
/// holds while the transport plays on. A jump (a seek) searches once.
#[derive(Clone, Copy, Debug, Default)]
pub struct Cursor {
    /// The first point after the last time read.
    at: usize,
    last: f64,
}

impl Cursor {
    /// The value at `t`, moving the cursor there. Allocation-free.
    pub fn value(&mut self, curve: &Curve, t: f64) -> Option<f32> {
        let p = &curve.0;
        if t < self.last {
            self.at = p.partition_point(|q| q.0 <= t);
        } else {
            while p.get(self.at).is_some_and(|q| q.0 <= t) {
                self.at += 1;
            }
        }
        self.last = t;
        segment_value(p, self.at, t)
    }

    /// The first breakpoint after `t` (`t` at or past the cursor).
    #[must_use]
    pub fn next_after(&self, curve: &Curve, t: f64) -> Option<f64> {
        curve.0.get(self.at..)?.iter().find(|q| q.0 > t).map(|q| q.0)
    }
}

// ── Signal playing the lanes itself ────────────────────────────────────

/// One lane the graph plays itself, against the transport.
pub struct PlayedLane {
    pub lane: usize,
    pub block: usize,
    pub param: usize,
    pub curve: Curve,
    pub cursor: Cursor,
}

/// The lanes a graph plays (preallocated when it is built) and the clock
/// it expects next, to tell a seek from playing on.
#[derive(Default)]
pub struct SelfPlay {
    pub lanes: Vec<PlayedLane>,
    pub expected: Option<u64>,
    pub sample_rate: f64,
}

impl SelfPlay {
    /// The first breakpoint of any lane after song frame `clock`, as frames
    /// from it (at least 1): where the processor ends a piece.
    ///
    /// The piece ends at the last frame at or before the breakpoint, so the
    /// curve is one straight segment over it; the next piece, a frame
    /// long when the breakpoint falls between two frames, starts on the
    /// curve's own value there. Every frame then plays the curve at its
    /// own time, exactly.
    #[must_use]
    pub fn frames_to_next(&self, clock: u64) -> Option<usize> {
        if self.lanes.is_empty() || self.sample_rate <= 0.0 {
            return None;
        }
        #[allow(clippy::cast_precision_loss)]
        let t = clock as f64 / self.sample_rate;
        let next = self
            .lanes
            .iter()
            .filter_map(|l| l.cursor.next_after(&l.curve, t))
            .fold(f64::INFINITY, f64::min);
        if !next.is_finite() {
            return None;
        }
        let frames = libm::floor((next - t) * self.sample_rate).max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        Some(frames as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn curve() -> Curve {
        Curve(alloc::vec![(1.0, 0.0), (2.0, -10.0), (4.0, -10.0)])
    }

    #[test]
    fn a_curve_ramps_between_and_holds_outside() {
        let c = curve();
        assert_eq!(c.value_at(0.0), Some(0.0));
        assert_eq!(c.value_at(1.5), Some(-5.0));
        assert_eq!(c.value_at(3.0), Some(-10.0));
        assert_eq!(c.value_at(9.0), Some(-10.0));
        assert_eq!(Curve::default().value_at(1.0), None);
        assert_eq!(c.next_after(1.0), Some(2.0));
    }

    #[test]
    fn a_cursor_reads_what_a_search_does_forwards_and_after_a_seek() {
        let c = curve();
        let mut cur = Cursor::default();
        for t in [0.0, 0.5, 1.0, 1.25, 2.0, 3.0, 5.0, 1.5, 1.75] {
            assert_eq!(cur.value(&c, t), c.value_at(t), "{t}");
        }
    }

    #[test]
    fn a_splice_replaces_only_its_range() {
        let c = curve();
        let part = Curve(alloc::vec![(2.5, 3.0), (3.5, 3.0)]);
        let s = c.spliced(Range::new(2.0, 4.0), &part);
        assert_eq!(s.0, [(1.0, 0.0), (2.5, 3.0), (3.5, 3.0), (4.0, -10.0)]);
    }

}
