//! Note input, as MuseScore's: the state a person's input is in, and the
//! operations that change the chart's bars.
//!
//! Three ways in ([`Mode`]): **by note name** (choose a duration, then
//! type A–G: the note is entered at that duration and the cursor moves on,
//! MuseScore's default), **by duration** (move the pitch cursor to the
//! pitch, then the duration key enters it), and **syntax** (Keyflow's own
//! text typed at the cursor, [`super::commit::splice_syntax`]). Normal mode
//! edits what is selected.
//!
//! What MuseScore does and this does too: overwrite at the cursor, the
//! octave nearest the previous note, the key signature's accidental or the
//! one earlier in the bar unless one is armed (`-` `+` `=`, for the next
//! note), ↑/↓ a semitone on the note just entered, Ctrl+↑/↓ an octave, `.`
//! a dot, `0` a rest (by duration, the next ones entered rests), W/Q the
//! next note's duration doubled or halved, → past the last note for a bar
//! more, `T` the note tied to another like it, Del and
//! Backspace a rest in a note's place and the cursor back to it, a note too
//! long for the bar split and tied over the barline, chords (Shift+letter,
//! Alt+number), four voices, Esc back to normal mode. What it does not do:
//! insert (a bar's length is its meter's).

use chord_chart::Chart;
use chord_chart::chart::ChartClef;
use chord_chart::chart::types::{ChartSection, Measure};
use chord_chart::sections::SectionType;

use super::chords::{ChordBar, Slot, transpose};
use super::degrees::{Kind, Scale};
use super::notes::{self, Change, Pick};
use chord_chart::core::TupletRatio;

use super::music::{Bar, Duration, Event, EventKind, MARKS, Pitch, TICKS_PER_WHOLE, Value};

/// Whether a section's bars are bars of the chart as the engraver lays it
/// out: a count-in is drawn in the title header as a countdown (`-1 0`)
/// and an `End` is not drawn at all, so neither has a measure number, and
/// the chart's bar 1 is the first bar after the count-in.
fn engraved(section: &SectionType) -> bool {
    !section.is_compact() && *section != SectionType::End
}

/// The sections whose bars are [`bars`], in order.
pub fn sections(chart: &Chart) -> impl Iterator<Item = &ChartSection> {
    chart.sections.iter().filter(|s| engraved(&s.section.section_type))
}

/// The chart's bars as note input numbers them, from 0: the engraver's
/// measures (`bar#N` on the chart, `BeatPosition::measure`), its count-in
/// and `End` sections left out. Every index into a [`Score`]'s bars, a
/// [`Pos`]'s and `KEYFLOW_INPUT_MOVE`'s `bar`, counts these.
#[must_use]
pub fn bars(chart: &Chart) -> Vec<&Measure> {
    sections(chart).flat_map(|s| s.measures().iter()).collect()
}

/// For each of [`bars`], the bar it plays again (the parser's
/// `Measure::replays`, which counts every section's bars) as one of
/// [`bars`] too, when it is one.
#[must_use]
pub fn replays(chart: &Chart) -> Vec<Option<usize>> {
    let mut index = Vec::new();
    let mut n = 0;
    for s in &chart.sections {
        let drawn = engraved(&s.section.section_type);
        for _ in s.measures() {
            index.push(drawn.then_some(n));
            n += usize::from(drawn);
        }
    }
    // Each bar's place among all the chart's bars, engraved or not, so a
    // copy's `plays_back` counts back from its own.
    let mut all: usize = 0;
    let mut out = Vec::new();
    for s in &chart.sections {
        let drawn = engraved(&s.section.section_type);
        for m in s.measures() {
            if drawn {
                let plays = m.replays.or_else(|| m.plays_back.and_then(|back| all.checked_sub(back)));
                out.push(plays.and_then(|g| index.get(g).copied().flatten()));
            }
            all += 1;
        }
    }
    out
}

/// Where an input is: a bar (the chart's bars counted from 0 across its
/// sections, as the engraver numbers them: [`bars`]) and a tick in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub bar: usize,
    pub tick: u32,
}

/// `key`'s signature: each letter's alteration, C to B.
fn signature(key: &chord_chart::Key) -> [i8; 7] {
    let mut signature = [0; 7];
    for note in key.notes() {
        if let Some(i) = "CDEFGAB".find(note.letter) {
            signature[i] = note
                .accidental
                .as_ref()
                .map_or(0, chord_chart::primitives::Accidental::semitone_offset);
        }
    }
    signature
}

/// `chart`'s key changes, each with the first of [`bars`] in it, in order.
fn later_keys(chart: &Chart) -> Vec<(usize, &chord_chart::Key)> {
    let mut first = 0;
    let mut out = Vec::new();
    for (index, section) in chart.sections.iter().enumerate() {
        let of_section = chart.key_changes.iter().filter(|change| change.section_index == index);
        out.extend(of_section.map(|change| {
            let bar = usize::try_from(change.position.total_duration.measure.max(0)).unwrap_or(0);
            (first + bar, &change.to_key)
        }));
        if engraved(&section.section.section_type) {
            first += section.measures().len();
        }
    }
    out.sort_by_key(|(bar, _)| *bar);
    out
}

/// The chart's bars as note input edits them, and its key signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Score {
    /// Each bar's line in the voice being entered ([`Self::voice`]).
    pub bars: Vec<Bar>,
    /// The voice `bars` holds, 0 to 3.
    pub voice: u8,
    /// Every voice's lines, the one being entered left empty while it is
    /// `bars` (see [`Self::set_voice`]).
    pub others: Vec<Vec<Bar>>,
    /// Each bar's chord symbols.
    pub chords: Vec<ChordBar>,
    /// Why a bar cannot be written back, when it has no text of its own
    /// (the parser's reason): it is shown, and an entry there refused.
    pub read_only: Vec<Option<String>>,
    /// The bar a bar plays again, when its section replays an earlier one
    /// note for note: an edit there is the edit of that bar.
    pub replays: Vec<Option<usize>>,
    /// The opening key signature's alteration of each letter, C to B.
    pub key: [i8; 7],
    /// The key signatures after it, each with the first bar in it.
    pub later_keys: Vec<(usize, [i8; 7])>,
    /// Every key's scale, with the first bar in it ([`Score::scale_at`]).
    pub scales: Vec<(usize, Scale)>,
    /// The middle line of the staff in the chart's clef: what a first note
    /// is entered near.
    pub middle: Pitch,
    /// The key's tonic, when the chart's chords are written in numbers
    /// (`1maj7 6m 4`): a chord entered is written as its degree.
    pub numbers: Option<Pitch>,
    /// The bars that are pickups, which aren't counted.
    pub pickups: Vec<usize>,
}

impl Score {
    /// Where `at` is, as Session writes it (`4.2.25`): the bar counted
    /// without the pickups, the beat in the bar's own meter.
    #[must_use]
    pub fn written_at(&self, at: Pos) -> String {
        let pickups = self.pickups.iter().filter(|bar| **bar <= at.bar).count();
        let bar = i32::try_from(at.bar + 1).unwrap_or(i32::MAX) - i32::try_from(pickups).unwrap_or(0);
        let beat = self.bars.get(at.bar).map_or(TICKS_PER_WHOLE / 4, |bar| bar.beat);
        tempo_map::BarPosition::in_bar(bar, at.tick, beat).to_string()
    }

    /// `chart`'s bars, in order, and its key's signature.
    #[must_use]
    pub fn from_chart(chart: &Chart) -> Self {
        let all = bars(chart);
        let mut others: Vec<Vec<Bar>> = (0..4u8).map(|v| all.iter().map(|m| Bar::from_voice(m, v)).collect()).collect();
        let bars = std::mem::take(&mut others[0]);
        let chords: Vec<ChordBar> = all.iter().map(|m| ChordBar::from_measure(m)).collect();
        let key = chart.initial_key.as_ref().or(chart.current_key.as_ref()).map_or([0; 7], signature);
        let read_only = all
            .iter()
            .map(|m| {
                m.source_span.is_none().then(|| {
                    m.read_only
                        .clone()
                        .unwrap_or_else(|| "it has no text of its own in the chart's text".to_owned())
                })
            })
            .collect();
        let replays = replays(chart)
            .into_iter()
            .zip(&all)
            .map(|(replays, m)| {
                // Only a copy note for note (not transposed or cut short).
                replays.filter(|&g| {
                    all.get(g)
                        .is_some_and(|src| super::commit::plays_again(m, src) && src.source_span.is_some())
                })
            })
            .collect();
        let tonic = chart.initial_key.as_ref().or(chart.current_key.as_ref()).map(|k| {
            let root = k.root();
            let alter = root
                .accidental
                .as_ref()
                .map_or(0, chord_chart::primitives::Accidental::semitone_offset);
            Pitch::new(root.letter.to_ascii_uppercase(), alter, 4)
        });
        let numbers = tonic.filter(|_| super::chords::written_in_numbers(&chords));
        Self {
            bars,
            voice: 0,
            others,
            chords,
            pickups: (0..all.len()).filter(|&bar| all[bar].pickup.is_some()).collect(),
            read_only,
            replays,
            key,
            later_keys: later_keys(chart).into_iter().map(|(bar, key)| (bar, signature(key))).collect(),
            scales: super::degrees::scales(chart, later_keys(chart).into_iter().map(|(bar, key)| (bar, Scale::of(key)))),
            // The clef the page draws.
            middle: match chart.clef() {
                ChartClef::Treble | ChartClef::Percussion => Pitch::new('B', 0, 4),
                ChartClef::Alto => Pitch::new('C', 0, 4),
                ChartClef::Tenor => Pitch::new('A', 0, 3),
                ChartClef::Bass => Pitch::new('D', 0, 3),
            },
            numbers,
        }
    }

    /// A chord's root as this chart writes it: the letter (`F#`), or in a
    /// chart written in numbers its degree in the key (`6`, `b7`).
    #[must_use]
    pub fn chord_root(&self, p: Pitch) -> String {
        self.numbers.map_or_else(|| root(p), |tonic| super::chords::degree(tonic, p))
    }

    /// `voice`'s lines made the ones entered (`bars`), the others kept.
    pub fn set_voice(&mut self, voice: u8) {
        let voice = voice.min(3);
        if voice == self.voice || self.others.len() < 4 {
            return;
        }
        std::mem::swap(&mut self.bars, &mut self.others[usize::from(self.voice)]);
        std::mem::swap(&mut self.bars, &mut self.others[usize::from(voice)]);
        self.voice = voice;
    }

    /// `voice`'s lines, 0 to 3.
    #[must_use]
    pub fn voice_bars(&self, voice: u8) -> &[Bar] {
        if voice == self.voice {
            &self.bars
        } else {
            self.others.get(usize::from(voice)).map_or(&[], Vec::as_slice)
        }
    }

    /// `voice`'s lines, to change.
    pub(super) fn line_mut(&mut self, voice: u8) -> &mut [Bar] {
        if voice == self.voice {
            &mut self.bars
        } else {
            self.others.get_mut(usize::from(voice)).map_or(&mut [], Vec::as_mut_slice)
        }
    }

    /// `chart`'s score, as [`Self::from_chart`], and its bars that share
    /// one text with no text alone read-only with why (the text tells).
    #[must_use]
    pub fn from_text(source: &str, chart: &Chart) -> Self {
        let mut score = Self::from_chart(chart);
        for (slot, why) in score.read_only.iter_mut().zip(super::commit::read_only_runs(source, chart)) {
            if slot.is_none() {
                *slot = why;
            }
        }
        score
    }

    /// The key signature bar `bar` is in: each letter's alteration, C to B.
    #[must_use]
    pub fn key_at(&self, bar: usize) -> [i8; 7] {
        let last = self.later_keys.iter().rev().find(|(from, _)| *from <= bar);
        last.map_or(self.key, |(_, key)| *key)
    }

    /// The key signature's alteration of `letter` in bar `bar`.
    #[must_use]
    pub fn key_alter(&self, bar: usize, letter: char) -> i8 {
        "CDEFGAB".find(letter).map_or(0, |i| self.key_at(bar)[i])
    }

    /// The last note before `pos`, the one a new note's octave is chosen
    /// near.
    #[must_use]
    pub fn pitch_before(&self, pos: Pos) -> Option<Pitch> {
        if self.bars.is_empty() {
            return None;
        }
        for b in (0..=pos.bar.min(self.bars.len().saturating_sub(1))).rev() {
            let bar = &self.bars[b];
            let starts = bar.starts();
            for (e, s) in bar.events.iter().zip(starts).rev() {
                if (b < pos.bar || s < pos.tick)
                    && let Some(p) = e.pitch()
                {
                    return Some(p);
                }
            }
        }
        None
    }
}

/// What a letter enters: a note of the melody, which note input starts with,
/// or a chord symbol (Y). Shown on the toolbar and the status line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Target {
    /// A–G a chord symbol's root at the duration, the cursor moving on.
    #[default]
    Chords,
    /// A–G a note, Shift+A–G a note added to the chord of notes.
    Notes,
}

impl Target {
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Chords => "Chord symbols",
            Self::Notes => "Notes",
        }
    }
}

/// How keys are read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Not entering: keys act on what is selected.
    #[default]
    Normal,
    /// Duration first, then a letter enters the note (MuseScore's default).
    NoteName,
    /// Pitch first (the pitch cursor), then a duration key enters it.
    Duration,
    /// Keyflow's syntax typed at the cursor.
    Syntax,
}

impl Mode {
    /// Its name, as the toolbar and the status line say it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normal mode",
            Self::NoteName => "Input by note name",
            Self::Duration => "Input by duration",
            Self::Syntax => "Input via syntax",
        }
    }

    /// Whether it enters notes.
    #[must_use]
    pub const fn is_input(self) -> bool {
        !matches!(self, Self::Normal)
    }
}

/// One person's note input: their mode, tools and cursor. Presence, not
/// the chart: another person editing the same chart has their own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputState {
    pub mode: Mode,
    /// The duration the next note or rest takes.
    pub duration: Duration,
    /// The accidental armed for the next note (`-` `+` `=`), if any.
    pub accidental: Option<i8>,
    /// The rest tool: the next entry is a rest.
    pub rest: bool,
    /// Where the next note goes.
    pub cursor: Pos,
    /// The pitch cursor (input by duration), and the pitch the next
    /// letter's octave is chosen near.
    pub pitch: Pitch,
    /// The note or rest last entered or moved to: what ↑ ↓ Del T act on.
    pub selected: Option<Pos>,
    /// The notes, rests and noteheads selected in normal mode, in order.
    pub picks: Vec<Pick>,
    /// The one a Shift+click selects from: the last clicked without it.
    pub pivot: Option<Pick>,
    /// What a letter enters.
    pub target: Target,
    /// The voice notes go into, 0 to 3 (MuseScore's voices 1 to 4).
    pub voice: u8,
    /// MuseScore's re-pitch method: a letter gives the note at the cursor
    /// that pitch, its length kept, and moves on to the next note.
    pub repitch: bool,
    /// Duration mode ([`super::degrees`]) while it is on, and what its keys
    /// enter.
    pub by_degree: Option<Kind>,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            mode: Mode::Normal,
            duration: Duration::new(Value::Quarter),
            accidental: None,
            rest: false,
            cursor: Pos::default(),
            // The middle line of a treble staff.
            pitch: Pitch::new('B', 0, 4),
            selected: None,
            picks: Vec::new(),
            pivot: None,
            target: Target::Chords,
            voice: 0,
            repitch: false,
            by_degree: None,
        }
    }
}

