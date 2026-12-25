//! Duration mode: the note lengths on one row and the key's seven degrees
//! on the other. A length stays chosen; a degree writes a note, or the
//! key's own chord, that long and the cursor goes on; for a rhythm alone the
//! length itself is written.
//!
//! It is note input by note name ([`Mode::NoteName`]) with what its keys are
//! for chosen ([`InputState::by_degree`]): what is entered, its ties over a
//! barline and its undo are note input's own. Here is what a degree is at a
//! place in the chart ([`Scale`]), and what the shaping keys do to the note
//! in hand: the one just entered, or the one the cursor stands on.

use chord_chart::Chart;
use chord_chart::primitives::Accidental;

use super::chords::{self, Slot};
use super::input::{InputState, Mode, Op, Outcome, Pos, Score, Target};
use super::music::{Duration, Event, EventKind, Pitch, TICKS_PER_WHOLE};
use super::notes::{self, Change, Pick};

/// What duration mode enters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Kind {
    #[default]
    Notes,
    /// The key's own chord on each degree.
    Chords,
    /// Rhythmic slashes: the length is all there is to say.
    Rhythms,
}

impl Kind {
    pub const ALL: [Self; 3] = [Self::Notes, Self::Chords, Self::Rhythms];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Notes => "Notes",
            Self::Chords => "Chords",
            Self::Rhythms => "Rhythms",
        }
    }

    /// The line of the bar it goes on.
    #[must_use]
    pub const fn target(self) -> Target {
        match self {
            Self::Chords => Target::Chords,
            Self::Notes | Self::Rhythms => Target::Notes,
        }
    }
}

/// What the seven keys say. What they write is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Names {
    Letters,
    #[default]
    Numbers,
    Roman,
}

impl Names {
    pub const ALL: [Self; 3] = [Self::Letters, Self::Numbers, Self::Roman];

    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Letters => "Letters",
            Self::Numbers => "Numbers",
            Self::Roman => "Roman",
        }
    }
}

const LETTERS: &str = "CDEFGAB";
const NATURAL: [i8; 7] = [0, 2, 4, 5, 7, 9, 11];

/// A key's seven notes from its first, each a letter of its own: F♯ major's
/// seventh is E♯.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale([Pitch; 7]);

impl Default for Scale {
    fn default() -> Self {
        Self::on(Pitch::new('C', 0, 4), NATURAL)
    }
}

impl Scale {
    /// On `tonic`, each degree `steps` semitones above it.
    #[must_use]
    pub fn on(tonic: Pitch, steps: [i8; 7]) -> Self {
        let from = LETTERS.find(tonic.letter).unwrap_or(0);
        Self(std::array::from_fn(|n| {
            let letter = (from + n) % 7;
            let above = NATURAL[letter] - NATURAL[from] - tonic.alter;
            // The accidental that makes the letter the scale's note.
            let alter = (steps[n] - above + 6).rem_euclid(12) - 6;
            Pitch::new(LETTERS.as_bytes()[letter] as char, alter, 4)
        }))
    }

    /// A chart's key's; a scale of other than seven notes is its major.
    #[must_use]
    pub fn of(key: &chord_chart::Key) -> Self {
        let root = key.root();
        let alter = root.accidental.as_ref().map_or(0, Accidental::semitone_offset);
        let steps: Vec<i8> = key.mode.interval_pattern().iter().map(|step| *step as i8).collect();
        let tonic = Pitch::new(root.letter.to_ascii_uppercase(), alter, 4);
        Self::on(tonic, steps.try_into().unwrap_or(NATURAL))
    }

    /// The note on `degree`, 1 to 7, whatever its octave.
    #[must_use]
    pub fn note(&self, degree: u8) -> Pitch {
        self.0[usize::from(degree.clamp(1, 7) - 1)]
    }

    /// The degree `p`'s letter is on, and whether `p` is the scale's note.
    fn degree_of(&self, p: Pitch) -> (u8, bool) {
        let at = self.0.iter().position(|note| note.letter == p.letter).unwrap_or(0);
        (at as u8 + 1, self.0[at].alter == p.alter)
    }

    /// The note on `degree` in the octave closest to `near`, counted in staff
    /// steps: three up or, a fourth step off, down, so there's never a tie.
    /// Accidentals don't count.
    #[must_use]
    pub fn closest(&self, degree: u8, near: Pitch) -> Pitch {
        let note = self.note(degree);
        let up = (note.step() - near.step()).rem_euclid(7);
        let to = Pitch::from_step(near.step() + if up > 3 { up - 7 } else { up });
        Pitch::new(note.letter, note.alter, to.octave)
    }

