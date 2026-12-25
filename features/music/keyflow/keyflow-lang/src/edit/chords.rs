//! A bar's chord symbols as note input edits them: the chord line of a
//! chord chart, what these charts are first. Each slot is a chord symbol
//! for a length (`F#m_4`), a rest (`r4`), or the chord before held on.

use chord_chart::chart::commands::Command;
use chord_chart::chart::types::{ChordInstance, Measure, RhythmElement};
use chord_chart::chord::ChordRhythm;
use chord_chart::time::{MusicalDuration, TimeSignature};

use super::music::{Duration, TICKS_PER_WHOLE, Value, bar_ticks};

/// What a slot of a bar's chord line holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// A chord symbol, as written (`F#m7`, `!B`, `'C`, `4`): its marks and
    /// its notation (letters, degrees) kept.
    Chord(String),
    /// No chord: a rest.
    Rest,
    /// No chord and nothing drawn (`s4`): a silence left to the melody
    /// written over the bar.
    Space,
    /// The chord before still sounding (the bar starts on it).
    Hold,
}

/// One slot and its length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChordEvent {
    pub slot: Slot,
    pub duration: Duration,
}

/// A bar's chord symbols, one after another, filling the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChordBar {
    pub length: u32,
    pub events: Vec<ChordEvent>,
    /// Why its chords cannot be edited here, when they cannot.
    pub locked: Option<String>,
    /// A beat of its meter, in ticks: what a slash is.
    pub beat: u32,
    /// Its chords and rests as they were written when it was read: a
    /// chord an edit leaves where it was is written back the same way
    /// (`G`, `D ///`, `C_4.`), its commands with it.
    pub written: Vec<Written>,
    /// Written as the bar before again (`%`): written so again while its
    /// chords are as they were read ([`ChordBar::read`]).
    pub simile: bool,
    /// Its events as read.
    pub read: Vec<ChordEvent>,
    /// Where chords entered here start that are tied into what follows
    /// (`Dm_2 ~ Dm_8`), ticks: written `~` after them.
    pub tied_at: Vec<u32>,
}

/// How a chord or rest of a bar was written, as it was read: where it
/// started and for how long (ticks), how its length was spelt, and the
/// commands written before and after it (`!STOP`, `\fermata`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub slot: Slot,
    pub at: u32,
    pub ticks: u32,
    pub spelling: Spelling,
    pub before: String,
    pub after: String,
    /// Tied into what follows (`~`).
    pub tied: bool,
}

/// How a length is spelt in Keyflow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spelling {
    /// Nothing: the chord is the bar (`G`).
    Bare,
    /// Beat slashes (`D ///`, dotted `D //.`).
    Slashes { count: u8, dotted: bool },
    /// A note value (`C_4.`, `r2`).
    Value,
}

/// Whether `rhythm` ties into what follows.
fn tied(rhythm: &ChordRhythm) -> bool {
    match rhythm {
        ChordRhythm::Default => false,
        ChordRhythm::Slashes { tied, .. } => *tied,
        ChordRhythm::Explicit(duration) => duration.tied,
    }
}

/// How `rhythm` spells its length.
fn spelling(rhythm: &ChordRhythm) -> Spelling {
    match rhythm {
        ChordRhythm::Default => Spelling::Bare,
        ChordRhythm::Slashes { count, dotted, .. } => Spelling::Slashes {
            count: *count,
            dotted: *dotted,
        },
        ChordRhythm::Explicit(_) => Spelling::Value,
    }
}

/// The commands written with `chord`, before it and after it, as Keyflow
/// writes them; a mark its token already carries (`>C`, `.C`) not again.
fn commands(chord: &ChordInstance) -> (String, String) {
    let token = &chord.original_token;
    let marks: &str = &token[..token.find(|c: char| c.is_ascii_alphanumeric()).unwrap_or(0)];
    let (mut before, mut after): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    for command in &chord.commands {
        match command {
            Command::Stop => before.push("!STOP"),
            Command::StopGroove => before.push("!STOPGROOVE"),
            Command::StopAfter => after.push("!STOP"),
            Command::StopGrooveAfter => after.push("!STOPGROOVE"),
            Command::Fermata => after.push("\\fermata"),
            Command::Marcato if !marks.contains('^') => after.push("\\marcato"),
            Command::Accent if !marks.contains('>') => after.push("\\accent"),
            Command::Staccato if !marks.contains('.') => after.push("\\staccato"),
            Command::Marcato | Command::Accent | Command::Staccato | Command::AccentOnPush => {}
        }
    }
    (before.join(" "), after.join(" "))
}

/// `after`, the commands written after a chord, without those the token of
/// `slot` says itself (`>C`).
fn commands_beside(slot: &Slot, after: &str) -> String {
    let marks = match slot {
        Slot::Chord(token) => parts(token).map_or("", |p| p.0),
        _ => "",
    };
    let said = |command: &str| match command {
        "\\marcato" => marks.contains('^'),
        "\\accent" => marks.contains('>'),
        "\\staccato" => marks.contains('.'),
        _ => false,
    };
    after.split(' ').filter(|command| !said(command)).collect::<Vec<_>>().join(" ")
}

/// `measure`'s chords as its text has them: a section's first chord, when
/// it's pushed, is read with a silence before it that isn't written.
#[must_use]
pub fn written(measure: &Measure) -> &[ChordInstance] {
    match measure.chords.as_slice() {
        [silence, first, ..] if silence.original_token == "s" && matches!(first.push_pull, Some((true, _))) => &measure.chords[1..],
        chords => chords,
    }
}

/// How far before the beat it is written on `c` sounds: an eighth for one
/// apostrophe, a sixteenth for two, a thirty-second for three; below 0, how
/// far after it, for a pulled chord. None for a chord on its beat, or moved
/// by a tuplet's value.
fn push_ticks(c: &ChordInstance) -> i64 {
    use chord_chart::chord::PushPullBase;
    match &c.push_pull {
        Some((push, amount)) if matches!(amount.base, PushPullBase::Standard) => {
            let ticks = i64::from(TICKS_PER_WHOLE >> (2 + u32::from(amount.level.min(3))));
            if *push { ticks } else { -ticks }
        }
        _ => 0,
    }
}

