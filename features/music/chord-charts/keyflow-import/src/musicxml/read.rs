//! A MusicXML part read as bars: every mark at its place on an exact clock,
//! before any of it is Keyflow's.

use std::collections::BTreeMap;

use chord_chart::chart::Feel;
use roxmltree::Node;
use spelling::{Interval, Letter, Spelling};

use super::symbol::Symbol;

/// The clock: ticks from a bar's start.
pub(super) type Ticks = i64;
/// A quarter note: whole down to 1/128, and in triplets, fives and sevens.
pub(super) const QUARTER: Ticks = 3360;

/// What the score has that no chart holds, counted by what it's called.
pub(super) type Lost = BTreeMap<&'static str, usize>;

#[derive(Debug, Default)]
pub(super) struct Part {
    pub bars: Vec<Bar>,
    pub lost: Lost,
    /// The swing the score is played with: the first half's share of a beat.
    pub swing: Option<f64>,
}

impl Part {
    /// The marks of `top` that are the whole score's, in the bars that have none.
    pub(super) fn take_marks(&mut self, top: Part) {
        // A jump, a feel and a change of pace: 1, 2 and 3.
        let kind = |words: &Words| {
            let each: Vec<&str> = words.text.split_whitespace().collect();
            let sign = chord_chart::chart::RoadSign::read(&words.text).map(|_| 1);
            let feel = Feel::read(&words.text).map(|_| 2);
            let pace = chord_chart::chart::Pace::read(&each).map(|_| 3);
            sign.or(feel).or(pace)
        };
        self.swing = self.swing.or(top.swing);
        for (bar, over) in self.bars.iter_mut().zip(top.bars) {
            bar.opens = bar.opens.take().or(over.opens);
            if bar.tempos.is_empty() {
                bar.tempos = over.tempos;
            }
            let mut own: Vec<u8> = bar.words.iter().filter_map(&kind).collect();
            if !bar.signs.is_empty() {
                own.push(1);
            }
            if !own.contains(&1) {
                bar.signs = over.signs;
            }
            let more = over.words.into_iter();
            bar.words
                .extend(more.filter(|words| kind(words).is_some_and(|kind| !own.contains(&kind))));
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(super) struct Bar {
    /// Before bar 1, by its own saying.
    pub implicit: bool,
    pub meter: (u8, u8),
    /// How long what's in it is; the meter's length when it has nothing.
    pub length: Ticks,
    /// The key it is in: fifths, and whether it's minor.
    pub key: Option<(i8, bool)>,
    pub clef: Option<&'static str>,
    /// The section that starts here.
    pub opens: Option<String>,
    pub forward: bool,
    /// Played this many times in all.
    pub backward: Option<u32>,
    pub ending: Option<Vec<u8>>,
    pub ending_stops: bool,
    pub starts: Option<&'static str>,
    /// The line that closes it, as a chart writes it, if not a plain one.
    pub line: Option<&'static str>,
    pub simile: bool,
    /// How many bars the sign over it stands for (`%%`), and which of them
    /// it is.
    pub simile_run: Option<(usize, usize)>,
    /// The bars of the long rest that starts here.
    pub long_rest: usize,
    /// Quarters a minute, from here.
    pub tempos: Vec<(Ticks, f64)>,
    pub words: Vec<Words>,
    pub dynamics: Vec<(Ticks, String, bool)>,
    pub hairpins: Vec<Hairpin>,
    /// Road signs known only by their sound.
    pub signs: Vec<&'static str>,
    pub harmonies: Vec<(Ticks, Symbol)>,
    pub voices: Vec<Vec<Note>>,
    /// Another player's line, printed small: a voice each.
    pub cues: Vec<Vec<Note>>,
    pub sung: Vec<Sung>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Words {
    pub at: Ticks,
    pub text: String,
    pub above: bool,
    pub boxed: bool,
    /// The instrument it's a cue for.
    pub cue: Option<String>,
}

#[derive(Debug, Clone)]
pub(super) struct Hairpin {
    pub at: Ticks,
    pub opens: bool,
    pub above: bool,
    /// The bar it ends in, counted from the score's first, and where.
    pub ends: (usize, Ticks),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Head {
    Rest,
    /// A note with no pitch of its own: a rhythm slash.
    Slash,
    Pitches(Vec<(Spelling, u8)>),
    /// Time the voice says nothing about.
    Space,
}

#[derive(Debug, Clone)]
pub(super) struct Note {
    pub start: Ticks,
    pub end: Ticks,
    pub head: Head,
    pub stemless: bool,
    pub tied_from: bool,
    pub tied: bool,
    pub slur_starts: bool,
    pub slur_stops: bool,
    pub beam_starts: bool,
    pub beam_stops: bool,
    pub marks: Vec<&'static str>,
    /// How many notes in the time of how many, when it's in a tuplet.
    pub tuplet: Option<(u8, u8)>,
}

impl Note {
    pub(super) fn length(&self) -> Ticks {
        self.end - self.start
    }

    pub(super) fn space(start: Ticks, end: Ticks) -> Note {
        Note {
            start,
            end,
            head: Head::Space,
            stemless: false,
            tied_from: false,
            tied: false,
            slur_starts: false,
            slur_stops: false,
            beam_starts: false,
            beam_stops: false,
            marks: Vec::new(),
            tuplet: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Sung {
    pub at: Ticks,
    /// From 1.
    pub verse: usize,
    pub text: String,
    pub hyphen: bool,
    pub held: bool,
    pub ends_line: bool,
}

pub(super) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children().find(|child| child.has_tag_name(name))
}

pub(super) fn text_in<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    child(node, name)
        .and_then(|child| child.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

pub(super) fn number_in<T: std::str::FromStr>(node: Node, name: &str) -> Option<T> {
    text_in(node, name)?.parse().ok()
}

/// A bar's length in `meter`.
pub(super) fn bar_length(meter: (u8, u8)) -> Ticks {
    i64::from(meter.0) * QUARTER * 4 / i64::from(meter.1)
}

/// The longest a score's bar may be: any longer is a damaged one.
const LONGEST: Ticks = QUARTER * 64;

/// The part `part` of a score.
pub(super) fn part(part: Node) -> Part {
    let mut reader = Reader {
        out: Part::default(),
        divisions: 1,
        meter: (4, 4),
        key: None,
        clef: None,
        sounds: Interval::UNISON,
        written_key: (0, false),
        simile: false,
        simile_run: None,
        struck: 0,
        late: None,
        late_tempo: None,
        other_staves: Vec::new(),
        open_wedges: BTreeMap::new(),
    };
    for measure in part.children().filter(|node| node.has_tag_name("measure")) {
        reader.measure(measure);
    }
    if reader.late.take().is_some() {
        reader.lose("Chord symbols after the last beat of a bar");
    }
    reader.settle_staves();
    reader.close_wedges();
    reader.out
}

/// What the name of a voice's cue notes begins with: they're a line of their own.
const CUE: &str = "cue ";

struct Reader {
    out: Part,
    divisions: i64,
    meter: (u8, u8),
    key: Option<(i8, bool)>,
    clef: Option<&'static str>,
    /// From what a transposing instrument reads to what it sounds.
    sounds: Interval,
    /// The key it reads.
    written_key: (i8, bool),
    simile: bool,
    /// The bars of the sign over the bars now, and the next of them.
    simile_run: Option<(usize, usize)>,
    /// Where the last note that isn't a chord's second starts, in whatever staff.
    struck: Ticks,
    /// A chord symbol after the last beat of the bar before.
    late: Option<Symbol>,
    /// A tempo at the end of the bar before: this one's.
    late_tempo: Option<f64>,
    /// The chord symbols of the other staves, by bar: the part's own when the
    /// first staff has none.
    other_staves: Vec<(usize, Ticks, Symbol)>,
    /// By number: the bar it began in, and its place in that bar's list.
    open_wedges: BTreeMap<String, (usize, usize)>,
}

impl Reader {
    fn lose(&mut self, what: &'static str) {
        *self.out.lost.entry(what).or_default() += 1;
    }

    fn ticks(&self, divisions: i64) -> Ticks {
        let exact = divisions.saturating_mul(QUARTER);
        (exact.saturating_add(self.divisions / 2).div_euclid(self.divisions)).clamp(-LONGEST, LONGEST)
    }

    fn duration(&self, node: Node) -> Ticks {
        // Some programs write a fraction of a division.
        let divisions = text_in(node, "duration")
            .and_then(|text| text.parse::<f64>().ok())
            .filter(|duration| duration.is_finite());
        divisions.map_or(0, |divisions| {
            ((divisions * QUARTER as f64 / self.divisions as f64).round() as i64).clamp(0, LONGEST)
        })
    }

    fn measure(&mut self, measure: Node) {
        let mut bar = Bar {
            implicit: measure.attribute("implicit") == Some("yes"),
            ..Bar::default()
        };
        let (mut at, mut reached) = (0, 0);
        // The voices by their own names, in the order they come.
        let mut voices: Vec<(String, Vec<Note>)> = Vec::new();
        for node in measure.children().filter(Node::is_element) {
            match node.tag_name().name() {
                "attributes" => self.attributes(node, &mut bar),
                "note" => self.note(node, &mut at, &mut bar, &mut voices),
                "backup" => at = (at - self.duration(node)).max(0),
                "forward" => at += self.duration(node),
                "direction" => self.direction(node, at, &mut bar),
                "harmony" => self.harmony(node, at, &mut bar),
                "barline" => self.barline(node, &mut bar),
                "print" => {
                    if node.attribute("new-page") == Some("yes") {
                        bar.starts = Some("\\pageBreak");
                    } else if node.attribute("new-system") == Some("yes") {
                        bar.starts = Some("\\break");
                    }
                }
                "sound" => self.sound(node, at, &mut bar),
                "figured-bass" => self.lose("Figured bass"),
                _ => {}
            }
            at = at.min(LONGEST);
            reached = reached.max(at);
        }
        bar.meter = self.meter;
        bar.key = self.key;
        bar.clef = self.clef;
        bar.simile = self.simile;
        bar.simile_run = self.simile_run;
        self.simile_run = self.simile_run.map(|(bars, at)| (bars, (at + 1) % bars));
        let full = bar_length(self.meter);
        bar.length = match reached {
            0 => full,
            // Nines and elevens don't go into the clock: a bar of them is still full.
            near if (near - full).abs() <= QUARTER / 128 => full,
            other => other,
        };
        let own = !bar.tempos.iter().any(|(at, _)| *at == 0);
        let late = bar.tempos.extract_if(.., |(at, _)| *at > 0 && *at >= bar.length).last();
        if let Some(tempo) = self.late_tempo.take().filter(|_| own) {
            bar.tempos.insert(0, (0, tempo));
        }
        self.late_tempo = late.map(|(_, tempo)| tempo);
        self.place_harmonies(&mut bar, &voices);
        for (name, mut notes) in voices {
            notes.sort_by_key(|note| note.start);
            let notes = end_to_end(notes, bar.length);
            if name.starts_with(CUE) {
                bar.cues.push(notes);
            } else {
                bar.voices.push(notes);
            }
        }
        self.out.bars.push(bar);
    }

    /// The bar's chords each at a place of its own inside it.
    fn place_harmonies(&mut self, bar: &mut Bar, voices: &[(String, Vec<Note>)]) {
        // One at the end of the bar before is the first of this one.
        let late: Vec<(Ticks, Symbol)> = bar.harmonies.extract_if(.., |(at, _)| *at >= bar.length).collect();
        if let Some(symbol) = self.late.take() {
            if bar.harmonies.iter().any(|(at, _)| *at == 0) {
                self.lose("Chord symbols after the last beat of a bar");
            } else {
                bar.harmonies.insert(0, (0, symbol));
            }
        }
        for (nth, (_, symbol)) in late.into_iter().rev().enumerate() {
            if nth == 0 {
                self.late = Some(symbol);
            } else {
                self.lose("Chord symbols after the last beat of a bar");
            }
        }
        bar.harmonies.sort_by_key(|(at, _)| *at);
        bar.harmonies.dedup_by(|two, one| two.0 == one.0 && two.1.text == one.1.text);
        // Several over one note share it, as they're heard.
        let mut first = 0;
        while first < bar.harmonies.len() {
            let at = bar.harmonies[first].0;
            let here = bar.harmonies[first..].iter().take_while(|(place, _)| *place == at).count();
            if here > 1 {
                let next = bar.harmonies.get(first + here).map_or(bar.length, |(place, _)| *place);
                let note = voices
                    .iter()
                    .flat_map(|(_, notes)| notes)
                    .filter(|note| note.start == at && !note.stemless)
                    .map(|note| note.end)
                    .max();
                let until = note.map_or(next, |end| end.min(next));
                for (nth, (place, _)) in bar.harmonies[first..first + here].iter_mut().enumerate() {
                    *place = at + (until - at) * nth as Ticks / here as Ticks;
                }
            }
            first += here;
        }
    }

    fn attributes(&mut self, node: Node, bar: &mut Bar) {
        if let Some(divisions) = number_in::<f64>(node, "divisions").filter(|divisions| *divisions >= 1.0) {
            self.divisions = divisions as i64;
        }
        // Written after the key, and the key is the one it reads.
        if let Some(transpose) = child(node, "transpose") {
            self.transpose(transpose);
        }
        for child in node.children().filter(Node::is_element) {
            match child.tag_name().name() {
                "key" => {
                    let Some(fifths) = number_in::<i8>(child, "fifths") else { continue };
                    let mode = text_in(child, "mode").unwrap_or("major");
                    if !matches!(mode, "major" | "minor" | "none" | "ionian" | "aeolian") {
                        self.lose("Modes other than major and minor (the key signature is kept)");
                    }
                    self.written_key = (fifths.clamp(-7, 7), matches!(mode, "minor" | "aeolian"));
                    self.key = Some(self.sounding_key().0);
                }
                "time" => match summed(child) {
                    Some((over @ 1..=32, under @ (1 | 2 | 4 | 8 | 16 | 32))) => self.meter = (over, under),
                    _ => self.lose("Meters Keyflow can't write"),
                },
                "clef" if child.attribute("number").is_none_or(|number| number == "1") => {
                    let clef = match (text_in(child, "sign"), number_in::<u8>(child, "line")) {
                        (Some("G"), _) => Some("treble"),
                        (Some("F"), _) => Some("bass"),
                        (Some("C"), Some(4)) => Some("tenor"),
                        (Some("C"), _) => Some("alto"),
                        (Some("percussion"), _) => Some("percussion"),
                        _ => None,
                    };
                    self.clef = clef.or(self.clef);
                }
                "staff-details" if number_in::<u8>(child, "capo").is_some_and(|fret| fret > 0) => {
                    self.lose("Capos (the chords are kept as written)");
                }
                "measure-style" => {
                    if let Some(bars) = number_in::<usize>(child, "multiple-rest") {
                        bar.long_rest = bars;
                    }
                    // One over another staff says nothing of this one's bars.
                    let own = child.attribute("number").is_none_or(|number| number == "1");
                    if let Some(repeat) = child.children().find(|node| own && node.has_tag_name("measure-repeat")) {
                        let one = repeat.text().is_none_or(|bars| bars.trim().is_empty() || bars.trim() == "1");
                        let starts = repeat.attribute("type") == Some("start");
                        self.simile = starts && one;
                        self.simile_run = repeat
                            .text()
                            .and_then(|bars| bars.trim().parse().ok())
                            .filter(|bars| starts && matches!(bars, 2 | 4))
                            .map(|bars| (bars, 0));
                    }
                }
                _ => {}
            }
        }
    }

    /// A transposing instrument's part: a chart is in the key it sounds in.
    /// Of an instrument read whole octaves from its sound the notes stay
    /// where they're read, as on the page it came from.
    fn transpose(&mut self, node: Node) {
        let semitones = number_in::<f64>(node, "chromatic").unwrap_or(0.0).round().clamp(-24.0, 24.0) as i32;
        let steps = number_in::<i32>(node, "diatonic").map(|steps| steps.clamp(-14, 14));
        self.sounds = steps.map_or_else(|| Interval::for_semitones(semitones), |steps| Interval::new(steps, semitones));
        if self.key.is_some() {
            self.key = Some(self.sounding_key().0);
        }
        if number_in::<i32>(node, "octave-change").is_some_and(|octaves| octaves != 0) {
            self.lose("An instrument that sounds in another octave (the notes are kept where they're read)");
        }
    }

    /// The key it sounds in, and the interval there: one with more than
    /// seven sharps or flats is named the other way, and all in it.
    fn sounding_key(&self) -> ((i8, bool), Interval) {
        let (fifths, minor) = self.written_key;
        let sharps = i32::from(fifths) + 7 * self.sounds.semitones - 12 * self.sounds.steps;
        let turn = if sharps > 7 { 1 } else { -i32::from(sharps < -7) };
        let named = (sharps - 12 * turn).clamp(-7, 7);
        (
            (i8::try_from(named).unwrap_or(0), minor),
            Interval::new(self.sounds.steps + turn, self.sounds.semitones),
        )
    }

    fn note(&mut self, node: Node, at: &mut Ticks, bar: &mut Bar, voices: &mut Vec<(String, Vec<Note>)>) {
        let staff = number_in::<u8>(node, "staff").unwrap_or(1);
        let has = |name: &str| child(node, name).is_some();
        let shown = node.attribute("print-object") != Some("no");
        if has("grace") {
            self.lose("Grace notes");
            return;
        }
        let length = self.duration(node);
        let cue = has("cue");
        let voice = format!("{}{}", if cue { CUE } else { "" }, text_in(node, "voice").unwrap_or("1"));
        let start = if has("chord") { self.struck } else { *at };
        if !has("chord") {
            self.struck = start;
            *at += length;
        }
        if staff > 1 {
            self.lose("Notes on the part's other staves");
            return;
        }
        let words_from = bar.sung.len();
        for lyric in node.children().filter(|node| node.has_tag_name("lyric")) {
            bar.sung.extend(sung(lyric, start));
        }
        if length == 0 || !shown {
            return;
        }
        // One that carries words is only where they're sung.
        if cue && bar.sung.len() > words_from {
            return;
        }
        let slash = child(node, "notehead")
            .and_then(|head| head.text())
            .is_some_and(|head| head.trim().starts_with("slash"));
        let head = if has("rest") {
            Head::Rest
        } else if slash || has("unpitched") {
            Head::Slash
        } else {
            child(node, "pitch")
                .and_then(|node| pitch(node, self.sounding_key().1))
                .map_or(Head::Slash, |pitch| Head::Pitches(vec![pitch]))
        };
        let place = voices.iter().position(|(name, _)| *name == voice).unwrap_or_else(|| {
            voices.push((voice, Vec::new()));
            voices.len() - 1
        });
        let tied = |kind: &str| {
            node.children()
                .any(|node| node.has_tag_name("tie") && node.attribute("type") == Some(kind))
        };
        // The eighths' beam is the one that says which notes stand together.
        let beam = node
            .children()
            .find(|node| node.has_tag_name("beam") && node.attribute("number").is_none_or(|number| number == "1"))
            .and_then(|beam| beam.text())
            .map(str::trim);
        let mut note = Note {
            head,
            beam_starts: beam == Some("begin"),
            beam_stops: beam == Some("end"),
            stemless: text_in(node, "stem") == Some("none"),
            tied_from: tied("stop"),
            tied: tied("start"),
            tuplet: child(node, "time-modification").and_then(|of| Some((number_in(of, "actual-notes")?, number_in(of, "normal-notes")?))),
            ..Note::space(start, start + length)
        };
        for notations in node.children().filter(|node| node.has_tag_name("notations")) {
            self.notations(notations, &mut note);
        }
        let notes = &mut voices[place].1;
        if has("chord")
            && let Some(last) = notes.last_mut()
            && last.start == start
        {
            // A tie or a mark may stand on any note of the chord.
            last.tied |= note.tied;
            last.tied_from |= note.tied_from;
            last.slur_starts |= note.slur_starts;
            last.slur_stops |= note.slur_stops;
            for mark in note.marks {
                if !last.marks.contains(&mark) {
                    last.marks.push(mark);
                }
            }
            if let (Head::Pitches(all), Head::Pitches(one)) = (&mut last.head, note.head) {
                all.extend(one);
            }
            return;
        }
        notes.push(note);
    }

    fn notations(&mut self, node: Node, note: &mut Note) {
        for child in node.children().filter(Node::is_element) {
            match child.tag_name().name() {
                "tied" => match child.attribute("type") {
                    Some("start") => note.tied = true,
                    // Nothing it is tied to: the next note is struck.
                    Some("let-ring") => note.marks.push("let-ring"),
                    Some("stop") => note.tied_from = true,
                    _ => {}
                },
                "slur" => match child.attribute("type") {
                    Some("start") => note.slur_starts = true,
                    Some("stop") => note.slur_stops = true,
                    _ => {}
                },
                "fermata" => note.marks.push("fermata"),
                "articulations" => {
                    for mark in child.children().filter(Node::is_element) {
                        match mark.tag_name().name() {
                            "accent" => note.marks.push("accent"),
                            "strong-accent" => note.marks.push("marcato"),
                            "staccato" => note.marks.push("staccato"),
                            "staccatissimo" | "spiccato" => note.marks.push("staccatissimo"),
                            "tenuto" => note.marks.push("tenuto"),
                            "detached-legato" => note.marks.extend(["tenuto", "staccato"]),
                            "falloff" => note.marks.push("fall"),
                            _ => self.lose("Scoops, breaths and other playing marks"),
                        }
                    }
                }
                "ornaments" => self.lose("Ornaments (trills and the like)"),
                "technical" => self.lose("Fingerings and technique marks"),
                "arpeggiate" | "glissando" | "slide" => self.lose("Arpeggios, slides and glissandos"),
                _ => {}
            }
        }
    }

    fn harmony(&mut self, node: Node, at: Ticks, bar: &mut Bar) {
        let other = number_in::<u8>(node, "staff").is_some_and(|staff| staff > 1);
        match Symbol::read(node, self.sounding_key().1) {
            Some(symbol) => {
                let at = (at + self.offset(node)).max(0);
                if !symbol.whole {
                    self.lose("Parts of chord symbols Keyflow has no spelling for");
                }
                if other {
                    self.other_staves.push((self.out.bars.len(), at, symbol));
                } else {
                    bar.harmonies.push((at, symbol));
                }
            }
            None => self.lose("Chord symbols with no root"),
        }
    }

    /// The other staves' chords, where the first has none in the whole part.
    fn settle_staves(&mut self) {
        let others = std::mem::take(&mut self.other_staves);
        if self.out.bars.iter().all(|bar| bar.harmonies.is_empty()) {
            for (bar, at, symbol) in others {
                if let Some(bar) = self.out.bars.get_mut(bar)
                    && at < bar.length
                {
                    bar.harmonies.push((at, symbol));
                    bar.harmonies.sort_by_key(|(at, _)| *at);
                    bar.harmonies.dedup_by_key(|(at, _)| *at);
                }
            }
        } else {
            let own = |(bar, at, symbol): &(usize, Ticks, Symbol)| {
                let mut said = self.out.bars.get(*bar).into_iter().flat_map(|bar| &bar.harmonies);
                said.any(|(place, own)| place == at && own.text == symbol.text)
            };
            let lost = others.iter().filter(|other| !own(other)).count();
            for _ in 0..lost {
                self.lose("Chord symbols over the part's other staves");
            }
        }
    }

    fn offset(&self, node: Node) -> Ticks {
        number_in::<i64>(node, "offset").map_or(0, |divisions| self.ticks(divisions))
    }

    fn direction(&mut self, node: Node, at: Ticks, bar: &mut Bar) {
        if number_in::<u8>(node, "staff").is_some_and(|staff| staff > 1) {
            self.lose("Marks on the part's other staves");
            return;
        }
        let at = (at + self.offset(node)).max(0);
        let above = node.attribute("placement") != Some("below");
        // Dynamics and hairpins stand below unless they say so.
        let raised = node.attribute("placement") == Some("above");
        let cue = node
            .attribute("id")
            .and_then(|id| id.strip_prefix("cue-"))
            .and_then(|id| Some(id.split_once('-')?.1.rsplit_once('-')?.0.to_owned()));
        let mut counted = None;
        let words_from = bar.words.len();
        let mut glyphs = Vec::new();
        for kind in node
            .children()
            .filter(|node| node.has_tag_name("direction-type"))
            .flat_map(|node| node.children())
            .filter(Node::is_element)
        {
            let text = kind.text().map(one_line).unwrap_or_default();
            match kind.tag_name().name() {
                "rehearsal" if !text.is_empty() => bar.opens = Some(text),
                "words" if !text.is_empty() => {
                    let boxed = kind.attribute("enclosure").is_some_and(|shape| shape != "none");
                    bar.words.push(Words {
                        at,
                        text,
                        above,
                        boxed,
                        cue: cue.clone(),
                    });
                }
                "segno" => glyphs.push("Segno"),
                "coda" => glyphs.push("Coda"),
                "metronome" => counted = quarters_of(kind),
                "dynamics" => {
                    for level in kind.children().filter(Node::is_element) {
                        match level.tag_name().name() {
                            known @ ("ppp" | "pp" | "p" | "mp" | "mf" | "f" | "ff" | "fff" | "sf" | "sfz" | "fp") => {
                                bar.dynamics.push((at, known.to_owned(), raised))
                            }
                            _ => self.lose("Dynamics Keyflow has no sign for"),
                        }
                    }
                }
                "wedge" => self.wedge(kind, at, raised, bar),
                "octave-shift" => self.lose("Octave lines (the notes are kept where they sound)"),
                "pedal" => self.lose("Pedal marks"),
                "dashes" | "bracket" => self.lose("Dashes and brackets over the staff"),
                _ => {}
            }
        }
        let sound = child(node, "sound");
        let tempo = counted.or_else(|| sound?.attribute("tempo")?.parse().ok());
        if let Some(tempo) = tempo.filter(|tempo: &f64| (5.0..=1000.0).contains(tempo)) {
            bar.tempos.push((at, tempo));
        }
        if let Some(sound) = sound {
            self.swing(sound, at, bar);
        }
        // The words of it say which sign it is, on their own or with the
        // sign after them (`To 𝄌`), then its sound, then the sign alone.
        let is_sign = |text: &str| chord_chart::chart::RoadSign::read(text).is_some();
        let words = bar.words.get_mut(words_from..).unwrap_or_default();
        if words.iter().any(|words| is_sign(&words.text)) {
            return;
        }
        if let (Some(last), Some(glyph)) = (words.last_mut(), glyphs.first()) {
            let joined = format!("{} {glyph}", last.text);
            if is_sign(&joined) {
                last.text = joined;
                return;
            }
        }
        match sound.and_then(sign_of) {
            Some(sign) => bar.signs.push(sign),
            None => bar.signs.extend(glyphs),
        }
    }

    /// A `<sound>` of the bar's own: a jump, when no words of the bar say it.
    fn sound(&mut self, node: Node, at: Ticks, bar: &mut Bar) {
        self.swing(node, at, bar);
        if let Some(tempo) = node
            .attribute("tempo")
            .and_then(|tempo| tempo.parse().ok())
            .filter(|tempo: &f64| (5.0..=1000.0).contains(tempo))
        {
            bar.tempos.push((at, tempo));
        }
        if !bar
            .words
            .iter()
            .any(|words| chord_chart::chart::RoadSign::read(&words.text).is_some())
        {
            bar.signs.extend(sign_of(node));
        }
    }

    /// How the eighths are played: the chart's own setting where the music
    /// starts, words over the bar where it changes.
    fn swing(&mut self, sound: Node, at: Ticks, bar: &mut Bar) {
        let Some(swing) = child(sound, "swing") else { return };
        let feel = if child(swing, "straight").is_some() {
            Feel::Straight
        } else {
            Feel::Swing
        };
        if !self.out.bars.is_empty() || at > 0 {
            if !bar.words.iter().any(|words| Feel::read(&words.text) == Some(feel)) {
                bar.words.push(Words {
                    at,
                    text: if feel == Feel::Swing { "Swing" } else { "Straight" }.to_owned(),
                    above: true,
                    boxed: false,
                    cue: None,
                });
            }
            return;
        }
        // The word is the setting's own.
        bar.words.retain(|words| words.at != at || Feel::read(&words.text) != Some(feel));
        if let (Some(first), Some(second)) = (number_in::<f64>(swing, "first"), number_in::<f64>(swing, "second"))
            && first > 0.0
            && second > 0.0
        {
            self.out.swing = self.out.swing.or(Some(first / (first + second)));
        }
    }

    fn wedge(&mut self, node: Node, at: Ticks, above: bool, bar: &mut Bar) {
        let here = self.out.bars.len();
        let number = node.attribute("number").unwrap_or("1").to_owned();
        match node.attribute("type") {
            Some(kind @ ("crescendo" | "diminuendo")) => {
                self.open_wedges.insert(number, (here, bar.hairpins.len()));
                bar.hairpins.push(Hairpin {
                    at,
                    opens: kind == "crescendo",
                    above,
                    ends: (here, 0),
                });
            }
            Some("stop") => {
                let Some((began, place)) = self.open_wedges.remove(&number) else {
                    return;
                };
                let list = if began == here {
                    &mut bar.hairpins
                } else {
                    &mut self.out.bars[began].hairpins
                };
                if let Some(hairpin) = list.get_mut(place) {
                    hairpin.ends = (here, at);
                }
            }
            _ => {}
        }
    }

    /// A hairpin nobody ended ends with its bar.
    fn close_wedges(&mut self) {
        for (_, (bar, place)) in std::mem::take(&mut self.open_wedges) {
            if let Some(bar) = self.out.bars.get_mut(bar) {
                let length = bar.length;
                if let Some(hairpin) = bar.hairpins.get_mut(place) {
                    hairpin.ends.1 = length;
                }
            }
        }
    }

    fn barline(&mut self, node: Node, bar: &mut Bar) {
        if node.attribute("location") != Some("left") {
            bar.line = match text_in(node, "bar-style") {
                Some("light-light") => Some("\\doubleBar"),
                Some("light-heavy" | "heavy-heavy") => Some("\\finalBar"),
                Some("dashed" | "dotted") => Some("\\dashedBar"),
                _ => None,
            };
        }
        for child in node.children().filter(Node::is_element) {
            match (child.tag_name().name(), child.attribute("direction").or(child.attribute("type"))) {
                ("repeat", Some("forward")) => bar.forward = true,
                ("repeat", Some("backward")) => {
                    bar.backward = Some(
                        child
                            .attribute("times")
                            .and_then(|times| times.parse().ok())
                            .unwrap_or(2)
                            .clamp(2, 64),
                    )
                }
                ("ending", Some("start")) => {
                    let numbers = child.attribute("number").unwrap_or("1");
                    let numbers: Vec<u8> = numbers
                        .split(|c: char| !c.is_ascii_digit())
                        .filter_map(|number| number.parse().ok())
                        .collect();
                    bar.ending = Some(if numbers.is_empty() { vec![1] } else { numbers });
                }
                ("ending", Some("stop" | "discontinue")) => bar.ending_stops = true,
                _ => {}
            }
        }
    }
}

/// The meter of a `<time>`: `3+2` over 8 is five, and 3/4 with 2/8 is 8/8.
fn summed(time: Node) -> Option<(u8, u8)> {
    let mut sum: Option<(u32, u32)> = None;
    let mut beats = 0;
    for node in time.children().filter(Node::is_element) {
        let text = node.text().unwrap_or_default();
        if node.has_tag_name("beats") {
            for part in text.split('+') {
                beats += u32::from(part.trim().parse::<u8>().ok()?);
            }
        } else if node.has_tag_name("beat-type") {
            let under = u32::from(text.trim().parse::<u8>().ok().filter(|under| under.is_power_of_two())?);
            let here = std::mem::take(&mut beats);
            sum = Some(sum.map_or((here, under), |(over, before)| {
                let both = before.max(under);
                (over * (both / before) + here * (both / under), both)
            }));
        }
    }
    let (over, under) = sum?;
    Some((u8::try_from(over).ok()?, u8::try_from(under).ok()?))
}

/// `notes` with nothing between them unsaid and nothing twice.
fn end_to_end(notes: Vec<Note>, length: Ticks) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    let mut at = 0;
    for mut note in notes {
        note.start = note.start.max(at);
        if note.end <= note.start {
            continue;
        }
        if note.start > at {
            out.push(Note::space(at, note.start));
        }
        at = note.end;
        out.push(note);
    }
    if at < length {
        out.push(Note::space(at, length));
    }
    out
}

/// The pitch of a `<pitch>`, moved by `sounds`.
fn pitch(node: Node, sounds: Interval) -> Option<(Spelling, u8)> {
    let letter = Letter::from_char(text_in(node, "step")?.chars().next()?)?;
    let alter = number_in::<f64>(node, "alter").unwrap_or(0.0).round().clamp(-2.0, 2.0) as i8;
    let octave = number_in::<u8>(node, "octave").unwrap_or(4).min(9);
    let read = Spelling::new(letter, alter);
    if sounds == Interval::UNISON {
        return Some((read, octave));
    }
    let above_c = |name: Spelling| name.letter.natural() + i32::from(name.accidental);
    let name = read.transposed(sounds);
    let octave = (i32::from(octave) * 12 + above_c(read) + sounds.semitones - above_c(name)).div_euclid(12);
    Some((name, u8::try_from(octave.clamp(0, 9)).unwrap_or(0)))
}

fn sung(node: Node, at: Ticks) -> Option<Sung> {
    let mut text = String::new();
    for part in node
        .children()
        .filter(|node| node.has_tag_name("text") || node.has_tag_name("elision"))
    {
        let words = part.text().unwrap_or_default();
        text.push_str(if part.has_tag_name("elision") && words.trim().is_empty() {
            " "
        } else {
            words
        });
    }
    let text = one_line(&text);
    if text.is_empty() {
        return None;
    }
    let number = node.attribute("number").unwrap_or("1");
    // `part1verse2` is verse 2.
    let verse = number
        .rsplit(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(1);
    Some(Sung {
        at,
        verse: verse.clamp(1, 16),
        text,
        hyphen: matches!(text_in(node, "syllabic"), Some("begin" | "middle")),
        held: child(node, "extend").is_some_and(|extend| extend.attribute("type") != Some("stop")),
        ends_line: child(node, "end-line").is_some() || child(node, "end-paragraph").is_some(),
    })
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A metronome mark in quarters a minute.
fn quarters_of(node: Node) -> Option<f64> {
    let per_minute = text_in(node, "per-minute")?;
    let count: f64 = per_minute
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .next()?
        .parse()
        .ok()?;
    let unit = match text_in(node, "beat-unit")? {
        "whole" => 4.0,
        "half" => 2.0,
        "quarter" => 1.0,
        "eighth" => 0.5,
        "16th" => 0.25,
        _ => return None,
    };
    let dots = node.children().filter(|node| node.has_tag_name("beat-unit-dot")).count().min(3) as i32;
    Some(count * unit * (2.0 - 0.5f64.powi(dots)))
}

/// The road sign a sound is, in Keyflow's words.
fn sign_of(sound: Node) -> Option<&'static str> {
    let has = |name: &str| sound.attribute(name).is_some();
    [
        ("segno", "Segno"),
        ("tocoda", "To Coda"),
        ("coda", "Coda"),
        ("dalsegno", "D.S."),
        ("dacapo", "D.C."),
        ("fine", "Fine"),
    ]
    .into_iter()
    .find(|(name, _)| has(name))
    .map(|(_, words)| words)
}
