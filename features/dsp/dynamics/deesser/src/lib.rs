//! Persisted Studio de-esser controls in slot order.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;
mod about;

use alloc::vec::Vec;
use parameters::{Parameter, Taper, Unit};

pub const COUNT: usize = 14;

/// Plain values are dB, Hz, milliseconds, fractional link and choice indices.
#[must_use]
pub fn parameters() -> Vec<Parameter> {
    ::parameters::described(listed(), about::about)
}

/// [`parameters`], before what each does is said.
fn listed() -> Vec<Parameter> {
    let frequency = |id: &'static str, label: &'static str, value| {
        Parameter::new(id, label, Unit::Hertz, 1000., 20000., value).with_taper(Taper::Logarithmic)
    };
    alloc::vec![
        Parameter::new("threshold", "Threshold", Unit::Decibels, -60., 0., -30.),
        Parameter::new("range", "Range", Unit::Decibels, 0., 24., 6.),
        frequency("hp", "High-pass", 4500.),
        frequency("lp", "Low-pass", 11000.),
        frequency("split", "Split frequency", 5000.),
        Parameter::new("lookahead", "Lookahead", Unit::Milliseconds, 0., 15., 5.),
        Parameter::new("link", "Stereo link", Unit::Percent, 0., 1., 1.),
        Parameter::choice("mode", "Detection", &["Single Vocal", "Allround"]),
        Parameter::choice("band", "Processing", &["Wide-band", "Split-band"]),
        Parameter::choice("channel", "Channels", &["Stereo", "Mid only", "Side only"]),
        Parameter::choice("key", "Sidechain", &["Internal", "External"]),
        Parameter::choice("monitor", "Monitor", &["Output", "Detection", "Listen"]),
        Parameter::choice("oversampling", "Split oversampling", &["Off", "2×", "4×", "8×"]),
        Parameter::new("output", "Output", Unit::Decibels, -24., 24., 0.),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn defaults_round_trip() {
        let params = super::parameters();
        assert_eq!(params.len(), super::COUNT);
        for p in params {
            assert!((p.plain(p.default_position()) - p.default).abs() < 0.01);
            assert_eq!(p.parse(&p.text(p.default)), Ok(p.default));
        }
    }
}