    /// The quality of the triad on `degree`, as a chart writes it.
    #[must_use]
    pub fn triad(&self, degree: u8) -> &'static str {
        let semitone = |n: u8| {
            let note = self.note((n - 1) % 7 + 1);
            NATURAL[LETTERS.find(note.letter).unwrap_or(0)] + note.alter
        };
        let above = |by: u8| (semitone(degree.clamp(1, 7) + by) - semitone(degree.clamp(1, 7))).rem_euclid(12);
        match (above(2), above(4)) {
            (3, 6) => "dim",
            (3, _) => "m",
            (4, 8) => "aug",
            _ => "",
        }
    }

    /// What the key of `degree` says.
    #[must_use]
    pub fn says(&self, degree: u8, kind: Kind, names: Names) -> String {
        const ROMAN: [&str; 7] = ["I", "II", "III", "IV", "V", "VI", "VII"];
        let triad = self.triad(degree);
        let sign = match triad {
            "dim" => "°",
            "aug" => "+",
            _ => "",
        };
        let minor = if triad == "m" { "m" } else { sign };
        let quality = if kind == Kind::Chords { minor } else { "" };
        match names {
            Names::Numbers => format!("{degree}{quality}"),
            Names::Roman => {
                let numeral = ROMAN[usize::from(degree.clamp(1, 7) - 1)];
                if matches!(triad, "m" | "dim") {
                    format!("{}{sign}", numeral.to_lowercase())
                } else {
                    format!("{numeral}{sign}")
                }
            }
            Names::Letters => {
                let note = self.note(degree);
                let accidental = match note.alter {
                    2.. => "𝄪",
                    1 => "♯",
                    0 => "",
                    -1 => "♭",
                    _ => "♭♭",
                };
                format!("{}{accidental}{quality}", note.letter)
            }
        }
    }
}

/// The scale each of `chart`'s keys is, with the first bar it is in, in
/// order (`changes`: the key changes' bars). A chart that names none is in C.
pub(super) fn scales(chart: &Chart, changes: impl Iterator<Item = (usize, Scale)>) -> Vec<(usize, Scale)> {
    let first = chart.initial_key.as_ref().or(chart.current_key.as_ref()).map(Scale::of);
    let mut all: Vec<_> = std::iter::once((0, first.unwrap_or_default())).chain(changes).collect();
    all.sort_by_key(|(bar, _)| *bar);
    all
}

impl Score {
    /// The scale bar `bar` is in.
    #[must_use]
    pub fn scale_at(&self, bar: usize) -> Scale {
        let last = self.scales.iter().rev().find(|(from, _)| *from <= bar);
        last.map_or_else(Scale::default, |(_, scale)| *scale)
    }

    /// The root `p` as this chart writes it in bar `bar`: its letter, or its
    /// degree in the key there.
    fn root_in(&self, bar: usize, p: Pitch) -> String {
        if self.numbers.is_some() {
            chords::degree(self.scale_at(bar).note(1), p)
        } else {
            super::input::root(p)
        }
    }
}

/// The pitch of a chord's root as written, a letter or a degree of the major
/// scale on `tonic`.
fn root_pitch(root: &str, tonic: Pitch) -> Option<Pitch> {
    let bare = root.trim_matches(['#', 'b']);
    let signs = root.matches('#').count() as i8 - root.matches('b').count() as i8;
    match bare.chars().next()? {
        digit @ '1'..='7' => {
            let note = Scale::on(tonic, NATURAL).note(digit.to_digit(10)? as u8);
            Some(Pitch::new(note.letter, note.alter + signs, 4))
        }
        letter @ 'A'..='G' => Some(Pitch::new(letter, signs, 4)),
        _ => None,
    }
}

impl InputState {
    /// Into duration mode for `kind`, or its keys made for it.
    pub(super) fn enter_by_degree(&mut self, score: &Score, kind: Kind) -> Outcome {
        let was = self.mode;
        self.mode = Mode::NoteName;
        self.by_degree = Some(kind);
        self.rest = false;
        self.repitch = false;
        self.accidental = None;
        if self.target != kind.target() {
            self.target = kind.target();
            self.selected = None;
        }
        if !was.is_input() && score.pitch_before(self.cursor).is_none() {
            self.pitch = score.middle;
        }
        Outcome::default()
    }

