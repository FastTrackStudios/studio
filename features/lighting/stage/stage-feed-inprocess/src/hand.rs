//! The hand on the stage's feed, as the desktop's camera input
//! (`stage_3d::controls::CameraInput`): one finger dragged orbits, two
//! fingers dragged pan and pinched dolly, a double tap goes back to the
//! venue's view (the desktop's Esc). Fingers by their pointer id, at
//! logical pixels, as the page's pointer events give them.

use std::time::{Duration, Instant};

use stage_3d::controls::{CameraInput, DOUBLE_CLICK_SECS};

/// A press that moves less than this (logical px) is a tap.
const TAP_SLOP: f32 = 10.0;

/// Two taps this far apart or nearer (logical px) are one double tap.
const DOUBLE_TAP_REACH: f32 = 30.0;

/// The fingers on the feed and the last tap.
#[derive(Debug, Default)]
pub struct Hand {
    /// Each finger: its id, where it is now.
    fingers: Vec<(i32, f32, f32)>,
    /// The press under way: where it began, and whether it moved past a
    /// tap's slop or had a second finger.
    press: Option<(f32, f32, bool)>,
    /// The last tap's time and place.
    tapped: Option<(Instant, f32, f32)>,
}

impl Hand {
    /// A finger down on the feed at `now`.
    pub fn down(&mut self, id: i32, x: f32, y: f32) -> Vec<CameraInput> {
        self.fingers.retain(|(had, _, _)| *had != id);
        self.fingers.push((id, x, y));
        match &mut self.press {
            None => self.press = Some((x, y, false)),
            // A second finger: not a tap.
            Some((_, _, moved)) => *moved = true,
        }
        Vec::new()
    }

    /// A finger moved to `x`, `y`: one finger orbits; with two, their
    /// middle's travel pans and their spread's change pinches.
    pub fn moved(&mut self, id: i32, x: f32, y: f32) -> Vec<CameraInput> {
        let Some(index) = self.fingers.iter().position(|(had, _, _)| *had == id) else {
            return Vec::new();
        };
        let before = self.fingers.clone();
        self.fingers[index] = (id, x, y);
        if let Some((from_x, from_y, moved)) = &mut self.press
            && (x - *from_x).hypot(y - *from_y) > TAP_SLOP
        {
            *moved = true;
        }
        if !self.press.is_some_and(|(_, _, moved)| moved) {
            return Vec::new();
        }
        match (before.as_slice(), self.fingers.as_slice()) {
            ([(_, bx, by)], [(_, ax, ay)]) => vec![CameraInput::Orbit { dx: ax - bx, dy: ay - by }],
            ([b0, b1, ..], [a0, a1, ..]) => {
                let middle = |p: &(i32, f32, f32), q: &(i32, f32, f32)| ((p.1 + q.1) / 2.0, (p.2 + q.2) / 2.0);
                let spread = |p: &(i32, f32, f32), q: &(i32, f32, f32)| (p.1 - q.1).hypot(p.2 - q.2);
                let (mb, ma) = (middle(b0, b1), middle(a0, a1));
                let mut out = Vec::new();
                if ma != mb {
                    out.push(CameraInput::Pan {
                        dx: ma.0 - mb.0,
                        dy: ma.1 - mb.1,
                    });
                }
                let (sb, sa) = (spread(b0, b1), spread(a0, a1));
                if sb > 1.0 && (sa - sb).abs() > f32::EPSILON {
                    out.push(CameraInput::Pinch { by: sa / sb - 1.0 });
                }
                out
            }
            _ => Vec::new(),
        }
    }