/// What an operation does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Into a mode (N, M, the syntax key) or back to normal.
    Mode(Mode),
    /// Duration mode, for notes, chords or rhythms.
    ByDegree(Kind),
    /// In duration mode a degree of the key, 1 to 7, `octave` octaves from
    /// the closest.
    Degree {
        degree: u8,
        octave: i8,
    },
    /// The key's chord on a degree in another quality than its own, its root
    /// `sign` half steps off.
    Shape {
        degree: u8,
        quality: Option<&'static str>,
        sign: i8,
    },
    /// Esc: out of note input.
    Escape,
    /// A duration key (1–7): chosen; in input by duration, entered.
    Duration(Value),
    /// `.`: the duration dotted, or not.
    Dot,
    /// `-` `=` `+` (and the double ones): armed for the next note, or
    /// disarmed when chosen again. −2 to +2; 0 is a natural.
    Accidental(i8),
    /// The rest tool, on or off.
    RestTool,
    /// A–G.
    Letter(char),
    /// Ctrl+Shift+A–G: the note put in before what is at the cursor, what
    /// follows moved later (MuseScore's insert).
    Insert(char),
    /// `0`: a rest at the duration. In input by duration, the duration keys
    /// enter rests until a pitch is chosen (or `0` again).
    Rest,
    /// A space at the duration on chord symbols (`s4`): silent and not
    /// drawn, left to a melody written over the bar.
    Space,
    /// `T`: a note of the same pitch, tied from the one before.
    Tie,
    /// ↑ / ↓: a semitone (in input by duration, the pitch cursor a step).
    Semitone(bool),
    /// Ctrl+↑ / Ctrl+↓: an octave.
    Octave(bool),
    /// Alt+Shift+↑ / ↓: a step of the key (a chord symbol's root too).
    Diatonic(bool),
    /// R: the selected note, chord or rest entered again at the cursor, as
    /// long as it is.
    Repeat,
    /// Del: the selected note becomes a rest.
    Delete,
    /// → / ←: the next or previous note or rest. In note input → on the last
    /// goes past the end, where the next note gets a bar of its own.
    Next,
    Prev,
    /// Ctrl+→ / Ctrl+←: the next or previous bar; past the end, as →.
    NextBar,
    PrevBar,
    /// Ctrl+Home / Ctrl+End: the first bar, or the last.
    First,
    Last,
    /// A click: the cursor to the note or rest at `pos`.
    MoveTo(Pos),
    /// Chord symbols or notes: what a letter enters.
    Target(Target),
    /// Shift+A–G: a note added above the selected note's chord.
    AddToChord(char),
    /// A key of a MIDI keyboard: its pitch, spelled by the key signature,
    /// entered at the cursor; `add` (another key still held), added to the
    /// chord just entered (MuseScore's step input).
    Midi {
        note: u8,
        add: bool,
    },
    /// Ctrl+Shift+I: MuseScore's re-pitch method, on or off: letters change
    /// the pitches of the notes from the cursor, their rhythm kept; `0`
    /// makes one a rest.
    Repitch,
    /// J: the selected note spelled the next way that sounds the same
    /// (`C#` → `Db`), MuseScore's respell.
    Respell,
    /// Alt+1–9, 0 (a tenth): a note that interval above the selected note's
    /// chord (its top note) added to it, in the key: MuseScore's "add
    /// interval". Below (negative, Alt+Shift): that interval under its
    /// lowest note.
    Interval(i8),
    /// A click on the staff in note input: a note at staff step `step`
    /// (`Pitch::step`) entered at the cursor, the bar's accidental for it
    /// (or the one armed) applied (MuseScore's mouse entry).
    EnterStep(i32),
    /// Ctrl+Alt+1–4: the voice notes go into (0 to 3).
    Voice(u8),
    /// Alt+↑ / Alt+↓: the selected chord symbol's quality stepped
    /// (`G` → `Gm` → `G7` …), its root and bass kept.
    Quality(bool),
    /// Ctrl+2–9: this many notes in the time of the chosen duration, made
    /// at the cursor and entered next; in Normal mode, in the selected
    /// note's time (MuseScore's tuplets).
    Tuplet(u8),
    /// W / Q: in note input the next note's duration doubled or halved; in
    /// Normal mode the selected note or chord's length.
    Double,
    Halve,
    /// Shift+W / Shift+Q: one step longer or shorter, dotted values
    /// between (a quarter, a dotted quarter, a half).
    Longer,
    Shorter,
}

/// A chord symbol's root as written: `F#`, `Bb`.
pub(super) fn root(p: Pitch) -> String {
    let acc = match p.alter {
        2 => "##",
        1 => "#",
        -1 => "b",
        -2 => "bb",
        _ => "",
    };
    format!("{}{acc}", p.letter)
}

/// `token` with its root made `p`'s, its marks and quality kept.
fn with_root(token: &str, p: Pitch) -> Option<String> {
    let at = token.char_indices().find(|(_, c)| c.is_ascii_alphabetic())?.0;
    let (marks, rest) = token.split_at(at);
    let mut chars = rest.chars();
    let first = chars.next()?;
    if !('A'..='G').contains(&first.to_ascii_uppercase()) {
        return None;
    }
    let after: String = chars.collect();
    let quality = after.strip_prefix(['#', 'b']).unwrap_or(&after);
    Some(format!("{marks}{}{quality}", root(p)))
}

/// What an operation did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The bars it changed, to be written back.
    pub changed: Vec<usize>,
    /// What it could not do, said as the status line says it.
    pub refused: Option<String>,
    /// What it did that the person should be told (an entry on a replayed
    /// bar written to the bar it replays).
    pub note: Option<String>,
    /// It ran off the end of the chart: with another bar there it goes in.
    pub short: bool,
}

impl Outcome {
    pub(super) fn refuse(why: impl Into<String>) -> Self {
        Self {
            refused: Some(why.into()),
            ..Self::default()
        }
    }

    pub(super) fn bars(changed: Vec<usize>) -> Self {
        Self {
            changed,
            ..Self::default()
        }
    }
}

impl Op {
    /// Whether it edits the music (rather than moving the cursor or
    /// choosing a tool), in `mode`.
    #[must_use]
    pub const fn edits(self, mode: Mode) -> bool {
        match self {
            Self::Letter(_)
            | Self::Degree { .. }
            | Self::Shape { .. }
            | Self::Insert(_)
            | Self::Tie
            | Self::Delete
            | Self::AddToChord(_)
            | Self::Interval(_)
            | Self::Respell
            | Self::Repeat
            | Self::EnterStep(_)
            | Self::Tuplet(_)
            | Self::Quality(_) => true,
            // In note input these choose the next note's duration, and by
            // duration `0` arms rests.
            Self::Double | Self::Halve | Self::Longer | Self::Shorter => !mode.is_input(),
            Self::Rest => !matches!(mode, Mode::Duration),
            // A duration key enters a note only in input by duration; ↑ ↓
            // there move the pitch cursor, elsewhere the selected note.
            Self::Duration(_) => matches!(mode, Mode::Duration),
            // One added goes on the note selected, wherever the cursor is.
            Self::Midi { add, .. } => matches!(mode, Mode::NoteName) && !add,
            Self::Semitone(_) | Self::Octave(_) | Self::Diatonic(_) => !matches!(mode, Mode::Duration),
            _ => false,
        }
    }
}

/// What a click on the staff in note input does (MuseScore's): a click
/// adds the note, Shift+click writes over what is there, Ctrl+Shift+click
/// puts it in before what is there, a right click takes away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Put {
    Add,
    Replace,
    Insert,
    Remove,
}

/// `event` made the notes `notes` (at least one), lowest first.
fn stack(event: &mut Event, mut notes: Vec<Pitch>) {
    notes.sort_by_key(|p| p.midi());
    event.set_notes(&notes);
}

/// The notes the one at `(bar, i)` is tied with, over barlines and itself
/// too: each one's bar and place in it.
fn tied_with(score: &Score, bar: usize, i: usize) -> Vec<(usize, usize)> {
    let line: Vec<(usize, usize)> = score
        .bars
        .iter()
        .enumerate()
        .flat_map(|(b, bar)| (0..bar.events.len()).map(move |e| (b, e)))
        .collect();
    let Some(at) = line.iter().position(|place| *place == (bar, i)) else {
        return Vec::new();
    };
    let event = |n: usize| &score.bars[line[n].0].events[line[n].1];
    // Whether the `n`th is tied into the one after it.
    let tied = |n: usize| {
        let next = event(n + 1).notes();
        event(n).tie && event(n).notes().iter().any(|p| next.iter().any(|q| q.midi() == p.midi()))
    };
    let first = (0..at).rev().take_while(|n| tied(*n)).last().unwrap_or(at);
    let last = (at + 1..line.len()).take_while(|n| tied(n - 1)).last().unwrap_or(at);
    line[first..=last].to_vec()
}

impl InputState {
    /// A click on the staff: the note on staff step `step` ([`Pitch::step`])
    /// put exactly at `at`, or taken away. The key signature and the bar's
    /// earlier accidentals apply to it, unless an accidental is armed.
    ///
    /// Added on a note of the chosen duration it joins that note's chord; a
    /// pitch the chord has already is taken out of it; anywhere else it is
    /// entered over what is there. The staff holds notes, so notes are what
    /// the keys enter after it.
    pub fn put(&mut self, score: &mut Score, at: Pos, step: i32, how: Put) -> Outcome {
        if self.repitch && how != Put::Remove {
            return Outcome::refuse("Re-pitch takes its pitches from the keyboard, not the mouse (⌘⇧I to enter notes again)");
        }
        if at.bar >= score.bars.len() {
            return Outcome::refuse("There is no bar there");
        }
        score.set_voice(self.voice);
        self.target = Target::Notes;
        self.cursor = at;
        let mut note = None;
        if let Some(src) = score.replays.get(at.bar).copied().flatten() {
            note = Some(format!(
                "Bar {} plays bar {} again: written at bar {}",
                at.bar + 1,
                src + 1,
                src + 1
            ));
            self.cursor.bar = src;
        }
        let mut out = self.put_at_cursor(score, step, how);
        if out.note.is_none() {
            out.note = note;
        }
        out
    }

    fn put_at_cursor(&mut self, score: &mut Score, step: i32, how: Put) -> Outcome {
        let at = self.cursor;
        let natural = Pitch::from_step(step);
        let alter = self
            .accidental
            .unwrap_or_else(|| self.carried(score, self.cursor, natural.letter, natural.octave));
        let pitch = self.armed(Pitch::new(natural.letter, alter, natural.octave));
        // The note there: its place in the bar, where it starts, its pitches.
        let bar = &score.bars[at.bar];
        let there = bar.index_at(at.tick).map(|i| {
            let event = &bar.events[i];
            let pitches: Vec<Pitch> = event.pitch().into_iter().chain(event.above.iter().flatten().copied()).collect();
            (i, bar.starts()[i], event.duration, pitches)
        });
        match (how, there) {
            (Put::Remove, there) => {
                let Some((i, start, duration, mut pitches)) = there.filter(|(_, _, _, pitches)| !pitches.is_empty()) else {
                    return Outcome::default();
                };
                if let Some(why) = score.read_only.get(at.bar).cloned().flatten().or_else(|| bar.locked.clone()) {
                    return Outcome::refuse(format!("Bar {} cannot be edited here: {why}", at.bar + 1));
                }
                let was = score.clone();
                let event = &mut score.bars[at.bar].events[i];
                match pitches.iter().position(|p| p.step() == step) {
                    // One note of a chord: the others stay.
                    Some(n) if pitches.len() > 1 => {
                        pitches.remove(n);
                        stack(event, pitches);
                    }
                    _ => *event = Event::rest(duration),
                }
                self.cursor = Pos { bar: at.bar, tick: start };
                self.selected = Some(self.cursor);
                Outcome::bars(notes::mended(&was, score, [at.bar]))
            }
            (Put::Add, Some((_, start, duration, pitches)))
                if !self.rest && start == at.tick && duration == self.duration && !pitches.is_empty() =>
            {
                if pitches.contains(&pitch) {
                    self.selected = Some(at);
                    self.accidental = None;
                    // Clicked again: out of the chord. A note alone stays, so
                    // a double click enters one note.
                    return if pitches.len() > 1 {
                        self.put_at_cursor(score, step, Put::Remove)
                    } else {
                        Outcome::default()
                    };
                }
                self.pitch = pitch;
                self.add_at_cursor(score)
                    .unwrap_or_else(|| self.enter(score, EventKind::Note(pitch)))
            }
            (Put::Insert, _) => self.insert(score, pitch),
            _ if self.rest => self.enter(score, EventKind::Rest),
            _ => self.enter(score, EventKind::Note(pitch)),
        }
    }

    /// `op` applied: the state moved and `score`'s bars changed as it says.
    ///
    /// An edit on a bar whose section plays an earlier section's again
    /// (`VS` with nothing under it) is the edit of the bar it plays: the
    /// cursor goes there, and the outcome says so. MuseScore has no such
    /// bar; a chord chart has many.
    pub fn apply(&mut self, score: &mut Score, op: Op) -> Outcome {
        let mut note = None;
        // Duration mode's own: a length writes a rhythm, or shapes the note in hand.
        let shapes = matches!(op, Op::Duration(_) | Op::Dot | Op::Double | Op::Halve | Op::Longer | Op::Shorter);
        if op.edits(self.mode) || (self.by_degree.is_some() && shapes) {
            let replayed = |bar: usize| score.replays.get(bar).copied().flatten();
            if let Some(src) = replayed(self.cursor.bar) {
                note = Some(format!(
                    "Bar {} plays bar {} again: entered at bar {}",
                    self.cursor.bar + 1,
                    src + 1,
                    src + 1
                ));
                self.cursor.bar = src;
            }
            if let Some(sel) = self.selected
                && let Some(src) = replayed(sel.bar)
            {
                self.selected = Some(Pos { bar: src, ..sel });
            }
        }
        let mut out = self.apply_op(score, op);
        // What is entered next is in the tuplet the cursor is in, if any.
        if self.mode.is_input() && self.target == Target::Notes {
            let tuplet = score.bars.get(self.cursor.bar).and_then(|bar| bar.tuplet_at(self.cursor.tick));
            self.duration.tuplet = tuplet.map(|(_, _, ratio)| ratio);
        }
        if out.note.is_none() {
            out.note = note;
        }
        out
    }