    /// The note in hand, which the shaping keys change: the note, slash or
    /// chord entered last or stood on.
    #[must_use]
    pub fn in_hand(&self, score: &Score) -> Option<Pos> {
        let there = match self.target {
            Target::Notes => self
                .selected_event(score)
                .is_some_and(|(bar, i)| score.bars[bar].events[i].kind != EventKind::Rest),
            Target::Chords => self
                .selected_chord(score)
                .is_some_and(|(bar, i)| matches!(score.chords[bar].events[i].slot, Slot::Chord(_))),
        };
        self.selected.filter(|_| there)
    }

    /// What the note in hand is called: its pitch, a chord's symbol as it is
    /// written, or a slash's length. None with nothing in hand.
    #[must_use]
    pub fn hand_name(&self, score: &Score) -> Option<String> {
        if self.target == Target::Chords {
            return self.selected_symbol(score);
        }
        let at = self.selected?;
        let event = notes::drawn(score, at, self.voice, None).and_then(|pick| notes::event_of(score, pick))?;
        match event.kind {
            EventKind::Note(_) => event.notes().last().map(|note| note.name()),
            EventKind::Slash => Some(event.duration.name()),
            EventKind::Rest => None,
        }
    }

    /// `op` as duration mode has it; none: as note input always has.
    pub(super) fn degree_op(&mut self, score: &mut Score, kind: Kind, op: Op) -> Option<Outcome> {
        let hand = self.in_hand(score).is_some();
        let chord = kind == Kind::Chords;
        Some(match op {
            Op::Target(target) if target != kind.target() => {
                self.by_degree = Some(if chord { Kind::Notes } else { Kind::Chords });
                return None;
            }
            Op::Degree { degree, octave } => self.enter_degree(score, kind, degree, octave),
            Op::Shape { degree, quality, sign } if chord => self.enter_shape(score, degree, quality, sign),
            Op::Duration(value) if kind == Kind::Rhythms => {
                self.duration = Duration::new(value);
                self.enter(score, EventKind::Slash)
            }
            Op::Dot if hand && kind == Kind::Rhythms => self.relength(score, Change::Dot),
            Op::Double | Op::Halve if hand => {
                let up = op == Op::Double;
                if chord {
                    self.rescale_on(score, up)
                } else {
                    self.relength(score, Change::Double(up))
                }
            }
            Op::Longer | Op::Shorter if hand && !chord => self.relength(score, Change::ByDot(op == Op::Longer)),
            Op::Diatonic(up) if chord => self.move_root(score, true, |scale, p| step(scale, p, up)),
            Op::Semitone(up) if chord => self.move_root(score, false, |scale, p| half_step(scale, p, up)),
            Op::Octave(_) if chord => Outcome::refuse("A chord symbol has no octave"),
            Op::Diatonic(_) | Op::Semitone(_) | Op::Octave(_) if kind == Kind::Rhythms => Outcome::refuse("A rhythm has no pitch"),
            Op::Delete if chord => self.delete_chord(score),
            // A rest just entered: back on it, before any note goes.
            Op::Delete if !hand && self.selected.is_some_and(|at| at < self.cursor) => {
                self.cursor = self.selected.unwrap_or(self.cursor);
                Outcome::default()
            }
            _ => return None,
        })
    }

    /// How long the next chord is: the length chosen, a whole one from a
    /// bar's start the bar, whatever its meter.
    fn chord_ticks(&self, score: &Score) -> u32 {
        let whole = self.duration.ticks() == TICKS_PER_WHOLE && self.cursor.tick == 0;
        let bar = score.chords.get(self.cursor.bar).map(|bar| bar.length);
        bar.filter(|length| whole && *length > 0).unwrap_or(self.duration.ticks())
    }

    fn enter_degree(&mut self, score: &mut Score, kind: Kind, degree: u8, octave: i8) -> Outcome {
        if !(1..=7).contains(&degree) {
            return Outcome::refuse(format!("A key has seven degrees: there is no {degree}"));
        }
        self.past_the_end(score);
        let bar = self.cursor.bar;
        let scale = score.scale_at(bar);
        match kind {
            Kind::Rhythms => Outcome::refuse("A rhythm has no pitch: choose a length"),
            Kind::Chords => {
                self.enter_shape(score, degree, None, 0)
            }
            Kind::Notes => {
                let mut pitch = scale.closest(degree, score.pitch_before(self.cursor).unwrap_or(score.middle));
                pitch.octave += octave.clamp(-1, 1);
                self.accidental = None;
                self.enter(score, EventKind::Note(pitch))
            }
        }
    }

