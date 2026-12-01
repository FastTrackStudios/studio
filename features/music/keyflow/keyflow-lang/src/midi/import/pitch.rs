//! Minimal pitch spelling helper for MIDI import.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PitchClass {
    C,
    D,
    E,
    F,
    G,
    A,
    B,
}

impl PitchClass {
    pub const fn staff_offset(self) -> i32 {
        match self {
            Self::C => 0,
            Self::D => 1,
            Self::E => 2,
            Self::F => 3,
            Self::G => 4,
            Self::A => 5,
            Self::B => 6,
        }
    }

    pub const fn base_midi(self) -> u8 {
        match self {
            Self::C => 0,
            Self::D => 2,
            Self::E => 4,
            Self::F => 5,
            Self::G => 7,
            Self::A => 9,
            Self::B => 11,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Octave(pub i8);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Pitch {
    pub class: PitchClass,
    pub octave: Octave,
    pub alteration: i8,
}

impl Pitch {
    pub const fn with_alteration(class: PitchClass, octave: Octave, alteration: i8) -> Self {
        Self { class, octave, alteration }
    }

    pub fn from_midi(midi: u8) -> Self {
        let octave = Octave((midi / 12) as i8 - 1);
        let pitch_in_octave = midi % 12;

        // Black keys sharp: the `spelling` crate's plain name.
        let spelt = spelling::Spelling::plain(pitch_in_octave, true);
        let class = match spelt.letter {
            spelling::Letter::C => PitchClass::C,
            spelling::Letter::D => PitchClass::D,
            spelling::Letter::E => PitchClass::E,
            spelling::Letter::F => PitchClass::F,
            spelling::Letter::G => PitchClass::G,
            spelling::Letter::A => PitchClass::A,
            spelling::Letter::B => PitchClass::B,
        };
        let alteration = spelt.accidental;

        Self::with_alteration(class, octave, alteration)
    }
}
