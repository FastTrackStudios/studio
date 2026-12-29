//! A drum's colour, and its layers' shades of it.

/// A colour by lightness (0 to 1), strength and hue (degrees), as `#rrggbb`:
/// Björn Ottosson's Oklch, in which every drum is as bright as the next.
/// What a screen can't show is brought to what it can.
fn oklch(lightness: f64, strength: f64, hue: f64) -> String {
    let (sin, cos) = hue.to_radians().sin_cos();
    let (a, b) = (strength * cos, strength * sin);
    let [l, m, s] = [
        lightness + 0.396_337_777_4 * a + 0.215_803_757_3 * b,
        lightness - 0.105_561_345_8 * a - 0.063_854_172_8 * b,
        lightness - 0.089_484_177_5 * a - 1.291_485_548 * b,
    ]
    .map(|cone| cone.powi(3));
    let [red, green, blue] = [
        4.076_741_662_1 * l - 3.307_711_591_3 * m + 0.230_969_929_2 * s,
        -1.268_438_004_6 * l + 2.609_757_401_1 * m - 0.341_319_396_5 * s,
        -0.004_196_086_3 * l - 0.703_418_614_7 * m + 1.707_614_701 * s,
    ]
    .map(|light| {
        let light = light.clamp(0.0, 1.0);
        let shown = if light <= 0.003_130_8 {
            12.92 * light
        } else {
            1.055 * light.powf(1.0 / 2.4) - 0.055
        };
        (shown * 255.0).round() as u8
    });
    format!("#{red:02x}{green:02x}{blue:02x}")
}

/// The colour of the drum with that hue.
pub(crate) fn drum(hue: f64) -> String {
    layer(hue, 0)
}

/// The shade of layer `at` of the drum with that hue; the first is the
/// drum's own colour.
pub(crate) fn layer(hue: f64, at: usize) -> String {
    let (lightness, strength, turned) = [
        (0.8, 0.145, 0.0),
        (0.88, 0.085, 20.0),
        (0.68, 0.15, -18.0),
        (0.76, 0.09, 40.0),
        (0.62, 0.12, 4.0),
    ][at % 5];
    oklch(lightness, strength, hue + turned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_colours_come_out() {
        assert_eq!(oklch(1.0, 0.0, 0.0), "#ffffff");
        assert_eq!(oklch(0.0, 0.0, 0.0), "#000000");
        // CSS Color 4's `oklch(62.796% 0.25768 29.234)` is pure red.
        assert_eq!(oklch(0.627_96, 0.257_68, 29.234), "#ff0000");
    }

    #[test]
    fn layers_side_by_side_are_told_apart() {
        for hue in [44.0, 190.0, 262.0] {
            let shades: std::collections::BTreeSet<String> = (0..5).map(|at| layer(hue, at)).collect();
            assert_eq!(shades.len(), 5);
        }
    }
}
