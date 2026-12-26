//! The song's chart as a performer reads it and as anyone edits it: the
//! page ([`ChartPage`]: sections, bars, each bar's chord line with its
//! rhythm, key and tempo changes, lyrics, when each bar plays) and every
//! edit ([`ChartAction`]), with the rule for each ([`ChartPage::check`]).
//!
//! The chart itself is notated MIDI in the song's chart item (the one
//! truth); `chart-editing` reads the page from it and does each edit to it.
//! The rule here is what can be decided from the page alone: the bar, the
//! beat, the section named are there; a chord, a key, a name are written
//! as they must be. What only the chart's text can say (a bar that shares
//! its text with others, say) `chart-editing` refuses with
//! [`ChartRefusal::CannotEdit`].
//!
//! - [`view`]: what a key asks of the chart shown ([`ChartViewAction`]):
//!   the view's own actions, bound in the keymap's `chart` context.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

mod syllables;
pub mod view;

use alloc::format;
use alloc::{string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use self::syllables::{Sung, Syllable, VERSES};
pub use self::view::{ChartViewAction, ChordShape, Enters};

/// Ticks of a whole note: a bar's places are counted in these, a whole
/// number of them for every note value and tuplet (a quarter is 40,320).
pub const TICKS_PER_WHOLE: u32 = 161_280;

/// The chart, as it's drawn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ChartPage {
    pub title: String,
    /// The key it starts in, as the chart names it (`G`, `Bb`, `F#m`).
    #[serde(default)]
    pub key: Option<String>,
    /// Beats a minute at the start.
    #[serde(default)]
    pub tempo: Option<f64>,
    /// The meter at the start.
    pub meter: (u8, u8),
    /// Bars before bar 1, counted in.
    #[serde(default)]
    pub count_in: u32,
    pub sections: Vec<PageSection>,
}

/// One section of the page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageSection {
    /// As the chart names it, numbered (`Verse 2`, `Chorus`, `Tag`).
    pub name: String,
    pub bars: Vec<PageBar>,
}

/// One bar as written.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PageBar {
    /// Its number as written, from 1 (the count-in isn't counted): what an
    /// edit names it by.
    pub number: u32,
    pub meter: (u8, u8),
    /// The chord line, one slot after another, filling the bar.
    pub slots: Vec<Slot>,
    /// A key change written on it.
    #[serde(default)]
    pub key: Option<String>,
    /// A meter change written on it.
    #[serde(default)]
    pub meter_change: bool,
    /// A tempo change written on it, beats a minute.
    #[serde(default)]
    pub tempo: Option<f64>,
    /// The words sung from it, when the chart has them.
    #[serde(default)]
    pub lyric: Option<String>,
    /// The words of its later verses: each verse's number, from 2, and what
    /// is sung from the bar.
    #[serde(default)]
    pub verses: Vec<(u32, String)>,
    /// Every syllable of it, each verse's, where it's sung.
    #[serde(default)]
    pub sung: Vec<Sung>,
    /// When it plays on the song, seconds: once, or once a pass of a repeat.
    #[serde(default)]
    pub plays: Vec<(f64, f64)>,
    /// Why its chord line can't be edited, when it can't.
    #[serde(default)]
    pub locked: Option<String>,
    /// Whether it's a pickup: not counted, and named so.
    #[serde(default)]
    pub pickup: bool,
}

impl PageBar {
    /// Ticks of a beat in its meter.
    pub fn beat_ticks(&self) -> u32 {
        TICKS_PER_WHOLE / u32::from(self.meter.1.max(1))
    }

    /// Its beats.
    pub fn beats(&self) -> u32 {
        u32::from(self.meter.0.max(1))
    }

    /// Whether it plays at `at` seconds.
    pub fn plays_at(&self, at: f64) -> bool {
        self.plays.iter().any(|(start, end)| *start <= at && at < *end)
    }
}

/// One place of a bar's chord line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Slot {
    /// Where it's written, ticks from the barline ([`TICKS_PER_WHOLE`]).
    pub at: u32,
    pub length: u32,
    pub kind: SlotKind,
}

/// What a slot holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SlotKind {
    /// A chord, as written (`F#m7`, `D/F#`); `pushed`: how long before where
    /// it's written it sounds.
    Chord { symbol: String, pushed: Option<Push> },
    /// No chord: the band stops.
    Rest,
    /// The chord before still sounding.
    Hold,
}

