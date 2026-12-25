//! The seven degrees' colours: one hue each, the same in every key and
//! under every way of naming them. A breath of it on the key, a light tone
//! of it for what the key says. The chart itself stays black.

/// A degree's colour on one ground.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tint {
    /// The hue the key's ground takes a little of.
    pub hue: &'static str,
    /// What the key says, readable on that ground.
    pub ink: &'static str,
}

/// How much of the hue is on a key, and on one pressed, percent.
pub const BREATH: u8 = 12;
pub const PRESSED: u8 = 32;

const fn tint(hue: &'static str, ink: &'static str) -> Tint {
    Tint { hue, ink }
}

/// 1 to 7: red, orange, yellow, green, blue, violet, pink, on the dark
/// ground. The hues are the family theme's own for pitches (`editor.pitch_*`).
pub const DARK: [Tint; 7] = [
    tint("#ef4444", "#ff8f96"),
    tint("#f97316", "#ffb56b"),
    tint("#eab308", "#f0dc7a"),
    tint("#22c55e", "#8fe0a4"),
    tint("#3b82f6", "#85c5ff"),
    tint("#a855f7", "#d3b5ff"),
    tint("#ec4899", "#ff9fd4"),
];

/// The same seven on a light ground.
pub const LIGHT: [Tint; 7] = [
    tint("#ef4444", "#a81c1c"),
    tint("#f97316", "#9a3d06"),
    tint("#eab308", "#6f5200"),
    tint("#22c55e", "#0f6630"),
    tint("#3b82f6", "#1a4fae"),
    tint("#a855f7", "#6b2bb0"),
    tint("#ec4899", "#a3195f"),
];

/// The tint of `degree`, 1 to 7, on Keyflow's dark window.
#[must_use]
pub fn of(degree: u8) -> Option<Tint> {
    DARK.get(usize::from(degree).checked_sub(1)?).copied()
}

impl Tint {
    /// `percent` of the hue over what is behind it.
    #[must_use]
    pub fn ground(self, percent: u8) -> String {
        let part = |at: usize| u8::from_str_radix(&self.hue[at..at + 2], 16).unwrap_or(0);
        format!("rgba({},{},{},0.{percent:02})", part(1), part(3), part(5))
    }
}

#[cfg(test)]
mod tests {
    use theme::look::Color;

    use super::*;

    fn rgb(hex: &str) -> [f64; 3] {
        [1, 3, 5].map(|at| f64::from(u8::from_str_radix(&hex[at..at + 2], 16).expect("a colour")))
    }

    fn over(hue: &str, percent: u8, ground: &str) -> [f64; 3] {
        let (hue, ground, part) = (rgb(hue), rgb(ground), f64::from(percent) / 100.0);
        [0, 1, 2].map(|n| hue[n] * part + ground[n] * (1.0 - part))
    }

    fn light(color: [f64; 3]) -> f64 {
        let [r, g, b] = color.map(|part| {
            let part = part / 255.0;
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: [f64; 3], b: [f64; 3]) -> f64 {
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn what_a_degree_says_is_read_on_its_ground_also_pressed() {
        for (table, ground) in [(DARK, crate::touch_bar::GROUND), (DARK, app_frame::look::PILL), (LIGHT, "#ffffff")] {
            for (n, tint) in table.into_iter().enumerate() {
                for percent in [BREATH, PRESSED] {
                    let found = contrast(rgb(tint.ink), over(tint.hue, percent, ground));
                    assert!(found >= 4.5, "{} at {percent} % on {ground}: {found:.2}", n + 1);
                }
            }
        }
    }

    #[test]
    fn no_two_degrees_look_alike_and_none_is_the_chosen_purple() {
        let apart = |a: [f64; 3], b: [f64; 3]| (0..3).map(|n| (a[n] - b[n]).powi(2)).sum::<f64>().sqrt();
        for table in [DARK, LIGHT] {
            for (n, a) in table.iter().enumerate() {
                for b in &table[n + 1..] {
                    assert!(apart(rgb(a.ink), rgb(b.ink)) > 40.0, "{} and {}", a.ink, b.ink);
                }
            }
        }
        let six = over(DARK[5].hue, PRESSED, crate::touch_bar::GROUND);
        assert!(apart(six, rgb(crate::parts::ACCENT)) > 80.0, "pressed, 6 isn't what's chosen");
    }

    #[test]
    fn the_hues_are_the_family_theme_s() {
        let look = theme::look::Look::fts();
        for (tint, pitch) in DARK.iter().zip([0, 1, 3, 5, 8, 10, 11]) {
            assert_eq!(look.color(&format!("editor.pitch_{pitch}")), Color::hex(tint.hue), "pitch {pitch}");
        }
        assert_eq!([DARK, LIGHT].map(|table| table.map(|tint| tint.hue))[0], LIGHT.map(|tint| tint.hue));
        assert_eq!((of(0), of(8)), (None, None));
    }
}
