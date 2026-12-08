//! A take's SECTION source: a stretch of another source, maybe reversed,
//! as REAPER writes it around the source it cuts:
//!
//! ```text
//! <SOURCE SECTION
//!   LENGTH 3        the section's length, seconds (0: to the source's end)
//!   MODE 2          flags: 2 the section plays reversed
//!   STARTPOS 0.5    where in the source it starts, seconds
//!   OVERLAP 0.01    the crossfade where a looped section meets itself
//!   <SOURCE WAVE
//!     FILE "a.wav"
//!   >
//! >
//! ```
//!
//! **Unverified:** written from REAPER's chunk format as documented and as
//! old files of the tree hold it (`rpp`'s `SourceType::Section`), not yet
//! checked against a file REAPER saved with a reversed take; the reverse
//! flag being `MODE`'s 2 is the part to confirm when the owner supplies one.

/// A SECTION source's fields.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Section {
    /// Where in the source it starts, seconds.
    pub start: f64,
    /// How long, seconds; 0 runs to the source's end.
    pub length: f64,
    /// `MODE`'s flags.
    pub mode: i64,
}

impl Section {
    /// Whether it plays reversed (`MODE`'s 2).
    pub fn reversed(&self) -> bool {
        self.mode & 2 != 0
    }
}

/// The section a SOURCE SECTION block's text says (`raw`, as `rpp` keeps
/// it), and the type of the source it cuts (`WAVE`, …); none if it isn't
/// one.
pub fn read(raw: &str) -> Option<(Section, String)> {
    let mut lines = raw.lines().map(str::trim);
    if !lines.next()?.starts_with("<SOURCE SECTION") {
        return None;
    }
    let mut section = Section {
        start: 0.0,
        length: 0.0,
        mode: 0,
    };
    for line in lines {
        if let Some(inner) = line.strip_prefix("<SOURCE ") {
            return Some((section, inner.split_whitespace().next().unwrap_or_default().to_string()));
        }
        let mut words = line.split_whitespace();
        let (Some(name), Some(value)) = (words.next(), words.next()) else {
            continue;
        };
        match name {
            "STARTPOS" => section.start = value.parse().ok()?,
            "LENGTH" => section.length = value.parse().ok()?,
            "MODE" => section.mode = value.parse().ok()?,
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reversed_section_reads_its_start_length_and_flag() {
        let raw = "<SOURCE SECTION\n  LENGTH 3\n  MODE 2\n  STARTPOS 0.5\n  OVERLAP 0.01\n  <SOURCE WAVE\n  FILE \"Media/a.wav\"\n>\n>";
        let (section, inner) = read(raw).expect("a section");
        assert_eq!(
            (section, inner.as_str()),
            (
                Section {
                    start: 0.5,
                    length: 3.0,
                    mode: 2
                },
                "WAVE"
            )
        );
        assert!(section.reversed());
        assert!(!read("<SOURCE SECTION\n  MODE 0\n  <SOURCE WAVE\n>\n>").unwrap().0.reversed());
        assert_eq!(read("<SOURCE WAVE\n  FILE \"a.wav\"\n>"), None);
    }
}
