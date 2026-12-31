//! An item's time-warp: which frame of its content each frame of the item
//! plays, as a pure function of the item (its offset, rate, stretch
//! markers and reverse). Frames are at the engine's rate, which media is
//! decoded at.
//!
//! **Forward**, item frame `k` is played frame `p = k × rate` (a stretch
//! marker's `position` counts in these, as REAPER's do), and plays content
//! frame:
//! - with no stretch markers, `offset + p`;
//! - with markers, between two of them, the content between theirs, at a
//!   rate that runs from `v × (1 − s)` to `v × (1 + s)` across the span
//!   (`v` the span's average rate, `s` the first marker's slope); before
//!   the first marker and after the last, at the item's rate, unstretched
//!   (old Studio's `StretchMarker::source_position_at`,
//!   `daw-proto/src/stretch_marker/types.rs:92` at `6985ad98f`, which
//!   ignored the slope: a fault, not copied).
//!
//! **Reversed**, item frame `k` plays the forward warp's frame for
//! `length − 1 − k`: the item's content backwards, frame for frame (old
//! Studio played a reversed item forwards: a fault, not copied).
//!
//! Looping (the content starting again where it runs out) is the reader's:
//! a content frame past the media's end is read modulo its length.

use item::Item;

/// One stretch marker in frames: where in played frames, which content
/// frame, and its slope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pin {
    pub played: f64,
    pub content: f64,
    pub slope: f64,
}

/// An item's warp, in frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Warp {
    /// The content frame item frame 0 plays forward (no markers).
    pub offset: f64,
    /// Played frames per item frame.
    pub rate: f64,
    pub pins: Vec<Pin>,
    /// The item's length in frames, when it plays reversed.
    pub reversed: Option<f64>,
}

impl Warp {
    /// `item`'s warp at `frames_per_second`.
    pub fn of(item: &Item, frames_per_second: f64) -> Warp {
        Warp {
            offset: item.offset * frames_per_second,
            rate: item.rate,
            pins: item
                .stretch_markers
                .iter()
                .map(|marker| Pin {
                    played: marker.position * frames_per_second,
                    content: marker.source * frames_per_second,
                    slope: marker.slope,
                })
                .collect(),
            reversed: item.reversed.then(|| (item.length * frames_per_second).round()),
        }
    }

    /// The same, with the sound around each marker played at the speed it
    /// was recorded: `lead` item frames before it and `tail` after, what's
    /// between two stretched that much more. Less where two are close (a
    /// third of what is between), and not where the speed bends or it plays
    /// backwards.
    #[must_use]
    pub fn holding(mut self, lead: f64, tail: f64) -> Warp {
        if self.reversed.is_some() || self.rate <= 0.0 || self.pins.len() < 2 {
            return self;
        }
        let rate = self.rate;
        // How long can be held between two markers, item frames.
        let room = |a: &Pin, b: &Pin| {
            let steady = a.slope == 0.0 && (((b.content - a.content) * rate) / (b.played - a.played) - 1.0).abs() > 1e-4;
            if steady {
                ((b.played - a.played) / rate).min(b.content - a.content) / 3.0
            } else {
                0.0
            }
        };
        let moved = |pin: &Pin, by: f64| Pin {
            played: pin.played + by * rate,
            content: pin.content + by,
            slope: if by < 0.0 { 0.0 } else { pin.slope },
        };
        let mut held = Vec::with_capacity(self.pins.len() * 2);
        for (n, pin) in self.pins.iter().enumerate() {
            let before = n.checked_sub(1).map_or(0.0, |b| room(&self.pins[b], pin)).min(lead);
            let after = self.pins.get(n + 1).map_or(0.0, |next| room(pin, next)).min(tail);
            if before > 0.0 {
                held.push(moved(pin, -before));
            }
            if after > 0.0 || before == 0.0 {
                held.push(moved(pin, after));
            } else {
                held.push(*pin);
            }
        }
        self.pins = held;
        self
    }

    /// Whether it plays its content frame for frame from its offset.
    pub fn is_straight(&self) -> bool {
        self.rate == 1.0 && self.pins.is_empty() && self.reversed.is_none()
    }

    /// The content frame played frame `p` plays, forward.
    pub fn forward_played(&self, p: f64) -> f64 {
        let (Some(first), Some(last)) = (self.pins.first(), self.pins.last()) else {
            return self.offset + p;
        };
        if p <= first.played {
            return first.content - (first.played - p);
        }
        if p >= last.played {
            return last.content + (p - last.played);
        }
        let i = self.pins.partition_point(|pin| pin.played <= p);
        let (a, b) = (self.pins[i - 1], self.pins[i]);
        let (span, content) = (b.played - a.played, b.content - a.content);
        let u = (p - a.played) / span;
        a.content + content * ((1.0 - a.slope) * u + a.slope * u * u)
    }

