//! Pan modes and laws, and what a strip does to a stereo signal: a 2×2
//! matrix, since stereo pan, dual pan and width mix one side into the
//! other. REAPER's four modes (`I_PANMODE`, the `.rpp`'s `PANMODE`) and
//! its law as a gain at the centre (`D_PANLAW`, `VOLPAN`'s fourth field).
//!
//! **Measured from REAPER 7** (a render of a left-only and a right-only
//! signal through every mode, at laws 0, −3, −6 and +3 dB, nine pans, and
//! widths and dual pans across their range): every side is placed by one
//! taper, straight lines from the law at the centre to 1 and 0 at the
//! ends ([`mono`]). Balance places each side by it; dual pan places each
//! input; stereo pan narrows the image by its width, then moves each side
//! by the pan, the far side's share going to the near side halved. At 0 dB
//! and −6 dB every matrix here is REAPER's exactly, in balance, stereo pan
//! and dual pan (and classic at 0 dB). REAPER's −3 dB, +3 dB and other
//! laws bend the taper (within 0.07 of these lines at −3 dB); classic
//! mode at a law other than 0 dB isn't this either. At the old engine's
//! settings (balance, 0 dB) it is exactly the old engine's law
//! ([`balance`](crate::balance)).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How a strip's pan acts on a stereo signal: REAPER's `I_PANMODE`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PanMode {
    /// Stereo balance, mono pan (REAPER's default, `3`, and the old
    /// engine's only mode): panned, the far side is turned down and the
    /// near side is left alone.
    #[default]
    Balance,
    /// REAPER 3's classic pan (`0`): each side follows the mono taper, so
    /// the near side is turned down at the centre by the law too.
    Classic,
    /// Stereo pan (`5`): width narrows the image, then pan moves it.
    StereoPan,
    /// Dual pan (`6`): each input side has its own pan.
    DualPan,
}

impl PanMode {
    /// REAPER's number for it; `from_reaper` reads one (unknown numbers,
    /// and `-1`, "the project's", are `None`).
    pub fn to_reaper(self) -> i32 {
        match self {
            PanMode::Classic => 0,
            PanMode::Balance => 3,
            PanMode::StereoPan => 5,
            PanMode::DualPan => 6,
        }
    }

    pub fn from_reaper(mode: i32) -> Option<PanMode> {
        match mode {
            0 => Some(PanMode::Classic),
            3 => Some(PanMode::Balance),
            5 => Some(PanMode::StereoPan),
            6 => Some(PanMode::DualPan),
            _ => None,
        }
    }
}

/// The lowest and highest pan law: a gain at the centre (REAPER's
/// `D_PANLAW`: 1 is 0 dB, 0.7071 is −3 dB, 0.5 is −6 dB, up to +6 dB).
pub const MIN_PAN_LAW: f64 = 0.25;
pub const MAX_PAN_LAW: f64 = 2.0;

/// A dual-pan strip's two pans: where its left input goes and where its
/// right one goes, each −1 to 1. Default: left hard left, right hard right.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct DualPan {
    pub left: f64,
    pub right: f64,
}

impl Default for DualPan {
    fn default() -> DualPan {
        DualPan { left: -1.0, right: 1.0 }
    }
}

/// What a strip does to a stereo signal: `out_left = ll·in_left +
/// lr·in_right`, `out_right = rl·in_left + rr·in_right`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Matrix {
    pub ll: f64,
    pub lr: f64,
    pub rl: f64,
    pub rr: f64,
}

impl Matrix {
    pub const SILENT: Matrix = Matrix {
        ll: 0.0,
        lr: 0.0,
        rl: 0.0,
        rr: 0.0,
    };
    pub const UNITY: Matrix = Matrix {
        ll: 1.0,
        lr: 0.0,
        rl: 0.0,
        rr: 1.0,
    };

    /// Every term times `gain`.
    pub fn scaled(self, gain: f64) -> Matrix {
        Matrix {
            ll: self.ll * gain,
            lr: self.lr * gain,
            rl: self.rl * gain,
            rr: self.rr * gain,
        }
    }

    /// What it does to one stereo frame.
    pub fn apply(&self, left: f64, right: f64) -> (f64, f64) {
        (self.ll * left + self.lr * right, self.rl * left + self.rr * right)
    }
}

/// Everything about a strip's panning, with the project's defaults already
/// put in where the strip has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Panning {
    pub mode: PanMode,
    /// The gain at the centre.
    pub law: f64,
    pub pan: f64,
    /// −1 (sides swapped) to 1 (as it is); 0 is mono. Stereo pan only.
    pub width: f64,
    pub dual: DualPan,
}

fn tidy(x: f64) -> f64 {
    if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) }
}

/// One input placed at `at` (−1 … 1) by the mono taper with `law` at the
/// centre: `(to the left, to the right)`. Hard left is `(1, 0)`, the centre
/// `(law, law)`, hard right `(0, 1)`, straight lines between.
pub fn mono(at: f64, law: f64) -> (f64, f64) {
    let at = tidy(at);
    if at <= 0.0 {
        (law + (1.0 - law) * -at, law * (1.0 + at))
    } else {
        (law * (1.0 - at), law + (1.0 - law) * at)
    }
}

impl Panning {
    /// The matrix at unity gain.
    pub fn matrix(&self) -> Matrix {
        let law = if self.law.is_nan() {
            1.0
        } else {
            self.law.clamp(MIN_PAN_LAW, MAX_PAN_LAW)
        };
        let pan = tidy(self.pan);
        // Two inputs placed at `left` and `right`.
        let placed = |left: f64, right: f64| {
            let (ll, rl) = mono(left, law);
            let (lr, rr) = mono(right, law);
            Matrix { ll, lr, rl, rr }
        };
        match self.mode {
            // Each side by the taper: at 0 dB that's the balance law, the
            // far side down and the near side as it is.
            PanMode::Balance | PanMode::Classic => {
                let (left, _) = mono(pan, law);
                let (_, right) = mono(pan, law);
                Matrix {
                    ll: left,
                    lr: 0.0,
                    rl: 0.0,
                    rr: right,
                }
            }
            PanMode::StereoPan => {
                // The width first: each side keeps (1 + w) / 2 of itself and
                // takes (1 − w) / 2 of the other.
                let width = tidy(self.width);
                let (keep, take) = ((1.0 + width) / 2.0, (1.0 - width) / 2.0);
                // Then the pan: the near side by the taper, the far side by
                // it less half the pan, which goes to the near side.
                let (near_left, near_right) = mono(pan, law);
                let ((a, b), (c, d)) = if pan >= 0.0 {
                    ((near_left, 0.0), (pan / 2.0, near_right - pan / 2.0))
                } else {
                    ((near_left + pan / 2.0, -pan / 2.0), (0.0, near_right))
                };
                Matrix {
                    ll: a * keep + b * take,
                    lr: a * take + b * keep,
                    rl: c * keep + d * take,
                    rr: c * take + d * keep,
                }
            }
            PanMode::DualPan => placed(self.dual.left, self.dual.right),
        }
    }
}