/// Everything anyone can do to the chart. As JSON
/// `{"action": "set_chord", "bar": 3, "beat": 1, "chord": "Em7"}`.
/// Bars and sections are numbered from 1, as the page numbers them; a beat
/// is a beat of the bar's meter, from 1.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ChartAction {
    /// `chord` from `beat` to where the next chord or rest is written (a
    /// chord on beat 1 of a bar of one chord is the bar's).
    SetChord { bar: u32, beat: u32, chord: String },
    /// A rest from `beat` to the next chord: the band stops there.
    SetRest { bar: u32, beat: u32 },
    /// The chord written on `beat` taken out: the chord before it in the
    /// bar carries on over its beats.
    CarryOver { bar: u32, beat: u32 },
    /// The chord written on `beat` sounds early (`pushed`) `by` an eighth
    /// (when it isn't said) or a sixteenth, or late by one, or on its beat.
    SetPush {
        bar: u32,
        beat: u32,
        pushed: bool,
        #[serde(default)]
        by: Push,
    },
    /// A new bar after bar `after` in its section, empty (a rest) until a
    /// chord is typed on it; `after` 0 is before the first bar.
    AddBar { after: u32 },
    /// Bar `bar` gone, the bars after it closing up. A section's only bar
    /// stays.
    RemoveBar { bar: u32 },
    /// The chart opened with a pickup `numerator`/`denominator` long (a
    /// quarter: 1, 4): a bar before bar 1 that isn't counted and plays only
    /// its own length. The one there made that long; `numerator` 0 takes it
    /// out.
    SetPickup { numerator: u8, denominator: u8 },
    /// Bars `from` to `to` gone, both of them too, the bars after them
    /// closing up; a section with no bar left goes with them. A key, meter
    /// or tempo that began in them begins on the bar after instead. The
    /// chart keeps at least one bar.
    RemoveBars { from: u32, to: u32 },
    /// `bars` (as [`ChartAction::WriteBars`] writes them; blank: one empty
    /// bar) put in before bar `before`, in its section, the bars from there
    /// on moving along.
    InsertBars { before: u32, bars: String },
    /// Section `section` called `name` (`Verse`, `Chorus`, `Tag`: a name a
    /// chart has is written as that kind of section, any other as itself).
    NameSection { section: u32, name: String },
    /// Section `section` moved to be section `to`, the others moving up
    /// or down.
    MoveSection { section: u32, to: u32 },
    /// The key from bar `bar` on (`A`, `Bb`, `F#m`); blank, the change on
    /// that bar taken off (the chart's own key, on bar 1, stays).
    SetKey { bar: u32, key: String },
    /// The chords and written notes `semitones` higher (lower when
    /// negative): the whole chart's with its keys, or those of `bars`
    /// alone, the key as it is.
    TransposeChart {
        semitones: i8,
        #[serde(default)]
        bars: Option<BarRange>,
    },
    /// The whole chart in the key on `key` (`A`, `Gb`; major or minor as it
    /// is now), its chords and written notes with it; or `bars` alone, the
    /// new key written at their start and the old one again after them.
    TransposeChartTo {
        key: String,
        #[serde(default)]
        way: Way,
        #[serde(default)]
        bars: Option<BarRange>,
    },
    /// `words` sung from bar `bar` (blank: none). `:2.5 ` first starts them
    /// on that beat; `2. ` before it makes them the second verse's.
    SetLyric { bar: u32, words: String },
    /// Syllables of verse `verse` (from 1), each written at its own place;
    /// the other words of their bars and the other verses stay as they are.
    SetSyllables { verse: u32, syllables: Vec<Syllable> },
    /// A mark on bar `bar` (a dynamic, a tempo or meter change, a repeat
    /// sign, an ending, a D.S.), or taken off it (`on` false). A mark of the
    /// same kind already there is replaced: a bar has one dynamic, one tempo.
    SetBarMark { bar: u32, mark: BarMark, on: bool },
    /// `bars` (Keyflow's syntax, bars between `|`: `C | Am | F G`) written
    /// over the chart's bars from bar `bar` on, as a paste does; bars past
    /// the chart's end are added after it. A snippet dropped in.
    WriteBars { bar: u32, bars: String },
    /// The whole chart as `text`, in Keyflow (`.kf`): what the text mode
    /// sends when what was typed reads. The chart item's MIDI is written
    /// from it, one step; a song with no chart gets one. Whether the text
    /// reads is the chart language's to say, not the page's, so the page's
    /// rule passes it and `chart-editing` refuses it with
    /// [`ChartRefusal::DoesNotRead`] at its line and column.
    SetChartText { text: String },
    /// A cue on bar `bar`, in the place of the one like it: words for the
    /// band under it (`Tracks only`) or over it (`^Lift`), or an
    /// instrument's beside the others' (`@drums Fill`: the instrument, then
    /// its words; none: its cue gone). Blank: every cue of the bar gone.
    SetCue { bar: u32, cue: String },
    /// The chord written on `beat` of `bar` accented, short or held, or not
    /// (`on` false).
    SetArticulation {
        bar: u32,
        beat: u32,
        articulation: Articulation,
        on: bool,
    },
    /// A new section called `name` (`Chorus`, `Break`, `Chorus (down)`: a
    /// note in brackets after it), of `bars` empty bars, after section
    /// `after` (0: before the first).
    AddSection { after: u32, name: String, bars: u32 },
    /// One of the chart's header lines written (blank: taken off).
    SetHeader { field: HeaderField, value: String },
}

/// Bars `from` to `to`, both of them too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BarRange {
    pub from: u32,
    pub to: u32,
}

/// Which way a chart is transposed to a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// Whichever is nearer.
    #[default]
    Closest,
    Up,
    Down,
}

