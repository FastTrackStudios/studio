//! The chord pads: a bare fifth, a minor and a major chord on each of the
//! twelve notes, changed by what's added; and the song's own chords.

/// The notes by name, as most charts write them.
pub const ROOTS: [&str; 12] = ["C", "D♭", "D", "E♭", "E", "F", "F♯", "G", "A♭", "A", "B♭", "B"];
/// The C a chord's own notes start from, its bass an octave under.
const MIDDLE: u8 = 48;

/// One chord to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chord {
    pub name: String,
    pub notes: Vec<u8>,
}

/// The rows of chord pads.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Row {
    Power,
    Minor,
    #[default]
    Major,
}

impl Row {
    pub const ALL: [Row; 3] = [Row::Power, Row::Minor, Row::Major];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Row::Power => "Power",
            Row::Minor => "Minor",
            Row::Major => "Major",
        }
    }
}

/// What takes the place of a chord's third or bends its fifth.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colour {
    Suspended,
    Diminished,
    Altered,
}

impl Colour {
    pub const ALL: [Colour; 3] = [Colour::Suspended, Colour::Diminished, Colour::Altered];

    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Colour::Suspended => "Sus",
            Colour::Diminished => "Dim",
            Colour::Altered => "Alt",
        }
    }
}

/// What the pads' chords have added.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Added {
    pub seventh: bool,
    pub colour: Option<Colour>,
}

impl Added {
    /// `colour` on in place of another, or off again.
    pub fn toggle(&mut self, colour: Colour) {
        self.colour = (self.colour != Some(colour)).then_some(colour);
    }
}

/// The chord of `row` on the note `root` (C is 0) with what's `added`.
#[must_use]
pub fn pad(row: Row, root: u8, added: Added) -> Chord {
    let seventh = added.seventh;
    let (ending, above): (&str, &[u8]) = match (added.colour, row, seventh) {
        (None, Row::Power, false) => ("5", &[0, 7]),
        (None, Row::Power | Row::Major, true) => ("7", if row == Row::Power { &[0, 7, 10] } else { &[0, 4, 7, 10] }),
        (None, Row::Minor, false) => ("m", &[0, 3, 7]),
        (None, Row::Minor, true) => ("m7", &[0, 3, 7, 10]),
        (None, Row::Major, false) => ("", &[0, 4, 7]),
        (Some(Colour::Suspended), _, false) => ("sus4", &[0, 5, 7]),
        (Some(Colour::Suspended), _, true) => ("7sus4", &[0, 5, 7, 10]),
        (Some(Colour::Diminished), _, false) => ("dim", &[0, 3, 6]),
        (Some(Colour::Diminished), _, true) => ("dim7", &[0, 3, 6, 9]),
        // A seventh is what makes it altered: it has one either way.
        (Some(Colour::Altered), _, _) => ("7alt", &[0, 4, 8, 10, 13]),
    };
    let root = root % 12;
    let notes = std::iter::once(MIDDLE - 12 + root).chain(above.iter().map(|up| MIDDLE + root + up));
    Chord {
        name: format!("{}{ending}", ROOTS[usize::from(root)]),
        notes: notes.collect(),
    }
}

/// A written chord to play: `pitches` its notes as pitch classes (C the
/// lowest bit), over `bass`.
#[must_use]
pub fn written(name: &str, bass: u8, pitches: u16) -> Chord {
    let bass = bass % 12;
    let up = (0..12_u8).map(|n| MIDDLE + bass + n).filter(|note| pitches >> (note % 12) & 1 == 1);
    Chord {
        name: name.to_owned(),
        notes: std::iter::once(MIDDLE - 12 + bass).chain(up).collect(),
    }
}