/// Ticks of `d` (beats as the measure counts them) in `time`.
pub(super) fn ticks_of(d: &MusicalDuration, time: (u8, u8)) -> u32 {
    use chord_chart::time::MusicalPositionExt as _;
    let sig = TimeSignature::new(u32::from(time.0), u32::from(time.1));
    let beats = d.to_beats(sig);
    ticks_near(beats / f64::from(time.1.max(1)))
}

/// `wholes` of a whole note in ticks: the nearest value a chord symbol is
/// written with (down to a 128th's triplet), as the parser's own fractions of
/// a beat are rounded.
pub(super) fn ticks_near(wholes: f64) -> u32 {
    const FINEST: u32 = 384;
    (wholes * f64::from(FINEST)).round() as u32 * (TICKS_PER_WHOLE / FINEST)
}

impl ChordBar {
    /// A bar of `(numerator, denominator)` with no chord: a rest.
    #[must_use]
    pub fn empty(time: (u8, u8)) -> Self {
        let length = bar_ticks(time);
        Self {
            length,
            events: Duration::split(length)
                .into_iter()
                .map(|d| ChordEvent {
                    slot: Slot::Rest,
                    duration: d,
                })
                .collect(),
            locked: None,
            beat: TICKS_PER_WHOLE / u32::from(time.1.max(1)),
            written: Vec::new(),
            simile: false,
            tied_at: Vec::new(),
            read: Vec::new(),
        }
    }

    /// `measure`'s chord line.
    #[must_use]
    pub fn from_measure(measure: &Measure) -> Self {
        let time = measure.time_signature;
        let length = bar_ticks(time);
        let chords = written(measure);
        let mut bar = Self {
            length,
            events: Vec::new(),
            locked: None,
            beat: TICKS_PER_WHOLE / u32::from(time.1.max(1)),
            written: Vec::new(),
            // Under a sign for several bars a bar has no `%` of its own.
            simile: measure.simile && measure.simile_run.is_none(),
            tied_at: Vec::new(),
            read: Vec::new(),
        };
        // How each was written: its spelling, its commands, its tie.
        let mut how: Vec<(Spelling, String, String, bool)> = Vec::new();
        let mut slots: Vec<(Slot, u32)> = Vec::new();
        // Its rhythm, when written, if it fills the bar (`C / / /` keeps its
        // chord at three beats there): else its chords by where they start.
        // A rest at its end gives its time to a chord pushed from the next
        // bar (`C // r2 | 'G`): it is written as long as it was.
        let meter = TimeSignature::new(u32::from(time.0), u32::from(time.1));
        let last = measure.rhythm_elements.len().saturating_sub(1);
        let filled = measure.rhythm_elements.iter().map(|r| ticks_of(r.duration(), time)).sum::<u32>() == length;
        let lasts = |i: usize, element: &RhythmElement| match element {
            RhythmElement::Rest(rest) if i == last && !filled => ticks_of(&rest.rhythm.to_duration(meter), time),
            RhythmElement::Space(space) if i == last && !filled => ticks_of(&space.rhythm.to_duration(meter), time),
            element => ticks_of(element.duration(), time),
        };
        let elements = || measure.rhythm_elements.iter().enumerate();
        let rhythm_fills = !measure.rhythm_elements.is_empty()
            && elements().map(|(i, element)| lasts(i, element)).sum::<u32>() == length
            // A pushed chord's rhythm reads its length from where it is
            // written; where it sounds is its place.
            && !chords.iter().any(|c| c.push_pull.is_some());
        if !rhythm_fills {
            // A chord sounds until the next one: each lasts from where it
            // starts to where the next starts (the last, to the barline).
            // Each chord where it is written: a pushed one (`'G`) sounds an
            // eighth or a sixteenth before that, and its mark pushes it
            // again when the bar is read back; one pushed onto the downbeat
            // sounds in the bar before, and is this bar's first. A pulled one
            // (`G'`) sounds that much after.
            let starts: Vec<u32> = chords
                .iter()
                .map(|c| {
                    let sounds = i64::from(ticks_of(&c.position.total_duration, time));
                    u32::try_from((sounds + push_ticks(c)).rem_euclid(i64::from(length.max(1)))).unwrap_or(0)
                })
                .collect();
            if starts.windows(2).any(|w| w[1] <= w[0]) {
                bar.locked = Some("its chords are not one after another".to_owned());
                return bar;
            }
            // A bar that opens with a rest (`r4 1 // '37 /`): rest, not the
            // chord before held on, up to its first chord.
            let opens_on_rest = matches!(measure.rhythm_elements.first(), Some(RhythmElement::Rest(_)));
            if let Some(&first) = starts.first()
                && first > 0
            {
                slots.push((if opens_on_rest { Slot::Rest } else { Slot::Hold }, first));
            }
            if starts.first().is_some_and(|first| *first > 0) {
                how.push((Spelling::Value, String::new(), String::new(), false));
            }
            // A rest between two chords (`1 // r4 '37 /`, the push taking
            // its eighth from it): the chord before stops where it starts.
            let rests: Vec<u32> = measure
                .rhythm_elements
                .iter()
                .filter_map(|r| match r {
                    RhythmElement::Rest(rest) => Some(ticks_of(&rest.position.total_duration, time) % length.max(1)),
                    RhythmElement::Chord(_) | RhythmElement::Space(_) => None,
                })
                .collect();
            for (i, c) in chords.iter().enumerate() {
                let end = starts.get(i + 1).copied().unwrap_or(length);
                let stops = rests.iter().copied().find(|r| *r > starts[i] && *r < end).unwrap_or(end);
                slots.push((Slot::Chord(token(&c.original_token)), stops - starts[i]));
                let (before, after) = commands(c);
                how.push((spelling(&c.rhythm), before, after, tied(&c.rhythm)));
                if stops < end {
                    slots.push((Slot::Rest, end - stops));
                    how.push((Spelling::Value, String::new(), String::new(), false));
                }
            }
            if chords.is_empty() {
                slots.push((if opens_on_rest { Slot::Rest } else { Slot::Hold }, length));
                how.push((Spelling::Value, String::new(), String::new(), false));
            }
        } else {
            for (i, element) in elements() {
                match element {
                    RhythmElement::Chord(c) => {
                        slots.push((Slot::Chord(token(&c.original_token)), ticks_of(&c.duration, time)));
                        let (before, after) = commands(c);
                        how.push((spelling(&c.rhythm), before, after, tied(&c.rhythm)));
                    }
                    RhythmElement::Rest(r) => {
                        slots.push((Slot::Rest, lasts(i, element)));
                        let held = if r.fermata { "\\fermata" } else { "" };
                        how.push((Spelling::Value, String::new(), held.to_owned(), false));
                    }
                    RhythmElement::Space(_) => {
                        slots.push((Slot::Space, lasts(i, element)));
                        how.push((Spelling::Value, String::new(), String::new(), false));
                    }
                }
            }
        }
        let total: u32 = slots.iter().map(|s| s.1).sum();
        if total != length {
            bar.locked = Some("its chords do not fill it exactly".to_owned());
            return bar;
        }
        let mut at = 0;
        for ((slot, ticks), (spelt, before, after, tie)) in slots.iter().zip(how) {
            bar.written.push(Written {
                slot: slot.clone(),
                at,
                ticks: *ticks,
                spelling: spelt,
                before,
                after,
                tied: tie,
            });
            at += ticks;
        }
        for (slot, len) in slots.into_iter().filter(|s| s.1 > 0) {
            let parts = Duration::split(len);
            // One value, or one triplet's (`Am_4t`).
            let one = match parts.as_slice() {
                [d] => Some(*d),
                _ => Value::ALL.into_iter().map(Duration::triplet).find(|d| d.ticks() == len),
            };
            let Some(duration) = one else {
                // A chord too: struck once and held on over the rest of it
                // (a 7/8 or 5/4 bar of one chord).
                if matches!(slot, Slot::Chord(_)) && parts.iter().map(|d| d.ticks()).sum::<u32>() == len {
                    let held = std::iter::once(slot.clone()).chain(std::iter::repeat(Slot::Hold));
                    bar.events
                        .extend(held.zip(parts).map(|(slot, duration)| ChordEvent { slot, duration }));
                    continue;
                }
                // A rest, or a chord held on, of no one value (a 5/4 bar's
                // `r1`): one after another, as many as it takes.
                if matches!(slot, Slot::Rest | Slot::Hold) {
                    bar.events.extend(parts.into_iter().map(|duration| ChordEvent {
                        slot: slot.clone(),
                        duration,
                    }));
                    continue;
                }
                bar.locked = Some("a chord in it lasts no single note value".to_owned());
                return bar;
            };
            bar.events.push(ChordEvent { slot, duration });
        }
        bar.read = bar.events.clone();
        bar
    }