/// How far from its beat a pushed (early) or pulled (late) chord sounds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Push {
    /// `'`: an eighth before its beat.
    #[default]
    Eighth,
    /// `''`: a sixteenth before its beat.
    Sixteenth,
    /// `'` after the chord: an eighth after its beat, a pull.
    LateEighth,
    /// `''` after the chord: a sixteenth after its beat.
    LateSixteenth,
}

impl Push {
    pub const ALL: [Push; 4] = [Push::Eighth, Push::Sixteenth, Push::LateEighth, Push::LateSixteenth];

    /// After its beat: a pull.
    #[must_use]
    pub const fn is_late(self) -> bool {
        matches!(self, Push::LateEighth | Push::LateSixteenth)
    }

    /// How many `'` it's written with.
    #[must_use]
    pub const fn quotes(self) -> usize {
        match self {
            Push::Eighth | Push::LateEighth => 1,
            Push::Sixteenth | Push::LateSixteenth => 2,
        }
    }

    /// The push written with `before` `'` before its chord, or the pull with
    /// `after` after it, if any.
    #[must_use]
    pub const fn read(before: usize, after: usize) -> Option<Push> {
        match (before, after) {
            (0, 0) => None,
            (0, 1) => Some(Push::LateEighth),
            (0, _) => Some(Push::LateSixteenth),
            (1, _) => Some(Push::Eighth),
            _ => Some(Push::Sixteenth),
        }
    }

    /// What it's called: `an eighth`, `a sixteenth`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Push::Eighth | Push::LateEighth => "an eighth",
            Push::Sixteenth | Push::LateSixteenth => "a sixteenth",
        }
    }

    /// What a chord is with it: `pushed an eighth`, `pulled a sixteenth`.
    #[must_use]
    pub fn said(self) -> String {
        format!("{} {}", if self.is_late() { "pulled" } else { "pushed" }, self.name())
    }
}

/// A mark only a note has, not a chord symbol: a drum's, or how it's let go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum NoteMark {
    /// `-x`: an X for its head (a cymbal, a hi-hat).
    Cross,
    /// `-ghost`: its head in parentheses, hardly played.
    Ghost,
    /// `-trem1` to `-trem3`: one to three strokes through its stem.
    Tremolo,
    /// `-!`: as short as it can be, a wedge over it.
    Staccatissimo,
    /// `-fall`: dropped away from, off its end.
    Fall,
    /// `-flam`: a small note before it, on its own pitch.
    Flam,
    /// `-drag`: two of them, in a flam's place.
    Drag,
    /// `-lv`: left to ring (laissez vibrer), a tie into nothing.
    LetRing,
}

impl NoteMark {
    pub const ALL: [NoteMark; 8] = [
        NoteMark::Cross,
        NoteMark::Ghost,
        NoteMark::Tremolo,
        NoteMark::Staccatissimo,
        NoteMark::Fall,
        NoteMark::Flam,
        NoteMark::Drag,
        NoteMark::LetRing,
    ];
}

/// What a chord is played with: a mark over or under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Articulation {
    /// `>`: played harder.
    Accent,
    /// `.`: cut short.
    Staccato,
    /// `\marcato`: a strong, short hit.
    Marcato,
    /// `\fermata`: held, as long as it's wanted.
    Fermata,
    /// `!STOP`: the band stops on it.
    Stop,
}

impl Articulation {
    pub const ALL: [Articulation; 5] = [
        Articulation::Accent,
        Articulation::Staccato,
        Articulation::Marcato,
        Articulation::Fermata,
        Articulation::Stop,
    ];

    /// The mark a chart writes before the chord (`>C`, `.C`); none for
    /// one written after it.
    #[must_use]
    pub fn sign(self) -> Option<char> {
        match self {
            Articulation::Accent => Some('>'),
            Articulation::Staccato => Some('.'),
            Articulation::Marcato | Articulation::Fermata | Articulation::Stop => None,
        }
    }

    /// The command a chart writes after the chord (`C \fermata`,
    /// `C !STOP`); none for a mark before it.
    #[must_use]
    pub fn command(self) -> Option<&'static str> {
        match self {
            Articulation::Accent | Articulation::Staccato => None,
            Articulation::Marcato => Some("\\marcato"),
            Articulation::Fermata => Some("\\fermata"),
            Articulation::Stop => Some("!STOP"),
        }
    }
}

/// A line of a chart's header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HeaderField {
    /// The title line: `Title (Subtitle) - Artist`.
    Title,
    /// The line under the title (`\subtitle "Live"`), blank for none.
    Subtitle,
    /// Who wrote the chart down: `Transcribed By …`.
    Credit,
    /// The count-in's bars before the first (0: none).
    CountIn,
    /// The clef its staves open with, one of [`CLEFS`] (blank: the
    /// one its melodies sit in, bass for a chart of slashes).
    Clef,
    /// Whose part it is, in the page's corner: `\part "Alto sax"` (blank:
    /// the master rhythm, or a lead sheet).
    Part,
    /// How it swings: `triplet`, or the share of the beat its first eighth
    /// takes (`0.6`); blank or `straight` for none.
    Swing,
    /// How big the printed staff is, percent of the usual (blank: 100).
    StaffSize,
    /// The most bars a printed line holds (blank: the page's own).
    BarsPerLine,
    /// The paper it is printed on, `a4` or `letter` (blank: A4).
    Paper,
    /// What stands at the foot of every page (blank: the app's own; `-`
    /// for nothing).
    Footer,
    /// The next line's new key and meter at the end of this one: `false` for
    /// not (blank: printed).
    CourtesySigns,
    /// Whose fretboard diagrams stand under the title, `guitar` or
    /// `ukulele` (blank: none).
    Fretboards,
    /// Shapes of its own: `C x32010, G 320033` (blank: those found).
    Frets,
}

