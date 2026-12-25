//! The values a note-input edit is made of: durations, pitches, and a
//! bar's notes.

use chord_chart::chart::melody::{MelodyNote, OctaveModifier, TupletText, grace_pitches, tuplets};
use chord_chart::chart::types::Measure;
use chord_chart::core::TupletRatio;

/// Ticks in a whole note: a whole number of them in every value down to a
/// dotted 64th, and in one of those in a tuplet of up to 9 (2⁹ × 9 × 5 × 7).
pub const TICKS_PER_WHOLE: u32 = 161_280;

/// A note value, MuseScore's duration keys 1–7: 1 a 64th up to 7 a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Value {
    SixtyFourth,
    ThirtySecond,
    Sixteenth,
    Eighth,
    Quarter,
    Half,
    Whole,
}

impl Value {
    /// Every value, shortest first.
    pub const ALL: [Self; 7] = [
        Self::SixtyFourth,
        Self::ThirtySecond,
        Self::Sixteenth,
        Self::Eighth,
        Self::Quarter,
        Self::Half,
        Self::Whole,
    ];

    /// Its ticks, undotted.
    #[must_use]
    pub const fn ticks(self) -> u32 {
        TICKS_PER_WHOLE >> (6 - self.index())
    }

    /// Its place, 0 (a 64th) to 6 (a whole).
    #[must_use]
    pub const fn index(self) -> u32 {
        match self {
            Self::SixtyFourth => 0,
            Self::ThirtySecond => 1,
            Self::Sixteenth => 2,
            Self::Eighth => 3,
            Self::Quarter => 4,
            Self::Half => 5,
            Self::Whole => 6,
        }
    }

    /// MuseScore's duration key for it (`1` a 64th … `5` a quarter … `7` a
    /// whole).
    #[must_use]
    pub const fn key(self) -> u8 {
        self.index() as u8 + 1
    }

    /// The value MuseScore's duration key `key` chooses.
    #[must_use]
    pub fn from_key(key: u8) -> Option<Self> {
        Self::ALL.get(usize::from(key.checked_sub(1)?)).copied()
    }

    /// Its Lilypond number: 4 a quarter, 8 an eighth.
    #[must_use]
    pub const fn lilypond(self) -> u8 {
        1 << (6 - self.index())
    }

    /// The value of Lilypond number `n`.
    #[must_use]
    pub fn from_lilypond(n: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.lilypond() == n)
    }

    /// Its name, as a status line says it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SixtyFourth => "64th",
            Self::ThirtySecond => "32nd",
            Self::Sixteenth => "16th",
            Self::Eighth => "Eighth",
            Self::Quarter => "Quarter",
            Self::Half => "Half",
            Self::Whole => "Whole",
        }
    }
}

/// A written duration: a note value, its dots, and the
/// tuplet it is in (`C:48t`, three in the time of two; `C:416t5`, five in
/// the time of four).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Duration {
    pub value: Value,
    pub dots: u8,
    /// The tuplet it is in.
    pub tuplet: Option<TupletRatio>,
}

impl Duration {
    #[must_use]
    pub const fn new(value: Value) -> Self {
        Self {
            value,
            dots: 0,
            tuplet: None,
        }
    }

    #[must_use]
    pub const fn dotted(value: Value) -> Self {
        Self {
            value,
            dots: 1,
            tuplet: None,
        }
    }

    /// A triplet `value`: two thirds of it.
    #[must_use]
    pub const fn triplet(value: Value) -> Self {
        Self {
            value,
            dots: 0,
            tuplet: Some(TupletRatio::TRIPLET),
        }
    }

    /// Its length in ticks.
    #[must_use]
    pub const fn ticks(self) -> u32 {
        let base = self.value.ticks();
        let mut total = base;
        let mut add = base;
        let mut d = 0;
        while d < self.dots {
            add /= 2;
            total += add;
            d += 1;
        }
        match self.tuplet {
            Some(ratio) => total * ratio.denominator as u32 / ratio.numerator as u32,
            None => total,
        }
    }

    /// It in the tuplet `tuplet`, or in none.
    #[must_use]
    pub const fn within(self, tuplet: Option<TupletRatio>) -> Self {
        Self { tuplet, ..self }
    }

    /// Its length as written, before the tuplet's ratio.
    #[must_use]
    pub const fn written(self) -> u32 {
        self.within(None).ticks()
    }

    /// It twice as long, or half (not `up`), its dots kept. None past the
    /// longest value or the shortest.
    #[must_use]
    pub fn doubled(self, up: bool) -> Option<Self> {
        let index = self.value.index() as usize;
        let to = if up { index + 1 } else { index.checked_sub(1)? };
        Value::ALL.get(to).map(|value| Self { value: *value, ..self })
    }

    /// The next one longer (`up`) or shorter, dotted values between: a
    /// quarter, a dotted quarter, a half.
    #[must_use]
    pub fn by_dot(self, up: bool) -> Option<Self> {
        match (up, self.dots) {
            (true, 0) if self.value != Value::Whole => Some(Self { dots: 1, ..self }),
            (false, 0) => self.doubled(false).map(|shorter| Self { dots: 1, ..shorter }),
            (true, _) => self.doubled(true).map(|longer| Self { dots: 0, ..longer }),
            (false, _) => Some(Self { dots: 0, ..self }),
        }
    }