    /// Where each slot starts.
    #[must_use]
    pub fn starts(&self) -> Vec<u32> {
        let mut at = 0;
        self.events
            .iter()
            .map(|e| {
                let s = at;
                at += e.duration.ticks();
                s
            })
            .collect()
    }

    /// The chord starting at `start` no longer tied to the next.
    pub(super) fn untie(&mut self, start: u32) {
        self.tied_at.retain(|tied| *tied != start);
        self.written.retain(|had| had.at != start);
    }

    /// The slot sounding at `tick`.
    #[must_use]
    pub fn index_at(&self, tick: u32) -> Option<usize> {
        self.starts()
            .iter()
            .zip(&self.events)
            .position(|(s, e)| tick >= *s && tick < s + e.duration.ticks())
    }

    /// `slot` over `[at, at + len)`, overwriting; what is left of a cut
    /// chord keeps sounding (`Hold`), of a cut rest stays rest. Returns the
    /// index of the new slot's first value.
    pub fn overwrite(&mut self, at: u32, len: u32, slot: &Slot) -> usize {
        let end = at + len;
        let mut out: Vec<ChordEvent> = Vec::new();
        let mut first = None;
        let mut tick = 0;
        let fill = |ticks: u32, what: Slot| {
            Duration::split(ticks).into_iter().map(move |d| ChordEvent {
                slot: what.clone(),
                duration: d,
            })
        };
        let new = |out: &mut Vec<ChordEvent>, first: &mut Option<usize>| {
            if first.is_none() {
                *first = Some(out.len());
                // A chord over a length no one value has: the chord, then
                // held; a triplet's value is one.
                let triplet = Value::ALL.into_iter().map(Duration::triplet).find(|d| d.ticks() == len);
                let mut parts = triplet.map_or_else(|| Duration::split(len), |d| vec![d]).into_iter();
                if let Some(d) = parts.next() {
                    out.push(ChordEvent {
                        slot: slot.clone(),
                        duration: d,
                    });
                }
                let after = if matches!(slot, Slot::Rest) { Slot::Rest } else { Slot::Hold };
                out.extend(parts.map(|d| ChordEvent {
                    slot: after.clone(),
                    duration: d,
                }));
            }
        };
        for e in &self.events {
            let (s, t) = (tick, tick + e.duration.ticks());
            tick = t;
            if t <= at || s >= end {
                if s >= end {
                    new(&mut out, &mut first);
                }
                out.push(e.clone());
                continue;
            }
            if s < at {
                out.extend(fill(at - s, e.slot.clone()));
            }
            new(&mut out, &mut first);
            if t > end {
                let rest = if matches!(e.slot, Slot::Rest) { Slot::Rest } else { Slot::Hold };
                out.extend(fill(t - end, rest));
            }
        }
        new(&mut out, &mut first);
        self.events = out;
        first.unwrap_or(0)
    }