impl HeaderField {
    /// The chart's directive that says it, for one that is a setting.
    #[must_use]
    pub const fn directive(self) -> Option<&'static str> {
        match self {
            Self::Swing => Some("swing"),
            Self::StaffSize => Some("staff_size"),
            Self::BarsPerLine => Some("bars_per_line"),
            Self::Paper => Some("paper"),
            Self::Footer => Some("footer"),
            Self::CourtesySigns => Some("courtesy_signs"),
            Self::Fretboards => Some("fretboards"),
            Self::Frets => Some("frets"),
            Self::Title | Self::Subtitle | Self::Credit | Self::CountIn | Self::Clef | Self::Part => None,
        }
    }
}

/// The clefs a chart's header can name.
pub const CLEFS: [&str; 5] = ["bass", "treble", "alto", "tenor", "percussion"];

/// What a bar is marked with, as a palette offers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mark", rename_all = "snake_case")]
pub enum BarMark {
    /// How loud from its beat `beat` on (`ppp` to `fff`, `sf`, `sfz`, `fp`).
    Dynamic {
        level: String,
        #[serde(default = "first_beat")]
        beat: u8,
    },
    /// The tempo from this bar, in the beats its meter counts a minute:
    /// dotted quarters in 6/8, 9/8 and 12/8, quarters in the others.
    Tempo { bpm: u32 },
    /// The meter from this bar on, or this bar only (`once`).
    Meter { numerator: u8, denominator: u8, once: bool },
    /// A repeat starts at this bar.
    RepeatStart,
    /// A repeat ends with this bar, played `times` in all.
    RepeatEnd { times: u8 },
    /// This bar is ending `number` (1st, 2nd…) of a repeat.
    Ending { number: u8 },
    /// A road sign over the bar.
    Navigation { sign: Navigation },
    /// The eighths swing, or are even again, from this bar on.
    Feel { feel: Feel },
    /// The bar starts a line or a page of the chart, whatever fits before it.
    Break { starts: Starts },
    /// The bar is closed with this line instead of a plain one.
    Barline { line: Barline },
    /// Louder or softer little by little, from beat `beat` of this bar to
    /// the end of beat `until` (0: the bar's end) of the last of `bars`
    /// bars, all in its section.
    Hairpin {
        swell: Swell,
        bars: u8,
        #[serde(default = "first_beat")]
        beat: u8,
        #[serde(default)]
        until: u8,
    },
    /// The tempo moves little by little over a stretch as a hairpin's, to
    /// `to` (in the beats the bar's meter counts; none: to about three
    /// quarters of the tempo, or four thirds for [`Gradual::Accel`]), and
    /// holds there until a tempo mark or an [`BarMark::ATempo`].
    Gradual {
        change: Gradual,
        bars: u8,
        #[serde(default = "first_beat")]
        beat: u8,
        #[serde(default)]
        until: u8,
        #[serde(default)]
        to: Option<u32>,
    },
    /// From beat `beat` on the tempo is what it was before it moved.
    ATempo {
        #[serde(default = "first_beat")]
        beat: u8,
    },
    /// The bar plays the one before it again, and is drawn as the sign that
    /// says so (`%`). Off: its chords are written out.
    RepeatBar,
    /// The next `bars` bars from this one (2 or 4) play as many before them
    /// again, under one sign. Off: they're written out.
    RepeatBars { bars: u8 },
}

fn first_beat() -> u8 {
    1
}

/// Which way a [`BarMark::Hairpin`] goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Swell {
    Crescendo,
    Diminuendo,
}

/// Which way a [`BarMark::Gradual`] goes, and the word printed for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Gradual {
    Rit,
    Rall,
    Accel,
}

impl Gradual {
    pub const ALL: [Gradual; 3] = [Gradual::Rit, Gradual::Rall, Gradual::Accel];

    /// Its word, as a chart writes it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Gradual::Rit => "rit",
            Gradual::Rall => "rall",
            Gradual::Accel => "accel",
        }
    }
}

/// What a [`BarMark::Break`] starts with its bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Starts {
    Line,
    Page,
}

/// How a [`BarMark::Barline`] closes its bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Barline {
    /// Two thin lines: a part of the song ends.
    Double,
    /// A thin and a thick one: the music ends.
    Final,
    Dashed,
}

impl Barline {
    pub const ALL: [Barline; 3] = [Barline::Double, Barline::Final, Barline::Dashed];
}

/// How a [`BarMark::Feel`] has the eighths played.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Feel {
    Swing,
    Straight,
}