    /// `notes` in its time, as MuseScore makes them: the value each is
    /// written with and their ratio. A quarter is three eighths in the time
    /// of two, or five sixteenths of four; a dotted quarter two eighths, or
    /// four, in the time of three.
    ///
    /// # Errors
    /// It is in a tuplet already, that many are plain values (two in a
    /// quarter), or they are too short to write.
    pub fn divided(self, notes: u8) -> Result<Self, String> {
        if self.tuplet.is_some() {
            return Err("It is in a tuplet already".to_owned());
        }
        let short = || format!("{notes} notes in a {} are too short to write", self.name().to_lowercase());
        let mut of = if self.dots == 0 { 1u8 } else { 3 };
        let mut unit = (self.value.index() as usize)
            .checked_sub(usize::from(self.dots))
            .ok_or_else(short)?;
        while notes >= of.saturating_mul(2) {
            of = of.saturating_mul(2);
            unit = unit.checked_sub(1).ok_or_else(short)?;
        }
        if notes < 2 || notes == of {
            return Err(format!(
                "{notes} notes in a {} are plain notes, not a tuplet",
                self.name().to_lowercase()
            ));
        }
        Ok(Self::new(Value::ALL[unit]).within(Some(TupletRatio::new(notes, of))))
    }

    /// `ticks` as written durations, longest first, each a value or a
    /// dotted one: how a remainder is filled (the rest after a cut) or a
    /// note split at a barline is written.
    #[must_use]
    pub fn split(mut ticks: u32) -> Vec<Self> {
        let mut out = Vec::new();
        while ticks > 0 {
            let fit = Value::ALL
                .iter()
                .rev()
                .flat_map(|v| [Self::dotted(*v), Self::new(*v)])
                .find(|d| d.ticks() <= ticks);
            let Some(d) = fit else { break };
            out.push(d);
            ticks -= d.ticks();
        }
        out
    }

    /// `ticks` from `at` as written durations in a bar `length` long of
    /// `beat`s: a silence the whole bar in one value if one is (`r1`), else
    /// split where the meter groups its beats (4/4 as 2+2, 5/4 as 3+2, 6/8
    /// as 3+3, 7/4 as 4+3, 7/8 as 2+2+3), and in each group the longest
    /// that starts on a multiple of its own length from the group's start
    /// (a dotted one, where the next longer plain value could, on a beat),
    /// or that runs from a beat to the group's end. So a rest shows the
    /// beats that start a group: 4/4 after beat 1 `r4 r2`, after the and of
    /// 2 `r8 r2`; 5/4 after beat 1 `r2 r2`, its whole bar `r2. r2`.
    #[must_use]
    pub fn split_from(at: u32, ticks: u32, beat: u32, length: u32) -> Vec<Self> {
        if at == 0
            && ticks == length
            && let [whole] = Self::split(ticks).as_slice()
        {
            return vec![*whole];
        }
        let beat = beat.max(1);
        let (start, end) = (at, at + ticks);
        let mut out = Vec::new();
        let mut group_start = 0;
        for beats in groups(length / beat, TICKS_PER_WHOLE / beat) {
            let group_end = (group_start + beats * beat).min(length.max(end));
            let (from, to) = (start.max(group_start), end.min(group_end));
            if from < to {
                out.extend(Self::split_in_group(from - group_start, to - from, beat, group_end - group_start));
            }
            group_start = group_end;
        }
        // Past the groups (a bar its meter outgrew): as one more group.
        if end > group_start {
            let from = start.max(group_start);
            out.extend(Self::split_in_group(from - group_start, end - from, beat, end - group_start));
        }
        out
    }

    /// [`Duration::split_from`] in one group, `at` from its start.
    fn split_in_group(mut at: u32, mut ticks: u32, beat: u32, group_end: u32) -> Vec<Self> {
        let mut out = Vec::new();
        while ticks > 0 {
            let fit = Value::ALL.iter().rev().flat_map(|v| [Self::dotted(*v), Self::new(*v)]).find(|d| {
                let plain = Self::new(d.value).ticks();
                let on_grid = if d.dots > 0 {
                    at.is_multiple_of(2 * plain) && at.is_multiple_of(beat)
                } else {
                    at.is_multiple_of(plain)
                };
                let to_the_end = at.is_multiple_of(beat) && at + d.ticks() == group_end;
                d.ticks() <= ticks && (on_grid || to_the_end)
            });
            let Some(d) = fit else {
                out.extend(Self::split(ticks));
                break;
            };
            out.push(d);
            at += d.ticks();
            ticks -= d.ticks();
        }
        out
    }

    /// Its name, as a status line says it: `Dotted quarter`.
    #[must_use]
    pub fn name(self) -> String {
        let name = match self.dots {
            0 => self.value.name().to_owned(),
            1 => format!("Dotted {}", self.value.name().to_lowercase()),
            _ => format!("Double-dotted {}", self.value.name().to_lowercase()),
        };
        match self.tuplet {
            Some(TupletRatio::TRIPLET) => format!("Triplet {}", name.to_lowercase()),
            Some(ratio) => format!("{name} in a {ratio} tuplet"),
            None => name,
        }
    }

    /// `ticks` as values in the tuplet `ratio`, longest first: what is left
    /// of one of its notes when another is written over part of it.
    #[must_use]
    pub fn split_tuplet(mut ticks: u32, ratio: TupletRatio) -> Vec<Self> {
        let mut out = Vec::new();
        while ticks > 0 {
            let fit = Value::ALL
                .iter()
                .rev()
                .map(|v| Self::new(*v).within(Some(ratio)))
                .find(|d| d.ticks() <= ticks);
            let Some(d) = fit else { break };
            out.push(d);
            ticks -= d.ticks();
        }
        out
    }

    /// `ticks` of a note in `tuplet` as written durations: plain values when
    /// it is in none.
    #[must_use]
    pub fn split_in(ticks: u32, tuplet: Option<TupletRatio>) -> Vec<Self> {
        tuplet.map_or_else(|| Self::split(ticks), |ratio| Self::split_tuplet(ticks, ratio))
    }
}

/// A written pitch: a letter, its alteration (−2 to +2), its octave
/// (scientific: middle C is C4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pitch {
    pub letter: char,
    pub alter: i8,
    pub octave: i8,
    /// A natural sign written on it (`Bn`): a courtesy, or cancelling an
    /// accidental earlier in the bar. Only with `alter` 0.
    pub natural: bool,
}