    fn apply_op(&mut self, score: &mut Score, op: Op) -> Outcome {
        if score.bars.is_empty() {
            // A blank chart: its first bars are typed in syntax mode.
            return match op {
                Op::ByDegree(kind) => self.enter_by_degree(score, kind),
                Op::Mode(mode) => {
                    self.mode = mode;
                    self.by_degree = None;
                    self.cursor = Pos::default();
                    Outcome::default()
                }
                Op::Escape => {
                    self.mode = Mode::Normal;
                    self.by_degree = None;
                    Outcome::default()
                }
                _ => Outcome::refuse("The chart has no bars yet: K, then type some (`C / / / | G / / /`) and Enter"),
            };
        }
        self.cursor.bar = self.cursor.bar.min(score.bars.len() - 1);
        score.set_voice(self.voice);
        if let Some(kind) = self.by_degree
            && let Some(out) = self.degree_op(score, kind, op)
        {
            return out;
        }
        match op {
            Op::ByDegree(kind) => self.enter_by_degree(score, kind),
            Op::Degree { .. } | Op::Shape { .. } => Outcome::refuse("A degree is entered in duration mode"),
            Op::Mode(mode) => {
                self.by_degree = None;
                if mode == Mode::Duration || score.pitch_before(self.cursor).is_none() {
                    self.pitch = score.pitch_before(self.cursor).unwrap_or(score.middle);
                }
                // Notes, as MuseScore's: the bar's chords stay over them. Y
                // for chord symbols in durations.
                if self.mode == Mode::Normal && matches!(mode, Mode::NoteName | Mode::Duration) {
                    self.target = Target::Notes;
                }
                self.mode = mode;
                Outcome::default()
            }
            Op::Escape => {
                self.mode = Mode::Normal;
                self.by_degree = None;
                self.accidental = None;
                self.rest = false;
                Outcome::default()
            }
            Op::Duration(value) => {
                // By duration, the dot is part of what the key enters.
                let dots = if self.mode == Mode::Duration { self.duration.dots } else { 0 };
                self.duration = Duration {
                    value,
                    dots,
                    ..self.duration
                };
                match self.mode {
                    Mode::Duration if self.target == Target::Chords => {
                        let slot = if self.rest {
                            Slot::Rest
                        } else {
                            Slot::Chord(score.chord_root(self.armed(self.pitch)))
                        };
                        self.enter_chord(score, &slot)
                    }
                    Mode::Duration => {
                        if !self.rest
                            && let Some(out) = self.add_at_cursor(score)
                        {
                            return out;
                        }
                        let kind = if self.rest {
                            EventKind::Rest
                        } else {
                            EventKind::Note(self.armed(self.pitch))
                        };
                        self.enter(score, kind)
                    }
                    Mode::Normal if self.target == Target::Chords => self.rechord_length(score),
                    Mode::Normal => self.touch(score, Change::Length(value)),
                    _ => Outcome::default(),
                }
            }
            Op::Dot => {
                self.duration.dots = u8::from(self.duration.dots == 0);
                if self.mode == Mode::Normal {
                    return self.touch(score, Change::Dot);
                }
                Outcome::default()
            }
            Op::Accidental(alter) => {
                if self.mode == Mode::Normal {
                    return self.touch(score, Change::Accidental(alter));
                }
                self.accidental = if self.accidental == Some(alter) { None } else { Some(alter) };
                Outcome::default()
            }
            Op::RestTool => {
                self.rest = !self.rest;
                Outcome::default()
            }
            Op::Letter(letter) => {
                let letter = letter.to_ascii_uppercase();
                if !('A'..='G').contains(&letter) {
                    return Outcome::refuse(format!("{letter} is not a note name"));
                }
                if self.target == Target::Chords {
                    // A chord symbol's root: the letter as typed (chord
                    // symbols do not take the key signature), with an armed
                    // accidental.
                    let alter = self.accidental.unwrap_or(0);
                    let pitch = Pitch::new(letter, alter, self.pitch.octave);
                    return match self.mode {
                        Mode::NoteName => {
                            let slot = if self.rest {
                                Slot::Rest
                            } else {
                                Slot::Chord(score.chord_root(pitch))
                            };
                            self.enter_chord(score, &slot)
                        }
                        Mode::Duration => {
                            self.choose_pitch(pitch);
                            Outcome::default()
                        }
                        Mode::Normal => self.rechord(score, |t| with_root(t, pitch)),
                        Mode::Syntax => Outcome::default(),
                    };
                }
                let pitch = self.pitch_of(score, letter);
                let alter = pitch.alter;
                match self.mode {
                    Mode::NoteName if self.repitch && !self.rest => self.repitch_next(score, pitch),
                    Mode::NoteName => {
                        let kind = if self.rest { EventKind::Rest } else { EventKind::Note(pitch) };
                        self.enter(score, kind)
                    }
                    Mode::Duration => {
                        self.choose_pitch(pitch);
                        Outcome::default()
                    }
                    Mode::Normal => self.repitch(score, false, |p| Pitch::nearest(letter, alter, p)),
                    Mode::Syntax => Outcome::default(),
                }
            }
            Op::Insert(letter) => self.insert_letter(score, letter.to_ascii_uppercase()),
            Op::Rest => {
                if self.mode == Mode::Normal {
                    return self.delete(score);
                }
                if self.mode == Mode::Duration {
                    self.rest = !self.rest;
                    return Outcome::default();
                }
                if self.target == Target::Chords {
                    return self.enter_chord(score, &Slot::Rest);
                }
                if self.repitch {
                    return self.rest_in_place(score);
                }
                self.enter(score, EventKind::Rest)
            }
            Op::Space => match (self.mode, self.target) {
                (Mode::Normal, _) => Outcome::refuse("A space is entered in note input: N, then the space at the cursor"),
                (_, Target::Chords) => self.enter_chord(score, &Slot::Space),
                (_, Target::Notes) => Outcome::refuse("A space is the chord symbols' (a melody's silence is a rest): Y for chord symbols"),
            },
            Op::Tie if self.target == Target::Chords => self.tie_chord(score),
            Op::Tie => self.tie(score),
            Op::Semitone(up) => {
                if self.mode == Mode::Duration {
                    let to = Pitch::from_step(self.pitch.step() + if up { 1 } else { -1 });
                    let alter = match self.target {
                        Target::Notes => self.carried(score, self.cursor, to.letter, to.octave),
                        Target::Chords => 0,
                    };
                    self.choose_pitch(Pitch::new(to.letter, alter, to.octave));
                    return Outcome::default();
                }
                if self.target == Target::Chords {
                    return self.rechord(score, |t| transpose(t, up));
                }
                self.touch(score, Change::Semitone(up))
            }
            Op::Octave(up) => {
                if self.mode == Mode::Duration {
                    self.choose_pitch(self.pitch.octave_shift(up));
                    return Outcome::default();
                }
                self.touch(score, Change::Octave(up))
            }
            Op::Diatonic(up) => {
                if self.mode == Mode::Duration {
                    return self.apply_op(score, Op::Semitone(up));
                }
                let by = if up { 1 } else { -1 };
                let key = score.key_at(self.selected_chord(score).map_or(self.cursor.bar, |(bar, _)| bar));
                let stepped = move |p: Pitch| {
                    let to = Pitch::from_step(p.step() + by);
                    Pitch::new(to.letter, key[to.step().rem_euclid(7) as usize], to.octave)
                };
                if self.target == Target::Chords {
                    return self.rechord(score, |t| {
                        let letter = t.chars().find(char::is_ascii_alphabetic)?;
                        ('A'..='G')
                            .contains(&letter)
                            .then(|| stepped(Pitch::new(letter, 0, 4)))
                            .and_then(|p| with_root(t, p))
                    });
                }
                self.touch(score, Change::Steps(by))
            }
            Op::Repeat => self.repeat(score),
            Op::Delete if self.target == Target::Chords => self.rechord_slot(score, Slot::Rest),
            Op::Delete => self.delete(score),
            Op::Next => {
                self.step_event(score, true);
                Outcome::default()
            }
            Op::Prev => {
                self.step_event(score, false);
                Outcome::default()
            }
            Op::NextBar if self.enters_notes() && self.cursor.bar + 1 >= score.bars.len() => {
                self.go_past_the_end(score);
                Outcome::default()
            }
            Op::NextBar | Op::PrevBar | Op::First | Op::Last => {
                let bar = match op {
                    Op::NextBar => (self.cursor.bar + 1).min(score.bars.len() - 1),
                    Op::PrevBar => self.cursor.bar.saturating_sub(1),
                    Op::First => 0,
                    _ => score.bars.len() - 1,
                };
                self.move_to(score, Pos { bar, tick: 0 });
                Outcome::default()
            }
            Op::MoveTo(pos) => {
                self.move_to(score, pos);
                Outcome::default()
            }
            Op::Target(target) => {
                self.target = target;
                match target {
                    Target::Chords => self.move_to(score, self.cursor),
                    Target::Notes => self.look(score),
                }
                Outcome::default()
            }
            Op::AddToChord(letter) => self.add_to_chord(score, letter),
            Op::Midi { note, add } => self.enter_midi(score, note, add),
            Op::Interval(n) => self.add_interval(score, n),
            Op::Repitch => {
                self.repitch = !self.repitch;
                Outcome::default()
            }
            Op::Respell => {
                if self.target == Target::Chords {
                    return self.respell_symbol(score);
                }
                self.touch(score, Change::Respell)
            }
            Op::Voice(voice) => {
                if voice > 3 {
                    return Outcome::refuse("There are four voices");
                }
                self.voice = voice;
                score.set_voice(voice);
                // Voices are notes' (chord symbols have one line).
                self.target = Target::Notes;
                self.look(score);
                Outcome::default()
            }
            Op::Tuplet(notes) => self.tuplet(score, notes),
            Op::Quality(up) => {
                if self.target != Target::Chords {
                    return Outcome::refuse("Alt+↑ ↓ change a chord symbol's quality: select one, or Y for chord symbols");
                }
                self.rechord(score, |t| super::chords::step_quality(t, up))
            }
            Op::EnterStep(_) if self.repitch => {
                Outcome::refuse("Re-pitch takes its pitches from the keyboard, not the mouse (⌘⇧I to enter notes again)")
            }
            Op::EnterStep(step) => {
                let natural = Pitch::from_step(step);
                let alter = self
                    .accidental
                    .unwrap_or_else(|| self.carried(score, self.cursor, natural.letter, natural.octave));
                let pitch = Pitch::new(natural.letter, alter, natural.octave);
                if self.rest {
                    return self.enter(score, EventKind::Rest);
                }
                self.enter(score, EventKind::Note(pitch))
            }
            Op::Double | Op::Halve | Op::Longer | Op::Shorter => self.step_length(score, op),
        }
    }

    /// W / Q, and with Shift by a dot: in note input the duration of the
    /// next note, as MuseScore's; in Normal mode the selected one's length.
    fn step_length(&mut self, score: &mut Score, op: Op) -> Outcome {
        let up = matches!(op, Op::Double | Op::Longer);
        let by_dot = matches!(op, Op::Longer | Op::Shorter);
        if self.mode.is_input() {
            let next = if by_dot {
                self.duration.by_dot(up)
            } else {
                self.duration.doubled(up)
            };
            let Some(next) = next else {
                return Outcome::refuse("It is as long, or as short, as it can be");
            };
            self.duration = next;
            return Outcome::default();
        }
        match self.target {
            Target::Notes if by_dot => self.touch(score, Change::ByDot(up)),
            Target::Notes => self.touch(score, Change::Double(up)),
            Target::Chords if by_dot => self.rescale(score, |d| d.within(None).by_dot(up)),
            Target::Chords => self.rescale(score, |d| d.doubled(up)),
        }
    }

    /// `R`: what is selected entered again at the cursor, as long as it is.
    /// With the cursor on it still (it was clicked, not just entered), after it.
    fn repeat(&mut self, score: &mut Score) -> Outcome {
        let Some(from) = self.selected else {
            return Outcome::refuse("Select a note or chord to repeat");
        };
        let note = self.selected_event(score).map(|(b, i)| score.bars[b].events[i]);
        let chord = self.selected_chord(score).map(|(b, i)| score.chords[b].events[i].clone());
        if self.cursor == from {
            self.step_event(score, true);
            if self.cursor == from {
                return Outcome::refuse("There is no room after it to repeat it");
            }
        }
        let (chosen, armed) = (self.duration, self.accidental.take());
        let mut out = match (self.target, note, chord) {
            (Target::Chords, _, Some(chord)) => {
                self.duration = chord.duration;
                self.enter_chord(score, &chord.slot)
            }
            (Target::Notes, Some(note), _) => self.enter_event(
                score,
                Event {
                    tie: false,
                    marks: 0,
                    grace: [None; 2],
                    slur_start: false,
                    slur_stop: false,
                    beam: (false, false),
                    ..note
                },
            ),
            _ => Outcome::refuse("Nothing there to repeat"),
        };
        self.duration = chosen;
        self.accidental = armed;
        if out.changed.is_empty() && out.refused.is_some() {
            self.cursor = from;
            self.selected = Some(from);
            out.note = None;
        }
        out
    }

    /// The selected chord symbol's length made `to` of it, what follows
    /// overwritten (or rest after it, made shorter).
    fn rescale(&mut self, score: &mut Score, to: impl Fn(Duration) -> Option<Duration>) -> Outcome {
        let Some(current) = self.selected_chord(score).map(|(b, i)| score.chords[b].events[i].duration) else {
            return Outcome::refuse("Nothing selected to change");
        };
        let Some(new) = to(current) else {
            return Outcome::refuse("It is as long, or as short, as it can be");
        };
        let saved = std::mem::replace(&mut self.duration, new);
        let out = self.rechord_length(score);
        self.duration = saved;
        out
    }

    /// The accidental a note of `letter` in `octave` has at `at`: that of
    /// the last such note earlier in the bar, in any voice (an accidental
    /// holds to the barline), else the key signature's. One tied from the
    /// note before shows no accidental, so it gives none.
    #[must_use]
    pub fn carried(&self, score: &Score, at: Pos, letter: char, octave: i8) -> i8 {
        // At the end of the chart, the note is the next bar's.
        if score.bars.get(at.bar).is_none_or(|bar| at.tick >= bar.length) {
            return score.key_alter(at.bar, letter);
        }
        let mut last: Option<(u32, i8)> = None;
        for voice in 0..4 {
            let bars = score.voice_bars(voice);
            let Some(bar) = bars.get(at.bar) else { continue };
            let mut before = at.bar.checked_sub(1).and_then(|bar| bars[bar].events.last());
            for (start, event) in bar.starts().into_iter().zip(&bar.events) {
                if start >= at.tick {
                    break;
                }
                let from = before
                    .replace(event)
                    .filter(|event| event.tie)
                    .map(Event::notes)
                    .unwrap_or_default();
                let written = event
                    .notes()
                    .into_iter()
                    .rfind(|p| p.letter == letter && p.octave == octave && from.iter().all(|q| q.midi() != p.midi()));
                if let Some(pitch) = written
                    && last.is_none_or(|(tick, _)| tick <= start)
                {
                    last = Some((start, pitch.alter));
                }
            }
        }
        last.map_or_else(|| score.key_alter(at.bar, letter), |(_, alter)| alter)
    }

    /// The bar `bar`'s events in the target's line: `(start, length)`. One
    /// with no melody yet is, in note input, its beats and not one long rest: a
    /// note goes on any of them.
    fn line(&self, score: &Score, bar: usize) -> Vec<(u32, u32)> {
        match self.target {
            Target::Notes if self.mode.is_input() && !score.bars[bar].written && score.bars[bar].beat > 0 => {
                let Bar { length, beat, .. } = score.bars[bar];
                (0..length.div_ceil(beat))
                    .map(|n| (n * beat, beat.min(length - n * beat)))
                    .collect()
            }
            Target::Notes => {
                let b = &score.bars[bar];
                b.starts()
                    .into_iter()
                    .zip(&b.events)
                    .map(|(s, e)| (s, e.duration.ticks()))
                    .collect()
            }
            Target::Chords => {
                let b = &score.chords[bar];
                b.starts()
                    .into_iter()
                    .zip(&b.events)
                    .map(|(s, e)| (s, e.duration.ticks()))
                    .collect()
            }
        }
    }

    /// A chord symbol (or a rest) entered at the cursor at the duration,
    /// overwriting, and the cursor moved past it. It stops at the barline:
    /// a chord sounds until the next one, so the next bar is its own.
    pub(super) fn enter_chord(&mut self, score: &mut Score, slot: &Slot) -> Outcome {
        self.past_the_end(score);
        let at = self.cursor;
        if let Some(why) = score.read_only.get(at.bar).cloned().flatten() {
            return Outcome::refuse(format!("Bar {} is read-only: {why}", at.bar + 1));
        }
        let Some(bar) = score.chords.get_mut(at.bar) else {
            return Outcome::refuse("The cursor is past the last bar");
        };
        if let Some(why) = &bar.locked {
            return Outcome::refuse(format!("Bar {}'s chords cannot be edited here: {why}", at.bar + 1));
        }
        if at.tick >= bar.length {
            return Outcome {
                short: true,
                ..Outcome::refuse("The cursor is at the end of the chart")
            };
        }
        let len = self.duration.ticks().min(bar.length - at.tick);
        bar.overwrite(at.tick, len, slot);
        let mut end = Pos {
            bar: at.bar,
            tick: at.tick + len,
        };
        if end.tick >= bar.length && end.bar + 1 < score.chords.len() {
            end = Pos { bar: end.bar + 1, tick: 0 };
        }
        self.selected = Some(at);
        self.cursor = end;
        self.accidental = None;
        Outcome::bars(vec![at.bar])
    }

    /// `/` on the selected chord symbol: written in beat slashes (`Dm //`)
    /// or in its note value (`Dm_2`), whichever it isn't, its length kept:
    /// the charts write a hit bar's chords both ways. On a rest, a space
    /// (`s4`) or back. On notes, a slash entered at the cursor instead.
    pub fn toggle_spelling(&mut self, score: &mut Score) -> Outcome {
        // On notes: a slash at the chosen length (`/4.`), as 0 is a rest.
        if self.target == Target::Notes {
            return self.enter(score, EventKind::Slash);
        }
        // On a rest: a space instead (`s4`, silent and not drawn, left to
        // the melody over the bar), or back; the whole silence it's in.
        if let Some((bar, i)) = self.selected_chord(score)
            && let silence @ (Slot::Rest | Slot::Space) = score.chords[bar].events[i].slot.clone()
        {
            let other = if silence == Slot::Rest { Slot::Space } else { Slot::Rest };
            let events = &mut score.chords[bar].events;
            let first = (0..i).rev().take_while(|&j| events[j].slot == silence).last().unwrap_or(i);
            let last = (i..events.len()).take_while(|&j| events[j].slot == silence).last().unwrap_or(i);
            for event in &mut events[first..=last] {
                event.slot = other.clone();
            }
            return Outcome::bars(vec![bar]);
        }
        use super::chords::{Spelling, Written};
        let Some((bar, i)) = self.selected_chord(score) else {
            return Outcome::refuse("Nothing selected to change");
        };
        let chords = &mut score.chords[bar];
        let at = chords.starts()[i];
        let ticks = chords.events[i].duration.ticks()
            + chords.events[i + 1..]
                .iter()
                .take_while(|e| matches!(e.slot, Slot::Hold))
                .map(|e| e.duration.ticks())
                .sum::<u32>();
        let slot = chords.events[i].slot.clone();
        let had = chords
            .written
            .iter()
            .find(|w| w.slot == slot && w.at == at && w.ticks == ticks)
            .cloned();
        let beat = chords.beat;
        let slashes = (beat > 0 && ticks.is_multiple_of(beat) && ticks / beat <= 16).then(|| Spelling::Slashes {
            count: u8::try_from(ticks / beat).unwrap_or(1),
            dotted: false,
        });
        // What it's written as now: its own way, else as the bar writes a
        // new chord (in values when the bar has hits).
        let hits = beat > 0 && chords.folded().iter().any(|(_, t)| t % beat != 0);
        let now_value = match had.as_ref().map(|w| w.spelling) {
            Some(Spelling::Value) => true,
            Some(_) => false,
            None => hits,
        };
        let next = if now_value {
            match slashes {
                // The bar's one chord, the whole bar: bare, as charts write it.
                Some(_) if at == 0 && ticks == chords.length => Spelling::Bare,
                Some(slashes) => slashes,
                None => return Outcome::refuse("It isn't whole beats long: it can't be written in slashes"),
            }
        } else {
            Spelling::Value
        };
        let (before, after, tied) = had.map_or((String::new(), String::new(), false), |w| (w.before, w.after, w.tied));
        chords.written.retain(|w| w.at != at);
        chords.written.push(Written {
            slot,
            at,
            ticks,
            spelling: next,
            before,
            after,
            tied,
        });
        Outcome::bars(vec![bar])
    }

    /// T on chord symbols: the chord before the cursor held on, the same
    /// chord entered again at the chosen length and the one before tied
    /// into it (`Dm_2 ~ Dm_8`), over the barline too.
    pub(super) fn tie_chord(&mut self, score: &mut Score) -> Outcome {
        let at = self.cursor;
        // The chord sounding before the cursor: in its bar, else the last
        // of the bar before.
        let before = |bar: &ChordBar, upto: u32| {
            bar.starts()
                .iter()
                .zip(&bar.events)
                .rev()
                .filter(|(start, _)| **start < upto)
                .find_map(|(start, e)| match &e.slot {
                    Slot::Chord(t) => Some((*start, t.clone())),
                    _ => None,
                })
        };
        let found = match score.chords.get(at.bar).and_then(|bar| before(bar, at.tick)) {
            Some((start, token)) => Some((at.bar, start, token)),
            None if at.bar > 0 => score
                .chords
                .get(at.bar - 1)
                .and_then(|bar| before(bar, bar.length))
                .map(|(start, token)| (at.bar - 1, start, token)),
            None => None,
        };
        let Some((tied_bar, start, token)) = found else {
            return Outcome::refuse("No chord before the cursor to tie from");
        };
        // The same chord, its marks (an accent, a push) left on the first.
        let bare = token.trim_start_matches(['>', '.', '\'']).to_owned();
        let mut outcome = self.enter_chord(score, &Slot::Chord(bare));
        if outcome.refused.is_some() {
            return outcome;
        }
        if let Some(bar) = score.chords.get_mut(tied_bar)
            && !bar.tied_at.contains(&start)
        {
            bar.tied_at.push(start);
        }
        if !outcome.changed.contains(&tied_bar) {
            outcome.changed.push(tied_bar);
        }
        outcome
    }