    /// The bar's chord line as Keyflow writes it (`F#m_4 B_4 E_2`), or why
    /// it cannot be: a bar that starts on the chord before has no token
    /// that says so alone.
    ///
    /// # Errors
    /// A held slot.
    pub fn to_text(&self) -> Result<String, String> {
        // A `%` bar its edit left as it was: `%` still.
        if self.simile && !self.read.is_empty() && self.events == self.read {
            return Ok("%".to_owned());
        }
        // A held slot lengthens the chord (or rest) before it: a chord
        // sounds until the next one.
        let mut runs: Vec<(Slot, u32)> = Vec::new();
        for e in &self.events {
            match (&e.slot, runs.last_mut()) {
                (Slot::Hold, Some(last)) => last.1 += e.duration.ticks(),
                (Slot::Hold, None) => {
                    return Err("this bar starts on the chord before it, which cannot be written alone yet".to_owned());
                }
                (slot, _) => runs.push((slot.clone(), e.duration.ticks())),
            }
        }
        let alone = runs.len() == 1;
        // The bar's own style, for a chord written anew: note values where
        // its chords were written in them, else slashes.
        let in_values = self
            .written
            .iter()
            .any(|w| matches!(w.slot, Slot::Chord(_)) && w.spelling == Spelling::Value)
            && !self.written.iter().any(|w| matches!(w.spelling, Spelling::Slashes { .. }));
        // A bar with hits (a length off the beat: `Dm_8`) writes its new
        // chords in note values, as the charts write such bars (`Dm_2 ~
        // Dm_8 >C_8`); a chord still where it was, shortened, keeps its
        // slashes (`Gb // >Gb_8`).
        let hits = self.beat > 0 && runs.iter().any(|(_, ticks)| ticks % self.beat != 0);
        // Rests side by side are one silence, written on the beat grid
        // (`r2 r2` is `r1`; a 5/4 bar's after a quarter, `r2. r4`). One held
        // by a fermata stays by itself.
        let held = |at: u32| {
            self.written
                .iter()
                .find(|w| w.slot == Slot::Rest && w.at == at && !w.after.is_empty())
        };
        let mut written: Vec<(Slot, u32)> = Vec::new();
        let (mut start, mut here, mut last_held) = (0, 0, false);
        for (slot, ticks) in runs {
            let is_held = slot == Slot::Rest && held(here).is_some();
            here += ticks;
            match written.last_mut() {
                Some(last) if matches!(slot, Slot::Rest | Slot::Space) && last.0 == slot && !is_held && !last_held => last.1 += ticks,
                _ => written.push((slot, ticks)),
            }
            last_held = is_held;
        }
        let runs: Vec<(Slot, u32)> = written
            .into_iter()
            .flat_map(|(slot, ticks)| {
                let at = start;
                start += ticks;
                match slot {
                    Slot::Rest | Slot::Space => Duration::split_from(at, ticks, self.beat, self.length)
                        .into_iter()
                        .map(|d| (slot.clone(), d.ticks()))
                        .collect(),
                    slot => vec![(slot, ticks)],
                }
            })
            .collect();
        let mut out: Vec<String> = Vec::new();
        let mut at = 0;
        for (slot, ticks) in runs {
            let was = self.written.iter().find(|w| w.slot == slot && w.at == at && w.ticks == ticks);
            let slashed_before = self
                .written
                .iter()
                .any(|w| w.slot == slot && w.at == at && matches!(w.spelling, Spelling::Bare | Spelling::Slashes { .. }));
            at += ticks;
            // As it was written, when it's where it was; else as Keyflow
            // writes a chart: the chord alone bare, whole beats in
            // slashes (note values in a bar written in them), a note
            // value for the rest.
            // Tied into a hit (`Dm_2 ~ Dm_8`): in its note value, as the
            // charts tie (a slashed chord isn't tied).
            let tied_on = was.is_some_and(|w| w.tied) || self.tied_at.contains(&(at - ticks));
            let spelt = match (was, &slot) {
                (was, Slot::Chord(_))
                    if tied_on
                        && (hits || was.is_some_and(|w| matches!(w.spelling, Spelling::Slashes { .. })))
                        && Duration::split(ticks).len() == 1 =>
                {
                    Spelling::Value
                }
                (Some(was), _) => was.spelling,
                (None, Slot::Chord(_)) if alone && ticks == self.length => Spelling::Bare,
                (None, Slot::Chord(_))
                    if (slashed_before || !(in_values || hits)) && self.beat > 0 && ticks % self.beat == 0 && ticks / self.beat <= 16 =>
                {
                    Spelling::Slashes {
                        count: u8::try_from(ticks / self.beat).unwrap_or(1),
                        dotted: false,
                    }
                }
                (None, _) => Spelling::Value,
            };
            let length = match spelt {
                Spelling::Bare => String::new(),
                Spelling::Slashes { count, dotted } => format!(" {}{}", "/".repeat(usize::from(count)), if dotted { "." } else { "" }),
                Spelling::Value => {
                    let parts = Duration::split(ticks);
                    if parts.iter().any(|d| d.value == Value::SixtyFourth) {
                        return Err("a chord or a rest beside it would be shorter than a thirty-second".to_owned());
                    }
                    match (
                        parts.as_slice(),
                        Value::ALL.into_iter().find(|v| Duration::triplet(*v).ticks() == ticks),
                    ) {
                        ([d], _) => format!("{}{}", d.value.lilypond(), ".".repeat(usize::from(d.dots))),
                        // A triplet's value: `_4t`.
                        (_, Some(v)) => format!("{}t", v.lilypond()),
                        _ => return Err("a chord in it would last no single note value".to_owned()),
                    }
                }
            };
            // A silence: a rest, or a space not drawn.
            let silence = if slot == Slot::Space { "s" } else { "r" };
            let written = match (&slot, spelt) {
                // A pull after the length: `G'_4` is pulled by a quarter.
                (Slot::Chord(t), Spelling::Value) => {
                    let (chord, pull) = t.split_at(t.len() - pull_of(t));
                    format!("{chord}_{length}{pull}")
                }
                (Slot::Chord(t), _) => format!("{t}{length}"),
                (_, Spelling::Bare) => silence.to_owned(),
                (_, Spelling::Slashes { .. }) => format!(
                    "{silence}{}",
                    Duration::split(ticks).first().map_or(String::new(), |d| format!(
                        "{}{}",
                        d.value.lilypond(),
                        ".".repeat(usize::from(d.dots))
                    ))
                ),
                (_, Spelling::Value) => format!("{silence}{length}"),
            };
            let was_held = was.or_else(|| held(at - ticks).filter(|_| slot == Slot::Rest));
            // Another chord in the place of one keeps what was written on it.
            let here = was_held.or_else(|| {
                let chord = |slot: &Slot| matches!(slot, Slot::Chord(_));
                self.written.iter().find(|w| w.at == at - ticks && chord(&w.slot) && chord(&slot))
            });
            let (before, after) = here.map_or(("", String::new()), |w| (w.before.as_str(), commands_beside(&slot, &w.after)));
            let after = after.as_str();
            let tie = if was.is_some_and(|w| w.tied) || self.tied_at.contains(&(at - ticks)) {
                "~"
            } else {
                ""
            };
            let words: Vec<&str> = [before, written.as_str(), tie, after]
                .into_iter()
                .filter(|w| !w.is_empty())
                .collect();
            out.push(words.join(" "));
        }
        Ok(out.join(" "))
    }

