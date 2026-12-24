//! The chords in a key, named as the palette shows them: the seven
//! diatonic triads, spelt by letter (F♯ major's seventh is E♯°, not F°).

/// A key as a chart writes it (`G`, `Bb`, `F#m`, `Ebm`): its tonic's
/// letter, its accidental in semitones, and whether it's minor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    letter: usize,
    accidental: i8,
    minor: bool,
}

const LETTERS: [char; 7] = ['C', 'D', 'E', 'F', 'G', 'A', 'B'];
/// Each letter's semitone above C.
const NATURAL: [i8; 7] = [0, 2, 4, 5, 7, 9, 11];
const MAJOR: [i8; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR: [i8; 7] = [0, 2, 3, 5, 7, 8, 10];

impl Key {
    /// The tonic's semitones above C, 0 to 11.
    #[must_use]
    pub fn semitone(self) -> u8 {
        u8::try_from((NATURAL[self.letter] + self.accidental).rem_euclid(12)).unwrap_or(0)
    }

    /// `text` read as a key; none when it isn't one.
    #[must_use]
    pub fn read(text: &str) -> Option<Key> {
        let mut chars = text.trim().chars().peekable();
        let letter = LETTERS
            .iter()
            .position(|&l| Some(l) == chars.peek().map(char::to_ascii_uppercase))?;
        chars.next();
        let mut accidental = 0;
        while let Some(&c) = chars.peek() {
            match c {
                '#' | '♯' => accidental += 1,
                'b' | '♭' => accidental -= 1,
                _ => break,
            }
            chars.next();
        }
        let rest: String = chars.collect();
        let minor = match rest.as_str() {
            "" | "maj" | "major" | " major" => false,
            "m" | "min" | "minor" | " minor" | "-" => true,
            _ => return None,
        };
        Some(Key { letter, accidental, minor })
    }

    /// The chord on each degree, 1 to 7: its name and its roman numeral.
    #[must_use]
    pub fn chords(self) -> [(String, &'static str); 7] {
        let scale = if self.minor { MINOR } else { MAJOR };
        let tonic = NATURAL[self.letter] + self.accidental;
        let qualities: [(&str, &str); 7] = if self.minor {
            [
                ("m", "i"),
                ("dim", "ii°"),
                ("", "III"),
                ("m", "iv"),
                ("m", "v"),
                ("", "VI"),
                ("", "VII"),
            ]
        } else {
            [
                ("", "I"),
                ("m", "ii"),
                ("m", "iii"),
                ("", "IV"),
                ("", "V"),
                ("m", "vi"),
                ("dim", "vii°"),
            ]
        };
        std::array::from_fn(|degree| {
            let letter = (self.letter + degree) % 7;
            let wanted = (tonic + scale[degree]).rem_euclid(12);
            // The accidental that makes this letter the scale's note, -2 to 2.
            let accidental = ((wanted - NATURAL[letter] + 18).rem_euclid(12)) - 6;
            let sign = match accidental {
                -2 => "bb",
                -1 => "b",
                1 => "#",
                2 => "##",
                _ => "",
            };
            let (quality, numeral) = qualities[degree];
            (format!("{}{sign}{quality}", LETTERS[letter]), numeral)
        })
    }
}

impl Key {
    /// The chord on each degree as a chart written in numbers writes it
    /// (`1`, `2m`, `7dim`; a minor key's flattened degrees `b3`, `b6`),
    /// and its roman numeral.
    #[must_use]
    pub fn numbered(self) -> [(String, &'static str); 7] {
        let lettered = self.chords();
        let scale = if self.minor { MINOR } else { MAJOR };
        std::array::from_fn(|degree| {
            let (name, numeral) = &lettered[degree];
            // The quality: what follows the root's letter and accidentals.
            let quality = name.get(1..).unwrap_or("").trim_start_matches(['#', 'b']);
            let sign = match scale[degree] - MAJOR[degree] {
                -2 => "bb",
                -1 => "b",
                1 => "#",
                _ => "",
            };
            (format!("{sign}{}{quality}", degree + 1), *numeral)
        })
    }
}

impl Key {
    /// The chords a song in this key most often borrows, as the chart
    /// writes them (`numbers`: by degree), the likeliest first: major's flat
    /// seventh, major two and three, minor four, flat six; minor's major
    /// five and four, flat two, and its own major.
    #[must_use]
    pub fn borrowed(self, numbers: bool) -> Vec<String> {
        // The degree (from 0), what it is lowered or raised by from the
        // scale's own, and the quality.
        let borrowed: [(usize, i8, &str); 5] = if self.minor {
            [(4, 0, ""), (3, 0, ""), (1, -1, ""), (0, 0, ""), (6, 0, "7")]
        } else {
            [(6, -1, ""), (1, 0, ""), (3, 0, "m"), (2, 0, ""), (5, -1, "")]
        };
        let roots = if numbers { self.numbered() } else { self.chords() };
        borrowed
            .into_iter()
            .map(|(degree, by, quality)| {
                let root: String = roots[degree]
                    .0
                    .chars()
                    .enumerate()
                    .take_while(|(n, c)| matches!(c, '#' | 'b') || (*n == 0 && c.is_ascii_alphanumeric()) || c.is_ascii_digit())
                    .map(|(_, c)| c)
                    .collect();
                let root = match (by, root.contains('#')) {
                    (0, _) => root,
                    (_, true) => root.replacen('#', "", 1),
                    (_, false) if numbers => format!("b{root}"),
                    (_, false) => format!("{root}b"),
                };
                format!("{root}{quality}")
            })
            .collect()
    }
}

/// A chord name as the page shows it: ♯ and ♭ for # and b after the letter.
#[must_use]
pub fn shown(chord: &str) -> String {
    let mut out = String::new();
    for (n, c) in chord.chars().enumerate() {
        match c {
            '#' if n > 0 => out.push('♯'),
            'b' if n > 0 && out.chars().last().is_some_and(|last| last.is_ascii_uppercase() || last == '♭') => out.push('♭'),
            _ => out.push(c),
        }
    }
    out
}