    /// The selected chord symbol's text changed by `to` (`None`: it cannot
    /// be, such as a degree's root moved a semitone).
    fn rechord(&mut self, score: &mut Score, to: impl Fn(&str) -> Option<String>) -> Outcome {
        let Some((bar, i)) = self.selected_chord(score) else {
            return Outcome::refuse("Nothing selected to change");
        };
        let Slot::Chord(t) = &score.chords[bar].events[i].slot else {
            return Outcome::refuse("No chord there");
        };
        let Some(new) = to(t) else {
            return Outcome::refuse("That chord's root is not a letter");
        };
        self.rechord_slot(score, Slot::Chord(new))
    }

    /// The selected chord made `slot`, all it is tied on through with it.
    pub(super) fn rechord_slot(&mut self, score: &mut Score, slot: Slot) -> Outcome {
        let pieces = self.chord_pieces(score);
        if pieces.is_empty() {
            return Outcome::refuse("Nothing selected to delete");
        }
        let gone = !matches!(slot, Slot::Chord(_));
        for (bar, start, _) in &pieces {
            let line = &mut score.chords[*bar];
            if let Some(i) = line.index_at(*start) {
                line.events[i].slot = slot.clone();
            }
            if gone && pieces.len() > 1 {
                line.untie(*start);
            }
            // As it was read, its tie is known by the symbol it had.
            if !gone && !line.tied_at.contains(start) && line.written.iter().any(|had| had.tied && had.at == *start) {
                line.tied_at.push(*start);
            }
        }
        let mut bars: Vec<usize> = pieces.iter().map(|(bar, ..)| *bar).collect();
        bars.dedup();
        Outcome::bars(bars)
    }

    /// The selected chord given the duration chosen (normal mode).
    fn rechord_length(&mut self, score: &mut Score) -> Outcome {
        let Some((bar, i)) = self.selected_chord(score) else {
            return Outcome::default();
        };
        let slot = score.chords[bar].events[i].slot.clone();
        let at = score.chords[bar].starts()[i];
        let saved = self.cursor;
        self.cursor = Pos { bar, tick: at };
        let out = self.enter_chord(score, &slot);
        self.cursor = saved;
        self.selected = Some(Pos { bar, tick: at });
        out
    }

    /// The selected chord slot: its bar and index.
    pub(super) fn selected_chord(&self, score: &Score) -> Option<(usize, usize)> {
        let pos = self.selected?;
        let i = score.chords.get(pos.bar)?.index_at(pos.tick)?;
        Some((pos.bar, i))
    }

    /// Shift+letter: a note added above the selected note (MuseScore adds
    /// it above what is there, so a chord is built from the bottom up).
    fn add_to_chord(&mut self, score: &mut Score, letter: char) -> Outcome {
        if self.target == Target::Chords {
            return Outcome::refuse("Shift+A–G adds a note to a chord of notes: switch to entering notes");
        }
        let letter = letter.to_ascii_uppercase();
        let Some((bar, i)) = self.selected_event(score) else {
            return Outcome::refuse("Enter a note to add to first");
        };
        let Some(top) = score.bars[bar].events[i].notes().pop() else {
            return Outcome::refuse("A rest takes no notes");
        };
        let mut new = Pitch::new(letter, 0, top.octave);
        if new.step() <= top.step() {
            new = new.octave_shift(true);
        }
        self.stack(score, new)
    }

    /// A MIDI keyboard's key `note`: its pitch entered as a note (never a
    /// chord symbol), or with `add` on the chord just entered. By duration it
    /// is the pitch the duration key enters, as a letter's is.
    fn enter_midi(&mut self, score: &mut Score, note: u8, add: bool) -> Outcome {
        if !matches!(self.mode, Mode::NoteName | Mode::Duration) {
            return Outcome::default();
        }
        let pitch = Pitch::spelled(note, &score.key_at(self.cursor.bar));
        if pitch.octave < 0 {
            return Outcome::refuse("That key is lower than a chart writes");
        }
        self.target = Target::Notes;
        // The key pressed says the pitch: an accidental armed isn't for it.
        self.accidental = None;
        if self.mode == Mode::Duration {
            self.choose_pitch(pitch);
            return Outcome::default();
        }
        if self.repitch && !self.rest {
            return if add {
                Outcome::refuse("Re-pitch takes one key at a time: let go of the last one first")
            } else {
                self.repitch_next(score, pitch)
            };
        }
        if add && let Some(pick) = self.pick(score) {
            return self.stack_on(score, pick, pitch);
        }
        let out = self.enter(score, if self.rest { EventKind::Rest } else { EventKind::Note(pitch) });
        if out.changed.is_empty() {
            // Not entered: the keys held with it don't go on the note before.
            self.selected = None;
        }
        out
    }

    /// The note on the staff line or space of `natural` added to the chord
    /// selected, all it is tied through; it is what ↑ ↓ act on then.
    fn stack(&mut self, score: &mut Score, natural: Pitch) -> Outcome {
        let Some(pick) = self.pick(score) else {
            return Outcome::refuse("Enter a note to add to first");
        };
        let alter = self
            .accidental
            .unwrap_or_else(|| self.carried(score, pick.pos(), natural.letter, natural.octave));
        self.stack_on(score, pick, Pitch::new(natural.letter, alter, natural.octave))
    }

    /// `new` added to the chord at `pick`, all it is tied through.
    fn stack_on(&mut self, score: &mut Score, pick: Pick, new: Pitch) -> Outcome {
        match notes::add_note(score, pick, new) {
            Ok(changed) => {
                self.accidental = None;
                self.pitch = new;
                Outcome::bars(changed)
            }
            Err(why) => Outcome::refuse(why),
        }
    }

    /// Re-pitch: the note at the cursor (or the next note, past rests) given
    /// `pitch`, all it is tied through with it, its length and ties kept (a
    /// chord is that one note then), and the cursor on to the note after it,
    /// as MuseScore's re-pitch method does.
    fn repitch_next(&mut self, score: &mut Score, pitch: Pitch) -> Outcome {
        // Past rests to a note.
        let mut guard = 0;
        loop {
            let at = self.cursor;
            let is_note = score
                .bars
                .get(at.bar)
                .and_then(|b| b.index_at(at.tick).map(|i| b.events[i].pitch().is_some()));
            match is_note {
                Some(true) => break,
                Some(false) => {
                    let before = self.cursor;
                    self.step_event(score, true);
                    guard += 1;
                    if self.cursor == before || guard > 4096 {
                        return Outcome::refuse("No note left to re-pitch");
                    }
                }
                None => return Outcome::refuse("No note left to re-pitch"),
            }
        }
        if let Some(why) = score.read_only.get(self.cursor.bar).cloned().flatten() {
            return Outcome::refuse(format!("Bar {} is read-only: {why}", self.cursor.bar + 1));
        }
        self.selected = Some(self.cursor);
        let out = self.repitch(score, true, |_| pitch);
        if out.refused.is_some() {
            return out;
        }
        self.accidental = None;
        // On past the note and any notes tied on from it.
        let bar = self.cursor.bar;
        let mut tied = score.bars[bar]
            .index_at(self.cursor.tick)
            .is_some_and(|i| score.bars[bar].events[i].tie);
        self.step_event(score, true);
        while tied {
            let at = self.cursor;
            tied = score
                .bars
                .get(at.bar)
                .and_then(|b| b.index_at(at.tick).map(|i| b.events[i].tie))
                .unwrap_or(false);
            let before = self.cursor;
            self.step_event(score, true);
            if self.cursor == before {
                break;
            }
        }
        out
    }

    /// `0` in re-pitch: a rest in place of what is at the cursor, as long as
    /// that is, and the cursor past it.
    fn rest_in_place(&mut self, score: &mut Score) -> Outcome {
        let there = score.bars.get(self.cursor.bar).and_then(|bar| {
            let i = bar.index_at(self.cursor.tick)?;
            Some((bar.starts()[i], bar.events[i].duration))
        });
        let Some((tick, duration)) = there else {
            return Outcome::refuse("No note left to re-pitch");
        };
        self.cursor.tick = tick;
        let chosen = std::mem::replace(&mut self.duration, duration);
        let out = self.enter(score, EventKind::Rest);
        self.duration = chosen;
        out
    }

    /// Input by duration, a duration that matches the note at the cursor:
    /// the pitch added to that note's chord, not written over it (MuseScore:
    /// "notes entered in Input by duration mode that match the duration at
    /// the cursor position will form a chord with the existing note"), and
    /// the cursor past it. `None` when there is no such note there.
    fn add_at_cursor(&mut self, score: &mut Score) -> Option<Outcome> {
        let at = self.cursor;
        let bar = score.bars.get(at.bar)?;
        if bar.locked.is_some() || score.read_only.get(at.bar).cloned().flatten().is_some() {
            return None;
        }
        let i = bar.index_at(at.tick)?;
        if bar.starts().get(i) != Some(&at.tick) {
            return None;
        }
        let event = &bar.events[i];
        event.pitch()?;
        if event.duration != self.duration {
            return None;
        }
        let new = self.armed(self.pitch);
        let pick = Pick {
            voice: score.voice,
            bar: at.bar,
            tick: at.tick,
            head: None,
        };
        Some(match notes::add_note(score, pick, new) {
            Ok(changed) => {
                self.selected = Some(at);
                self.cursor = notes::end_of(score, pick);
                self.pitch = new;
                self.accidental = None;
                Outcome::bars(changed)
            }
            Err(why) => Outcome::refuse(why),
        })
    }

    /// Alt+1–9: a note `n` steps of the scale above the selected chord's
    /// top note (2 a second, 3 a third, 8 an octave), as the key spells it,
    /// added to the chord; `-n`, as far under its lowest note.
    fn add_interval(&mut self, score: &mut Score, n: i8) -> Outcome {
        if self.target == Target::Chords {
            return Outcome::refuse("Alt+1–0 adds an interval to a chord of notes: switch to entering notes");
        }
        if !(1..=10).contains(&n.unsigned_abs()) {
            return Outcome::refuse("An interval from a unison (1) to a tenth (10)");
        }
        let Some((bar, i)) = self.selected_event(score) else {
            return Outcome::refuse("Select a note to add an interval to");
        };
        let notes = score.bars[bar].events[i].notes();
        let (Some(low), Some(top)) = (notes.first(), notes.last()) else {
            return Outcome::refuse("A rest takes no notes");
        };
        let step = if n > 0 {
            top.step() + i32::from(n) - 1
        } else {
            low.step() + i32::from(n) + 1
        };
        self.stack(score, Pitch::from_step(step))
    }

    /// `pitch` with the armed accidental, which an entry uses up.
    fn armed(&self, pitch: Pitch) -> Pitch {
        self.accidental.map_or(pitch, |a| Pitch::new(pitch.letter, a, pitch.octave))
    }

    /// The pitch cursor (input by duration) to `pitch`: the duration keys
    /// enter notes again.
    const fn choose_pitch(&mut self, pitch: Pitch) {
        self.pitch = pitch;
        self.rest = false;
    }

    /// Whether the mode enters notes and chords at the cursor.
    const fn enters_notes(&self) -> bool {
        matches!(self.mode, Mode::NoteName | Mode::Duration)
    }

    /// The cursor past the last bar in note input, what was selected still
    /// so: what is entered next gets a bar of its own, as in MuseScore.
    fn go_past_the_end(&mut self, score: &Score) {
        if self.enters_notes()
            && let Some(last) = score.bars.last()
        {
            self.cursor = Pos {
                bar: score.bars.len() - 1,
                tick: last.length,
            };
        }
    }

    /// The cursor to the note or rest at `pos`, which is selected.
    fn move_to(&mut self, score: &Score, pos: Pos) {
        let bar = pos.bar.min(score.bars.len() - 1);
        let line = self.line(score, bar);
        let tick = line.iter().find(|(s, l)| pos.tick >= *s && pos.tick < s + l).map_or(0, |(s, _)| *s);
        self.cursor = Pos { bar, tick };
        self.look(score);
    }

    /// The note or rest at the cursor selected, a chord's top note as what
    /// ↑ ↓ act on; the cursor stays where it is.
    fn look(&mut self, score: &Score) {
        self.selected = Some(self.cursor);
        let top = self
            .selected_event(score)
            .and_then(|(bar, i)| score.bars[bar].events[i].notes().pop());
        self.pitch = top.unwrap_or(self.pitch);
    }

    /// The cursor one note or rest on (or back), over barlines, and from the
    /// last one past the end.
    pub(super) fn step_event(&mut self, score: &Score, forward: bool) {
        let line = self.line(score, self.cursor.bar);
        let starts: Vec<u32> = line.iter().map(|x| x.0).collect();
        let i = line
            .iter()
            .position(|(s, l)| self.cursor.tick >= *s && self.cursor.tick < s + l)
            .unwrap_or(starts.len());
        let to = if forward {
            match starts.get(i + 1) {
                Some(&tick) => Pos {
                    bar: self.cursor.bar,
                    tick,
                },
                None if self.cursor.bar + 1 < score.bars.len() => Pos {
                    bar: self.cursor.bar + 1,
                    tick: 0,
                },
                None => return self.go_past_the_end(score),
            }
        } else if i > 0 {
            Pos {
                bar: self.cursor.bar,
                tick: starts[i - 1],
            }
        } else if self.cursor.bar > 0 {
            let prev = self.line(score, self.cursor.bar - 1);
            Pos {
                bar: self.cursor.bar - 1,
                tick: prev.last().map_or(0, |x| x.0),
            }
        } else {
            return;
        };
        self.move_to(score, to);
    }

    /// `kind` entered at the cursor at the duration, overwriting, and the
    /// cursor moved past it. Too long for the bar, it is split at the
    /// barline and tied into the next bar.
    pub(super) fn enter(&mut self, score: &mut Score, kind: EventKind) -> Outcome {
        let kind = match kind {
            EventKind::Note(p) => EventKind::Note(self.armed(p)),
            kind @ (EventKind::Rest | EventKind::Slash) => kind,
        };
        self.enter_event(
            score,
            Event {
                kind,
                ..Event::rest(self.duration)
            },
        )
    }

    /// The cursor left at the end of what was the last bar, on to the bar
    /// added after it since.
    pub(super) fn past_the_end(&mut self, score: &Score) {
        let over = score.bars.get(self.cursor.bar).is_some_and(|bar| self.cursor.tick >= bar.length);
        if over && self.cursor.bar + 1 < score.bars.len() {
            self.cursor = Pos {
                bar: self.cursor.bar + 1,
                tick: 0,
            };
        }
    }

    /// [`Self::enter`] of `event` as it is, a chord of notes with all of it.
    pub(super) fn enter_event(&mut self, score: &mut Score, event: Event) -> Outcome {
        self.past_the_end(score);
        let at = self.cursor;
        let Some(length) = score.bars.get(at.bar).map(|bar| bar.length) else {
            return Outcome::refuse("The cursor is past the last bar");
        };
        if at.tick >= length {
            return Outcome {
                short: true,
                ..Outcome::refuse("The cursor is at the end of the chart")
            };
        }
        // In a tuplet, a note takes its ratio.
        let tuplet = score.bars[at.bar].tuplet_at(at.tick);
        let event = Event {
            duration: event.duration.within(tuplet.map(|(_, _, ratio)| ratio)),
            ..event
        };
        let was = score.clone();
        let laid = match notes::lay_from(score, score.voice, at, event) {
            Ok(laid) => laid,
            Err(why) => {
                *score = was;
                return Outcome::refuse(why);
            }
        };
        let changed = notes::mended(&was, score, laid.changed);
        // The end of the last bar has no bar after it to start.
        let last = score.bars.len() - 1;
        let end = if laid.end.bar > last {
            Pos {
                bar: last,
                tick: score.bars[last].length,
            }
        } else {
            laid.end
        };
        self.selected = Some(at);
        self.cursor = end;
        // The tuplet filled: back to the value it was made of.
        if let Some((from, to, _)) = tuplet
            && at.tick + event.duration.ticks() == to
        {
            self.duration = Duration::split(to - from)[0];
        }
        if let Some(top) = event.notes().pop() {
            self.pitch = top;
        }
        self.accidental = None;
        let mut outcome = Outcome::bars(changed);
        if laid.cut {
            outcome.refused = Some("Cut at the barline: there is no bar after it to tie into".into());
            outcome.short = true;
        }
        outcome
    }

    /// The note `letter` is at the cursor: in the octave nearest the note
    /// before, with the accidental armed or the one it has in the bar.
    fn pitch_of(&self, score: &Score, letter: char) -> Pitch {
        let near = score.pitch_before(self.cursor).unwrap_or(self.pitch);
        let octave = Pitch::nearest(letter, score.key_alter(self.cursor.bar, letter), near).octave;
        let alter = self.accidental.unwrap_or_else(|| self.carried(score, self.cursor, letter, octave));
        Pitch::nearest(letter, alter, near)
    }