const LETTERS: &str = "CDEFGAB";

/// Semitones above C of each letter.
fn letter_semitone(letter: char) -> i32 {
    match letter {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        _ => 11,
    }
}

impl Pitch {
    #[must_use]
    pub const fn new(letter: char, alter: i8, octave: i8) -> Self {
        Self {
            letter,
            alter,
            octave,
            natural: false,
        }
    }

    /// The key `note` of a MIDI keyboard (60 is C4) as the key signature
    /// `key` spells it ([`Score::key`](super::input::Score::key)), as
    /// MuseScore does: the nearest on the circle of fifths, from three flat
    /// of the key to eight sharp of it. C major has E♭ and F♯, D minor C♯.
    #[must_use]
    pub fn spelled(note: u8, key: &[i8; 7]) -> Self {
        let midi = i32::from(note);
        let tonic: i32 = key.iter().map(|alter| i32::from(*alter)).sum();
        "FCGDAEB"
            .chars()
            .zip(-1..)
            .flat_map(|(letter, fifths)| (-2_i8..=2).map(move |alter| (letter, alter, fifths + 7 * i32::from(alter))))
            .filter(|(.., fifths)| (tonic - 3..=tonic + 8).contains(fifths))
            .map(|(letter, alter, _)| {
                let octave = (midi - letter_semitone(letter) - i32::from(alter)).div_euclid(12) - 1;
                Self::new(letter, alter, octave as i8)
            })
            .find(|p| p.midi() == midi)
            .expect("twelve fifths in a row are every key of a keyboard")
    }

    /// It with a natural sign written on it.
    #[must_use]
    pub const fn with_natural(mut self, natural: bool) -> Self {
        self.natural = natural && self.alter == 0;
        self
    }

    /// The next way to spell it, sounding the same (MuseScore's J): its
    /// spellings with no more than a double sharp or flat, the plainest
    /// first (`C#` → `Db` → `B##` → `C#`; `E` → `Fb` → `D##` → `E`).
    #[must_use]
    pub fn respelled(self) -> Self {
        let midi = self.midi();
        let mut all: Vec<Self> = Vec::new();
        for letter in LETTERS.chars() {
            for alter in -2..=2_i8 {
                for octave in self.octave - 1..=self.octave + 1 {
                    let p = Self::new(letter, alter, octave);
                    if p.midi() == midi {
                        all.push(p);
                    }
                }
            }
        }
        all.sort_by_key(|p| (p.alter.abs(), p.alter < 0, p.step()));
        let at = all
            .iter()
            .position(|p| p.letter == self.letter && p.alter == self.alter && p.octave == self.octave)
            .unwrap_or(0);
        all[(at + 1) % all.len()]
    }

    /// Its MIDI number (C4 = 60).
    #[must_use]
    pub fn midi(self) -> i32 {
        12 * (i32::from(self.octave) + 1) + letter_semitone(self.letter) + i32::from(self.alter)
    }

    /// Its staff step: letters counted from C0, a line or a space each.
    #[must_use]
    pub fn step(self) -> i32 {
        i32::from(self.octave) * 7 + LETTERS.find(self.letter).map_or(0, |i| i as i32)
    }

    /// The natural pitch at staff step `step`.
    #[must_use]
    pub fn from_step(step: i32) -> Self {
        let letter = LETTERS.chars().nth(step.rem_euclid(7) as usize).unwrap_or('C');
        Self::new(letter, 0, step.div_euclid(7) as i8)
    }

    /// `letter` with `alter`, in the octave nearest `near`, as MuseScore
    /// chooses it: by the staff, accidentals apart, no more than a tritone
    /// away (F to B goes up, B to F down).
    #[must_use]
    pub fn nearest(letter: char, alter: i8, near: Self) -> Self {
        let natural = |octave| Self::new(letter, 0, octave).midi() - Self::new(near.letter, 0, near.octave).midi();
        let octave = match natural(near.octave) {
            up if up > 6 => near.octave - 1,
            down if down < -6 => near.octave + 1,
            _ => near.octave,
        };
        Self::new(letter, alter, octave)
    }

    /// One semitone up (spelled with sharps) or down (with flats), as
    /// MuseScore's ↑ and ↓.
    #[must_use]
    pub fn semitone(self, up: bool) -> Self {
        let target = self.midi() + if up { 1 } else { -1 };
        let alters: [i8; 2] = if up { [0, 1] } else { [0, -1] };
        for alter in alters {
            for letter in LETTERS.chars() {
                let pc = (letter_semitone(letter) + i32::from(alter)).rem_euclid(12);
                if pc == target.rem_euclid(12) {
                    let octave = (target - letter_semitone(letter) - i32::from(alter)) / 12 - 1;
                    return Self::new(letter, alter, octave as i8);
                }
            }
        }
        self
    }

    /// An octave up or down.
    #[must_use]
    pub const fn octave_shift(self, up: bool) -> Self {
        Self::new(self.letter, self.alter, if up { self.octave + 1 } else { self.octave - 1 })
    }

    /// Its name with octave: `F♯4`, `B♭3`.
    #[must_use]
    pub fn name(self) -> String {
        let accidental = match self.alter {
            2 => "𝄪",
            1 => "♯",
            -1 => "♭",
            -2 => "𝄫",
            _ => "",
        };
        format!("{}{accidental}{}", self.letter, self.octave)
    }
}

/// What an event is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    Note(Pitch),
    Rest,
    /// A slash (`/4.`): the chord carries on, in rhythm, no pitch.
    Slash,
}

/// The articulations a melody note can carry, by name, as the melody
/// model writes them (`-.` staccato, `->` accent …): bit `i` is `MARKS[i]`.
/// `tremolo1` to `tremolo3` are its strokes: a note has one at most. So it
/// has of [`GRACES`], and of [`STEMS`].
pub const MARKS: [&str; 18] = [
    "staccato",
    "accent",
    "tenuto",
    "marcato",
    "staccatissimo",
    "fall",
    "fermata",
    "cross",
    "ghost",
    "tremolo1",
    "tremolo2",
    "tremolo3",
    "flam",
    "drag",
    "grace",
    "let-ring",
    "stem-up",
    "stem-down",
];