    /// The chord on `degree` with `quality` (none: the key's own), its root
    /// `sign` half steps from the key's.
    fn enter_shape(&mut self, score: &mut Score, degree: u8, quality: Option<&str>, sign: i8) -> Outcome {
        if !(1..=7).contains(&degree) {
            return Outcome::refuse(format!("A key has seven degrees: there is no {degree}"));
        }
        self.past_the_end(score);
        let bar = self.cursor.bar;
        let scale = score.scale_at(bar);
        let note = scale.note(degree);
        let root = score.root_in(bar, Pitch::new(note.letter, note.alter + sign.clamp(-1, 1), note.octave));
        let chord = format!("{root}{}", quality.unwrap_or_else(|| scale.triad(degree)));
        self.enter_chord_on(score, &chord, self.chord_ticks(score))
    }

    /// The note in hand made as long as `change` says, and the cursor after
    /// it when it was.
    fn relength(&mut self, score: &mut Score, change: Change) -> Outcome {
        let past = self.selected.is_some_and(|at| at < self.cursor);
        let out = match self.pick(score) {
            Some(pick) if notes::tied_on(score, pick) != pick => self.relength_tied(score, pick, change),
            _ => self.touch(score, change),
        };
        if past
            && !out.changed.is_empty()
            && let Some(pick) = self.pick(score)
        {
            self.cursor = notes::end_of(score, pick);
        }
        out
    }

    /// The note at `pick`, tied through others, made as long as `change` says
    /// of all of it.
    fn relength_tied(&mut self, score: &mut Score, pick: Pick, change: Change) -> Outcome {
        let last = notes::tied_on(score, pick);
        let chain: Vec<Pick> = std::iter::successors(Some(pick), |at| notes::beside(score, *at, true))
            .take_while(|at| at.pos() <= last.pos())
            .collect();
        let events = chain.iter().filter_map(|at| notes::event_of(score, *at));
        let length: u32 = events.map(|event| event.duration.ticks()).sum();
        let to = match change {
            Change::Double(true) => length * 2,
            Change::Double(false) => length / 2,
            _ => length + length / 2,
        };
        let (Some(event), &[duration]) = (notes::event_of(score, pick), Duration::split(to).as_slice()) else {
            return Outcome::refuse("It is as long, or as short, as it can be");
        };
        let was = (score.clone(), self.clone());
        let mut touched: Vec<usize> = Vec::new();
        for at in &chain {
            let bar = &mut score.bars[at.bar];
            if let Some(i) = bar.index_at(at.tick) {
                bar.events[i] = Event::rest(bar.events[i].duration);
            }
            touched.push(at.bar);
        }
        self.cursor = pick.pos();
        let mut out = self.enter_event(
            score,
            Event {
                duration,
                tie: false,
                ..event
            },
        );
        if out.changed.is_empty() {
            (*score, *self) = was;
            return out;
        }
        out.changed.extend(touched);
        out.changed.sort_unstable();
        out.changed.dedup();
        out
    }

    /// `chord` entered `ticks` long: over a barline it is written again in
    /// the next bar, tied.
    fn enter_chord_on(&mut self, score: &mut Score, chord: &str, ticks: u32) -> Outcome {
        let chosen = self.duration;
        let mut left = ticks;
        let mut first: Option<Pos> = None;
        let mut out = Outcome::default();
        while left > 0 {
            self.past_the_end(score);
            let at = self.cursor;
            let room = score.chords.get(at.bar).map_or(0, |bar| bar.length.saturating_sub(at.tick));
            let part = if room == 0 { left } else { left.min(room) };
            let Some(value) = Duration::split(part).first().copied() else {
                break;
            };
            self.duration = value;
            let entered = match first {
                None => self.enter_chord(score, &Slot::Chord(chord.to_owned())),
                Some(_) => self.tie_chord(score),
            };
            let done = !entered.changed.is_empty();
            out.short |= entered.short;
            out.refused = entered.refused.or(out.refused);
            for bar in entered.changed {
                if !out.changed.contains(&bar) {
                    out.changed.push(bar);
                }
            }
            if !done {
                break;
            }
            first = first.or(Some(at));
            left -= value.ticks();
        }
        self.duration = chosen;
        if first.is_some() {
            self.selected = first;
        }
        out
    }