    /// Content frames per played frame at played frame `p`, forward.
    fn forward_rate_played(&self, p: f64) -> f64 {
        let (Some(first), Some(last)) = (self.pins.first(), self.pins.last()) else {
            return 1.0;
        };
        if p < first.played || p >= last.played {
            return 1.0;
        }
        let i = self.pins.partition_point(|pin| pin.played <= p);
        let (a, b) = (self.pins[i - 1], self.pins[i]);
        let (span, content) = (b.played - a.played, b.content - a.content);
        let u = (p - a.played) / span;
        content / span * ((1.0 - a.slope) + 2.0 * a.slope * u)
    }

    /// The content frame item frame `k` plays forward.
    pub fn forward(&self, k: f64) -> f64 {
        if self.pins.is_empty() {
            // Kept as one product, so simple rates land on whole frames.
            return self.offset + k * self.rate;
        }
        self.forward_played(k * self.rate)
    }

    /// The content frame item frame `k` plays.
    pub fn at(&self, k: f64) -> f64 {
        match self.reversed {
            Some(length) => self.forward(length - 1.0 - k),
            None => self.forward(k),
        }
    }

    /// Content frames per item frame at item frame `k`: negative when
    /// reversed.
    pub fn speed(&self, k: f64) -> f64 {
        match self.reversed {
            Some(length) => -self.rate * self.forward_rate_played((length - 1.0 - k) * self.rate),
            None => self.rate * self.forward_rate_played(k * self.rate),
        }
    }