/// The marks that are small notes before a note: one on its pitch, two, or
/// those of [`Event::grace`].
pub const GRACES: [&str; 3] = ["flam", "drag", "grace"];

/// The marks that turn a note's stem by hand, up and down: with neither it
/// goes as the staff has it.
pub const STEMS: [&str; 2] = ["stem-up", "stem-down"];

/// The most notes a chord of notes holds.
pub const CHORD: usize = 8;
/// Those over its lowest.
const STACKED: usize = CHORD - 1;

/// One note or rest of a bar's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event {
    pub kind: EventKind,
    pub duration: Duration,
    /// Tied into the next note.
    pub tie: bool,
    /// Its articulations ([`MARKS`], a bit each).
    pub marks: u32,
    /// A slur starts on it (`(`).
    pub slur_start: bool,
    /// A slur ends on it (`)`).
    pub slur_stop: bool,
    /// A beam written by hand starts on it (`[`), and ends on it (`]`).
    pub beam: (bool, bool),
    /// The notes stacked on it, lowest first (a chord of notes, Shift+A–G).
    pub above: [Option<Pitch>; STACKED],
    /// The grace notes before it, when its marks have `grace`.
    pub grace: [Option<Pitch>; 2],
}

impl Event {
    #[must_use]
    pub const fn rest(duration: Duration) -> Self {
        Self {
            kind: EventKind::Rest,
            duration,
            tie: false,
            marks: 0,
            slur_start: false,
            slur_stop: false,
            beam: (false, false),
            above: [None; STACKED],
            grace: [None; 2],
        }
    }

    #[must_use]
    pub const fn note(pitch: Pitch, duration: Duration) -> Self {
        Self {
            kind: EventKind::Note(pitch),
            duration,
            tie: false,
            marks: 0,
            slur_start: false,
            slur_stop: false,
            beam: (false, false),
            above: [None; STACKED],
            grace: [None; 2],
        }
    }

    #[must_use]
    pub const fn pitch(&self) -> Option<Pitch> {
        match self.kind {
            EventKind::Note(p) => Some(p),
            EventKind::Rest | EventKind::Slash => None,
        }
    }

    /// Its notes, as written (lowest first in one note input wrote): none
    /// for a rest.
    #[must_use]
    pub fn notes(&self) -> Vec<Pitch> {
        self.pitch().into_iter().chain(self.above.into_iter().flatten()).collect()
    }

    /// Made the chord of `notes`, lowest first: [`CHORD`] at most, and none
    /// leaves it as it is.
    pub fn set_notes(&mut self, notes: &[Pitch]) {
        let Some(first) = notes.first() else { return };
        self.kind = EventKind::Note(*first);
        self.above = std::array::from_fn(|i| notes.get(i + 1).copied());
    }
}

/// A bar's line of notes and rests, one after another, filling the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bar {
    /// Its length in ticks (its time signature's).
    pub length: u32,
    /// Its beat in ticks (its time signature's lower number): with the
    /// length, how its rests are grouped.
    pub beat: u32,
    pub events: Vec<Event>,
    /// Whether the chart wrote a melody in it (`m{ }`): a bar without one
    /// is all rest here, and gets a melody when a note is entered.
    pub written: bool,
    /// Another player's line, in small notes (`m{ cue … }`).
    pub cue: bool,
    /// Why it cannot be edited here, when it cannot (a tuplet, a chord of
    /// notes, a line longer than the bar): the edit is refused rather than
    /// losing what the bar holds.
    pub locked: Option<String>,
}

impl Bar {
    /// An empty bar of `(numerator, denominator)`: rests.
    #[must_use]
    pub fn empty(time: (u8, u8)) -> Self {
        let length = bar_ticks(time);
        let beat = TICKS_PER_WHOLE / u32::from(time.1.max(1));
        Self {
            length,
            beat,
            events: rests(0, length, beat, length),
            written: false,
            cue: false,
            locked: None,
        }
    }

    /// `measure`'s line: its first voice's notes, or rests.
    #[must_use]
    pub fn from_measure(measure: &Measure) -> Self {
        Self::from_voice(measure, 0)
    }

    /// `measure`'s line in `voice` (0 to 3): that voice's first melody's
    /// notes, or rests.
    #[must_use]
    pub fn from_voice(measure: &Measure, voice: u8) -> Self {
        let mut bar = Self::empty(measure.time_signature);
        // Melodies one after another in a bar (`C m{ … } G m{ … }`) are one
        // line that runs on.
        let notes = measure.melodies.iter().filter(|m| m.voice == voice).flat_map(|m| &m.notes);
        if !measure.melodies.iter().any(|m| m.voice == voice) {
            return bar;
        }
        bar.written = true;
        let mut cues = measure.melodies.iter().filter(|m| m.voice == voice).map(|m| m.cue);
        bar.cue = cues.next().unwrap_or(false);
        if cues.any(|cue| cue != bar.cue) {
            bar.locked = Some("a cue and a line of its own, one after the other".to_owned());
        }
        let mut events = Vec::new();
        for note in notes {
            match event_of(note) {
                Ok(e) => events.push(e),
                Err(why) => {
                    bar.locked = Some(why);
                    return bar;
                }
            }
        }
        let filled: u32 = events.iter().map(|e| e.duration.ticks()).sum();
        if filled > bar.length {
            bar.locked = Some("its notes run past its end".to_owned());
            return bar;
        }
        // A line shorter than its bar ends in rest.
        events.extend(rests(filled, bar.length - filled, bar.beat, bar.length));
        bar.events = events;
        bar
    }

