//! Road signs: where the band jumps in a chart, and where it lands.
//!
//! A sign is written as the words it prints, over its bar
//! (`^"D.S. al Coda" G`), so it is one of the bar's staff texts;
//! [`RoadSign::read`] says which text is a sign. `Segno` and `Coda` are
//! places, at the start of their bar; the others act at the end of theirs.

use super::notations::StaffText;
use super::types::Measure;

/// How far a `D.S.` or `D.C.` is played once it has jumped back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Until {
    /// Only the jump is written: to whatever the way holds.
    Unsaid,
    /// `al Fine`: to the bar marked Fine.
    Fine,
    /// `al Coda`: to the bar marked To Coda, and on from the Coda.
    Coda,
}

/// One road sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoadSign {
    Segno,
    Coda,
    ToCoda,
    Fine,
    /// Back to the segno.
    DalSegno(Until),
    /// Back to the top.
    DaCapo(Until),
}

impl RoadSign {
    /// The sign `words` are, however they're dotted, spaced and capitalised
    /// (`D.S. al Coda`, `DS al coda`), or the sign itself (`𝄋`, `𝄌`). None
    /// for any other text.
    #[must_use]
    pub fn read(words: &str) -> Option<RoadSign> {
        let mut plain = String::with_capacity(words.len());
        for c in words.chars() {
            match c {
                '𝄋' => plain.push_str("segno"),
                '𝄌' => plain.push_str("coda"),
                c if c.is_alphanumeric() => plain.extend(c.to_lowercase()),
                _ => {}
            }
        }
        let jump = |from: &str| match from {
            "" => Some(Until::Unsaid),
            "alfine" => Some(Until::Fine),
            "alcoda" => Some(Until::Coda),
            _ => None,
        };
        let after = |heads: [&str; 2]| heads.into_iter().find_map(|head| plain.strip_prefix(head));
        match plain.as_str() {
            "segno" => Some(RoadSign::Segno),
            // `𝄌 Coda` is the sign and its name.
            "coda" | "codacoda" => Some(RoadSign::Coda),
            // `To Coda` is often printed with the sign after the words.
            "tocoda" | "tocodacoda" => Some(RoadSign::ToCoda),
            "fine" => Some(RoadSign::Fine),
            _ => after(["dalsegno", "ds"])
                .and_then(jump)
                .map(RoadSign::DalSegno)
                .or_else(|| after(["dacapo", "dc"]).and_then(jump).map(RoadSign::DaCapo)),
        }
    }

    /// The sign `text` is. A boxed text is a rehearsal mark, never a sign.
    #[must_use]
    pub fn of(text: &StaffText) -> Option<RoadSign> {
        if text.boxed { None } else { RoadSign::read(&text.text) }
    }

    /// Whether it acts once its bar has been played (and is printed at the
    /// bar's end), as every sign but the two places does.
    #[must_use]
    pub const fn at_bar_end(self) -> bool {
        !matches!(self, RoadSign::Segno | RoadSign::Coda)
    }
}

impl Measure {
    /// The road signs over the bar, as written.
    pub fn road_signs(&self) -> impl Iterator<Item = RoadSign> + '_ {
        self.staff_text.iter().filter_map(RoadSign::of)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sign_reads_however_it_is_dotted_and_spaced() {
        for (words, sign) in [
            ("Segno", RoadSign::Segno),
            ("𝄋", RoadSign::Segno),
            ("Coda", RoadSign::Coda),
            ("𝄌 Coda", RoadSign::Coda),
            ("To Coda", RoadSign::ToCoda),
            ("to coda 𝄌", RoadSign::ToCoda),
            ("Fine", RoadSign::Fine),
            ("D.S.", RoadSign::DalSegno(Until::Unsaid)),
            ("DS al coda", RoadSign::DalSegno(Until::Coda)),
            ("D. S. al Fine", RoadSign::DalSegno(Until::Fine)),
            ("Dal Segno al Coda", RoadSign::DalSegno(Until::Coda)),
            ("D.C.", RoadSign::DaCapo(Until::Unsaid)),
            ("D.C. al Fine", RoadSign::DaCapo(Until::Fine)),
            ("Da Capo al Coda", RoadSign::DaCapo(Until::Coda)),
        ] {
            assert_eq!(RoadSign::read(words), Some(sign), "{words}");
        }
    }

    #[test]
    fn other_words_are_no_sign() {
        for words in ["", "Fine tune", "Codas", "Ring out", "DSP", "dc al dente", "Bass in"] {
            assert_eq!(RoadSign::read(words), None, "{words}");
        }
    }
}