    /// The bar as its written text would read back: held slots folded into
    /// the chord before them (what [`ChordBar::to_text`] writes), and rests
    /// side by side into one (it may write them as one).
    #[must_use]
    pub fn folded(&self) -> Vec<(Slot, u32)> {
        let mut runs: Vec<(Slot, u32)> = Vec::new();
        for e in &self.events {
            match (&e.slot, runs.last_mut()) {
                (Slot::Hold, Some(last)) => last.1 += e.duration.ticks(),
                (Slot::Rest | Slot::Space, Some(last)) if last.0 == e.slot => last.1 += e.duration.ticks(),
                (slot, _) => runs.push((slot.clone(), e.duration.ticks())),
            }
        }
        runs
    }
}

/// Whether `bars`' chords are written in numbers (`1maj7`, `6m`, `b7`):
/// more of them by degree than by letter.
#[must_use]
pub fn written_in_numbers(bars: &[ChordBar]) -> bool {
    let (mut degrees, mut letters) = (0, 0);
    for event in bars.iter().flat_map(|bar| &bar.events) {
        if let Slot::Chord(token) = &event.slot
            && let Some((_, root, _, _)) = parts(token)
        {
            if root.chars().any(|c| c.is_ascii_digit()) {
                degrees += 1;
            } else {
                letters += 1;
            }
        }
    }
    degrees > letters
}

/// `p` as a degree of the major scale on `tonic`, flat or sharp where
/// it isn't the scale's: in E, `C#` is `6`, `D` is `b7`, `G` is `b3`.
#[must_use]
pub fn degree(tonic: super::music::Pitch, p: super::music::Pitch) -> String {
    const LETTERS: &str = "CDEFGAB";
    const SEMITONES: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];
    let index = |letter: char| LETTERS.find(letter.to_ascii_uppercase()).unwrap_or(0);
    let (from, to) = (index(tonic.letter), index(p.letter));
    let step = (to + 7 - from) % 7;
    let semis = |i: usize, alter: i8| SEMITONES[i] + i32::from(alter);
    let actual = (semis(to, p.alter) - semis(from, tonic.alter)).rem_euclid(12);
    let mut off = actual - SEMITONES[step];
    if off > 6 {
        off -= 12;
    } else if off < -6 {
        off += 12;
    }
    let sign = match off {
        o if o < 0 => "b".repeat(o.unsigned_abs() as usize),
        o => "#".repeat(o as usize),
    };
    format!("{sign}{}", step + 1)
}

/// A chord token without its written length: `F#m_4` → `F#m`.
fn token(original: &str) -> String {
    let bare = original.split('_').next().unwrap_or(original);
    // A pull is written after the length (`G_4'`), and is the chord's own.
    let pull = if bare.len() < original.len() {
        "'".repeat(pull_of(original))
    } else {
        String::new()
    };
    // A degree and a seventh written together (`37`) are read split
    // (`3:7`): written back as they're written.
    let marks = bare.len() - bare.trim_start_matches(['>', '.', '\'', '!', '^']).len();
    let (front, rest) = bare.split_at(marks);
    let degree = rest.len()
        - rest
            .trim_start_matches(['b', '#'])
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    let accidentals = rest.len() - rest.trim_start_matches(['b', '#']).len();
    match rest[degree..].strip_prefix(':') {
        Some(after) if degree > accidentals && after.starts_with(|c: char| c.is_ascii_digit()) => {
            format!("{front}{}{after}{pull}", &rest[..degree])
        }
        _ => format!("{bare}{pull}"),
    }
}

/// `token`'s root, and its bass, moved a semitone (`up`: spelled with
/// sharps), its marks (`!`, `>`, `'`) and quality kept: `!F#m7/E` →
/// `!Gm7/F`. `None` for a token whose root is not a letter (a degree).
#[must_use]
pub fn transpose(token: &str, up: bool) -> Option<String> {
    let front = token.find(|c: char| c.is_ascii_alphanumeric())?;
    if token[front..]
        .trim_start_matches(['b', '#'])
        .starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    if let Some((chord, bass)) = token.split_once('/')
        && let Some(bass) = transpose(bass, up)
    {
        return Some(format!("{}/{bass}", transpose(chord, up)?));
    }
    let marks_len = token.char_indices().find(|(_, c)| c.is_ascii_alphabetic()).map(|(i, _)| i)?;
    let (marks, rest) = token.split_at(marks_len);
    let mut chars = rest.chars();
    let letter = chars.next()?.to_ascii_uppercase();
    if !('A'..='G').contains(&letter) {
        return None;
    }
    let after: String = chars.collect();
    let (alter, quality) = if let Some(q) = after.strip_prefix('#') {
        (1, q)
    } else if let Some(q) = after.strip_prefix('b') {
        (-1, q)
    } else {
        (0, after.as_str())
    };
    let p = super::music::Pitch::new(letter, alter, 4).semitone(up);
    let acc = match p.alter {
        1 => "#",
        -1 => "b",
        _ => "",
    };
    Some(format!("{marks}{}{acc}{quality}", p.letter))
}

/// A chord token's parts: its marks (`!`, `>`, `'`, `.`), its root (`F#`,
/// `Bb`, a degree `6`, `b7`), its quality (`m7`, `sus4`, empty for a major
/// triad) and its bass (`/A`, empty). `None` when it has no root.
#[must_use]
pub fn parts(token: &str) -> Option<(&str, &str, &str, &str)> {
    let start = token.find(|c: char| c.is_ascii_alphanumeric())?;
    // A degree written flat or sharp (`b7`, `#4`) starts at its accidental.
    let start = if token[..start].ends_with('#') { start - 1 } else { start };
    let (marks, rest) = token.split_at(start);
    let mut end = 0;
    let bytes = rest.as_bytes();
    if bytes.first().is_some_and(|c| matches!(c, b'A'..=b'G')) {
        end = 1;
        while bytes.get(end).is_some_and(|c| matches!(c, b'#' | b'b')) {
            end += 1;
        }
    } else {
        while bytes.get(end).is_some_and(|c| matches!(c, b'#' | b'b')) {
            end += 1;
        }
        // A degree is one digit: `37` is the 3 with a seventh.
        if !rest[end..].starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        end += 1;
    }
    let (root, after) = rest.split_at(end);
    let (quality, bass) = after.find('/').map_or((after, ""), |i| after.split_at(i));
    Some((marks, root, quality, bass))
}