    /// The item frame that plays content frame `content` forward (the
    /// inverse of [`Warp::forward`]); none at a rate of 0.
    pub fn forward_inverse(&self, content: f64) -> Option<f64> {
        if self.rate <= 0.0 {
            return None;
        }
        let (Some(first), Some(last)) = (self.pins.first(), self.pins.last()) else {
            return Some((content - self.offset) / self.rate);
        };
        let played = if content <= first.content {
            first.played - (first.content - content)
        } else if content >= last.content {
            last.played + (content - last.content)
        } else {
            let i = self.pins.partition_point(|pin| pin.content <= content);
            let (a, b) = (self.pins[i - 1], self.pins[i]);
            let (span, along) = (b.played - a.played, b.content - a.content);
            let w = (content - a.content) / along;
            // a.slope × u² + (1 − a.slope) × u = w, for u in 0..1.
            let u = if a.slope.abs() < 1e-12 {
                w
            } else {
                let (qa, qb) = (a.slope, 1.0 - a.slope);
                (-qb + (qb * qb + 4.0 * qa * w).max(0.0).sqrt()) / (2.0 * qa)
            };
            a.played + u * span
        };
        Some(played / self.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pins(list: &[(f64, f64, f64)]) -> Vec<Pin> {
        list.iter()
            .map(|&(played, content, slope)| Pin { played, content, slope })
            .collect()
    }

    #[test]
    fn old_studio_s_marker_map_with_no_slope() {
        // Old `source_position_follows_the_marker_map`: 1 s of take time
        // plays 2 s of source between the markers, unstretched either side.
        let warp = Warp {
            offset: 0.0,
            rate: 1.0,
            pins: pins(&[(1.0, 1.0, 0.0), (2.0, 3.0, 0.0)]),
            reversed: None,
        };
        let got: Vec<f64> = [0.5, 1.0, 1.5, 2.0, 3.0].iter().map(|&k| warp.forward(k)).collect();
        assert_eq!(got, [0.5, 1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_held_marker_plays_at_speed_around_it_and_everything_else_stays_pinned() {
        let warp = Warp {
            offset: 0.0,
            rate: 1.0,
            pins: pins(&[(0.0, 0.0, 0.0), (1_000.0, 800.0, 0.0), (2_000.0, 2_000.0, 0.0)]),
            reversed: None,
        };
        let held = warp.clone().holding(50.0, 100.0);
        for k in [950.0, 1_000.0, 1_099.0] {
            assert!((held.speed(k) - 1.0).abs() < 1e-9, "{k}: {}", held.speed(k));
        }
        for pin in &warp.pins {
            assert!((held.forward(pin.played) - pin.content).abs() < 1e-9);
        }
        assert!(
            held.pins
                .windows(2)
                .all(|p| p[0].played < p[1].played && p[0].content < p[1].content)
        );
        // Two markers closer than what's held share what's between them.
        let close = Warp {
            pins: pins(&[(0.0, 0.0, 0.0), (30.0, 60.0, 0.0), (90.0, 90.0, 0.0)]),
            ..warp
        };
        let held = close.holding(50.0, 100.0);
        assert!(
            held.pins
                .windows(2)
                .all(|p| p[0].played < p[1].played && p[0].content < p[1].content),
            "{held:?}"
        );
    }

    #[test]
    fn a_slope_bends_the_span_and_keeps_its_ends() {
        // Span 0..10 played onto 0..20 content: average rate 2; slope 0.5
        // runs from 1 to 3.
        let warp = Warp {
            offset: 0.0,
            rate: 1.0,
            pins: pins(&[(0.0, 0.0, 0.5), (10.0, 20.0, 0.0)]),
            reversed: None,
        };
        assert_eq!(warp.forward(0.0), 0.0);
        assert!((warp.forward(10.0) - 20.0).abs() < 1e-12);
        assert!((warp.speed(0.0) - 1.0).abs() < 1e-12 && (warp.speed(9.999_999) - 3.0).abs() < 1e-5);
        assert!((warp.forward(5.0) - 7.5).abs() < 1e-12, "half way: 20 × (0.5 × 0.5 + 0.5 × 0.25)");
    }

    #[test]
    fn reversed_plays_the_last_frame_first() {
        let warp = Warp {
            offset: 100.0,
            rate: 1.0,
            pins: Vec::new(),
            reversed: Some(10.0),
        };
        let got: Vec<f64> = (0..10).map(|k| warp.at(f64::from(k))).collect();
        assert_eq!(got, [109.0, 108.0, 107.0, 106.0, 105.0, 104.0, 103.0, 102.0, 101.0, 100.0]);
        assert_eq!(warp.speed(3.0), -1.0);
    }

    use proptest::prelude::*;

    prop_compose! {
        /// A warp with up to six markers, each span 100 to 10,000 played
        /// frames onto 10 to 20,000 content frames, slopes −1 to 1, at a
        /// rate of 0.25 to 4.
        fn a_warp()(rate in 0.25..4.0f64, offset in 0.0..48_000.0f64,
                    spans in prop::collection::vec((100.0..10_000.0f64, 10.0..20_000.0f64, -1.0..=1.0f64), 0..6))
            -> Warp {
            let (mut played, mut content) = (offset, offset);
            let mut pins = Vec::new();
            for (p, c, slope) in spans {
                pins.push(Pin { played, content, slope });
                played += p;
                content += c;
            }
            if let Some(last) = pins.last_mut() {
                last.slope = 0.0;
            }
            Warp { offset, rate, pins, reversed: None }
        }
    }

    proptest! {
        #[test]
        fn it_always_moves_forward_and_its_speed_is_its_slope(warp in a_warp(), k in 0.0..100_000.0f64) {
            let (a, b) = (warp.forward(k), warp.forward(k + 1.0));
            prop_assert!(b >= a, "{a} then {b}");
            let h = 1e-3;
            let numeric = (warp.forward(k + h) - warp.forward(k - h)) / (2.0 * h);
            let near_pin = warp.pins.iter().any(|pin| (pin.played / warp.rate - k).abs() < 2.0 * h);
            prop_assert!(near_pin || (numeric - warp.speed(k)).abs() < 1e-4 * warp.speed(k).max(1.0), "{numeric} against {}", warp.speed(k));
        }

        #[test]
        fn its_inverse_finds_the_item_frame(warp in a_warp(), k in 0.0..100_000.0f64) {
            let back = warp.forward_inverse(warp.forward(k)).expect("a rate above 0");
            prop_assert!((back - k).abs() < 1e-6 * k.max(1.0), "{k} back as {back}");
        }

        #[test]
        fn it_is_continuous_at_every_marker(warp in a_warp()) {
            for pin in &warp.pins {
                let k = pin.played / warp.rate;
                prop_assert!((warp.forward(k) - pin.content).abs() < 1e-6 * pin.content.max(1.0));
                prop_assert!((warp.forward(k - 1e-9) - warp.forward(k + 1e-9)).abs() < 1e-3);
            }
        }

        #[test]
        fn reversed_is_forward_mirrored(warp in a_warp(), length in 1.0..50_000.0f64, k in 0.0..50_000.0f64) {
            let k = k.min(length - 1.0);
            let reversed = Warp { reversed: Some(length), ..warp.clone() };
            prop_assert_eq!(reversed.at(k), warp.forward(length - 1.0 - k));
            prop_assert_eq!(reversed.speed(k), -warp.speed(length - 1.0 - k));
        }
    }
}
