//! Which second of its media an item plays at each second of its own: its
//! offset, rate, stretch markers and reverse, as a pure function of the
//! item. A waveform is drawn as played through this; the player
//! warps by frames, with its own (`audio-item-player`'s `Warp`).

use alloc::vec::Vec;

use item::{Item, StretchMarker};

/// An item's time, as its media plays under it.
#[derive(Debug, Clone, PartialEq)]
pub struct Warp {
    /// Seconds into its media it starts (no markers).
    pub offset: f64,
    pub rate: f64,
    pub markers: Vec<StretchMarker>,
    /// Its length, when it plays backwards.
    pub reversed: Option<f64>,
}

impl Warp {
    #[must_use]
    pub fn of(item: &Item) -> Warp {
        Warp {
            offset: item.offset,
            rate: item.rate,
            markers: item.stretch_markers.clone(),
            reversed: item.reversed.then_some(item.length),
        }
    }

    /// Straight through from `offset` at `rate`.
    #[must_use]
    pub const fn straight(offset: f64, rate: f64) -> Warp {
        Warp {
            offset,
            rate,
            markers: Vec::new(),
            reversed: None,
        }
    }

    /// Whether it's `offset + into × rate` and nothing more.
    #[must_use]
    pub fn is_straight(&self) -> bool {
        self.markers.is_empty() && self.reversed.is_none()
    }

    /// The media second played `into` seconds after the item starts.
    #[must_use]
    pub fn at(&self, into: f64) -> f64 {
        let into = self.reversed.map_or(into, |length| length - into);
        let played = into * self.rate;
        let (Some(first), Some(last)) = (self.markers.first(), self.markers.last()) else {
            return self.offset + played;
        };
        if played <= first.position {
            return first.source - (first.position - played);
        }
        if played >= last.position {
            return last.source + (played - last.position);
        }
        let next = self.markers.partition_point(|marker| marker.position <= played);
        let (a, b) = (self.markers[next - 1], self.markers[next]);
        let u = (played - a.position) / (b.position - a.position);
        a.source + (b.source - a.source) * ((1.0 - a.slope) * u + a.slope * u * u)
    }

    /// The media from `into` for `step` seconds, earliest first: what one
    /// column of its waveform covers.
    #[must_use]
    pub fn span(&self, into: f64, step: f64) -> (f64, f64) {
        let (a, b) = (self.at(into), self.at(into + step));
        if a <= b { (a, b) } else { (b, a) }
    }
}

#[cfg(test)]
mod tests {
    use alloc::vec;

    use super::*;

    #[test]
    fn straight_is_offset_and_rate() {
        let warp = Warp::straight(2.0, 1.5);
        assert!(warp.is_straight());
        assert_eq!([0.0, 1.0, 4.0].map(|at| warp.at(at)), [2.0, 3.5, 8.0]);
    }

    #[test]
    fn markers_pin_the_media_and_slopes_bend_between_them() {
        let warp = Warp {
            markers: vec![StretchMarker::new(1.0, 1.0), StretchMarker::new(2.0, 3.0)],
            ..Warp::straight(0.0, 1.0)
        };
        assert_eq!([0.5, 1.0, 1.5, 2.0, 3.0].map(|at| warp.at(at)), [0.5, 1.0, 2.0, 3.0, 4.0]);
        let bent = Warp {
            markers: vec![
                StretchMarker {
                    slope: 0.5,
                    ..StretchMarker::new(0.0, 0.0)
                },
                StretchMarker::new(10.0, 20.0),
            ],
            ..Warp::straight(0.0, 1.0)
        };
        assert!((bent.at(5.0) - 7.5).abs() < 1e-12);
    }

    #[test]
    fn reversed_plays_the_end_first_and_its_columns_are_still_in_order() {
        let warp = Warp {
            reversed: Some(4.0),
            ..Warp::straight(10.0, 1.0)
        };
        assert_eq!((warp.at(0.0), warp.at(4.0)), (14.0, 10.0));
        assert_eq!(warp.span(0.0, 1.0), (13.0, 14.0));
    }
}