    /// The chord in hand's pieces, over all it is held and tied through: each
    /// one's bar, where it starts and how long it is.
    pub(super) fn chord_pieces(&self, score: &Score) -> Vec<(usize, u32, u32)> {
        let Some((mut bar, mut i)) = self.selected_chord(score) else {
            return Vec::new();
        };
        let mut pieces = Vec::new();
        while let Some(line) = score.chords.get(bar).filter(|line| i < line.events.len()) {
            let holds = line.events[i + 1..].iter().take_while(|event| event.slot == Slot::Hold).count();
            let start = line.starts()[i];
            let ticks = line.events[i..=i + holds].iter().map(|event| event.duration.ticks()).sum();
            pieces.push((bar, start, ticks));
            if !line.tied_at.contains(&start) && !line.written.iter().any(|had| had.tied && had.at == start) {
                break;
            }
            i += 1 + holds;
            if i >= line.events.len() {
                (bar, i) = (bar + 1, 0);
            }
        }
        pieces
    }

    /// The chord in hand twice as long, or half.
    fn rescale_on(&mut self, score: &mut Score, up: bool) -> Outcome {
        let (Some(at), Some(chord)) = (self.selected, self.selected_symbol(score)) else {
            return Outcome::refuse("Nothing in hand to change");
        };
        let pieces = self.chord_pieces(score);
        let length: u32 = pieces.iter().map(|(_, _, ticks)| ticks).sum();
        let to = if up { length * 2 } else { length / 2 };
        if to > TICKS_PER_WHOLE || Duration::split(to).len() != 1 {
            return Outcome::refuse("It is as long, or as short, as it can be");
        }
        let was = (score.clone(), self.clone());
        for (bar, start, ticks) in &pieces {
            let line = &mut score.chords[*bar];
            line.overwrite(*start, *ticks, &Slot::Rest);
            line.untie(*start);
        }
        self.cursor = at;
        let mut out = self.enter_chord_on(score, &chord, to);
        if out.changed.is_empty() {
            (*score, *self) = was;
            return out;
        }
        out.changed.extend(pieces.iter().map(|(bar, ..)| *bar));
        out.changed.sort_unstable();
        out.changed.dedup();
        if was.1.cursor <= at {
            self.cursor = was.1.cursor;
        }
        out
    }

    /// The root of the chord in hand moved by `to`, its kind kept (♭ on the 7
    /// of C is B♭dim). Going along the scale (`own`), the key's own chord
    /// goes on as the key's own.
    fn move_root(&mut self, score: &mut Score, own: bool, to: impl Fn(&Scale, Pitch) -> Pitch) -> Outcome {
        let Some((bar, i)) = self.selected_chord(score) else {
            return Outcome::refuse("Nothing in hand to change");
        };
        let Slot::Chord(symbol) = score.chords[bar].events[i].slot.clone() else {
            return Outcome::refuse("No chord there");
        };
        let scale = score.scale_at(bar);
        let moved = chords::parts(&symbol).and_then(|(marks, root, quality, bass)| {
            let had = root_pitch(root, scale.note(1))?;
            let triad = |p: Pitch| match scale.degree_of(p) {
                (degree, true) => Some(scale.triad(degree)),
                _ => None,
            };
            let now = to(&scale, had);
            let quality = match (triad(had), triad(now)) {
                (Some(was), Some(is)) if own && quality == was => is,
                _ => quality,
            };
            Some(format!("{marks}{}{quality}{bass}", score.root_in(bar, now)))
        });
        let Some(moved) = moved else {
            return Outcome::refuse("That chord has no root to move");
        };
        self.rechord_slot(score, Slot::Chord(moved))
    }

    /// The chord in hand made a rest, the cursor back on it; on none, the
    /// one before.
    fn delete_chord(&mut self, score: &mut Score) -> Outcome {
        while self.in_hand(score).is_none() {
            let was = self.cursor;
            self.step_event(score, false);
            if self.cursor == was {
                return Outcome::refuse("There is no chord before it");
            }
        }
        let out = self.rechord_slot(score, Slot::Rest);
        if let Some(at) = self.selected {
            self.cursor = at;
        }
        out
    }
}

/// `p` a step of the scale up or down.
fn step(scale: &Scale, p: Pitch, up: bool) -> Pitch {
    let (degree, _) = scale.degree_of(p);
    scale.note(if up { degree % 7 + 1 } else { (degree + 5) % 7 + 1 })
}

/// `p` a half step up or down: the scale's own note where there is one, else
/// spelled the way it went.
fn half_step(scale: &Scale, p: Pitch, up: bool) -> Pitch {
    let to = p.semitone(up);
    let same = |note: &&Pitch| (note.midi() - to.midi()).rem_euclid(12) == 0;
    scale.0.iter().find(same).copied().unwrap_or(to)
}

#[cfg(test)]
#[path = "degrees/tests.rs"]
mod tests;
