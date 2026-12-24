//! Where on the screen the plan puts things, as pure functions: metres to
//! pixels (the rig fitted to the view, its aspect kept), a fixture's size,
//! and a moving head's beam.

use stage_picture::{Kind, StageFixture, StagePicture, bounds};

/// The plan at a size: metres to pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plan {
    /// Pixels a metre.
    pub scale: f64,
    /// Where (0, 0) metres falls, pixels.
    pub origin: (f64, f64),
    /// The rig's extent, metres.
    pub across: (f64, f64),
    pub down: (f64, f64),
}

/// Pixels round the deck.
pub const MARGIN: f64 = 24.0;

/// A moving head's beam at full tilt, metres out from it.
pub const THROW: f64 = 3.0;

impl Plan {
    /// The plan fitting `picture`'s rig (with a beam's throw of room) into
    /// `width` × `height`.
    pub fn new(picture: &StagePicture, width: f32, height: f32) -> Plan {
        let ((x0, x1), (y0, y1)) = bounds(picture);
        // Room downstage for the beams.
        let (y0, y1) = (
            y0,
            y1 + if picture.fixtures.iter().any(|f| f.kind == Kind::Mover) {
                THROW
            } else {
                0.0
            },
        );
        let (w, h) = (f64::from(width) - 2.0 * MARGIN, f64::from(height) - 2.0 * MARGIN);
        let scale = (w / (x1 - x0)).min(h / (y1 - y0)).max(1.0);
        let used = ((x1 - x0) * scale, (y1 - y0) * scale);
        let origin = (MARGIN + (w - used.0) / 2.0 - x0 * scale, MARGIN + (h - used.1) / 2.0 - y0 * scale);
        Plan {
            scale,
            origin,
            across: (x0, x1),
            down: (y0, y1),
        }
    }

    /// Metres to pixels.
    pub fn at(&self, x: f64, y: f64) -> (f64, f64) {
        ((self.origin.0 + x * self.scale).round(), (self.origin.1 + y * self.scale).round())
    }

    /// A fixture's size on the plan, pixels.
    pub fn size(&self, kind: Kind) -> f64 {
        let base = (self.scale * 0.45).clamp(14.0, 44.0).round();
        if kind == Kind::Mover { (base * 1.15).round() } else { base }
    }

    /// The deck: the rig's extent, pixels (left, top, width, height).
    pub fn deck(&self) -> (f64, f64, f64, f64) {
        let (a, b) = (self.at(self.across.0, self.down.0), self.at(self.across.1, self.down.1));
        (a.0, a.1, b.0 - a.0, b.1 - a.1)
    }

    /// A moving head's beam, from it to where it lands, pixels: pan 0
    /// downstage (down the plan), positive to stage right; tilt 0 straight
    /// down (no throw), ±90° a full throw. None for a fixture with no pan.
    pub fn beam(&self, fixture: &StageFixture) -> Option<((f64, f64), (f64, f64))> {
        let pan = f64::from(fixture.pan?).to_radians();
        let tilt = f64::from(fixture.tilt.unwrap_or(0.0)).to_radians();
        let reach = THROW * tilt.sin().abs();
        let from = self.at(fixture.x, fixture.y);
        let to = self.at(fixture.x + reach * pan.sin(), fixture.y + reach * pan.cos());
        Some((from, to))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use stage_picture::Kind;

    fn fixture(x: f64, y: f64, kind: Kind, pan: Option<f32>, tilt: Option<f32>) -> StageFixture {
        StageFixture {
            chan: 1,
            name: "f".into(),
            x,
            y,
            kind,
            intensity: 1.0,
            colour: [255, 255, 255],
            pan,
            tilt,
            patched: true,
            cell: None,
        }
    }

    #[test]
    fn the_rig_fits_the_view_and_upstage_is_up() {
        let picture = StagePicture {
            fixtures: vec![
                fixture(-3.0, 0.0, Kind::Wash, None, None),
                fixture(3.0, 2.0, Kind::Wash, None, None),
            ],
        };
        let plan = Plan::new(&picture, 800.0, 400.0);
        let (left, right) = (plan.at(-3.0, 0.0), plan.at(3.0, 2.0));
        assert!(left.0 < right.0 && left.1 < right.1, "stage right is right, downstage is down");
        let (x, y, w, h) = plan.deck();
        assert!(
            x >= MARGIN - 1.0 && y >= MARGIN - 1.0 && x + w <= 800.0 - MARGIN + 1.0 && y + h <= 400.0 - MARGIN + 1.0,
            "inside the view"
        );
    }

    #[test]
    fn a_heads_beam_goes_where_it_pans_as_far_as_it_tilts() {
        let picture = StagePicture {
            fixtures: vec![fixture(0.0, 0.0, Kind::Mover, Some(0.0), Some(90.0))],
        };
        let plan = Plan::new(&picture, 600.0, 600.0);
        let (from, to) = plan.beam(&picture.fixtures[0]).unwrap();
        assert!((to.0 - from.0).abs() < 1.0 && to.1 > from.1, "pan 0: straight downstage");
        let right = fixture(0.0, 0.0, Kind::Mover, Some(90.0), Some(90.0));
        let (from, to) = plan.beam(&right).unwrap();
        assert!(to.0 > from.0 && (to.1 - from.1).abs() < 1.0, "pan 90: to stage right");
        let down = fixture(0.0, 0.0, Kind::Mover, Some(90.0), Some(0.0));
        let (from, to) = plan.beam(&down).unwrap();
        assert_eq!(from, to, "tilt 0: straight down, no throw");
        assert_eq!(plan.beam(&fixture(0.0, 0.0, Kind::Wash, None, None)), None);
    }
}