impl Feel {
    pub const ALL: [Feel; 2] = [Feel::Swing, Feel::Straight];

    /// As it's printed over the bar.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Feel::Swing => "Swing",
            Feel::Straight => "Straight",
        }
    }

    /// The feel printed as `words`, if it's one.
    #[must_use]
    pub fn from_words(words: &str) -> Option<Feel> {
        Feel::ALL.into_iter().find(|feel| feel.words() == words)
    }
}

/// The road signs of a chart: where the band jumps, and where it lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Navigation {
    Segno,
    Coda,
    ToCoda,
    DalSegno,
    DalSegnoAlCoda,
    DalSegnoAlFine,
    DaCapo,
    DaCapoAlCoda,
    DaCapoAlFine,
    Fine,
}

impl Navigation {
    pub const ALL: [Navigation; 10] = [
        Navigation::Segno,
        Navigation::Coda,
        Navigation::ToCoda,
        Navigation::DalSegno,
        Navigation::DalSegnoAlCoda,
        Navigation::DalSegnoAlFine,
        Navigation::DaCapo,
        Navigation::DaCapoAlCoda,
        Navigation::DaCapoAlFine,
        Navigation::Fine,
    ];

    /// As it's printed over the bar.
    #[must_use]
    pub fn words(self) -> &'static str {
        match self {
            Navigation::Segno => "Segno",
            Navigation::Coda => "Coda",
            Navigation::ToCoda => "To Coda",
            Navigation::DalSegno => "D.S.",
            Navigation::DalSegnoAlCoda => "D.S. al Coda",
            Navigation::DalSegnoAlFine => "D.S. al Fine",
            Navigation::DaCapo => "D.C.",
            Navigation::DaCapoAlCoda => "D.C. al Coda",
            Navigation::DaCapoAlFine => "D.C. al Fine",
            Navigation::Fine => "Fine",
        }
    }

    /// The sign printed as `words`, if it's one.
    #[must_use]
    pub fn from_words(words: &str) -> Option<Navigation> {
        Navigation::ALL.into_iter().find(|sign| sign.words() == words)
    }
}

/// The dynamics a bar can be marked with, softest first.
pub const DYNAMICS: [&str; 11] = ["ppp", "pp", "p", "mp", "mf", "f", "ff", "fff", "sf", "sfz", "fp"];

/// Why a chart edit was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ChartRefusal {
    #[error("the song has no chart to edit")]
    NoChart,
    #[error("there is no bar {bar}")]
    NoSuchBar { bar: u32 },
    #[error("bar {bar} has no beat {beat}")]
    NoSuchBeat { bar: u32, beat: u32 },
    #[error("there is no section {section}")]
    NoSuchSection { section: u32 },
    #[error("no chord is written on beat {beat} of bar {bar}")]
    NoChordThere { bar: u32, beat: u32 },
    #[error("no chord comes before beat {beat} in bar {bar} to carry on over it")]
    NothingToCarry { bar: u32, beat: u32 },
    #[error("`{chord}` isn't a chord: a chord starts with its root (A to G, or a degree 1 to 7)")]
    NotAChord { chord: String },
    #[error("`{key}` isn't a key: a letter A to G, a sharp or flat, m for minor")]
    NotAKey { key: String },
    #[error("that mark can't be written: {why}")]
    NotAMark { why: String },
    #[error("there are no bars to write")]
    NothingToWrite,
    #[error("a section needs a name")]
    NoName,
    #[error("the chart has no pickup bar")]
    NoPickup,
    #[error("bar {bar} is its section's only bar")]
    OnlyBar { bar: u32 },
    #[error("bar {bar} can't be edited here: {why}")]
    CannotEdit { bar: u32, why: String },
    /// `line` and `column` from 1 where the text stops reading; 0 when the
    /// reason has no one place (a chart with no bars).
    #[error("the chart this makes doesn't read{}: {why}", place(*line, *column))]
    DoesNotRead {
        #[serde(default)]
        line: u32,
        #[serde(default)]
        column: u32,
        why: String,
    },
}

impl ChartRefusal {
    /// A text that doesn't read, for a reason with no one place.
    pub fn does_not_read(why: impl Into<String>) -> ChartRefusal {
        ChartRefusal::DoesNotRead {
            line: 0,
            column: 0,
            why: why.into(),
        }
    }
}

/// ` at line 3, column 7`, or nothing when there is no place.
fn place(line: u32, column: u32) -> String {
    match (line, column) {
        (0, _) => String::new(),
        (line, 0) => alloc::format!(" at line {line}"),
        (line, column) => alloc::format!(" at line {line}, column {column}"),
    }
}

impl ChartPage {
    /// Every bar, in order.
    pub fn bars(&self) -> impl Iterator<Item = &PageBar> {
        self.sections.iter().flat_map(|section| section.bars.iter())
    }