    /// `letter` inserted at the cursor ([`Self::insert`]).
    fn insert_letter(&mut self, score: &mut Score, letter: char) -> Outcome {
        if !('A'..='G').contains(&letter) {
            return Outcome::refuse(format!("{letter} is not a note name"));
        }
        if !matches!(self.mode, Mode::NoteName | Mode::Duration) {
            return Outcome::refuse("A note is inserted in note input: N, then Ctrl+Shift and its letter");
        }
        if self.target == Target::Chords {
            return Outcome::refuse("Ctrl+Shift+A–G inserts a note, not a chord symbol: Y for notes");
        }
        self.past_the_end(score);
        let pitch = self.pitch_of(score, letter);
        self.insert(score, pitch)
    }

    /// `pitch` (or a rest, with the rest tool) put in at the cursor before
    /// what is there, at the duration, and the cursor moved past it.
    fn insert(&mut self, score: &mut Score, pitch: Pitch) -> Outcome {
        // It goes before a tuplet, never into one.
        let duration = self.duration.within(None);
        let event = if self.rest {
            Event::rest(duration)
        } else {
            Event::note(pitch, duration)
        };
        let (outcome, new) = match super::insert::insert(score, score.voice, self.cursor, event) {
            Ok(done) => done,
            Err(refused) => return refused,
        };
        let last = score.bars.len() - 1;
        self.selected = Some(new.at);
        self.cursor = if new.end.bar > last {
            Pos {
                bar: last,
                tick: score.bars[last].length,
            }
        } else {
            new.end
        };
        self.pitch = event.pitch().unwrap_or(self.pitch);
        self.accidental = None;
        outcome
    }

    /// The selected chord symbol made `typed` (its length kept, and its
    /// marks when `typed` has none): a chord retyped without the bar.
    pub fn set_chord(&mut self, score: &mut Score, typed: &str) -> Outcome {
        if typed.trim().is_empty() {
            return Outcome::refuse("Type a chord symbol");
        }
        self.follow_replay(score);
        self.target = Target::Chords;
        self.rechord(score, |old| Some(super::chords::retyped(old, typed)))
    }

    /// A palette's quality cell on the selected chord symbol: its quality
    /// made `quality`, its root, bass and marks kept.
    pub fn set_quality(&mut self, score: &mut Score, quality: &str) -> Outcome {
        self.follow_replay(score);
        self.target = Target::Chords;
        self.rechord(score, |old| super::chords::with_quality(old, quality))
    }

    /// A palette's articulation cell on the selected chord symbol: `mark`
    /// (an accent, a staccato, a push) put on, or off when it is on.
    pub fn toggle_mark(&mut self, score: &mut Score, mark: &str) -> Outcome {
        self.follow_replay(score);
        // On notes: the selected note's accent or staccato (`->`, `-.`).
        if self.target == Target::Notes {
            let name = match mark {
                ">" => "accent",
                "." => "staccato",
                _ => return Outcome::refuse("A push is a chord symbol's: enter the note earlier instead"),
            };
            let Some((bar, i)) = self.selected_event(score) else {
                return Outcome::refuse("Nothing selected to mark");
            };
            let event = &mut score.bars[bar].events[i];
            if event.pitch().is_none() {
                return Outcome::refuse(format!("A rest or a slash takes no {name}"));
            }
            let bit = MARKS.iter().position(|m| *m == name).expect("accent and staccato are marks");
            event.marks ^= 1 << bit;
            return Outcome::bars(vec![bar]);
        }
        // A push sounds the chord an eighth or a sixteenth before the beat
        // it is written on; on a bar's first chord, in the bar before,
        // which would change that bar's last chord.
        if mark.starts_with('\'')
            && let Some((bar, i)) = self.selected_chord(score)
            && score.chords[bar].starts().get(i) == Some(&0)
        {
            return Outcome::refuse(
                "A push on a bar's first chord sounds in the bar before, so it is not put on or taken off here: push a chord after the downbeat",
            );
        }
        self.rechord(score, |old| super::chords::with_mark(old, mark))
    }

    /// The selection on a replayed bar moved to the bar it plays, where
    /// an edit of it is written.
    fn follow_replay(&mut self, score: &Score) {
        if let Some(sel) = self.selected
            && let Some(src) = score.replays.get(sel.bar).copied().flatten()
        {
            self.selected = Some(Pos { bar: src, ..sel });
        }
    }

    /// The selected chord's symbol, as written: what retyping it starts
    /// from.
    #[must_use]
    pub fn selected_symbol(&self, score: &Score) -> Option<String> {
        let (bar, i) = self.selected_chord(score)?;
        match &score.chords[bar].events[i].slot {
            Slot::Chord(t) => Some(t.clone()),
            _ => None,
        }
    }

    /// Ctrl+2–9: `notes` in the time of the chosen duration made at the
    /// cursor (three eighths in a quarter's), and the duration made theirs,
    /// so the next ones entered fill it. A note there stays, its first.
    fn tuplet(&mut self, score: &mut Score, notes: u8) -> Outcome {
        if !self.mode.is_input() && self.target == Target::Notes {
            return self.touch(score, Change::Tuplet(notes));
        }
        if !matches!(self.mode, Mode::NoteName | Mode::Duration) {
            return Outcome::refuse("A tuplet of chord symbols is made in note input (N)");
        }
        let total = self.duration.within(None);
        let unit = match total.divided(notes) {
            Ok(unit) => unit,
            Err(why) => return Outcome::refuse(why),
        };
        // Chord symbols: the next three chords are the triplet's (a half
        // makes three triplet quarters: `Am_4t Am_4t Am_4t`).
        if self.target == Target::Chords {
            if unit.tuplet != Some(TupletRatio::TRIPLET) {
                return Outcome::refuse("Chord symbols are written in triplets only (Ctrl+3)");
            }
            let at = self.cursor;
            let total = total.ticks();
            let Some(bar) = score.chords.get_mut(at.bar) else {
                return Outcome::refuse("The cursor is past the last bar");
            };
            if let Some(why) = &bar.locked {
                return Outcome::refuse(format!("Bar {}'s chords cannot be edited here: {why}", at.bar + 1));
            }
            if at.tick + total > bar.length {
                return Outcome::refuse("The triplet would run over the barline");
            }
            // The group's room made: three triplets of what sounds there now
            // (a triplet rest doesn't read back), each the next chord's to take.
            let sounding = bar
                .starts()
                .iter()
                .zip(&bar.events)
                .rev()
                .find(|(start, e)| **start <= at.tick && !matches!(e.slot, Slot::Hold))
                .map(|(_, e)| e.slot.clone())
                .unwrap_or(Slot::Rest);
            bar.overwrite(at.tick, total, &sounding);
            if let Some(i) = bar.starts().iter().position(|start| *start == at.tick) {
                let held = super::chords::ChordEvent {
                    slot: sounding,
                    duration: unit,
                };
                bar.events.splice(i..=i, [held.clone(), held.clone(), held]);
            }
            self.duration = unit;
            self.selected = Some(at);
            return Outcome::bars(vec![at.bar]);
        }
        self.past_the_end(score);
        let at = self.cursor;
        let Some(bar) = score.bars.get(at.bar) else {
            return Outcome::refuse("The cursor is past the last bar");
        };
        if bar.tuplet_at(at.tick).is_some() {
            return Outcome::refuse("The cursor is in a tuplet already");
        }
        if at.tick + total.ticks() > bar.length {
            return Outcome::refuse("The tuplet would run over the barline");
        }
        // The note at the cursor is its first, as in MuseScore.
        let there = bar.starts().iter().position(|start| *start == at.tick).map(|i| bar.events[i]);
        let group = notes::tuplet_of(there.unwrap_or(Event::rest(unit)), unit, notes);
        let was = score.clone();
        match notes::lay(score, score.voice, at, &group) {
            Ok(laid) => {
                self.duration = unit;
                self.selected = Some(at);
                Outcome::bars(notes::mended(&was, score, laid.changed))
            }
            Err(why) => {
                *score = was;
                Outcome::refuse(why)
            }
        }
    }

    /// The selected note's pitch changed by `to`, all it is tied through;
    /// `alone`, a chord made the one note.
    fn repitch(&mut self, score: &mut Score, alone: bool, to: impl Fn(Pitch) -> Pitch) -> Outcome {
        let Some((bar, i)) = self.selected_event(score) else {
            return Outcome::refuse("Nothing selected to change");
        };
        let key = score.key_at(bar);
        let Some(old) = score.bars[bar].events[i].pitch() else {
            return Outcome::refuse("A rest has no pitch");
        };
        let new = to(old);
        let tied = tied_with(score, bar, i);
        for (bar, _) in &tied {
            if let Err(why) = notes::editable(score, score.voice, *bar) {
                return Outcome::refuse(why);
            }
        }
        // Its grace notes go as many steps as it does, in the key.
        let event = &mut score.bars[bar].events[i];
        event.grace = event.grace.map(|grace| {
            let grace = Pitch::from_step(grace?.step() + new.step() - old.step());
            let alter = key[grace.step().rem_euclid(7) as usize];
            Some(Pitch::new(grace.letter, alter, grace.octave))
        });
        for (bar, i) in &tied {
            let event = &mut score.bars[*bar].events[*i];
            if alone {
                event.set_notes(&[new]);
            } else {
                event.kind = EventKind::Note(new);
            }
        }
        self.pitch = new;
        let mut changed: Vec<usize> = tied.into_iter().map(|(bar, _)| bar).collect();
        changed.dedup();
        Outcome::bars(changed)
    }

    /// What ↑ ↓, a length or Del act on: the note or rest selected, of a
    /// chord the note last entered (the top one, moved to).
    pub(super) fn pick(&self, score: &Score) -> Option<Pick> {
        let (bar, i) = self.selected_event(score)?;
        let notes = score.bars[bar].events[i].notes();
        let same = |p: &Pitch| (p.letter, p.alter, p.octave) == (self.pitch.letter, self.pitch.alter, self.pitch.octave);
        let head = notes.iter().position(same).unwrap_or(notes.len().saturating_sub(1));
        Some(Pick {
            voice: score.voice,
            bar,
            tick: score.bars[bar].starts()[i],
            head: (notes.len() > 1).then_some(head as u8),
        })
    }

    /// `change` made to what is selected, as to notes selected on the page.
    pub(super) fn touch(&mut self, score: &mut Score, change: Change) -> Outcome {
        let Some(pick) = self.pick(score) else {
            return Outcome::refuse("Nothing selected to change");
        };
        let mut picks = vec![pick];
        let out = notes::change(score, &mut picks, change);
        if out.refused.is_none()
            && let Some(first) = picks.first()
        {
            self.selected = Some(first.pos());
            self.pitch = notes::picked_notes(score, &picks).pop().unwrap_or(self.pitch);
        }
        out
    }

    /// The selected note taken away: out of its chord, or a rest in its
    /// place (all it is tied through) and the cursor back to it. On a rest,
    /// the note before it.
    fn delete(&mut self, score: &mut Score) -> Outcome {
        let Some(mut pick) = self.pick(score) else {
            return Outcome::refuse("Nothing selected to delete");
        };
        if self.mode.is_input() && notes::event_of(score, pick).is_some_and(|event| event.kind == EventKind::Rest) {
            self.cursor = pick.pos();
            self.step_event(score, false);
            pick = self.pick(score).unwrap_or(pick);
        }
        let last = notes::tied_on(score, pick).pos();
        let mut picks = vec![pick];
        while pick.head.is_none()
            && let Some(next) = picks
                .last()
                .and_then(|at| notes::beside(score, *at, true))
                .filter(|next| next.pos() <= last)
        {
            picks.push(next);
        }
        let out = notes::change(score, &mut picks, Change::Delete);
        if out.refused.is_none() && self.mode.is_input() {
            self.selected = Some(pick.pos());
            if let Some(top) = self
                .selected_event(score)
                .and_then(|(bar, i)| score.bars[bar].events[i].notes().pop())
            {
                self.pitch = top;
            } else {
                self.cursor = pick.pos();
            }
        }
        out
    }

    /// `T`: the selected note or chord tied to another like it at the
    /// cursor, as long as the duration chosen.
    fn tie(&mut self, score: &mut Score) -> Outcome {
        let Some(pick) = self.pick(score) else {
            return Outcome::refuse("Enter a note to tie from first");
        };
        let last = notes::tied_on(score, pick);
        let Some(event) = notes::event_of(score, last).filter(|event| event.kind != EventKind::Rest) else {
            return Outcome::refuse("A rest cannot be tied");
        };
        let (was, from) = (score.bars.clone(), self.cursor);
        if self.cursor <= last.pos() {
            self.cursor = notes::end_of(score, last);
        }
        if let Some(i) = score.bars[last.bar].index_at(last.tick) {
            score.bars[last.bar].events[i].tie = true;
        }
        let saved = self.accidental.take();
        let mut out = self.enter_event(
            score,
            Event {
                duration: self.duration,
                tie: false,
                marks: 0,
                grace: [None; 2],
                slur_start: false,
                slur_stop: false,
                beam: (false, false),
                ..event
            },
        );
        self.accidental = saved;
        if out.changed.is_empty() {
            score.bars = was;
            self.cursor = from;
        } else if !out.changed.contains(&last.bar) {
            out.changed.insert(0, last.bar);
        }
        out
    }

    /// The selected event: its bar and index.
    pub(super) fn selected_event(&self, score: &Score) -> Option<(usize, usize)> {
        let pos = self.selected?;
        let i = score.bars.get(pos.bar)?.index_at(pos.tick)?;
        Some((pos.bar, i))
    }

    /// The selected element as MuseScore's status bar describes it: what
    /// it is, its pitch or symbol, its duration, its voice, its bar and beat
    /// (`Note C4 · quarter · voice 1 · 3.2.00`).
    fn describe_selected(&self, score: &Score, p: Pos) -> String {
        // A bar with no notes written in any voice is its chord symbols, as
        // the chart shows it (a chord chart's bar): described as them even
        // when note input was left entering notes.
        let no_notes = !(0..4).any(|v| score.voice_bars(v).get(p.bar).is_some_and(|b| b.written));
        if self.target == Target::Chords || no_notes {
            if let Some((bar, i)) = score.chords.get(p.bar).and_then(|c| c.index_at(p.tick)).map(|i| (p.bar, i)) {
                let c = &score.chords[bar];
                let at = c.starts().get(i).copied().unwrap_or(p.tick);
                let e = &c.events[i];
                let what = match &e.slot {
                    Slot::Chord(t) => format!("Chord symbol {t}"),
                    Slot::Rest => "No chord".to_owned(),
                    Slot::Space => "No chord, not drawn (space)".to_owned(),
                    Slot::Hold => "The chord before, held".to_owned(),
                };
                return format!(
                    "{what} · {} · {}",
                    e.duration.name().to_lowercase(),
                    score.written_at(Pos { bar, tick: at })
                );
            }
        } else if let Some((bar, i)) = self.selected_event(score) {
            let b = &score.bars[bar];
            let at = b.starts().get(i).copied().unwrap_or(p.tick);
            let e = &b.events[i];
            let what = match e.pitch() {
                Some(pitch) => {
                    let above: Vec<String> = e.above.iter().flatten().map(|q| q.name()).collect();
                    if above.is_empty() {
                        format!("Note {}", pitch.name())
                    } else {
                        format!("Chord {} {}", pitch.name(), above.join(" "))
                    }
                }
                None => "Rest".to_owned(),
            };
            return format!(
                "{what} · {} · voice {} · {}",
                e.duration.name().to_lowercase(),
                self.voice + 1,
                score.written_at(Pos { bar, tick: at })
            );
        }
        format!("bar {} selected", p.bar + 1)
    }

    /// What the status line says: the mode, what the next key enters, and
    /// where.
    #[must_use]
    pub fn status(&self, score: &Score) -> String {
        let line = self.status_line(score);
        if let Some(src) = score.replays.get(self.cursor.bar).copied().flatten()
            && self.mode.is_input()
        {
            return format!(
                "Bar {} plays bar {} again: what you enter here is written at bar {} · {line}",
                self.cursor.bar + 1,
                src + 1,
                src + 1
            );
        }
        match score.read_only.get(self.cursor.bar).cloned().flatten() {
            Some(why) if self.mode.is_input() => {
                format!("Bar {} is read-only: {why} · {line}", self.cursor.bar + 1)
            }
            _ => line,
        }
    }