/// The qualities Alt+↑ and Alt+↓ step through, in order.
pub const QUALITIES: &[&str] = &["", "m", "7", "m7", "maj7", "sus4", "sus2", "6", "m6", "9", "add9", "dim", "aug"];

/// `token` with its quality the next (or, not `up`, the previous) of
/// [`QUALITIES`], its root, bass and marks kept: `G` → `Gm` → `G7`. A
/// quality not in the list goes to the first or the last. `None` for a
/// token with no root.
#[must_use]
pub fn step_quality(token: &str, up: bool) -> Option<String> {
    let (token, pull) = token.split_at(token.len() - pull_of(token));
    let (marks, root, quality, bass) = parts(token)?;
    let n = QUALITIES.len();
    let next = match QUALITIES.iter().position(|q| *q == quality) {
        Some(i) if up => (i + 1) % n,
        Some(i) => (i + n - 1) % n,
        None if up => 0,
        None => n - 1,
    };
    Some(format!("{marks}{root}{}{bass}{pull}", QUALITIES[next]))
}

/// The symbol typed for a chord, its marks kept from `old` when it writes
/// none of its own (a pushed `'G` retyped as `Gsus4` stays pushed, a pulled
/// `G'` pulled).
#[must_use]
pub fn retyped(old: &str, typed: &str) -> String {
    let typed = typed.trim();
    let typed_marks = parts(typed).map_or("", |p| p.0);
    match parts(old) {
        Some((marks, ..)) if typed_marks.is_empty() && pull_of(typed) == 0 => format!("{marks}{typed}{}", "'".repeat(pull_of(old))),
        _ => typed.to_owned(),
    }
}

/// `token` with its quality made `quality`, its root, bass and marks kept
/// (a palette's quality cell: `'F#m7/A` made `maj7` is `'F#maj7/A`). `None`
/// for a token with no root.
#[must_use]
pub fn with_quality(token: &str, quality: &str) -> Option<String> {
    let (token, pull) = token.split_at(token.len() - pull_of(token));
    let (marks, root, _, bass) = parts(token)?;
    Some(format!("{marks}{root}{quality}{bass}{pull}"))
}

/// The marks a chord symbol is written with before its root: an accent,
/// a staccato, and a push an eighth or a sixteenth early.
pub const MARKS: &[&str] = &[">", ".", "'", "''"];

/// `token` with `mark` (one of [`MARKS`]) put on, or taken off when it is
/// on already: a palette's articulation cell. A chord is pushed once, so
/// an eighth's push replaces a sixteenth's and the other way round.
/// `None` for a token with no root, or a mark that is not one of these.
#[must_use]
pub fn with_mark(token: &str, mark: &str) -> Option<String> {
    if !MARKS.contains(&mark) {
        return None;
    }
    let (marks, root, quality, bass) = parts(token)?;
    let accent = marks.contains('>');
    let staccato = marks.contains('.');
    let push = marks.chars().filter(|c| *c == '\'').count();
    // Anything else written before the root (`!`), kept as it is.
    let other: String = marks.chars().filter(|c| !matches!(c, '>' | '.' | '\'')).collect();
    let (accent, staccato, push) = match mark {
        ">" => (!accent, staccato, push),
        "." => (accent, !staccato, push),
        _ => {
            let wanted = mark.len();
            (accent, staccato, if push == wanted { 0 } else { wanted })
        }
    };
    Some(format!(
        "{other}{}{}{}{root}{quality}{bass}",
        if accent { ">" } else { "" },
        if staccato { "." } else { "" },
        "'".repeat(push),
    ))
}

/// How many `'` `token` is pushed by: one an eighth early, two a sixteenth.
/// A push by a tuplet's value (`'tC`) counts as one.
#[must_use]
pub fn push_of(token: &str) -> usize {
    parts(token).map_or_else(|| usize::from(token.starts_with('\'')), |(marks, ..)| marks.matches('\'').count())
}

/// How many `'` `token` is pulled by, written after it: one an eighth late,
/// two a sixteenth.
#[must_use]
pub fn pull_of(token: &str) -> usize {
    token.len() - token.trim_end_matches('\'').len()
}

/// `token` pulled by `quotes` `'`, in the place of the push or pull it has.
#[must_use]
pub fn with_pull(token: &str, quotes: usize) -> String {
    format!("{}{}", with_push(token, 0), "'".repeat(quotes))
}

/// `token` pushed by `quotes` `'` (none: on its beat), in the place of the
/// push or pull it has, its other marks kept: `>G` is `>'G`.
#[must_use]
pub fn with_push(token: &str, quotes: usize) -> String {
    let token = token.trim_end_matches('\'');
    let marks = parts(token).map_or_else(|| token.len() - token.trim_start_matches('\'').len(), |(marks, ..)| marks.len());
    let (marks, chord) = token.split_at(marks);
    format!("{}{}{chord}", marks.replace('\'', ""), "'".repeat(quotes))
}