    /// Whether its chords are written in numbers (`1maj7`, `6m`, `b7`):
    /// more of its chord symbols by degree than by letter.
    #[must_use]
    pub fn in_numbers(&self) -> bool {
        let (mut degrees, mut letters) = (0, 0);
        for slot in self.bars().flat_map(|bar| &bar.slots) {
            if let SlotKind::Chord { symbol, .. } = &slot.kind {
                let root = symbol.trim_start_matches(['>', '.', '\'', '!']);
                if root.trim_start_matches(['#', 'b']).starts_with(|c: char| c.is_ascii_digit()) {
                    degrees += 1;
                } else if root.starts_with(|c: char| ('A'..='G').contains(&c)) {
                    letters += 1;
                }
            }
        }
        degrees > letters
    }

    /// What bar `number` is called: `Bar 3`, counted without the pickups, or
    /// `Pickup`.
    #[must_use]
    pub fn called(&self, number: u32) -> String {
        if self.bar(number).is_some_and(|bar| bar.pickup) {
            return "Pickup".into();
        }
        alloc::format!("Bar {}", self.counted(number))
    }

    /// The number bar `number` has in a position (`4.2.25`): pickups aren't
    /// counted, so the one a chart opens with is 0.
    #[must_use]
    pub fn counted(&self, number: u32) -> i32 {
        let pickups = self.bars().filter(|bar| bar.pickup && bar.number <= number).count();
        i32::try_from(number).unwrap_or(i32::MAX) - i32::try_from(pickups).unwrap_or(0)
    }

    /// What bars `from` to `to` are called: `Bars 3–5`, `between` them.
    #[must_use]
    pub fn called_from_to(&self, from: u32, to: u32, between: &str) -> String {
        let last = self.called(to);
        match self.called(from).strip_prefix("Bar ") {
            Some(first) => alloc::format!("Bars {first}{between}{}", last.trim_start_matches("Bar ")),
            None => alloc::format!("Pickup to {}", last.to_lowercase()),
        }
    }

    /// Bar `number`, if there is one.
    pub fn bar(&self, number: u32) -> Option<&PageBar> {
        self.bars().find(|bar| bar.number == number)
    }

    /// The section bar `number` is in (from 1).
    pub fn section_of(&self, number: u32) -> Option<u32> {
        self.sections
            .iter()
            .position(|section| section.bars.iter().any(|bar| bar.number == number))
            .map(|at| at as u32 + 1)
    }

    /// The bar playing at `at` seconds, and which section it's in.
    pub fn playing(&self, at: f64) -> Option<&PageBar> {
        self.bars().find(|bar| bar.plays_at(at))
    }