    fn status_line(&self, score: &Score) -> String {
        let bar = score.bars.get(self.cursor.bar);
        let at = match bar {
            // The chart's last bar, full: where the next one begins.
            Some(bar) if self.cursor.tick >= bar.length => score.written_at(Pos {
                bar: self.cursor.bar + 1,
                tick: 0,
            }),
            _ => score.written_at(self.cursor),
        };
        let accidental = match self.accidental {
            Some(2) => " · double sharp armed",
            Some(1) => " · sharp armed",
            Some(0) => " · natural armed",
            Some(-1) => " · flat armed",
            Some(-2) => " · double flat armed",
            _ => "",
        };
        let what = if self.rest { "rest" } else { "note" };
        // The first voice is the usual one, and goes without saying.
        let voice = if self.voice == 0 {
            String::new()
        } else {
            format!(" · voice {}", self.voice + 1)
        };
        // Why nothing can be entered here comes first: the end of a long
        // line is cut off on a narrow page.
        let refused = |locked: Option<&str>| locked.map(|why| format!("Can't be edited here: {why} · ")).unwrap_or_default();
        let locked = refused(bar.and_then(|b| b.locked.as_deref()));
        match self.mode {
            Mode::Normal => match self.selected {
                Some(p) => format!(
                    "Normal mode · {} · N: input by note name · M: input by duration",
                    self.describe_selected(score, p)
                ),
                None => "Normal mode · N: input by note name · M: input by duration".to_owned(),
            },
            Mode::NoteName if self.by_degree.is_some() => {
                let kind = self.by_degree.map_or("", Kind::name);
                let locked = match self.target {
                    Target::Notes => locked,
                    Target::Chords => refused(score.chords.get(self.cursor.bar).and_then(|b| b.locked.as_deref())),
                };
                let enters = if self.by_degree == Some(Kind::Rhythms) {
                    "a length enters"
                } else {
                    "1–7 enter"
                };
                format!("{locked}{kind} · {} · {at}{voice} · {enters} · Esc: done", self.duration.name())
            }
            Mode::NoteName if self.target == Target::Chords => format!(
                "{}Chord symbols · {} {}{accidental} · {at} · A–G a root · Y: notes · Esc: done",
                refused(score.chords.get(self.cursor.bar).and_then(|b| b.locked.as_deref())),
                self.duration.name(),
                if self.rest { "rest" } else { "chord" },
            ),
            Mode::NoteName if self.repitch && self.target == Target::Notes => {
                format!("{locked}Re-pitch · {at}{accidental}{voice} · A–G the next note's pitch · Esc: done")
            }
            Mode::NoteName => format!(
                "{locked}Notes · {} {what}{accidental} · {at}{voice} · A–G enter · Y: chords · Esc: done",
                self.duration.name()
            ),
            Mode::Duration if self.rest => {
                format!("{locked}By duration · rests armed · {at}{voice} · 1–7 enter · A–G ↑ ↓ a pitch · Esc: done")
            }
            Mode::Duration => format!(
                "{locked}By duration · {}{accidental} · {at}{voice} · 1–7 enter · ↑ ↓ the pitch · Esc: done",
                self.armed(self.pitch).name()
            ),
            Mode::Syntax => {
                format!("Keyflow text · from {at} · `C /// | Am7 // F //` · Enter: write it · Esc: done")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::music::Value::{Eighth, Half, Quarter, Whole};

    fn score(bars: usize) -> Score {
        let empty = || (0..bars).map(|_| Bar::empty((4, 4))).collect::<Vec<_>>();
        Score {
            bars: empty(),
            voice: 0,
            others: vec![Vec::new(), empty(), empty(), empty()],
            chords: (0..bars).map(|_| ChordBar::empty((4, 4))).collect(),
            read_only: vec![None; bars],
            replays: vec![None; bars],
            key: [0; 7],
            later_keys: Vec::new(),
            scales: Vec::new(),
            middle: Pitch::new('B', 0, 4),
            numbers: None,
            pickups: Vec::new(),
        }
    }

    fn notes(bar: &Bar) -> Vec<String> {
        bar.events
            .iter()
            .map(|e| {
                let d = format!("{}{}", e.duration.value.lilypond(), if e.duration.dots > 0 { "." } else { "" });
                match e.kind {
                    EventKind::Note(p) => {
                        format!("{}{d}{}", p.name(), if e.tie { "~" } else { "" })
                    }
                    EventKind::Rest => format!("r{d}"),
                    EventKind::Slash => format!("/{d}"),
                }
            })
            .collect()
    }

    fn input(mode: Mode) -> InputState {
        InputState {
            mode,
            target: Target::Notes,
            ..InputState::default()
        }
    }

    fn chords(bar: &ChordBar) -> String {
        bar.to_text().unwrap()
    }

    #[test]
    fn chord_symbols_are_what_a_letter_enters_first() {
        assert_eq!(InputState::default().target, Target::Chords);
        let mut s = score(2);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('d'));
        i.apply(&mut s, Op::Accidental(-1));
        i.apply(&mut s, Op::Letter('B'));
        assert_eq!(chords(&s.chords[0]), "D // Bb //");
        assert_eq!(i.cursor, Pos { bar: 1, tick: 0 }, "on to the next bar");
        // ↑ on the chord just entered moves its root, quality kept.
        i.apply(&mut s, Op::Semitone(true));
        assert_eq!(chords(&s.chords[0]), "D // B //");
        // No melody was touched.
        assert!(s.bars[0].events.iter().all(|e| e.pitch().is_none()));
        // Y: notes instead.
        i.apply(&mut s, Op::Target(Target::Notes));
        i.apply(&mut s, Op::Letter('E'));
        assert!(s.bars[1].events[0].pitch().is_some());
    }

    #[test]
    fn in_a_chart_written_in_numbers_a_letter_enters_its_degree() {
        let mut s = score(1);
        s.numbers = Some(Pitch::new('E', 0, 4));
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Accidental(1));
        i.apply(&mut s, Op::Letter('c'));
        i.apply(&mut s, Op::Letter('d'));
        // In E: C# is 6, D is 7 flattened.
        assert_eq!(chords(&s.chords[0]), "6 // b7 //");
        let e = |letter: char, alter: i8| Pitch::new(letter, alter, 4);
        assert_eq!(super::super::chords::degree(e('E', 0), e('G', 1)), "3");
        assert_eq!(super::super::chords::degree(e('E', 0), e('G', 0)), "b3");
        assert_eq!(super::super::chords::degree(e('E', 0), e('A', 1)), "#4");
        assert_eq!(super::super::chords::degree(e('B', -1), e('E', -1)), "4");
        assert_eq!(super::super::chords::degree(e('C', 0), e('C', 0)), "1");
    }

    #[test]
    fn a_tie_on_chord_symbols_holds_the_chord_on_and_a_hit_bar_is_written_in_values() {
        let mut s = score(2);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('d'));
        i.apply(&mut s, Op::Duration(Eighth));
        i.apply(&mut s, Op::Tie);
        i.apply(&mut s, Op::Letter('c'));
        assert_eq!(chords(&s.chords[0]), "D_2 ~ D_8 C_8 r4", "the bar has hits: values");
        // Over the barline: the bar's last chord tied into the next's first.
        let mut s = score(2);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.apply(&mut s, Op::Duration(Whole));
        i.apply(&mut s, Op::Letter('g'));
        i.apply(&mut s, Op::Tie);
        assert_eq!(chords(&s.chords[0]), "G ~");
        assert_eq!(chords(&s.chords[1]), "G");
        // No chord before the cursor: nothing to tie from.
        let mut s = score(1);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        assert!(i.apply(&mut s, Op::Tie).refused.is_some());
    }

    #[test]
    fn a_slash_on_notes_is_the_chord_carrying_on() {
        let text = "Song\n#D 120bpm 4/4\n\nVS 1\n<< D ; m{ /4. A:316 B:316 r2 } >>\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let mut s = Score::from_text(text, &chart);
        assert_eq!(notes(&s.bars[0]), ["/4.", "A316", "B316", "r2"], "read, not locked");
        let mut i = InputState {
            mode: Mode::NoteName,
            target: Target::Notes,
            ..InputState::default()
        };
        i.cursor = Pos {
            bar: 0,
            tick: Half.ticks(),
        };
        i.apply(&mut s, Op::Duration(Quarter));
        let out = i.toggle_spelling(&mut s);
        assert_eq!(out.refused, None);
        assert_eq!(notes(&s.bars[0]), ["/4.", "A316", "B316", "/4", "r4"]);
        let written = crate::edit::commit::write_bars(text, &chart, &s, &out.changed).expect("written");
        assert!(written.contains("m{ /4. A:316 B:316 /4 r4 }"), "{written}");
    }