    /// A finger lifted (or cancelled) at `now`: the last of a press that
    /// didn't move is a tap; a second tap soon after and near the first
    /// goes back to the venue's view.
    pub fn up(&mut self, id: i32, now: Instant) -> Vec<CameraInput> {
        self.fingers.retain(|(had, _, _)| *had != id);
        if !self.fingers.is_empty() {
            return Vec::new();
        }
        let Some((x, y, moved)) = self.press.take() else {
            return Vec::new();
        };
        if moved {
            self.tapped = None;
            return Vec::new();
        }
        match self.tapped.take() {
            Some((then, tx, ty))
                if now.duration_since(then) <= Duration::from_secs_f32(DOUBLE_CLICK_SECS) && (x - tx).hypot(y - ty) <= DOUBLE_TAP_REACH =>
            {
                vec![CameraInput::Back]
            }
            _ => {
                self.tapped = Some((now, x, y));
                Vec::new()
            }
        }
    }

    /// Whether a finger is on the feed: a drag under way.
    pub fn holding(&self) -> bool {
        !self.fingers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_finger_orbits_once_past_a_taps_slop() {
        let mut hand = Hand::default();
        hand.down(1, 100.0, 100.0);
        assert!(hand.moved(1, 104.0, 100.0).is_empty(), "inside the slop: maybe a tap");
        assert_eq!(hand.moved(1, 120.0, 90.0), vec![CameraInput::Orbit { dx: 16.0, dy: -10.0 }]);
        assert_eq!(hand.moved(1, 130.0, 90.0), vec![CameraInput::Orbit { dx: 10.0, dy: 0.0 }]);
        assert!(hand.up(1, Instant::now()).is_empty());
        assert!(!hand.holding());
    }

    #[test]
    fn two_fingers_pan_and_pinch() {
        let mut hand = Hand::default();
        hand.down(1, 100.0, 100.0);
        hand.down(2, 200.0, 100.0);
        // Both moved right by 10, one event a finger: a pan of 10 in all,
        // the spread back where it was.
        let mut out = hand.moved(1, 110.0, 100.0);
        out.extend(hand.moved(2, 210.0, 100.0));
        let panned: f32 = out
            .iter()
            .map(|input| if let CameraInput::Pan { dx, .. } = input { *dx } else { 0.0 })
            .sum();
        let pinched: f32 = out
            .iter()
            .map(|input| {
                if let CameraInput::Pinch { by } = input {
                    (1.0 + by).ln()
                } else {
                    0.0
                }
            })
            .sum();
        assert!((panned - 10.0).abs() < 1e-4, "{out:?}");
        assert!(pinched.abs() < 1e-4, "{out:?}");
        // Spread from 100 to 150 around the same middle: closer.
        let mut out = hand.moved(1, 85.0, 100.0);
        out.extend(hand.moved(2, 235.0, 100.0));
        let pinched: f32 = out
            .iter()
            .map(|input| {
                if let CameraInput::Pinch { by } = input {
                    (1.0 + by).ln()
                } else {
                    0.0
                }
            })
            .sum();
        assert!((pinched - 1.5_f32.ln()).abs() < 1e-4, "{out:?}");
    }

    #[test]
    fn a_double_tap_goes_back_and_a_drag_between_does_not() {
        let start = Instant::now();
        let mut hand = Hand::default();
        hand.down(1, 50.0, 50.0);
        assert!(hand.up(1, start).is_empty());
        hand.down(2, 52.0, 51.0);
        assert_eq!(hand.up(2, start + Duration::from_millis(200)), vec![CameraInput::Back]);

        hand.down(3, 50.0, 50.0);
        hand.up(3, start + Duration::from_secs(2));
        hand.down(4, 50.0, 50.0);
        hand.moved(4, 90.0, 50.0);
        assert!(hand.up(4, start + Duration::from_millis(2200)).is_empty(), "a drag is no tap");
    }

    #[test]
    fn taps_too_far_apart_in_time_are_two_taps() {
        let start = Instant::now();
        let mut hand = Hand::default();
        hand.down(1, 50.0, 50.0);
        hand.up(1, start);
        hand.down(1, 50.0, 50.0);
        assert!(hand.up(1, start + Duration::from_secs(1)).is_empty());
    }
}
