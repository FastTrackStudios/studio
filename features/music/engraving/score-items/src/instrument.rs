//! What a track's instrument asks of its staff: its clef, how many staves
//! (a grand staff for harp and piano), and how its part is written (a B♭
//! clarinet a major second above where it sounds, a horn in F a fifth, a
//! double bass an octave). Read from the track's name, as the golden
//! template names its orchestra; a name it doesn't know is read from the
//! notes' range.

use finale_import::score::model::{Clef, ClefSign};
use spelling::Interval;

/// A staff's clef.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StaffClef {
    Treble,
    Bass,
    Alto,
    Tenor,
    Percussion,
}

impl StaffClef {
    /// How far up its bottom line is, in letters from C of octave 0: a
    /// treble staff's is the E of octave 4.
    pub fn bottom_line(self) -> i32 {
        let (octave, letter) = match self {
            StaffClef::Treble | StaffClef::Percussion => (4, 2),
            StaffClef::Bass => (2, 4),
            StaffClef::Alto => (3, 3),
            StaffClef::Tenor => (3, 1),
        };
        octave * 7 + letter
    }

    /// The clef as the score model writes it.
    pub fn model(self) -> Clef {
        let (sign, line) = match self {
            StaffClef::Treble => (ClefSign::G, 2),
            StaffClef::Bass => (ClefSign::F, 4),
            StaffClef::Alto => (ClefSign::C, 3),
            StaffClef::Tenor => (ClefSign::C, 4),
            StaffClef::Percussion => (ClefSign::Percussion, 3),
        };
        Clef {
            sign,
            line: Some(line),
            octave_change: 0,
        }
    }
}

/// How a track's part is engraved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Instrument {
    /// Each staff's clef, top first: one, or two for a grand staff.
    pub clefs: [Option<StaffClef>; 2],
    /// Where its written notes are from where they sound (up: written
    /// higher). A concert-pitch part's is the unison.
    pub written: Interval,
}

impl Instrument {
    /// As a score at concert pitch shows it: only an octave's transposition
    /// kept (a contrabass, a piccolo still read an octave from where they
    /// sound), so every other part is in the song's key.
    #[must_use]
    pub const fn at_concert(self) -> Instrument {
        let octaves = self.written.semitones.div_euclid(12);
        Instrument {
            written: Interval::new(7 * octaves, 12 * octaves),
            ..self
        }
    }

    /// One staff in `clef`, at concert pitch.
    pub const fn plain(clef: StaffClef) -> Instrument {
        Instrument {
            clefs: [Some(clef), None],
            written: Interval::UNISON,
        }
    }

    /// A grand staff: treble over bass.
    pub const fn grand() -> Instrument {
        Instrument {
            clefs: [Some(StaffClef::Treble), Some(StaffClef::Bass)],
            written: Interval::UNISON,
        }
    }

    /// How many staves.
    pub fn staves(self) -> u8 {
        if self.clefs[1].is_some() { 2 } else { 1 }
    }

    /// The instrument a track named `name` plays, its notes at `pitches`
    /// when the name says nothing (treble above middle C on average, bass
    /// below; a wide part a grand staff).
    pub fn for_track(name: &str, pitches: &[u8]) -> Instrument {
        let name = name.to_ascii_lowercase();
        let has = |word: &str| name.contains(word);
        let written = |clef: StaffClef, steps: i32, semitones: i32| Instrument {
            written: Interval::new(steps, semitones),
            ..Instrument::plain(clef)
        };
        // A keyboard's part is a grand staff once it has notes to put on two;
        // with none (a chart's cues for the keys) one staff reads.
        if (has("harp") || has("piano") || has("celesta") || has("organ") || has("keys")) && !pitches.is_empty() {
            Instrument::grand()
        } else if has("keys") || has("piano") || has("organ") {
            Instrument::plain(StaffClef::Treble)
        } else if has("piccolo") {
            written(StaffClef::Treble, -7, -12)
        } else if has("bass clarinet") {
            written(StaffClef::Treble, 8, 14)
        } else if has("clarinet") || has("trumpet") || has("cornet") || has("soprano sax") || has("tenor sax") {
            // In B♭: written a major second above (a tenor sax a ninth).
            if has("tenor sax") {
                written(StaffClef::Treble, 8, 14)
            } else {
                written(StaffClef::Treble, 1, 2)
            }
        } else if has("horn") || has("english horn") || has("cor anglais") {
            // In F: written a fifth above.
            written(StaffClef::Treble, 4, 7)
        } else if has("alto sax") {
            written(StaffClef::Treble, 5, 9)
        } else if has("contrabass") || has("double bass") || has("contrabassoon") {
            written(StaffClef::Bass, 7, 12)
        } else if has("guitar") {
            written(StaffClef::Treble, 7, 12)
        } else if has("viola") {
            Instrument::plain(StaffClef::Alto)
        } else if has("cello") || has("bassoon") || has("trombone") || has("tuba") || has("timpani") || has("bass") {
            Instrument::plain(StaffClef::Bass)
        } else if has("percussion") || has("drum") || has("cymbal") || has("hits") {
            Instrument::plain(StaffClef::Percussion)
        } else if has("flute") || has("oboe") || has("violin") || has("soprano") || has("alto") {
            Instrument::plain(StaffClef::Treble)
        } else {
            by_range(pitches)
        }
    }
}

/// A part's staff from its range: a grand staff when it spans both clefs
/// widely, else the clef its middle sits in.
fn by_range(pitches: &[u8]) -> Instrument {
    let (Some(low), Some(high)) = (pitches.iter().min(), pitches.iter().max()) else {
        return Instrument::plain(StaffClef::Treble);
    };
    if *low < 53 && *high > 67 {
        return Instrument::grand();
    }
    let mut sorted = pitches.to_vec();
    sorted.sort_unstable();
    let middle = sorted[sorted.len() / 2];
    Instrument::plain(if middle < 60 { StaffClef::Bass } else { StaffClef::Treble })
}