    #[test]
    fn an_accent_on_notes_marks_the_note_entered() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.target = Target::Notes;
        i.apply(&mut s, Op::Letter('G'));
        assert_eq!(i.toggle_mark(&mut s, ">").refused, None);
        assert_eq!(s.bars[0].to_melody().split_whitespace().nth(1), Some("G:44->"));
        assert_eq!(i.target, Target::Notes, "still entering notes");
        i.toggle_mark(&mut s, ">");
        assert_eq!(s.bars[0].to_melody().split_whitespace().nth(1), Some("G:44"));
    }

    #[test]
    fn note_input_starts_on_notes() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Target(Target::Chords));
        i.apply(&mut s, Op::Escape);
        i.apply(&mut s, Op::Mode(Mode::NoteName));
        assert_eq!(i.target, Target::Notes);
    }

    #[test]
    fn a_slash_on_a_rest_makes_it_a_space_for_the_melody_over_it() {
        let text = "Song\n#D 120bpm 4/4\n\nVS 1\n<< >D_8 >D_8 r4 r2 ; m{ /8 /8 r8 A:316 B:316 A:38 G:38 F#:38 D:38 } >>\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let mut s = Score::from_text(text, &chart);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.selected = Some(Pos {
            bar: 0,
            tick: Half.ticks(),
        });
        let out = i.toggle_spelling(&mut s);
        let written = crate::edit::commit::write_bars(text, &chart, &s, &out.changed).expect("written");
        assert!(written.contains("<< >D_8 >D_8 s4 s2 ; m{"), "{written}");
        // Read back as written, and a space in it back to a rest.
        let (chart, _) = crate::text::chart::parse_document(&written).expect("a chart");
        let mut s = Score::from_text(&written, &chart);
        assert_eq!(chords(&s.chords[0]), ">D_8 >D_8 s4 s2");
        i.selected = Some(Pos {
            bar: 0,
            tick: Quarter.ticks(),
        });
        i.toggle_spelling(&mut s);
        assert_eq!(chords(&s.chords[0]), ">D_8 >D_8 r4 r2");
    }

    #[test]
    fn a_space_is_entered_on_chord_symbols() {
        let mut s = score(1);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Letter('D'));
        assert_eq!(i.apply(&mut s, Op::Space).refused, None);
        assert_eq!(chords(&s.chords[0]), "D / s4 r2");
        i.target = Target::Notes;
        assert!(i.apply(&mut s, Op::Space).refused.is_some(), "a melody's silence is a rest");
    }

    #[test]
    fn a_whole_bar_chord_goes_back_to_bare() {
        let text = "Song\n#C 120bpm 4/4\n\nVS 1\nD\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let mut s = Score::from_text(text, &chart);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.selected = Some(Pos { bar: 0, tick: 0 });
        i.toggle_spelling(&mut s);
        assert_eq!(chords(&s.chords[0]), "D_1");
        i.toggle_spelling(&mut s);
        assert_eq!(chords(&s.chords[0]), "D");
    }

    #[test]
    fn a_tie_into_the_chord_already_there_is_written() {
        // `D // D //`, an eighth tied in on beat 3: the same chord, held
        // on into an eighth, which the bar didn't say before.
        let text = "Song\n#C 120bpm 4/4\n\nVS 1\nD // D //\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let mut s = Score::from_text(text, &chart);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        i.cursor = Pos {
            bar: 0,
            tick: Half.ticks(),
        };
        i.apply(&mut s, Op::Duration(Eighth));
        let out = i.apply(&mut s, Op::Tie);
        assert_eq!(out.refused, None);
        let written = crate::edit::commit::write_bars(text, &chart, &s, &out.changed).expect("written");
        // Held on to the bar's end: the D on beat 3 is the tied one's now.
        assert_eq!(written.lines().last(), Some("D_2 ~ D //"), "{written}");
    }

    #[test]
    fn a_slash_writes_the_selected_chord_in_its_value_or_back_in_slashes() {
        // A bar as the chart has it written (each key's edit is written and
        // read back): its chords' own ways kept.
        let text = "Song\n#C 120bpm 4/4\n\nVS 1\nD // C //\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let mut s = Score::from_text(text, &chart);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        assert_eq!(chords(&s.chords[0]), "D // C //");
        i.selected = Some(Pos { bar: 0, tick: 0 });
        i.toggle_spelling(&mut s);
        assert_eq!(chords(&s.chords[0]), "D_2 C //");
        i.toggle_spelling(&mut s);
        assert_eq!(chords(&s.chords[0]), "D // C //");
    }

    #[test]
    fn a_triplet_on_chord_symbols_takes_the_next_three_chords() {
        let mut s = score(1);
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        // Over a bar of one chord (what the triplet doesn't fill stays it).
        i.apply(&mut s, Op::Duration(Whole));
        i.apply(&mut s, Op::Letter('f'));
        i.cursor = Pos { bar: 0, tick: 0 };
        i.apply(&mut s, Op::Duration(Half));
        assert!(i.apply(&mut s, Op::Tuplet(3)).refused.is_none());
        for _ in 0..3 {
            i.apply(&mut s, Op::Letter('a'));
        }
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Tuplet(3));
        for letter in ['g', 'g', 'e'] {
            i.apply(&mut s, Op::Letter(letter));
        }
        assert_eq!(chords(&s.chords[0]), "A_4t A_4t A_4t G_4t G_4t E_4t");
    }

    #[test]
    fn a_click_on_the_staff_enters_that_note() {
        let mut s = score(1);
        s.key = [0, 0, 0, 1, 0, 0, 0]; // G major: F#
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::EnterStep(Pitch::new('F', 0, 5).step()));
        i.apply(&mut s, Op::EnterStep(Pitch::new('A', 0, 4).step()));
        assert_eq!(&notes(&s.bars[0])[..2], ["F♯54", "A44"], "the key's sharp applies");
    }

    fn step(letter: char, octave: i8) -> i32 {
        Pitch::new(letter, 0, octave).step()
    }

    #[test]
    fn a_click_puts_the_note_exactly_where_it_was_clicked() {
        let mut s = score(2);
        // From chord symbols: the staff holds notes.
        let mut i = InputState {
            mode: Mode::NoteName,
            ..InputState::default()
        };
        let out = i.put(
            &mut s,
            Pos {
                bar: 0,
                tick: Half.ticks(),
            },
            step('D', 3),
            Put::Add,
        );
        assert_eq!((out.changed, out.refused), (vec![0], None));
        assert_eq!(notes(&s.bars[0]), ["r2", "D34", "r4"]);
        assert_eq!(i.target, Target::Notes);
        assert_eq!(
            i.selected,
            Some(Pos {
                bar: 0,
                tick: Half.ticks()
            }),
            "the note entered is selected"
        );
        assert_eq!(
            i.cursor,
            Pos {
                bar: 0,
                tick: Duration::dotted(Half).ticks()
            },
            "and the cursor past it"
        );
    }

    #[test]
    fn clicks_on_one_beat_stack_a_chord_and_shift_writes_over_it() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        let at = Pos::default();
        i.put(&mut s, at, step('E', 4), Put::Add);
        i.put(&mut s, at, step('C', 4), Put::Add);
        let chord = &s.bars[0].events[0];
        assert_eq!(
            (chord.pitch(), chord.above[0]),
            (Some(Pitch::new('C', 0, 4)), Some(Pitch::new('E', 0, 4))),
            "lowest first"
        );
        // A pitch it has already comes out of it.
        i.put(&mut s, at, step('E', 4), Put::Add);
        assert_eq!(
            (s.bars[0].events[0].pitch(), s.bars[0].events[0].above[0]),
            (Some(Pitch::new('C', 0, 4)), None)
        );
        // A note alone stays when it is clicked again.
        let again = i.put(&mut s, at, step('C', 4), Put::Add);
        assert_eq!(again, Outcome::default());
        assert_eq!(notes(&s.bars[0])[0], "C44");
        i.put(&mut s, at, step('G', 4), Put::Add);
        i.put(&mut s, at, step('A', 4), Put::Replace);
        assert_eq!((notes(&s.bars[0])[0].as_str(), s.bars[0].events[0].above[0]), ("A44", None));
    }

    #[test]
    fn a_right_click_takes_away_one_note_of_a_chord_then_leaves_a_rest() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        let at = Pos {
            bar: 0,
            tick: Quarter.ticks(),
        };
        i.put(&mut s, at, step('C', 4), Put::Add);
        i.put(&mut s, at, step('E', 4), Put::Add);
        i.put(&mut s, at, step('C', 4), Put::Remove);
        assert_eq!(notes(&s.bars[0])[1], "E44");
        i.put(&mut s, at, step('A', 2), Put::Remove);
        assert_eq!(notes(&s.bars[0])[1], "r4", "anywhere on it takes the last one");
        assert_eq!(
            i.put(&mut s, at, step('A', 2), Put::Remove),
            Outcome::default(),
            "a rest has nothing to take"
        );
    }

    #[test]
    fn a_right_click_leaves_no_half_of_a_tie_or_a_slur() {
        let quarter = |letter| Event::note(Pitch::new(letter, 0, 4), Duration::new(Quarter));
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        let (mut first, mut last) = (quarter('C'), quarter('D'));
        (first.tie, first.slur_start, last.slur_stop) = (true, true, true);
        s.bars[0].write(0, vec![first, quarter('C'), last]);
        let at = |beats: u32| Pos {
            bar: 0,
            tick: beats * Quarter.ticks(),
        };
        i.put(&mut s, at(1), step('C', 4), Put::Remove);
        assert_eq!(melody(&s.bars[0]), "C:44( r4 D:44) r4");
        i.put(&mut s, at(2), step('D', 4), Put::Remove);
        assert_eq!(melody(&s.bars[0]), "C:44 r4 r4 r4");
    }

    #[test]
    fn a_tuplet_made_on_a_note_keeps_it_as_its_first() {
        let quarter = |letter| Event::note(Pitch::new(letter, 0, 4), Duration::new(Quarter));
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        let (mut first, mut last) = (quarter('C'), quarter('E'));
        (first.tie, first.slur_start, last.slur_stop) = (true, true, true);
        s.bars[0].write(0, vec![first, quarter('C'), last]);
        i.apply(&mut s, Op::MoveTo(Pos::default()));
        i.apply(&mut s, Op::Duration(Quarter));
        assert_eq!(i.apply(&mut s, Op::Tuplet(3)).refused, None);
        assert_eq!(melody(&s.bars[0]), "C:48t( r8t r8t C:44 E:44) r4");
        // Longer than the note there: over the next ones, their slur mended.
        s.bars[0].write(0, vec![first, quarter('C'), last]);
        i.duration = Duration::new(Whole);
        assert_eq!(i.apply(&mut s, Op::Tuplet(3)).refused, None);
        assert_eq!(melody(&s.bars[0]), "C:42t r2t r2t");
    }

    #[test]
    fn a_click_takes_the_key_and_an_armed_accidental_and_the_rest_tool_a_rest() {
        let mut s = score(1);
        s.key = [0, 0, 0, 1, 0, 0, 0]; // G major: F#
        let mut i = input(Mode::NoteName);
        i.put(&mut s, Pos::default(), step('F', 4), Put::Add);
        i.accidental = Some(0);
        i.put(
            &mut s,
            Pos {
                bar: 0,
                tick: Quarter.ticks(),
            },
            step('F', 4),
            Put::Add,
        );
        assert_eq!(&notes(&s.bars[0])[..2], ["F♯44", "F44"]);
        assert_eq!(i.accidental, None, "used up");
        i.rest = true;
        i.put(&mut s, Pos::default(), step('F', 4), Put::Add);
        assert_eq!(notes(&s.bars[0])[0], "r4");
    }

    #[test]
    fn a_click_on_a_replayed_bar_is_written_to_the_bar_it_plays() {
        let mut s = score(2);
        s.replays[1] = Some(0);
        let mut i = input(Mode::NoteName);
        let out = i.put(&mut s, Pos { bar: 1, tick: 0 }, step('C', 4), Put::Add);
        assert_eq!(out.changed, [0]);
        assert!(out.note.is_some_and(|note| note.contains("Bar 2 plays bar 1")));
        s.bars[0].locked = Some("a tuplet".into());
        assert!(i.put(&mut s, Pos::default(), step('C', 4), Put::Remove).refused.is_some());
    }

    #[test]
    fn an_accidental_holds_to_the_barline() {
        let mut s = score(2);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Accidental(1));
        i.apply(&mut s, Op::Letter('F')); // F#
        i.apply(&mut s, Op::Letter('G'));
        i.apply(&mut s, Op::Letter('F')); // still F#: the sharp holds
        i.apply(&mut s, Op::Letter('E'));
        i.apply(&mut s, Op::Letter('F')); // next bar: natural again
        let n = notes(&s.bars[0]);
        assert_eq!(&n[..3], ["F♯44", "G44", "F♯44"]);
        assert_eq!(notes(&s.bars[1])[0], "F44");
    }

    #[test]
    fn q_and_w_halve_double_and_step_through_dotted_values() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::Escape);
        i.apply(&mut s, Op::Longer);
        assert_eq!(notes(&s.bars[0])[0], "C54.");
        i.apply(&mut s, Op::Longer);
        assert_eq!(notes(&s.bars[0])[0], "C52");
        i.apply(&mut s, Op::Shorter);
        assert_eq!(notes(&s.bars[0])[0], "C54.");
        i.apply(&mut s, Op::Halve);
        assert_eq!(notes(&s.bars[0])[0], "C58.");
        i.apply(&mut s, Op::Double);
        assert_eq!(notes(&s.bars[0])[0], "C54.");
        // The rest after it is regrouped by the beat.
        assert_eq!(&notes(&s.bars[0])[1..], ["r8", "r2"]);
    }

    #[test]
    fn w_and_q_in_note_input_change_only_the_next_note() {
        let (mut s, mut i, _) = after(1, Mode::NoteName, &[Op::Letter('C')]);
        let before = (s.clone(), i.cursor);
        assert_eq!(i.apply(&mut s, Op::Longer), Outcome::default());
        assert_eq!(i.duration, Duration::dotted(Quarter));
        i.apply(&mut s, Op::Halve);
        assert_eq!(i.duration, Duration::dotted(Eighth));
        i.apply(&mut s, Op::Shorter);
        assert_eq!(i.duration, Duration::new(Eighth));
        assert_eq!((s, i.cursor), before, "the note entered stays, and the cursor");
    }

    #[test]
    fn an_arrow_steps_a_bar_with_no_melody_yet_by_its_beats() {
        let (s, i, _) = after(
            2,
            Mode::NoteName,
            &[Op::First, Op::Next, Op::Next, Op::Duration(Quarter), Op::Letter('C')],
        );
        assert_eq!(notes(&s.bars[0]), ["r2", "C54", "r4"], "put on the third beat");
        assert_eq!(i.cursor.tick, 3 * Quarter.ticks());
        let (_, i, _) = after(2, Mode::NoteName, &[Op::First, Op::NextBar, Op::Prev]);
        assert_eq!((i.cursor.bar, i.cursor.tick), (0, 3 * Quarter.ticks()), "back is the last beat");
    }

    #[test]
    fn an_arrow_on_the_last_note_goes_past_the_end() {
        for on in [Op::Next, Op::NextBar] {
            let ops = [Op::Duration(Whole), Op::Letter('C'), Op::Prev, on, Op::Letter('D')];
            let (s, i, out) = after(1, Mode::NoteName, &ops);
            assert!(out.short && out.changed.is_empty(), "the next letter asks for a bar");
            assert_eq!(notes(&s.bars[0]), ["C51"], "and isn't written over the last note");
            let end = Pos {
                bar: 0,
                tick: Whole.ticks(),
            };
            assert_eq!(i.cursor, end);
        }
        let (_, i, _) = after(1, Mode::Normal, &[Op::First, Op::Next]);
        assert_eq!(i.cursor, Pos::default(), "in normal mode there is nothing there");
    }

    #[test]
    fn a_re_pitched_chord_is_one_note_with_all_it_is_tied_through() {
        let ops = [
            Op::Duration(Half),
            Op::Rest,
            Op::Duration(Quarter),
            Op::Rest,
            Op::Duration(Half),
            Op::Letter('C'),
            Op::AddToChord('E'),
            Op::MoveTo(Pos {
                bar: 0,
                tick: Duration::dotted(Half).ticks(),
            }),
            Op::Repitch,
            Op::Letter('D'),
        ];
        let (s, _, out) = after(2, Mode::NoteName, &ops);
        assert_eq!(out.changed, [0, 1]);
        assert_eq!(
            (melody(&s.bars[0]).as_str(), melody(&s.bars[1]).as_str()),
            ("r2 r4 D:54~", "D:54 r4 r2")
        );
    }

    #[test]
    fn zero_in_re_pitch_is_a_rest_as_long_as_the_note() {
        let ops = [
            Op::Duration(Half),
            Op::Letter('C'),
            Op::Letter('D'),
            Op::Duration(Quarter),
            Op::First,
            Op::Repitch,
            Op::Rest,
        ];
        let (s, i, _) = after(1, Mode::NoteName, &ops);
        assert_eq!(notes(&s.bars[0]), ["r2", "D52"]);
        assert_eq!((i.cursor.tick, i.duration), (Half.ticks(), Duration::new(Quarter)));
    }

    #[test]
    fn zero_by_duration_arms_rests_until_a_pitch_is_chosen() {
        let (mut s, mut i, out) = after(1, Mode::Duration, &[Op::Rest]);
        assert_eq!((&s, out), (&score(1), Outcome::default()), "it enters nothing");
        let line = i.status(&s);
        assert!(line.contains("rests armed") && line.chars().count() <= 100, "{line}");
        i.apply(&mut s, Op::Duration(Quarter));
        assert_eq!(i.cursor.tick, Quarter.ticks(), "the duration key enters the rest");
        i.apply(&mut s, Op::Letter('G'));
        i.apply(&mut s, Op::Duration(Quarter));
        assert_eq!(notes(&s.bars[0]), ["r4", "G44", "r2"]);
        i.apply(&mut s, Op::Rest);
        i.apply(&mut s, Op::Semitone(true));
        assert!(!i.rest, "an arrow chooses a pitch too");
    }

    #[test]
    fn an_accidental_holds_in_every_voice_but_not_from_a_note_tied_in() {
        let sharp = [Op::Accidental(1), Op::Letter('F')];
        let (s, ..) = after(1, Mode::NoteName, &[sharp[0], sharp[1], Op::Voice(1), Op::Letter('F')]);
        assert_eq!(notes(&s.bars[0])[1], "F♯44", "voice 1's sharp, in voice 2");
        let ops = [
            Op::Duration(Whole),
            sharp[0],
            sharp[1],
            Op::Duration(Quarter),
            Op::Tie,
            Op::Letter('F'),
        ];
        let (s, ..) = after(2, Mode::NoteName, &ops);
        assert_eq!(&notes(&s.bars[1])[..2], ["F♯44", "F44"]);
    }

    #[test]
    fn a_note_longer_than_the_tuplet_has_left_goes_on_tied_after_it() {
        let ops = [
            Op::Tuplet(3),
            Op::Letter('C'),
            Op::Letter('D'),
            Op::Duration(Quarter),
            Op::Letter('E'),
        ];
        let (s, i, out) = after(1, Mode::NoteName, &ops);
        assert_eq!(out.refused, None);
        assert_eq!(notes(&s.bars[0]), ["C58", "D58", "E58~", "E58", "r8", "r2"]);
        let tuplets: Vec<bool> = s.bars[0].events.iter().map(|e| e.duration.tuplet.is_some()).collect();
        assert_eq!(tuplets, [true, true, true, false, false, false]);
        assert_eq!(i.cursor.tick, Duration::dotted(Quarter).ticks());
        assert_eq!(i.duration, Duration::new(Quarter), "the duration chosen stays");
    }

    #[test]
    fn shift_letter_adds_a_note_above_the_chord_of_notes() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::AddToChord('E'));
        i.apply(&mut s, Op::AddToChord('G'));
        let e = &s.bars[0].events[0];
        let above: Vec<String> = e.above.iter().flatten().map(|p| p.name()).collect();
        assert_eq!(e.pitch().unwrap().name(), "C5");
        assert_eq!(above, ["E5", "G5"], "each above the last");
        // As chord symbols, Shift+letter says what it is for.
        i.target = Target::Chords;
        assert!(i.apply(&mut s, Op::AddToChord('B')).refused.is_some());
    }

    #[test]
    fn the_line_of_every_input_mode_fits_the_page_and_a_refusal_comes_first() {
        let mut s = score(12);
        let mut i = input(Mode::NoteName);
        i.cursor = Pos {
            bar: 11,
            tick: TICKS_PER_WHOLE * 5 / 8,
        };
        i.voice = 1;
        let set = |mode, target, repitch| InputState {
            mode,
            target,
            repitch,
            ..i.clone()
        };
        let ways = [
            set(Mode::NoteName, Target::Notes, false),
            set(Mode::NoteName, Target::Notes, true),
            set(Mode::NoteName, Target::Chords, false),
            set(Mode::Duration, Target::Notes, false),
            set(Mode::Syntax, Target::Notes, false),
        ];
        for way in &ways {
            let line = way.status(&s);
            assert!(line.chars().count() <= 100, "{line}");
            assert!(line.contains("12.3.50") && line.contains("Esc"), "{line}");
        }
        s.bars[11].locked = Some("it holds two voices".into());
        assert!(ways[0].status(&s).starts_with("Can't be edited here: it holds two voices"));
    }

    #[test]
    fn a_chord_only_bar_is_described_by_its_chords_with_notes_targeted() {
        // Note input left entering notes; a bar with no notes in any voice
        // is described as the chart shows it: its chord.
        let mut s = score(1);
        let mut i = input(Mode::Normal);
        i.target = Target::Notes;
        i.selected = Some(Pos { bar: 0, tick: 0 });
        let line = i.status(&s);
        assert!(!line.contains("Rest"), "{line}");
        // With a note written, the note.
        let mut j = input(Mode::NoteName);
        j.apply(&mut s, Op::Duration(Quarter));
        j.apply(&mut s, Op::Letter('C'));
        j.apply(&mut s, Op::Escape);
        assert!(j.status(&s).contains("Note C"), "{}", j.status(&s));
    }

    #[test]
    fn normal_mode_s_status_line_describes_the_selection() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::Letter('E'));
        i.apply(&mut s, Op::Escape);
        // The last note entered stays selected, as MuseScore leaves it.
        let line = i.status(&s);
        assert!(line.starts_with("Normal mode · Note E"), "{line}");
        assert!(line.contains("quarter · voice 1 · 1.2.00"), "{line}");
    }

    #[test]
    fn re_pitch_changes_the_notes_pitches_and_keeps_their_rhythm() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        // C a half, then two quarters: C and a rest.
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::Rest);
        let lengths: Vec<u32> = s.bars[0].events.iter().map(|e| e.duration.ticks()).collect();
        i.apply(&mut s, Op::MoveTo(Pos { bar: 0, tick: 0 }));
        i.apply(&mut s, Op::Repitch);
        i.apply(&mut s, Op::Letter('E'));
        i.apply(&mut s, Op::Letter('G'));
        let names: Vec<String> = s.bars[0]
            .events
            .iter()
            .map(|e| e.pitch().map_or("r".into(), |p| p.name()))
            .collect();
        assert_eq!(names[..2], ["E5", "G5"]);
        assert_eq!(names[2], "r", "the rest kept");
        let after: Vec<u32> = s.bars[0].events.iter().map(|e| e.duration.ticks()).collect();
        assert_eq!(after, lengths, "the rhythm kept");
        // Past the last note: says so.
        assert!(i.apply(&mut s, Op::Letter('A')).refused.is_some());
        // Off: letters enter notes again.
        i.apply(&mut s, Op::Repitch);
        assert!(!i.repitch);
    }

    #[test]
    fn r_enters_the_selected_note_again_with_its_chord_and_its_length() {
        let mut s = score(2);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::Interval(3));
        // The duration chosen since doesn't matter, and stays chosen.
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Repeat);
        i.apply(&mut s, Op::Repeat);
        let (a, b, c) = (&s.bars[0].events[0], &s.bars[0].events[1], &s.bars[1].events[0]);
        assert_eq!((a.kind, a.above, a.duration), (b.kind, b.above, b.duration));
        assert_eq!((a.kind, a.above, a.duration), (c.kind, c.above, c.duration), "on into the next bar");
        assert_eq!(i.duration, Duration::new(Quarter));
        assert!(b.above[0].is_some(), "the chord's third too");
        // On a note clicked: after it, not over it.
        i.apply(&mut s, Op::MoveTo(Pos { bar: 1, tick: 0 }));
        i.apply(&mut s, Op::Repeat);
        assert_eq!(s.bars[1].events[1].kind, s.bars[1].events[0].kind);
    }

    #[test]
    fn a_diatonic_step_stays_in_the_key_for_notes_and_chord_roots() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Letter('E'));
        let from = s.bars[0].events[0].pitch().unwrap();
        i.apply(&mut s, Op::Diatonic(true));
        let up = s.bars[0].events[0].pitch().unwrap();
        assert_eq!((up.step(), up.alter), (from.step() + 1, s.key_alter(0, 'F')));
        i.apply(&mut s, Op::Diatonic(false));
        assert_eq!(s.bars[0].events[0].pitch().unwrap(), from);
    }

    #[test]
    fn j_respells_the_selected_note_the_next_way_that_sounds_the_same() {
        let spell = |p: Pitch| p.respelled().name();
        assert_eq!(spell(Pitch::new('C', 1, 4)), "D♭4");
        assert_eq!(spell(Pitch::new('D', -1, 4)), "B𝄪3");
        assert_eq!(spell(Pitch::new('B', 2, 3)), "C♯4");
        assert_eq!(spell(Pitch::new('E', 0, 4)), "F♭4");
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Accidental(1));
        i.apply(&mut s, Op::Letter('C'));
        let before = s.bars[0].events[0].pitch().unwrap();
        i.apply(&mut s, Op::Respell);
        let after = s.bars[0].events[0].pitch().unwrap();
        assert_eq!(after.midi(), before.midi(), "it sounds the same");
        assert_eq!((after.letter, after.alter), ('D', -1));
    }

    #[test]
    fn alt_number_adds_an_interval_above_the_chord_in_the_key() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('C'));
        // A third above C, then a third above that (the chord's top note).
        i.apply(&mut s, Op::Interval(3));
        i.apply(&mut s, Op::Interval(3));
        let e = &s.bars[0].events[0];
        let above: Vec<String> = e.above.iter().flatten().map(|p| p.name()).collect();
        assert_eq!(above, ["E5", "G5"]);
        // An octave above the top note.
        i.apply(&mut s, Op::Interval(8));
        let above: Vec<String> = s.bars[0].events[0].above.iter().flatten().map(|p| p.name()).collect();
        assert_eq!(above, ["E5", "G5", "G6"]);
        // A third below a C: A, the chord's new bottom note.
        let mut s2 = score(1);
        let mut j = input(Mode::NoteName);
        j.apply(&mut s2, Op::Duration(Half));
        j.apply(&mut s2, Op::Letter('C'));
        j.apply(&mut s2, Op::Interval(-3));
        let e = &s2.bars[0].events[0];
        assert_eq!(e.pitch().unwrap().name(), "A4");
        let above: Vec<String> = e.above.iter().flatten().map(|p| p.name()).collect();
        assert_eq!(above, ["C5"]);
        // As chord symbols, it says what it is for.
        i.target = Target::Chords;
        assert!(i.apply(&mut s, Op::Interval(3)).refused.is_some());
    }

    #[test]
    fn by_duration_a_matching_duration_adds_to_the_chord_at_the_cursor() {
        let mut s = score(1);
        let mut i = input(Mode::Duration);
        // A quarter C, then back to it: E at a quarter joins it as a chord;
        // at a half, it is written over it.
        i.pitch = Pitch::new('C', 0, 5);
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Prev);
        i.pitch = Pitch::new('E', 0, 5);
        let out = i.apply(&mut s, Op::Duration(Quarter));
        assert_eq!(out.changed, [0]);
        let e = &s.bars[0].events[0];
        assert_eq!(e.pitch().unwrap().name(), "C5");
        let above: Vec<String> = e.above.iter().flatten().map(|p| p.name()).collect();
        assert_eq!(above, ["E5"]);
        assert_eq!(i.cursor.tick, TICKS_PER_WHOLE / 4, "past the chord");
        i.apply(&mut s, Op::Prev);
        i.pitch = Pitch::new('G', 0, 5);
        i.apply(&mut s, Op::Duration(Half));
        let e = &s.bars[0].events[0];
        assert_eq!(e.pitch().unwrap().name(), "G5");
        assert!(e.above.iter().all(Option::is_none), "a half is written over it");
    }

    #[test]
    fn by_note_name_a_letter_enters_at_the_duration_and_advances() {
        let mut s = score(2);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Quarter));
        let out = i.apply(&mut s, Op::Letter('c'));
        assert_eq!(out.changed, vec![0]);
        i.apply(&mut s, Op::Letter('D'));
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('E'));
        assert_eq!(notes(&s.bars[0]), ["C54", "D54", "E52"]);
        assert_eq!(i.cursor, Pos { bar: 1, tick: 0 }, "the cursor moved to the next bar");
    }

    #[test]
    fn the_octave_is_the_one_nearest_the_note_before() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Eighth));
        for l in ['G', 'C', 'B', 'D'] {
            i.apply(&mut s, Op::Letter(l));
        }
        let names: Vec<String> = notes(&s.bars[0]).into_iter().take(4).collect();
        // From B4 (the default): G4, then C5 (nearer G4 than C4), B4, D5.
        assert_eq!(names, ["G48", "C58", "B48", "D58"]);
    }

    #[test]
    fn the_key_signature_and_an_armed_accidental_spell_the_letter() {
        let mut s = score(1);
        s.key = [1, 0, 0, 1, 0, 0, 0]; // D major: C# and F#
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Letter('F'));
        i.apply(&mut s, Op::Accidental(0));
        i.apply(&mut s, Op::Letter('F'));
        i.apply(&mut s, Op::Accidental(-1));
        i.apply(&mut s, Op::Letter('B'));
        let n = notes(&s.bars[0]);
        assert_eq!(&n[..3], ["F♯44", "F44", "B♭44"]);
        assert_eq!(i.accidental, None, "an accidental is used up by the note it armed");
    }

    #[test]
    fn rest_dot_and_a_note_too_long_for_the_bar() {
        let mut s = score(2);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Rest);
        i.apply(&mut s, Op::Duration(Quarter));
        i.apply(&mut s, Op::Rest);
        i.apply(&mut s, Op::Dot);
        assert_eq!(i.duration, Duration::dotted(Quarter));
        let out = i.apply(&mut s, Op::Letter('C'));
        // A dotted quarter on beat 4 of 4: a quarter, tied over to an eighth.
        assert_eq!(out.changed, vec![0, 1]);
        assert_eq!(notes(&s.bars[0]), ["r2", "r4", "C54~"]);
        assert_eq!(notes(&s.bars[1])[0], "C58");
        assert_eq!(
            i.cursor,
            Pos {
                bar: 1,
                tick: Eighth.ticks()
            }
        );
    }

    #[test]
    fn tie_enters_the_same_pitch_tied_from_the_note_before() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Letter('G'));
        i.apply(&mut s, Op::Duration(Eighth));
        let out = i.apply(&mut s, Op::Tie);
        assert_eq!(out.changed, vec![0]);
        assert_eq!(&notes(&s.bars[0])[..2], ["G44~", "G48"]);
    }

    #[test]
    fn up_down_octave_and_delete_act_on_the_note_just_entered() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Letter('E'));
        i.apply(&mut s, Op::Semitone(false));
        // E nearest B4 is E5.
        assert_eq!(notes(&s.bars[0])[0], "E♭54");
        i.apply(&mut s, Op::Semitone(true));
        i.apply(&mut s, Op::Semitone(true));
        assert_eq!(notes(&s.bars[0])[0], "F54");
        i.apply(&mut s, Op::Octave(true));
        assert_eq!(notes(&s.bars[0])[0], "F64");
        i.apply(&mut s, Op::Delete);
        assert_eq!(notes(&s.bars[0]), ["r1"], "a bar with nothing left in it is one rest");
        assert_eq!(i.cursor, Pos::default(), "and the cursor is back there");
    }

    #[test]
    fn by_duration_the_pitch_comes_first_and_the_duration_key_enters_it() {
        let mut s = score(1);
        let mut i = InputState::default();
        i.apply(&mut s, Op::Mode(Mode::Duration));
        i.apply(&mut s, Op::Target(Target::Notes));
        i.apply(&mut s, Op::Letter('A'));
        assert!(s.bars[0].events.iter().all(|e| e.pitch().is_none()), "a letter enters nothing");
        i.apply(&mut s, Op::Semitone(true)); // a step up: B
        let out = i.apply(&mut s, Op::Duration(Half));
        assert_eq!(out.changed, vec![0]);
        i.apply(&mut s, Op::Octave(false));
        i.apply(&mut s, Op::Duration(Half));
        assert_eq!(notes(&s.bars[0]), ["B42", "B32"]);
    }

    #[test]
    fn escape_leaves_note_input_and_disarms_the_tools() {
        let mut s = score(1);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Accidental(1));
        i.apply(&mut s, Op::RestTool);
        i.apply(&mut s, Op::Escape);
        assert_eq!((i.mode, i.accidental, i.rest), (Mode::Normal, None, false));
    }

    #[test]
    fn a_blank_chart_goes_into_syntax_mode_and_takes_nothing_else() {
        let mut s = score(0);
        assert_eq!(s.pitch_before(Pos { bar: 5, tick: 0 }), None, "no panic");
        let mut i = InputState::default();
        assert!(i.apply(&mut s, Op::Mode(Mode::Syntax)).refused.is_none());
        assert_eq!(i.mode, Mode::Syntax);
        assert!(i.apply(&mut s, Op::Letter('C')).refused.is_some());
    }

    #[test]
    fn a_read_only_bar_says_why_and_takes_nothing() {
        let mut s = score(2);
        s.read_only[1] = Some("it is a repeat of its line made by `x2`".into());
        let before = s.clone();
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::MoveTo(Pos { bar: 1, tick: 0 }));
        assert!(i.status(&s).starts_with("Bar 2 is read-only: it is a repeat"));
        let out = i.apply(&mut s, Op::Letter('C'));
        assert!(out.refused.unwrap().contains("read-only"));
        i.target = Target::Chords;
        assert!(i.apply(&mut s, Op::Letter('C')).refused.is_some());
        assert_eq!(s, before);
    }

    #[test]
    fn a_locked_bar_is_refused_not_rewritten() {
        let mut s = score(1);
        s.bars[0].locked = Some("it holds a tuplet".into());
        let before = s.clone();
        let mut i = input(Mode::NoteName);
        let out = i.apply(&mut s, Op::Letter('C'));
        assert!(out.changed.is_empty());
        assert!(out.refused.unwrap().contains("tuplet"));
        assert_eq!(s, before);
    }

    #[test]
    fn arrows_walk_the_notes_over_barlines() {
        let mut s = score(2);
        let mut i = input(Mode::NoteName);
        i.apply(&mut s, Op::Duration(Whole));
        i.apply(&mut s, Op::Letter('C'));
        i.apply(&mut s, Op::Duration(Half));
        i.apply(&mut s, Op::Letter('D'));
        i.apply(&mut s, Op::Prev);
        assert_eq!(i.cursor, Pos { bar: 1, tick: 0 });
        i.apply(&mut s, Op::Prev);
        assert_eq!(i.cursor, Pos { bar: 0, tick: 0 });
        i.apply(&mut s, Op::NextBar);
        assert_eq!(i.cursor, Pos { bar: 1, tick: 0 });
        assert!(i.status(&s).contains("2.1.00"));
    }

    /// `ops` done from the start of `bars` empty bars.
    fn after(bars: usize, mode: Mode, ops: &[Op]) -> (Score, InputState, Outcome) {
        let (mut s, mut i) = (score(bars), input(mode));
        let mut last = Outcome::default();
        for op in ops {
            last = i.apply(&mut s, *op);
        }
        (s, i, last)
    }

    fn melody(bar: &Bar) -> String {
        bar.to_melody().trim_start_matches("m{ ").trim_end_matches(" }").to_owned()
    }

    #[test]
    fn arrows_move_the_note_last_added_to_a_chord_and_leave_the_others() {
        let (s, ..) = after(
            1,
            Mode::NoteName,
            &[Op::Letter('C'), Op::AddToChord('E'), Op::AddToChord('G'), Op::Semitone(true)],
        );
        assert_eq!(melody(&s.bars[0]).split(" r").next(), Some("<C:5 E:5 G#:5>4"));
        let (s, ..) = after(1, Mode::NoteName, &[Op::Letter('C'), Op::AddToChord('E'), Op::Escape, Op::Double]);
        assert_eq!(melody(&s.bars[0]), "<C:5 E:5>2 r2", "longer, the chord whole");
    }

    #[test]
    fn a_midi_key_enters_its_pitch_and_those_held_with_it_join_its_chord() {
        let key = |note, add| Op::Midi { note, add };
        let (s, ..) = after(1, Mode::NoteName, &[key(60, false), key(64, true), key(67, true), key(62, false)]);
        assert_eq!(melody(&s.bars[0]), "<C:4 E:4 G:4>4 D:44 r2");
        // On chord symbols it is still a note that goes in, spelled by the key.
        let (mut s, mut i) = (score(1), input(Mode::NoteName));
        s.key[6] = -1;
        i.target = Target::Chords;
        i.apply(&mut s, key(70, false));
        assert_eq!(notes(&s.bars[0])[0], "B♭44");
        // In Normal mode it does nothing.
        let (s, _, out) = after(1, Mode::Normal, &[key(60, false)]);
        assert_eq!((s, out), (score(1), Outcome::default()));
    }

    #[test]
    fn a_midi_chord_a_bar_refuses_does_not_go_on_the_note_before() {
        let (mut s, mut i) = (score(2), input(Mode::NoteName));
        s.read_only[1] = Some("it is a repeat".into());
        i.apply(&mut s, Op::Duration(Whole));
        i.apply(&mut s, Op::Midi { note: 60, add: false });
        let before = s.clone();
        for (note, add) in [(64, false), (67, true)] {
            assert!(i.apply(&mut s, Op::Midi { note, add }).refused.is_some());
        }
        assert_eq!(s, before);
    }

    #[test]
    fn a_tie_takes_the_whole_chord_and_goes_on_from_one_stepped_back_to() {
        let chord = [Op::Letter('C'), Op::AddToChord('E')];
        let (s, ..) = after(1, Mode::NoteName, &[chord[0], chord[1], Op::Tie]);
        assert_eq!(melody(&s.bars[0]), "<C:5 E:5>4~ <C:5 E:5>4 r2");
        let (s, i, _) = after(1, Mode::NoteName, &[chord[0], chord[1], Op::Prev, Op::Tie]);
        assert_eq!(melody(&s.bars[0]), "<C:5 E:5>4~ <C:5 E:5>4 r2", "after it, not over it");
        assert_eq!(i.cursor.tick, Half.ticks());
        // Nowhere to go: nothing is left half tied.
        let (s, _, out) = after(1, Mode::NoteName, &[Op::Duration(Whole), Op::Letter('C'), Op::Tie]);
        assert!(out.refused.is_some() && out.changed.is_empty());
        assert_eq!(melody(&s.bars[0]), "C:51");
    }

    #[test]
    fn a_note_added_to_a_chord_over_the_barline_is_in_both_halves() {
        let (s, ..) = after(
            2,
            Mode::NoteName,
            &[
                Op::Duration(Half),
                Op::Rest,
                Op::Duration(Quarter),
                Op::Rest,
                Op::Duration(Half),
                Op::Letter('C'),
                Op::AddToChord('E'),
            ],
        );
        assert_eq!(melody(&s.bars[0]), "r2 r4 <C:5 E:5>4~");
        assert_eq!(melody(&s.bars[1]), "<C:5 E:5>4 r4 r2");
    }

    #[test]
    fn backspace_takes_notes_back_one_by_one() {
        let three = [Op::Letter('C'), Op::Letter('D'), Op::Letter('E')];
        let (s, i, _) = after(1, Mode::NoteName, &[three[0], three[1], three[2], Op::Delete]);
        assert_eq!((melody(&s.bars[0]).as_str(), i.cursor.tick), ("C:54 D:54 r2", Half.ticks()));
        let (s, i, _) = after(1, Mode::NoteName, &[three[0], three[1], three[2], Op::Delete, Op::Delete]);
        assert_eq!((melody(&s.bars[0]).as_str(), i.cursor.tick), ("C:54 r4 r2", Quarter.ticks()));
        let (s, ..) = after(1, Mode::NoteName, &[Op::Letter('C'), Op::AddToChord('E'), Op::Delete]);
        assert_eq!(melody(&s.bars[0]), "C:54 r4 r2", "a chord loses the note last added");
    }

    #[test]
    fn a_letter_goes_the_shorter_way_on_the_staff() {
        for (first, next, octave) in [('F', 'B', 4), ('B', 'F', 4), ('C', 'F', 5), ('C', 'G', 4)] {
            let near = Pitch::new(first, 0, if first == 'C' { 5 } else { 4 });
            assert_eq!(Pitch::nearest(next, 1, near).octave, octave, "{first} to {next} sharp");
        }
    }

    #[test]
    fn by_duration_a_dot_stays_and_the_pitch_cursor_is_in_the_key() {
        let mut s = score(1);
        s.key = [1, 0, 0, 1, 0, 0, 0];
        let mut i = input(Mode::Duration);
        for op in [Op::Letter('E'), Op::Semitone(true), Op::Dot, Op::Duration(Quarter)] {
            i.apply(&mut s, op);
        }
        assert_eq!(melody(&s.bars[0]), "F#:54. r8 r2");
    }

    #[test]
    fn another_voice_starts_where_the_cursor_is() {
        let (_, i, _) = after(1, Mode::NoteName, &[Op::Letter('C'), Op::Letter('D'), Op::Voice(1)]);
        assert_eq!(i.cursor.tick, Half.ticks());
    }

    #[test]
    fn note_input_starts_on_notes_in_a_bar_with_a_melody() {
        let (_, i, _) = after(1, Mode::NoteName, &[Op::Letter('C'), Op::Escape, Op::Mode(Mode::NoteName)]);
        assert_eq!(i.target, Target::Notes);
    }

    #[test]
    fn an_inserted_note_moves_the_later_ones() {
        let (s, i, out) = after(1, Mode::NoteName, &[Op::Letter('C'), Op::Letter('D'), Op::Prev, Op::Insert('E')]);
        assert_eq!(notes(&s.bars[0]), ["C54", "E54", "D54", "r4"]);
        assert_eq!(
            (out.changed, i.cursor),
            (
                vec![0],
                Pos {
                    bar: 0,
                    tick: Half.ticks()
                }
            )
        );
    }

    #[test]
    fn an_insert_moves_a_note_over_the_barline_tied() {
        let ops = [
            Op::Letter('C'),
            Op::Letter('D'),
            Op::Duration(Half),
            Op::Letter('E'),
            Op::MoveTo(Pos {
                bar: 0,
                tick: Half.ticks(),
            }),
        ];
        let ops = [&ops[..], &[Op::Duration(Quarter), Op::Insert('F')]].concat();
        let (s, ..) = after(2, Mode::NoteName, &ops);
        assert_eq!(notes(&s.bars[0]), ["C54", "D54", "F54", "E54~"]);
        assert_eq!(notes(&s.bars[1]), ["E54", "r4", "r2"]);
        // With no bar to move into, nothing is changed and one is asked for.
        let (s, _, out) = after(1, Mode::NoteName, &ops);
        assert!(out.short && out.changed.is_empty());
        assert_eq!(notes(&s.bars[0]), ["C54", "D54", "E52"]);
    }

    #[test]
    fn a_rest_long_enough_takes_an_insert_in() {
        let ops = [
            Op::Letter('C'),
            Op::Rest,
            Op::Letter('D'),
            Op::Letter('E'),
            Op::First,
            Op::Insert('F'),
        ];
        let (s, _, out) = after(1, Mode::NoteName, &ops);
        assert_eq!(notes(&s.bars[0]), ["F54", "C54", "D54", "E54"]);
        assert!(out.refused.is_none());
    }
}