    /// Whether `action` can be done to this chart, or why not.
    ///
    /// # Errors
    ///
    /// [`ChartRefusal`]: what it names isn't there, or what it writes
    /// isn't written as it must be.
    pub fn check(&self, action: &ChartAction) -> Result<(), ChartRefusal> {
        // A whole text: a song with no chart may be given one, and whether
        // it reads is the language's to say.
        if let ChartAction::SetChartText { .. } = action {
            return Ok(());
        }
        if self.sections.is_empty() {
            return Err(ChartRefusal::NoChart);
        }
        let bar = |number: u32| self.bar(number).ok_or(ChartRefusal::NoSuchBar { bar: number });
        let beat = |number: u32, beat: u32| {
            let found = bar(number)?;
            if beat == 0 || beat > found.beats() {
                return Err(ChartRefusal::NoSuchBeat { bar: number, beat });
            }
            if let Some(why) = &found.locked {
                return Err(ChartRefusal::CannotEdit {
                    bar: number,
                    why: why.clone(),
                });
            }
            Ok(found)
        };
        let section = |number: u32| {
            if number == 0 || number as usize > self.sections.len() {
                return Err(ChartRefusal::NoSuchSection { section: number });
            }
            Ok(())
        };
        match action {
            ChartAction::SetChord { bar, beat: on, chord } => {
                beat(*bar, *on)?;
                if !is_chord(chord) {
                    return Err(ChartRefusal::NotAChord { chord: chord.clone() });
                }
                Ok(())
            }
            ChartAction::SetRest { bar, beat: on } => beat(*bar, *on).map(|_| ()),
            ChartAction::CarryOver { bar, beat: on } => {
                let found = beat(*bar, *on)?;
                let at = (on - 1) * found.beat_ticks();
                if !found
                    .slots
                    .iter()
                    .any(|slot| slot.at == at && matches!(slot.kind, SlotKind::Chord { .. }))
                {
                    return Err(ChartRefusal::NoChordThere { bar: *bar, beat: *on });
                }
                match found.slots.iter().rfind(|slot| slot.at < at) {
                    Some(slot) if matches!(slot.kind, SlotKind::Chord { .. }) => Ok(()),
                    _ => Err(ChartRefusal::NothingToCarry { bar: *bar, beat: *on }),
                }
            }
            ChartAction::SetPush { bar, beat: on, .. } => {
                let found = beat(*bar, *on)?;
                let at = (on - 1) * found.beat_ticks();
                if found
                    .slots
                    .iter()
                    .any(|slot| slot.at == at && matches!(slot.kind, SlotKind::Chord { .. }))
                {
                    Ok(())
                } else {
                    Err(ChartRefusal::NoChordThere { bar: *bar, beat: *on })
                }
            }
            ChartAction::AddBar { after } => {
                if *after > 0 {
                    bar(*after)?;
                }
                Ok(())
            }
            ChartAction::SetPickup { numerator, denominator } => {
                let first = self.bars().next().ok_or(ChartRefusal::NoChart)?;
                match (*numerator, denominator.is_power_of_two() && *denominator <= 32) {
                    (0, _) if first.pickup => Ok(()),
                    (0, _) => Err(ChartRefusal::NoPickup),
                    (_, true) => Ok(()),
                    (_, false) => Err(ChartRefusal::CannotEdit {
                        bar: first.number,
                        why: alloc::format!("no note is 1/{denominator} of a bar"),
                    }),
                }
            }
            ChartAction::RemoveBar { bar: number } => {
                bar(*number)?;
                let section = self.section_of(*number).expect("a bar that is there is in a section");
                if self.sections[section as usize - 1].bars.len() < 2 {
                    return Err(ChartRefusal::OnlyBar { bar: *number });
                }
                Ok(())
            }
            ChartAction::RemoveBars { from, to } => {
                bar(*from)?;
                bar(*to)?;
                if from.abs_diff(*to) as usize + 1 >= self.bars().count() {
                    return Err(ChartRefusal::CannotEdit {
                        bar: *from,
                        why: String::from("a chart keeps at least one bar"),
                    });
                }
                Ok(())
            }
            ChartAction::InsertBars { before, .. } => bar(*before).map(|_| ()),
            ChartAction::NameSection { section: number, name } => {
                section(*number)?;
                if name.trim().is_empty() || name.contains(['[', ']', '\n']) {
                    return Err(ChartRefusal::NoName);
                }
                Ok(())
            }
            ChartAction::MoveSection { section: from, to } => {
                section(*from)?;
                section(*to)
            }
            ChartAction::TransposeChart { bars, .. } => bars.map_or(Ok(()), |bars| {
                bar(bars.from)?;
                bar(bars.to).map(|_| ())
            }),
            ChartAction::TransposeChartTo { key, bars, .. } => {
                if let Some(bars) = bars {
                    bar(bars.from)?;
                    bar(bars.to)?;
                }
                if is_key(key) {
                    Ok(())
                } else {
                    Err(ChartRefusal::NotAKey { key: key.clone() })
                }
            }
            ChartAction::SetKey { bar: number, key } => {
                bar(*number)?;
                if !is_key(key) && !(key.trim().is_empty() && *number > 1) {
                    return Err(ChartRefusal::NotAKey { key: key.clone() });
                }
                Ok(())
            }
            ChartAction::SetLyric { bar: number, .. } => bar(*number).map(|_| ()),
            ChartAction::SetSyllables { verse, syllables } => self.check_syllables(*verse, syllables),
            ChartAction::SetBarMark { bar: number, mark, .. } => {
                bar(*number)?;
                check_mark(mark)
            }
            ChartAction::WriteBars { bar: number, bars } => {
                bar(*number)?;
                if bars.trim().is_empty() {
                    return Err(ChartRefusal::NothingToWrite);
                }
                Ok(())
            }
            ChartAction::SetChartText { .. } => unreachable!("passed above"),
            ChartAction::SetCue { bar: number, cue } => {
                bar(*number)?;
                // `""` takes off only the words under the bar.
                if cue != "\"\"" && cue.contains(['\n', '"', ';']) {
                    return Err(ChartRefusal::NotAMark {
                        why: String::from("a cue is one line, with no quote or ;"),
                    });
                }
                Ok(())
            }
            ChartAction::SetArticulation {
                bar,
                beat: on,
                articulation,
                ..
            } => {
                let found = beat(*bar, *on)?;
                let at = (on - 1) * found.beat_ticks();
                // A rest is held, as a chord is, and nothing else.
                let takes = |kind: &SlotKind| match kind {
                    SlotKind::Chord { .. } => true,
                    SlotKind::Rest => *articulation == Articulation::Fermata,
                    SlotKind::Hold => false,
                };
                if found.slots.iter().any(|slot| slot.at == at && takes(&slot.kind)) {
                    Ok(())
                } else {
                    Err(ChartRefusal::NoChordThere { bar: *bar, beat: *on })
                }
            }
            ChartAction::AddSection { after, name, bars } => {
                if *after > 0 {
                    section(*after)?;
                }
                if name.trim().is_empty() || name.contains(['[', ']', '\n']) {
                    return Err(ChartRefusal::NoName);
                }
                if !(1..=64).contains(bars) {
                    return Err(ChartRefusal::NotAMark {
                        why: String::from("a section is 1 to 64 bars"),
                    });
                }
                Ok(())
            }
            ChartAction::SetHeader { field, value } => {
                if value.contains('\n') {
                    return Err(ChartRefusal::NotAMark {
                        why: String::from("a header line is one line"),
                    });
                }
                if *field == HeaderField::CountIn && !value.trim().is_empty() && !value.trim().parse::<u8>().is_ok_and(|bars| bars <= 8) {
                    return Err(ChartRefusal::NotAMark {
                        why: String::from("a count-in is 0 to 8 bars"),
                    });
                }
                if *field == HeaderField::Clef && !value.trim().is_empty() && !CLEFS.contains(&value.trim()) {
                    return Err(ChartRefusal::NotAMark {
                        why: String::from("a chart's clef is bass, treble, alto, tenor or percussion"),
                    });
                }
                Ok(())
            }
        }
    }
}

