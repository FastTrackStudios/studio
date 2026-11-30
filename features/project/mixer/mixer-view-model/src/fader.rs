//! The fader's taper: a gain to a position on the rail and back. Moved as
//! it was from old `daw-ui` `controls/fader.rs`, so the screen and the
//! gesture functions share one curve.
//!
//! REAPER's fader taper, in both directions.
//!
//! `Track::volume` is linear gain with 1.0 at 0 dB, and the rail's top is
//! **+12 dB**, not unity — so a fader that treated the gain as its position
//! pinned every default track to the very top of the rail, where REAPER puts
//! unity a little under three-quarters of the way up.
//!
//! The curve is a fourth root over 0..+12 dB, which is the shape REAPER's own
//! fader has: it puts unity at 0.708 of travel against the 0.744 measured off
//! a screenshot of REAPER's mixer, and it is exact at both ends.

mod taper {
    /// +12 dB as gain — the top of the rail.
    pub const TOP: f64 = 3.981_071_705_534_972;
    pub const CURVE: f64 = 4.0;
}

/// Gain to cap position, 0 at the bottom of the rail and 1 at the top.
///
/// Public as `fader_position`: the track panel's volume knob has to swing
/// on the same taper the fader rides, or the two controls disagree about
/// where unity is.
pub fn fader_position(gain: f64) -> f64 {
    position(gain)
}

/// Gain to cap position.
pub fn position(gain: f64) -> f64 {
    (gain.max(0.0) / taper::TOP).powf(1.0 / taper::CURVE).clamp(0.0, 1.0)
}

/// The inverse, for a drag — which moves the cap, not the gain.
pub fn gain(position: f64) -> f64 {
    taper::TOP * position.clamp(0.0, 1.0).powf(taper::CURVE)
}