    /// Where each event starts, in ticks.
    #[must_use]
    pub fn starts(&self) -> Vec<u32> {
        let mut at = 0;
        self.events
            .iter()
            .map(|e| {
                let start = at;
                at += e.duration.ticks();
                start
            })
            .collect()
    }

    /// The index of the event sounding at tick `tick`.
    #[must_use]
    pub fn index_at(&self, tick: u32) -> Option<usize> {
        self.starts()
            .iter()
            .zip(&self.events)
            .position(|(s, e)| tick >= *s && tick < s + e.duration.ticks())
    }

    /// `kind` written over `[at, at + len)` (within the bar), as
    /// MuseScore's note input overwrites: a note it starts inside is made
    /// shorter, and what is left after it becomes rest. The new event is written as as
    /// many tied values as `len` needs; `tie_last` ties its last into the
    /// next bar. Returns the index of its first value.
    pub fn overwrite(&mut self, at: u32, len: u32, kind: EventKind, tie_last: bool) -> usize {
        self.splice(at, len, new_events(kind, len, tie_last));
        // Rests regrouped by the beat; the new event is where it starts.
        self.regroup_rests();
        self.index_at(at).unwrap_or(0)
    }

    /// The tuplet the event at or round `tick` is in: where it starts and
    /// ends, and its ratio.
    #[must_use]
    pub fn tuplet_at(&self, tick: u32) -> Option<(u32, u32, TupletRatio)> {
        self.tuplets().into_iter().find(|(from, to, _)| (*from..*to).contains(&tick))
    }

    /// Its tuplets: where each starts and ends, and its ratio.
    #[must_use]
    pub fn tuplets(&self) -> Vec<(u32, u32, TupletRatio)> {
        let line: Vec<_> = self
            .events
            .iter()
            .map(|event| (event.duration.tuplet, event.duration.written()))
            .collect();
        let starts = self.starts();
        tuplets(&line)
            .into_iter()
            .map(|(from, to, ratio)| (starts[from], starts[to - 1] + self.events[to - 1].duration.ticks(), ratio))
            .collect()
    }

    /// The tuplets `[at, at + len)` cuts into made plain rest, all of each,
    /// unless what is written there (`new`) is in one itself.
    fn clear_tuplets(&mut self, at: u32, len: u32, new: &[Event]) {
        let end = at + len;
        for (from, to, ratio) in self.tuplets() {
            let whole = at <= from && to <= end;
            let inside = from <= at && end <= to && new.iter().all(|event| event.duration.tuplet == Some(ratio));
            if to <= at || end <= from || whole || inside {
                continue;
            }
            self.silence_tuplet(from, to);
        }
    }

    /// The tuplet from `from` to `to` made plain rest.
    pub fn silence_tuplet(&mut self, from: u32, to: u32) {
        let starts = self.starts();
        let places = starts.partition_point(|start| *start < from)..starts.partition_point(|start| *start < to);
        self.events.splice(places, Duration::split(to - from).into_iter().map(Event::rest));
        self.written = true;
    }

    /// `events` written from `at` on, as they are, over what was there, and
    /// the rests around them grouped by the beat.
    pub fn write(&mut self, at: u32, events: Vec<Event>) {
        let len = events.iter().map(|e| e.duration.ticks()).sum();
        self.splice(at, len, events);
        self.regroup_rests();
    }

    /// `new` written over `[at, at + len)`: an event it starts inside made
    /// as long as what comes before `at`, and what is left after it rest.
    fn splice(&mut self, at: u32, len: u32, new: Vec<Event>) {
        self.clear_tuplets(at, len, &new);
        let end = at + len;
        let rests = |ticks: u32, of: &Event| Duration::split_in(ticks, of.duration.tuplet).into_iter().map(Event::rest);
        let mut out: Vec<Event> = Vec::new();
        let mut new = Some(new);
        let mut tick = 0;
        for event in &self.events {
            let (s, e) = (tick, tick + event.duration.ticks());
            tick = e;
            if e <= at || s >= end {
                if s >= end
                    && let Some(n) = new.take()
                {
                    out.extend(n);
                }
                out.push(*event);
                continue;
            }
            if s < at {
                out.extend(head(event, at - s));
            }
            if let Some(n) = new.take() {
                out.extend(n);
            }
            if e > end {
                out.extend(rests(e - end, event));
            }
        }
        if let Some(n) = new.take() {
            out.extend(n);
        }
        self.events = out;
        self.written = true;
    }

    /// Each run of rests rewritten as the meter groups it, MuseScore's
    /// rests after an edit ([`Duration::split_from`]): from beat 2 to the
    /// end of a 4/4 bar `r4 r2`, from the and of 1 `r8 r4 r2`, and in 6/8
    /// after the first eighth `r4 r4.`.
    pub fn regroup_rests(&mut self) {
        let mut out: Vec<Event> = Vec::new();
        let mut tick = 0;
        // Where the run of rests being read started.
        let mut run: Option<u32> = None;
        for event in &self.events {
            // A tuplet's rests stay as it has them.
            if event.kind == EventKind::Rest && event.marks == 0 && event.duration.tuplet.is_none() {
                run.get_or_insert(tick);
            } else {
                if let Some(from) = run.take() {
                    out.extend(rests(from, tick - from, self.beat, self.length));
                }
                out.push(*event);
            }
            tick += event.duration.ticks();
        }
        if let Some(from) = run {
            out.extend(rests(from, tick - from, self.beat, self.length));
        }
        self.events = out;
    }

    /// The bar's line as Keyflow writes a melody: `m{ F#:44 r2 }`, every
    /// octave explicit, so the bar reads the same wherever it moves.
    #[must_use]
    pub fn to_melody(&self) -> String {
        let notes: Vec<String> = self.events.iter().map(note_text).collect();
        self.melody_of(&notes)
    }