/// Whether `mark` can be written: a dynamic the chart knows, a tempo of 10
/// to 999, a meter of 1 to 32 beats of a whole to a 64th, a repeat played
/// 2 to 9 times, an ending 1 to 9.
///
/// # Errors
///
/// [`ChartRefusal::NotAMark`], saying why.
pub fn check_mark(mark: &BarMark) -> Result<(), ChartRefusal> {
    let refuse = |why: &str| Err(ChartRefusal::NotAMark { why: String::from(why) });
    match mark {
        BarMark::Dynamic { level, .. } if !DYNAMICS.contains(&level.as_str()) => refuse("a dynamic is ppp to fff, sf, sfz or fp"),
        BarMark::Tempo { bpm } if !(10..=999).contains(bpm) => refuse("a tempo is 10 to 999 beats a minute"),
        BarMark::Meter {
            numerator, denominator, ..
        } if !(1..=32).contains(numerator) || !matches!(denominator, 1 | 2 | 4 | 8 | 16 | 32 | 64) => {
            refuse("a meter is 1 to 32 beats of a whole, half, quarter… to a 64th")
        }
        BarMark::RepeatEnd { times } if !(2..=9).contains(times) => refuse("a repeat is played 2 to 9 times"),
        BarMark::Ending { number } if !(1..=9).contains(number) => refuse("an ending is numbered 1 to 9"),
        BarMark::Hairpin { bars, .. } if !(1..=64).contains(bars) => refuse("a hairpin is over 1 to 64 bars"),
        BarMark::Hairpin { bars: 1, beat, until, .. } if *until != 0 && until < beat => refuse("a hairpin ends after it starts"),
        BarMark::Gradual { bars, .. } if !(1..=64).contains(bars) => refuse("a tempo changes over 1 to 64 bars"),
        BarMark::Gradual { bars: 1, beat, until, .. } if *until != 0 && until < beat => refuse("a tempo change ends after it starts"),
        BarMark::Gradual { to: Some(to), .. } if !(10..=999).contains(to) => refuse("a tempo is 10 to 999 beats a minute"),
        BarMark::Dynamic { .. }
        | BarMark::Tempo { .. }
        | BarMark::Meter { .. }
        | BarMark::RepeatStart
        | BarMark::RepeatEnd { .. }
        | BarMark::Ending { .. }
        | BarMark::Navigation { .. }
        | BarMark::Feel { .. }
        | BarMark::Break { .. }
        | BarMark::Barline { .. }
        | BarMark::Hairpin { .. }
        | BarMark::Gradual { .. }
        | BarMark::ATempo { .. }
        | BarMark::RepeatBar => Ok(()),
        BarMark::RepeatBars { bars } if !matches!(bars, 2 | 4) => refuse("one sign repeats 2 or 4 bars"),
        BarMark::RepeatBars { .. } => Ok(()),
    }
}

/// Whether `chord` is written as a chord: its root a letter A to G (with
/// a sharp or flat) or a degree 1 to 7, what follows it letters, digits
/// and the marks a chord symbol uses, a bass after one slash. Two run
/// together (`CDm`) are none: only the first would be read.
pub fn is_chord(chord: &str) -> bool {
    // Its marks before it, as a chart writes them: an accent, a staccato,
    // a push (`>'G`).
    let chord = chord.trim().trim_start_matches(['>', '.', '\'']);
    let mut chars = chord.chars();
    let root = match chars.next() {
        Some('A'..='G' | '1'..='7') => true,
        // A degree out of the key: `b7`, `#4`.
        Some('b' | '#') => matches!(chars.next(), Some('1'..='7')),
        _ => false,
    };
    let rest_ok = chord
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '#' | '/' | '(' | ')' | '+' | '-' | ',' | '°' | 'ø' | 'Δ'));
    let one_bass = chord.matches('/').count() <= 1 && !chord.ends_with('/');
    root && rest_ok && one_bass && !chord.is_empty() && !has_another_root(chord)
}

/// Whether a letter that names a root comes after `chord`'s own, not as its bass.
fn has_another_root(chord: &str) -> bool {
    const QUALITIES: [&str; 4] = ["Add", "Alt", "Aug", "Dim"];
    chord.char_indices().skip(1).any(|(at, c)| {
        matches!(c, 'A'..='G') && !chord[..at].ends_with('/') && !QUALITIES.iter().any(|quality| chord[at..].starts_with(quality))
    })
}

/// Whether `key` names a key: a letter A to G, then `#` or `b`, then `m`
/// for minor.
pub fn is_key(key: &str) -> bool {
    let key = key.trim();
    let key = key.strip_suffix('m').unwrap_or(key);
    let mut chars = key.chars();
    matches!(chars.next(), Some('A'..='G')) && matches!(chars.as_str(), "" | "#" | "b")
}

/// The JSON Schema of [`ChartAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(ChartAction)
}

#[cfg(test)]
mod tests;