/// How `measure`'s chords were read, beat by beat, in the words a
/// musician checks a typed bar against: `Em7 1 beat, A7 3 beats`. A beat is
/// the meter's (a quarter in 4/4); a part of one is written as a fraction
/// (`1½ beats`). `None` for a bar whose chords cannot be told apart.
#[must_use]
pub fn beats_read(measure: &Measure) -> Option<String> {
    let bar = ChordBar::from_measure(measure);
    if bar.locked.is_some() {
        return None;
    }
    let beat = TICKS_PER_WHOLE / u32::from(measure.time_signature.1.max(1));
    let beats = |ticks: u32| -> String {
        let whole = ticks / beat;
        let part = match (ticks % beat) * 4 / beat.max(1) {
            1 => "¼",
            2 => "½",
            3 => "¾",
            _ => "",
        };
        let n = if whole == 0 && !part.is_empty() {
            part.to_owned()
        } else {
            format!("{whole}{part}")
        };
        let one = whole == 1 && part.is_empty();
        format!("{n} beat{}", if one { "" } else { "s" })
    };
    let parts: Vec<String> = bar
        .folded()
        .iter()
        .map(|(slot, ticks)| match slot {
            Slot::Chord(t) => format!("{t} {}", beats(*ticks)),
            Slot::Rest => format!("no chord {}", beats(*ticks)),
            Slot::Space => format!("no chord, not drawn, {}", beats(*ticks)),
            Slot::Hold => format!("the chord before {}", beats(*ticks)),
        })
        .collect();
    Some(parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A quarter.
    const BEAT: u32 = TICKS_PER_WHOLE / 4;

    #[test]
    fn a_bar_s_chords_are_read_back_beat_by_beat() {
        // `/` is a beat and the chord itself none: `Em7 / A7 /` is one beat
        // and the three left, as Keyflow reads it; `Em7 // A7 //` is two each.
        let read = |text: &str| {
            let chart = parse_chart(&format!("T - A\n4/4\n\nVS 1\n{text}\n")).unwrap();
            beats_read(&chart.sections[0].measures()[0]).unwrap()
        };
        assert_eq!(read("Em7 / A7 /"), "Em7 1 beat, A7 3 beats");
        assert_eq!(read("Em7 // A7 //"), "Em7 2 beats, A7 2 beats");
        assert_eq!(read("Dmaj7"), "Dmaj7 4 beats");
        assert_eq!(read("C_4. G_8 F_2"), "C 1½ beats, G ½ beats, F 2 beats");
    }

    #[test]
    fn a_rest_before_a_pushed_chord_is_read_as_a_rest() {
        let read = |text: &str| {
            let chart = parse_chart(&format!("T - A\n#E 4/4\n\nVS 1\n{text}\n")).unwrap();
            let bar = ChordBar::from_measure(&chart.sections[0].measures()[0]);
            (bar.folded(), bar.to_text())
        };
        let chord = |t: &str, beats: u32| (Slot::Chord(t.to_owned()), beats * BEAT);
        let rest = |beats: u32| (Slot::Rest, beats * BEAT);
        assert_eq!(
            read("1 / 1 / r4 '37 /"),
            (
                vec![chord("1", 1), chord("1", 1), rest(1), chord("'37", 1)],
                Ok("1 / 1 / r4 '37 /".to_owned())
            )
        );
        assert_eq!(
            read("1_2 r4 '37_4"),
            (vec![chord("1", 2), rest(1), chord("'37", 1)], Ok("1_2 r4 '37_4".to_owned()))
        );
    }

    #[test]
    fn rests_are_written_on_the_beat() {
        let mut bar = ChordBar::empty((5, 4));
        bar.overwrite(0, BEAT * 3 / 4, &Slot::Chord("6".into()));
        bar.overwrite(0, BEAT * 3 / 4, &Slot::Rest);
        assert_eq!(bar.to_text().as_deref(), Ok("r2. r2"), "a 5/4 bar's silence, as 3+2");
        let mut bar = ChordBar::empty((4, 4));
        bar.overwrite(0, BEAT, &Slot::Chord("G".into()));
        assert_eq!(bar.to_text().as_deref(), Ok("G / r4 r2"), "beat 3 seen");
        bar.overwrite(BEAT, BEAT / 2, &Slot::Chord("C".into()));
        assert_eq!(bar.to_text().as_deref(), Ok("G_4 C_8 r8 r2"), "the and of 2's rest, then beat 3's");
    }

    #[test]
    fn a_chord_filling_a_bar_of_seven_or_five_is_held_and_can_be_edited() {
        for (meter, length, split) in [("7/8", BEAT * 7 / 2, "G // D /////"), ("5/4", BEAT * 5, "G // D ///")] {
            let chart = parse_chart(&format!("T - A\n#G {meter}\n\nVS 1\nG\n")).unwrap();
            let mut bar = ChordBar::from_measure(&chart.sections[0].measures()[0]);
            assert_eq!(
                (bar.locked.clone(), bar.folded()),
                (None, vec![(Slot::Chord("G".into()), length)]),
                "{meter}"
            );
            assert_eq!(bar.to_text().as_deref(), Ok("G"), "{meter}: as it was written");
            let from = bar.beat * 2;
            bar.overwrite(from, length - from, &Slot::Chord("D".into()));
            assert_eq!(bar.to_text().as_deref(), Ok(split), "{meter}");
        }
    }

    #[test]
    fn a_rest_in_a_bar_its_meter_outgrew_fills_it() {
        let chart = parse_chart("T - A\n#E 4/4\n\nVS 2\nC\nT5/4 r1\n").unwrap();
        let mut bar = ChordBar::from_measure(&chart.sections[0].measures()[1]);
        assert_eq!((bar.locked.clone(), bar.folded()), (None, vec![(Slot::Rest, BEAT * 5)]));
        bar.overwrite(0, BEAT, &Slot::Chord("6m".into()));
        assert_eq!(bar.to_text().as_deref(), Ok("6m / r2 r2"), "5/4 as 3+2: beat 4 seen");
    }

    #[test]
    fn a_palette_cell_sets_a_chord_s_quality_or_puts_a_mark_on_and_off() {
        assert_eq!(with_quality("G", "maj7").as_deref(), Some("Gmaj7"));
        assert_eq!(with_quality("'F#m7/A", "maj7").as_deref(), Some("'F#maj7/A"));
        assert_eq!(with_quality("b7m", "7").as_deref(), Some("b77"));
        assert_eq!(with_quality(">37", "m7").as_deref(), Some(">3m7"));
        assert_eq!(step_quality("37", true).as_deref(), Some("3m7"));
        assert_eq!(with_quality("Bbsus4", "").as_deref(), Some("Bb"));
        assert_eq!(with_mark("G", ">").as_deref(), Some(">G"));
        assert_eq!(with_mark(">G", ">").as_deref(), Some("G"));
        assert_eq!(with_mark(">G7", "'").as_deref(), Some(">'G7"));
        assert_eq!(with_mark("''G", "'").as_deref(), Some("'G"));
        assert_eq!(with_mark("'G", "'").as_deref(), Some("G"));
        assert_eq!(with_mark("!'G", ".").as_deref(), Some("!.'G"));
        assert_eq!(with_mark("G", "~"), None);
        assert_eq!(with_mark("/", ">"), None);
        assert_eq!((push_of("G"), push_of(">'G"), push_of("''G/B"), push_of("'tC")), (0, 1, 2, 1));
        assert_eq!(with_push(">'G", 2), ">''G");
        assert_eq!(with_push("''b7", 0), "b7");
        assert_eq!((with_quality("G'", "7"), retyped("G''", "Am")), (Some("G7'".into()), "Am''".into()));
        assert_eq!((pull_of("G"), pull_of("'G"), pull_of(">G/B''")), (0, 0, 2));
        assert_eq!(
            (with_pull(">'G", 1), with_pull("G'", 2), with_push("G''", 1), with_push("G'", 0)),
            (">G'".into(), "G''".into(), "'G".into(), "G".into())
        );
    }

    #[test]
    fn a_chord_s_quality_steps_and_its_root_bass_and_marks_stay() {
        assert_eq!(step_quality("G", true).as_deref(), Some("Gm"));
        assert_eq!(step_quality("Gm", true).as_deref(), Some("G7"));
        assert_eq!(step_quality("G", false).as_deref(), Some("Gaug"));
        assert_eq!(step_quality("'F#m7/A", true).as_deref(), Some("'F#maj7/A"));
        assert_eq!(step_quality("b7", true).as_deref(), Some("b7m"));
        assert_eq!(step_quality("'6m", true).as_deref(), Some("'67"));
        assert_eq!(step_quality("C13#11", true).as_deref(), Some("C"));
        assert_eq!(retyped("'G", "Gsus4"), "'Gsus4");
        assert_eq!(retyped("'G", "!Gsus4"), "!Gsus4");
    }
    use crate::edit::music::Value;
    use crate::text::chart::parse_chart;

    #[test]
    fn a_pushed_chord_is_on_the_beat_it_is_written_on() {
        // `'G` on beat 3 sounds an eighth early: the bar's chord line has it
        // on beat 3 (the C a half), as written, its push in its mark.
        for (text, want) in [
            // Read and written back unchanged: as it was written.
            ("C // 'G / F /", "C // 'G / F /"),
            ("C_2 'G_4 F_4", "C_2 'G_4 F_4"),
            ("C // ''G / F /", "C // ''G / F /"),
            // Its slashes joined: the same rhythm.
            ("C / / / 'G", "C /// 'G"),
        ] {
            let b = bar(text);
            assert_eq!(b.locked, None, "{text}");
            assert_eq!(b.to_text().unwrap(), want, "{text}");
            assert_eq!(bar(want).folded(), b.folded(), "{want} reads back as {text} does");
        }
    }

    fn bar(text: &str) -> ChordBar {
        let chart = parse_chart(&format!("T - A\n4/4\n\nVS 1\n| {text} |\n")).unwrap();
        ChordBar::from_measure(&chart.sections[0].measures()[0])
    }

    #[test]
    fn a_bar_s_chords_are_read_with_their_lengths() {
        let b = bar("Dm7_2 G7_4 C_4");
        let names: Vec<String> = b
            .events
            .iter()
            .map(|e| format!("{:?}{}", e.slot, e.duration.value.lilypond()))
            .collect();
        assert_eq!(names, ["Chord(\"Dm7\")2", "Chord(\"G7\")4", "Chord(\"C\")4"]);
        assert_eq!(b.to_text().unwrap(), "Dm7_2 G7_4 C_4");
    }

    #[test]
    fn a_chord_entered_overwrites_and_what_it_cuts_holds_on() {
        let mut b = bar("C_1");
        let q = Value::Quarter.ticks();
        b.overwrite(2 * q, q, &Slot::Chord("F".into()));
        // F from beat 3 sounds to the end of the bar: a chord lasts till the next.
        assert_eq!(b.to_text().unwrap(), "C_2 F_2");
    }

    #[test]
    fn a_root_moves_a_semitone_keeping_marks_and_quality() {
        assert_eq!(transpose("!F#m7", true).as_deref(), Some("!Gm7"));
        assert_eq!(transpose("Bbmaj7", false).as_deref(), Some("Amaj7"));
        assert_eq!(transpose("E", false).as_deref(), Some("Eb"));
        assert_eq!(transpose("4", true), None);
    }

    /// A bar read and written back unchanged is written as it was: its
    /// rhythm's spelling (bare, slashes, note values), its ties, its
    /// commands, a rest it opens with.
    /// A bar written on a line of its own (no barlines: a bare chord is
    /// the bar, as charts write it).
    fn line(text: &str) -> ChordBar {
        let chart = parse_chart(&format!("T - A\n4/4\n\nVS 1\n{text}\n")).unwrap();
        ChordBar::from_measure(&chart.sections[0].measures()[0])
    }

    #[test]
    fn a_bar_written_back_unchanged_is_written_as_it_was() {
        for text in [
            "G",
            "D /// G /",
            "Bmaj7 // Gmaj7 / F#7 /",
            "F_2. >C_4 ~",
            "Dm_2 ~ Dm_8 >C_8 >C_8 >C_8",
            "D_1 \\fermata",
            "r4 C // 'G7 /",
        ] {
            let b = line(text);
            assert_eq!(b.locked, None, "{text}");
            assert_eq!(b.to_text().unwrap(), text, "{text}");
        }
    }

    /// A chord written anew is written as the bar is: alone, bare; on
    /// beats, slashes; in a bar written in note values, a note value.
    #[test]
    fn a_chord_written_anew_is_written_as_its_bar_is() {
        let mut alone = line("G");
        alone.overwrite(0, alone.length, &Slot::Chord("Em".into()));
        assert_eq!(alone.to_text().unwrap(), "Em");
        // Over D's first two beats: its third is the chord before held on,
        // C now.
        let mut slashes = line("D /// G /");
        slashes.overwrite(0, slashes.length / 2, &Slot::Chord("C".into()));
        assert_eq!(slashes.to_text().unwrap(), "C /// G /");
        let mut values = line("Bbmaj7_8 Ebmaj7_8 Am7_4 Dm7_2");
        values.overwrite(values.length / 2, values.length / 2, &Slot::Chord("F".into()));
        assert_eq!(values.to_text().unwrap(), "Bbmaj7_8 Ebmaj7_8 Am7_4 F_2");
    }
}

#[cfg(test)]
mod triplet_bars {
    #[test]
    fn a_bar_of_chord_triplets_reads_and_writes_back_the_same() {
        let text = "Song\n#C 120bpm 4/4\n\nVS 1\n>Am_4t >Am_4t >Am_4t Am_2\n";
        let (chart, _) = crate::text::chart::parse_document(text).expect("a chart");
        let bar = super::ChordBar::from_measure(crate::edit::bars(&chart)[0]);
        assert_eq!(bar.locked, None);
        assert_eq!(bar.to_text().as_deref(), Ok(">Am_4t >Am_4t >Am_4t Am_2"));
    }
}