    /// [`Bar::to_melody`], a note still as `was` has it in `voice` written as
    /// it was where a note here says less: a space not drawn (`s4`), a degree
    /// (`3:4_4`), a tied slash.
    #[must_use]
    pub fn to_melody_from(&self, was: &Measure, voice: u8) -> String {
        let mut at = 0;
        let mut before = Vec::new();
        for note in was
            .melodies
            .iter()
            .filter(|melody| melody.voice == voice)
            .flat_map(|melody| &melody.notes)
        {
            let Ok(event) = event_of(note) else { return self.to_melody() };
            if note.pitch == "s" || note.scale_degree.is_some() || (event.kind == EventKind::Slash && note.tie_start) {
                before.push((at, event, note));
            }
            at += event.duration.ticks();
        }
        let notes: Vec<String> = self
            .events
            .iter()
            .zip(self.starts())
            .map(|(event, start)| {
                let same = before.iter().find(|(at, was, _)| *at == start && was == event);
                same.map_or_else(
                    || note_text(event),
                    |(_, _, note)| {
                        let mut note = (*note).clone();
                        if note.scale_degree.is_none() {
                            note.octave = None;
                        }
                        note.to_string()
                    },
                )
            })
            .collect();
        self.melody_of(&notes)
    }

    fn melody_of(&self, notes: &[String]) -> String {
        format!("m{{ {}{} }}", if self.cue { "cue " } else { "" }, notes.join(" "))
    }
}

/// `ticks` of silence from `at` in a bar `length` long of `beat`s, as its
/// meter groups it; what no plain values add up to (part of a triplet), as
/// near as it is written.
fn rests(at: u32, ticks: u32, beat: u32, length: u32) -> Vec<Event> {
    let grouped = Duration::split_from(at, ticks, beat, length);
    let whole = grouped.iter().map(|d| d.ticks()).sum::<u32>() == ticks;
    let durations = if whole { grouped } else { Duration::split(ticks) };
    durations.into_iter().map(Event::rest).collect()
}

/// The first `ticks` of `event`, what comes after written over: tied values
/// where no one value is as long, its marks on the first, its own tie gone.
fn head(event: &Event, ticks: u32) -> Vec<Event> {
    let values = Duration::split_in(ticks, event.duration.tuplet);
    let last = values.len().saturating_sub(1);
    values
        .into_iter()
        .enumerate()
        .map(|(i, duration)| Event {
            duration,
            tie: event.pitch().is_some() && i < last,
            marks: if i == 0 { event.marks } else { 0 },
            grace: if i == 0 { event.grace } else { [None; 2] },
            slur_start: i == 0 && event.slur_start,
            slur_stop: i == last && event.slur_stop,
            beam: (i == 0 && event.beam.0, i == last && event.beam.1),
            ..*event
        })
        .collect()
}

/// The new event `kind` over `len` ticks: one value if one fits, else
/// tied values (a rest is not tied).
fn new_events(kind: EventKind, len: u32, tie_last: bool) -> Vec<Event> {
    let parts = Duration::split(len);
    let n = parts.len();
    parts
        .into_iter()
        .enumerate()
        .map(|(i, d)| Event {
            kind,
            duration: d,
            tie: matches!(kind, EventKind::Note(_)) && (i + 1 < n || tie_last),
            marks: 0,
            slur_start: false,
            slur_stop: false,
            beam: (false, false),
            above: [None; STACKED],
            grace: [None; 2],
        })
        .collect()
}

/// How a bar of `beats` beats of 1/`denominator` groups them, as rests
/// show it: 4 as 2+2, 5 as 3+2, 6/8 (and 9/8, 12/8) in threes, 6/4 as
/// 3+3, 7/8 as 2+2+3, 7/4 as 4+3; any other, as one group.
pub(super) fn groups(beats: u32, denominator: u32) -> Vec<u32> {
    match (beats, denominator) {
        (n, 8) if n > 3 && n.is_multiple_of(3) => vec![3; (n / 3) as usize],
        (4, _) => vec![2, 2],
        (5, _) => vec![3, 2],
        (6, _) => vec![3, 3],
        (7, 8) => vec![2, 2, 3],
        (7, _) => vec![4, 3],
        (n, _) => vec![n],
    }
}

/// A bar's ticks in `(numerator, denominator)`.
#[must_use]
pub fn bar_ticks((num, den): (u8, u8)) -> u32 {
    u32::from(num.max(1)) * TICKS_PER_WHOLE / u32::from(den.max(1))
}

fn event_of(note: &MelodyNote) -> Result<Event, String> {
    if note.extra_pitches.len() > STACKED {
        return Err(format!("it holds a chord of more than {CHORD} notes"));
    }
    let value = Value::from_lilypond(note.duration).ok_or_else(|| format!("a 1/{} note is not one note input edits", note.duration))?;
    let duration = Duration {
        value,
        dots: u8::from(note.dotted),
        tuplet: note.tuplet,
    };
    let mut marks = 0u32;
    let mut grace = [None; 2];
    for name in &note.articulations {
        let graces = grace_pitches(name);
        for (slot, (pitch, octave)) in grace.iter_mut().zip(graces.iter().flatten()) {
            *slot = Some(pitch_of(pitch, Some(*octave))?);
        }
        let name = if graces.is_some() { "grace" } else { name.as_str() };
        let bit = MARKS
            .iter()
            .position(|m| *m == name)
            .ok_or_else(|| format!("its `{name}` mark is not one note input keeps yet"))?;
        marks |= 1 << bit;
    }
    if note.pitch == "/" {
        return Ok(Event {
            marks,
            grace,
            kind: EventKind::Slash,
            tie: note.tie_start,
            ..Event::rest(duration)
        });
    }
    if note.is_rest() || note.pitch == "s" {
        return Ok(Event {
            marks,
            grace,
            ..Event::rest(duration)
        });
    }
    let mut chars = note.pitch.chars();
    let letter = chars
        .next()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| ('A'..='G').contains(c))
        .ok_or_else(|| format!("`{}` is not a pitch note input edits", note.pitch))?;
    let rest: String = chars.collect();
    let alter = rest.chars().fold(0i8, |a, c| match c {
        '#' => a + 1,
        'b' => a - 1,
        _ => a,
    });
    let natural = rest.contains('n');
    let octave = note.octave.ok_or("a note without a resolved octave")?;
    let mut above = [None; STACKED];
    for (slot, (name, octave)) in above.iter_mut().zip(&note.extra_pitches) {
        *slot = Some(pitch_of(name, *octave)?);
    }
    Ok(Event {
        kind: EventKind::Note(Pitch::new(letter, alter, octave as i8).with_natural(natural)),
        duration,
        tie: note.tie_start,
        marks,
        slur_start: note.slur_start,
        slur_stop: note.slur_stop,
        beam: (note.beam_start, note.beam_stop),
        above,
        grace,
    })
}

