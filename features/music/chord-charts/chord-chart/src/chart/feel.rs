//! Swing and straight from a bar on.
//!
//! The chart's own feel is its `\swing` setting. A change is written as the
//! words it prints, over its bar (`^"Swing" G`, `^"Straight" G`), so it is
//! one of the bar's staff texts, and lasts until the next one.

use super::Chart;
use super::notations::StaffText;

/// How far into a beat its second eighth is played in swing, where the chart
/// gives no share of its own: a triplet's.
pub const TRIPLET: f64 = 2.0 / 3.0;

/// How a beat's two eighths are played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Feel {
    Swing,
    Straight,
}

impl Feel {
    /// The feel `words` ask for (`Swing`, `Straight 8ths`), however they're
    /// spaced and capitalised. None for any other text.
    #[must_use]
    pub fn read(words: &str) -> Option<Feel> {
        let plain: String = words.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        let named = |word: &str| matches!(plain.strip_prefix(word), Some("" | "feel" | "8ths" | "eighths"));
        if named("swing") {
            Some(Feel::Swing)
        } else if named("straight") {
            Some(Feel::Straight)
        } else {
            None
        }
    }

    /// The feel `text` asks for. A boxed text is a rehearsal mark.
    #[must_use]
    pub fn of(text: &StaffText) -> Option<Feel> {
        if text.boxed { None } else { Feel::read(&text.text) }
    }
}

impl Chart {
    /// How far into a beat its second eighth is played in each bar, by
    /// section and by bar in it; none where the eighths are even.
    #[must_use]
    pub fn swung(&self) -> Vec<Vec<Option<f64>>> {
        let own = self.settings.swing.filter(|share| *share > 0.5 && *share < 1.0);
        let mut now = own;
        self.sections
            .iter()
            .map(|section| {
                let bars = section.measures().iter();
                bars.map(|bar| {
                    match bar.staff_text.iter().filter_map(Feel::of).last() {
                        Some(Feel::Swing) => now = own.or(Some(TRIPLET)),
                        Some(Feel::Straight) => now = None,
                        None => {}
                    }
                    now
                })
                .collect()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Feel;

    #[test]
    fn a_feel_reads_however_it_is_spaced_and_nothing_else_does() {
        for words in ["Swing", "swing", "SWING FEEL", "Swing 8ths"] {
            assert_eq!(Feel::read(words), Some(Feel::Swing), "{words}");
        }
        for words in ["Straight", "straight eighths"] {
            assert_eq!(Feel::read(words), Some(Feel::Straight), "{words}");
        }
        for words in ["Swing it, Joe", "Straight to the bridge", "Let ring", ""] {
            assert_eq!(Feel::read(words), None, "{words}");
        }
    }
}