/// A chord note's pitch, `C#` in octave `octave`.
fn pitch_of(name: &str, octave: Option<u8>) -> Result<Pitch, String> {
    let mut chars = name.chars();
    let letter = chars
        .next()
        .map(|c| c.to_ascii_uppercase())
        .filter(|c| ('A'..='G').contains(c))
        .ok_or_else(|| format!("`{name}` is not a pitch note input edits"))?;
    let rest: String = chars.collect();
    let alter = rest.chars().fold(0i8, |a, c| match c {
        '#' => a + 1,
        'b' => a - 1,
        _ => a,
    });
    let octave = octave.ok_or("a chord note without a resolved octave")?;
    Ok(Pitch::new(letter, alter, octave as i8).with_natural(rest.contains('n')))
}

/// The written name of a pitch with its octave: `F#:4`.
fn pitch_text(p: Pitch) -> String {
    let accidental = match p.alter {
        2 => "##",
        1 => "#",
        -1 => "b",
        -2 => "bb",
        _ if p.natural => "n",
        _ => "",
    };
    format!("{}{accidental}:{}", p.letter, p.octave.max(0))
}

/// `event`'s grace notes as its mark names them: `B3.C#4`.
fn grace_text(event: &Event) -> String {
    let names: Vec<String> = event.grace.iter().flatten().map(|p| pitch_text(*p).replace(':', "")).collect();
    names.join(".")
}

/// How a mark is written after a note; `-grace:` with its pitches after it.
const MARK_TEXT: [&str; MARKS.len()] = [
    "-.", "->", "--", "-^", "-!", "-fall", "-fermata", "-x", "-ghost", "-trem1", "-trem2", "-trem3", "-flam", "-drag", "-grace:", "-lv",
    "-up", "-down",
];

/// `event` as Keyflow writes it in a melody: a note (`F#:44.~-.`), a rest,
/// or a chord of notes (`<C:4 E:4 G:4>2`).
fn note_text(event: &Event) -> String {
    let EventKind::Note(p) = event.kind else {
        return melody_note(event).to_string();
    };
    if event.above.iter().all(Option::is_none) {
        return melody_note(event).to_string();
    }
    let mut out = format!("<{}", pitch_text(p));
    for q in event.above.iter().flatten() {
        out.push(' ');
        out.push_str(&pitch_text(*q));
    }
    out.push('>');
    out.push_str(&event.duration.value.lilypond().to_string());
    for _ in 0..event.duration.dots {
        out.push('.');
    }
    if let Some(tuplet) = event.duration.tuplet {
        out.push_str(&TupletText(tuplet).to_string());
    }
    if event.tie {
        out.push('~');
    }
    for (i, m) in MARK_TEXT.iter().enumerate() {
        if event.marks & (1 << i) != 0 {
            out.push_str(m);
            if MARKS[i] == "grace" {
                out.push_str(&grace_text(event));
            }
        }
    }
    if event.slur_stop {
        out.push(')');
    }
    if event.slur_start {
        out.push('(');
    }
    out.push_str(if event.beam.0 { "[" } else { "" });
    out.push_str(if event.beam.1 { "]" } else { "" });
    out
}

/// `event` as the melody model writes it.
fn melody_note(event: &Event) -> MelodyNote {
    let d = event.duration;
    let mut note = match event.kind {
        EventKind::Rest => MelodyNote::rest(d.value.lilypond()),
        EventKind::Slash => MelodyNote::new("/", d.value.lilypond()),
        EventKind::Note(p) => {
            let accidental = match p.alter {
                2 => "##",
                1 => "#",
                -1 => "b",
                -2 => "bb",
                _ if p.natural => "n",
                _ => "",
            };
            let mut n = MelodyNote::new(format!("{}{accidental}", p.letter), d.value.lilypond());
            n.octave = Some(p.octave.max(0) as u8);
            n.octave_modifier = OctaveModifier::None;
            n.slur_start = event.slur_start;
            n.slur_stop = event.slur_stop;
            (n.beam_start, n.beam_stop) = event.beam;
            n
        }
    };
    // A slash held on over the barline, as a note is.
    note.tie_start = event.tie && event.kind != EventKind::Rest;
    note.dotted = d.dots > 0;
    note.tuplet = d.tuplet;
    note.articulations = MARKS
        .iter()
        .enumerate()
        .filter(|(i, _)| event.marks & (1 << i) != 0)
        .map(|(_, m)| match *m {
            "grace" => format!("grace:{}", grace_text(event)),
            m => m.to_owned(),
        })
        .collect();
    note
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_are_musescore_s_keys_and_ticks() {
        assert_eq!(Value::from_key(5), Some(Value::Quarter));
        assert_eq!(Value::from_key(4), Some(Value::Eighth));
        assert_eq!(Value::from_key(6), Some(Value::Half));
        assert_eq!(Value::from_key(1), Some(Value::SixtyFourth));
        assert_eq!(Value::from_key(7), Some(Value::Whole));
        assert_eq!(Value::from_key(8), None);
        assert_eq!(Duration::new(Value::Quarter).ticks(), 40_320);
        assert_eq!(Duration::dotted(Value::Quarter).ticks(), 60_480);
        assert_eq!(Duration::dotted(Value::SixtyFourth).ticks(), 3_780);
        assert_eq!(
            Duration::split(40_320 + 20_160 + 10_080),
            vec![Duration::dotted(Value::Quarter), Duration::new(Value::Sixteenth)]
        );
    }

    #[test]
    fn a_duration_is_divided_as_musescore_divides_it() {
        let of = |duration: Duration, notes| {
            duration
                .divided(notes)
                .map(|d| (d.value, d.tuplet.map(|r| (r.numerator, r.denominator))))
        };
        let quarter = Duration::new(Value::Quarter);
        assert_eq!(of(quarter, 3), Ok((Value::Eighth, Some((3, 2)))));
        assert_eq!(of(quarter, 5), Ok((Value::Sixteenth, Some((5, 4)))));
        assert_eq!(of(quarter, 7), Ok((Value::Sixteenth, Some((7, 4)))));
        assert_eq!(of(quarter, 9), Ok((Value::ThirtySecond, Some((9, 8)))));
        assert_eq!(of(Duration::dotted(Value::Quarter), 2), Ok((Value::Eighth, Some((2, 3)))));
        assert_eq!(of(Duration::dotted(Value::Quarter), 4), Ok((Value::Eighth, Some((4, 3)))));
        assert!(
            of(quarter, 2).is_err() && of(quarter, 4).is_err() && of(quarter, 8).is_err(),
            "plain notes"
        );
        assert!(of(Duration::triplet(Value::Quarter), 3).is_err() && of(Duration::new(Value::SixtyFourth), 3).is_err());
        // Every one adds up to the note it was made of, to the tick.
        for value in Value::ALL {
            for whole in [Duration::new(value), Duration::dotted(value)] {
                for notes in 2..=9 {
                    if let Ok(each) = whole.divided(notes) {
                        assert_eq!(each.ticks() * u32::from(notes), whole.ticks(), "{notes} in {whole:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_midi_key_is_spelled_as_the_key_signature_has_it() {
        let names = |key: [i8; 7], notes: &[u8]| notes.iter().map(|&n| Pitch::spelled(n, &key).name()).collect::<Vec<_>>();
        // F major: its B♭, and D minor's C♯.
        assert_eq!(names([0, 0, 0, 0, 0, 0, -1], &[70, 61, 71]), ["B♭4", "C♯4", "B4"]);
        // D major: its F♯ and C♯, and sharps for what it hasn't.
        assert_eq!(names([1, 0, 0, 1, 0, 0, 0], &[66, 61, 70, 65]), ["F♯4", "C♯4", "A♯4", "F4"]);
        // G♭ major's C♭ and C♯ major's B♯ are over the octave's edge.
        assert_eq!(names([-1, -1, -1, 0, -1, -1, -1], &[71]), ["C♭5"]);
        assert_eq!(names([1; 7], &[60]), ["B♯3"]);
    }

    #[test]
    fn pitches_move_as_musescore_moves_them() {
        let c4 = Pitch::new('C', 0, 4);
        assert_eq!(c4.midi(), 60);
        assert_eq!(c4.semitone(true), Pitch::new('C', 1, 4), "up spells with sharps");
        assert_eq!(c4.semitone(false), Pitch::new('B', 0, 3), "down to B");
        assert_eq!(
            Pitch::new('E', 0, 4).semitone(false),
            Pitch::new('E', -1, 4),
            "down spells with flats"
        );
        assert_eq!(Pitch::nearest('B', 0, c4), Pitch::new('B', 0, 3), "B below");
        assert_eq!(Pitch::nearest('D', 0, c4), Pitch::new('D', 0, 4));
        assert_eq!(c4.octave_shift(true), Pitch::new('C', 0, 5));
        assert_eq!(Pitch::from_step(c4.step() + 1), Pitch::new('D', 0, 4));
    }

    #[test]
    fn an_overwrite_cuts_what_was_there_and_rests_the_rest() {
        let mut bar = Bar::empty((4, 4));
        let q = Value::Quarter.ticks();
        let at = bar.overwrite(q, q, EventKind::Note(Pitch::new('D', 0, 4)), false);
        assert_eq!(at, 1);
        assert_eq!(bar.starts(), vec![0, q, 2 * q]);
        assert_eq!(bar.events[0], Event::rest(Duration::new(Value::Quarter)));
        assert_eq!(bar.events[2], Event::rest(Duration::new(Value::Half)));
        // A dotted half over the D and the half rest after it.
        bar.overwrite(q, 3 * q, EventKind::Note(Pitch::new('E', 0, 4)), false);
        assert_eq!(bar.events.len(), 2);
        assert_eq!(bar.events[1].duration, Duration::dotted(Value::Half));
    }

    #[test]
    fn an_entry_inside_a_held_note_makes_it_shorter() {
        let mut bar = Bar::empty((4, 4));
        let (half, eighth) = (Value::Half.ticks(), Value::Eighth.ticks());
        bar.overwrite(0, 2 * half, EventKind::Note(Pitch::new('C', 0, 4)), true);
        bar.events[0].marks = 1;
        bar.overwrite(half + eighth, eighth, EventKind::Note(Pitch::new('D', 0, 4)), false);
        let line: Vec<_> = bar.events.iter().map(|e| (e.duration.value, e.tie, e.marks)).collect();
        assert_eq!(
            line,
            [
                (Value::Half, true, 1),
                (Value::Eighth, false, 0),
                (Value::Eighth, false, 0),
                (Value::Quarter, false, 0),
            ]
        );
        assert_eq!(bar.events[1].pitch(), bar.events[0].pitch(), "the C held up to the D");
        assert_eq!(bar.events[3].kind, EventKind::Rest);
    }
}
