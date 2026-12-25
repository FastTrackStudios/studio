//! A chart as a MusicXML 4.0 score (partwise): one part, one staff, as the
//! page has it.
//!
//! - A chord bar's rhythm is slash noteheads on the middle line: a chord's
//!   plain beats without stems, a note value with one. A push is the slash
//!   before the beat, tied into it.
//! - A bar with melody lanes has their notes, a voice each, and no slashes.
//! - Syllables sit on the notes they are sung on; where one falls between
//!   the notes, the bar's words are on hidden cue notes in a voice of their
//!   own, so each keeps its place.
//! - A chord still sounding isn't named again, as on the page. A bar written
//!   `%` is a measure repeat, its chords there but hidden.

use chord_chart::Chart;
use chord_chart::chart::melody::grace_pitches;
use chord_chart::chart::notations::{BarlineStyle, DynamicLevel, HairpinKind, Placement, RepeatMark};
use chord_chart::chart::settings::{ChartSetting, RepeatChordSymbols};
use chord_chart::chart::types::Measure;
use chord_chart::chart::{ChartClef, Command, Feel, GradualKind, InstrumentGroup, LayoutBreak, Pace, RoadSign, TempoStretch, bar_tempos};
use keyflow_lang::text::bar_times::DEFAULT_BPM;
use spelling::Spelling;

use crate::beams::beams;
use crate::harmony::Harmony;
use crate::rhythm::{self, QUARTER, Ticks, Written, exact};
use crate::score::{Bar, Head, Kind, Score, Stroke, Sung, Tone, beat, hairpin_end, signature, span_end, words};
use crate::xml::Xml;
use crate::{Exported, Format, Transposed};

/// The score's divisions of a quarter: fine enough for every place a chart
/// has, and small enough for programs that hold them in 16 bits.
const DIVISIONS: Ticks = QUARTER;

/// The voice the hidden notes that carry words are in.
const WORDS_VOICE: usize = 4;

/// `chart` as a MusicXML file, `written` as a transposing instrument's part.
#[must_use]
pub fn export(chart: &Chart, written: Option<Transposed>) -> Exported {
    let score = Score::of(chart);
    let mut writer = Writer {
        xml: Xml::default(),
        score: &score,
        written,
        part: chart.metadata.part_name.as_deref(),
        current: None,
        wedges: Vec::new(),
        gradual: Vec::new(),
        tempos: bar_tempos(score.chart, score.chart.opening_tempo().map_or(DEFAULT_BPM, |tempo| tempo.bpm)),
        said: Said::default(),
        slurs: Default::default(),
        cues: 0,
    };
    writer.document();
    let (mut losses, mut notes) = (score.losses.clone(), score.notes.clone());
    writer.said.tell(chart, &mut losses, &mut notes);
    let mut text = String::from(HEAD);
    text.push_str(&writer.xml.finish());
    Exported {
        format: Format::MusicXml,
        bytes: text.into_bytes(),
        losses,
        notes,
    }
}

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>\n<!DOCTYPE score-partwise PUBLIC \"-//Recordare//DTD MusicXML 4.0 Partwise//EN\" \"http://www.musicxml.org/dtds/partwise.dtd\">\n";

/// What had to be written another way, or not at all, counted as it's met.
#[derive(Debug, Default)]
struct Said {
    numbers: usize,
    rootless: usize,
    pushes: usize,
    stops: usize,
    hidden_words: usize,
    under_melody: usize,
    lanes: usize,
}

impl Said {
    fn tell(&self, chart: &Chart, losses: &mut Vec<String>, notes: &mut Vec<String>) {
        let say = |count: usize, what: &str, how: &str, list: &mut Vec<String>| {
            if count > 0 {
                list.push(crate::said(what, count, how));
            }
        };
        say(
            self.rootless,
            "Chords written as numbers in a chart that names no key",
            "their symbols are left out",
            losses,
        );
        say(self.numbers, "Chords written as numbers", "written by letter, in the key", notes);
        say(self.pushes, "Pushes and pulls", "written out as the rhythm they make", notes);
        say(self.stops, "Stop signs", "written as the word STOP", notes);
        say(
            self.hidden_words,
            "Bars sung between their written notes",
            "the words are on hidden notes",
            notes,
        );
        say(
            self.under_melody,
            "Bars whose chords have a rhythm of their own under a melody",
            "the chords are symbols over the melody's notes",
            notes,
        );
        say(self.lanes, "Melody lanes past the four voices a staff has", "left out", losses);
        let mut own = Vec::new();
        if chart.settings.media.is_some() || chart.settings.downbeat.is_some() {
            own.push("The recording it plays along to: a score names none");
        }
        if chart.sections.iter().any(|section| section.folded) {
            own.push("Which sections are folded: all are written in full");
        }
        losses.extend(own.into_iter().map(str::to_owned));
    }
}

/// Something written over or under the staff.
#[derive(Debug, Clone, PartialEq)]
enum Mark {
    Rehearsal(String),
    Tempo(f64),
    /// How far into a beat its second eighth is; none: even again.
    Swing(Option<f64>),
    Words(Words),
    Sign(RoadSign, String),
    Dynamic(DynamicLevel, bool),
    WedgeStarts(HairpinKind, usize, bool),
    WedgeStops(usize),
    /// A gradual tempo change: its word, and the dashes after it.
    Gradual(GradualKind, usize),
    /// Where its dashes end, and the tempo it got to, quarters a minute.
    GradualStops(usize, f64),
    /// `a tempo`, and the tempo that is, quarters a minute.
    ATempo(f64),
    Harmony {
        harmony: Harmony,
        hidden: bool,
    },
    /// The chord before stops here: a silence the tune goes on over.
    NoChord,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Words {
    text: String,
    above: bool,
    bold: bool,
    italic: bool,
    boxed: bool,
    /// The instrument it's for, whose colour it has.
    cue: Option<InstrumentGroup>,
}

/// A hairpin still open: which number it has, and where it ends.
struct Wedge {
    number: usize,
    ends: Ticks,
}

struct Writer<'s, 'c> {
    xml: Xml,
    score: &'s Score<'c>,
    /// Of a transposing instrument: how it is written.
    written: Option<Transposed>,
    part: Option<&'c str>,
    /// The chord symbol in force, and where its chord stops sounding.
    current: Option<(Harmony, Ticks)>,
    wedges: Vec<Wedge>,
    /// The gradual tempo changes still open.
    gradual: Vec<Wedge>,
    /// Every bar's tempos.
    tempos: Vec<Vec<Vec<TempoStretch>>>,
    said: Said,
    /// The numbers of the slurs open in each voice, the innermost last.
    slurs: [Vec<u8>; 5],
    /// The instrument cues written: each has an id of its own.
    cues: usize,
}

/// One stretch of a voice, ready to be written as notes.
struct Stretch<'b> {
    start: Ticks,
    end: Ticks,
    head: Head,
    stemless: bool,
    hidden: bool,
    tied_from: bool,
    tied: bool,
    /// The pitches the ties are on: a melody's chord may hold only some.
    /// None for all of them.
    held: Option<(Vec<(Spelling, u8)>, Vec<(Spelling, u8)>)>,
    /// The tuplet it's written in, where the chart says one.
    tuplet: Option<(u8, u8)>,
    /// Tied to nothing: left to ring.
    rings: bool,
    slur_starts: bool,
    slur_stops: bool,
    beam: (bool, bool),
    marks: Vec<&'static str>,
    /// The notes struck just before it, in no time of their own.
    graces: Vec<(Spelling, u8)>,
    /// How many strokes its stem has: a roll.
    tremolo: Option<u8>,
    /// A head of its own: `cross` or `ghost`.
    shape: Option<Shape>,
    /// The way its stem was asked to go.
    stem: Option<&'static str>,
    /// Another player's, to read and not to play.
    cue: bool,
    sung: Vec<&'b Sung>,
}

/// A note's head, when it isn't the plain one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Cross,
    Ghost,
}

impl Writer<'_, '_> {
    fn document(&mut self) {
        self.xml.open("score-partwise", &[("version", "4.0")]);
        self.identity();
        self.xml.open("part-list", &[]);
        self.xml.open("score-part", &[("id", "P1")]);
        self.xml.text("part-name", &[("print-object", "no")], self.part.unwrap_or("Chart"));
        self.xml.open("score-instrument", &[("id", "P1-I1")]);
        self.xml.text("instrument-name", &[], "Piano");
        self.xml.close();
        self.xml.open("midi-instrument", &[("id", "P1-I1")]);
        self.xml.number("midi-channel", 1);
        self.xml.number("midi-program", 1);
        self.xml.close();
        self.xml.close();
        self.xml.close();
        self.xml.open("part", &[("id", "P1")]);
        let signs = Signs::of(self.score);
        for at in 0..self.score.bars.len() {
            self.bar(at, &signs);
        }
        if self.score.bars.is_empty() {
            // A part has a bar at least.
            self.xml.open("measure", &[("number", "1")]);
            self.xml.open("attributes", &[]);
            self.xml.number("divisions", DIVISIONS);
            self.xml.close();
            self.xml.open("note", &[]);
            self.xml.empty("rest", &[("measure", "yes")]);
            self.xml.number("duration", QUARTER * 4);
            self.xml.close();
            self.xml.close();
        }
        self.xml.close();
    }

    /// The title, its credits, and the page.
    fn identity(&mut self) {
        let meta = &self.score.chart.metadata;
        let title = meta.title.as_deref().unwrap_or("Chart");
        let xml = &mut self.xml;
        xml.open("work", &[]);
        xml.text("work-title", &[], title);
        xml.close();
        xml.open("identification", &[]);
        let artist = meta.artist.as_deref();
        let composer = meta.composer.as_deref().or(meta.writer.as_deref());
        for (kind, name) in [
            ("composer", composer),
            ("lyricist", meta.lyricist.as_deref()),
            ("arranger", meta.arranger.as_deref()),
            ("artist", artist),
            ("transcriber", meta.transcriber.as_deref()),
        ] {
            if let Some(name) = name {
                xml.text("creator", &[("type", kind)], name);
            }
        }
        if let Some(rights) = &meta.copyright {
            xml.text("rights", &[], rights);
        }
        xml.open("encoding", &[]);
        xml.text("software", &[], "Keyflow");
        for element in ["accidental", "tie", "stem"] {
            xml.empty("supports", &[("element", element), ("type", "yes")]);
        }
        xml.empty("supports", &[("element", "beam"), ("type", "yes")]);
        xml.empty(
            "supports",
            &[("element", "print"), ("attribute", "new-system"), ("type", "yes"), ("value", "yes")],
        );
        xml.empty(
            "supports",
            &[("element", "print"), ("attribute", "new-page"), ("type", "yes"), ("value", "yes")],
        );
        xml.close();
        xml.close();
        // A4, at 7 mm a staff.
        xml.open("defaults", &[]);
        xml.open("scaling", &[]);
        xml.number("millimeters", 7);
        xml.number("tenths", 40);
        xml.close();
        xml.open("page-layout", &[]);
        xml.number("page-height", 1697);
        xml.number("page-width", 1200);
        xml.open("page-margins", &[("type", "both")]);
        for side in ["left-margin", "right-margin", "top-margin", "bottom-margin"] {
            xml.number(side, 86);
        }
        xml.close();
        xml.close();
        xml.close();
        let mut credit = |kind: &str, words: &str, (x, y): (&str, &str), justify: &str, size: &str| {
            xml.open("credit", &[("page", "1")]);
            xml.text("credit-type", &[], kind);
            xml.text(
                "credit-words",
                &[
                    ("default-x", x),
                    ("default-y", y),
                    ("justify", justify),
                    ("valign", "top"),
                    ("font-size", size),
                ],
                words,
            );
            xml.close();
        };
        credit("title", title, ("600", "1611"), "center", "22");
        if let Some(subtitle) = &meta.subtitle {
            credit("subtitle", subtitle, ("600", "1553"), "center", "14");
        }
        let transcriber = meta.transcriber.as_deref().map(|name| format!("Transcribed by {name}"));
        let names: Vec<&str> = artist.or(composer).into_iter().chain(transcriber.as_deref()).collect();
        if !names.is_empty() {
            credit("composer", &names.join("\n"), ("1114", "1511"), "right", "10");
        }
        if let Some(rights) = &meta.copyright {
            credit("rights", rights, ("600", "86"), "center", "8");
        }
    }

    fn bar(&mut self, at: usize, signs: &Signs) {
        let score = self.score;
        let bar = &score.bars[at];
        let before = at.checked_sub(1).map(|at| &score.bars[at]);
        let number = bar.number.to_string();
        let attributes: &[(&str, &str)] = if bar.counts_in || bar.pickup {
            &[("number", &number), ("implicit", "yes")]
        } else {
            &[("number", &number)]
        };
        self.xml.open("measure", attributes);
        match bar.measure.starts {
            Some(LayoutBreak::Line) => self.xml.empty("print", &[("new-system", "yes")]),
            Some(LayoutBreak::Page) => self.xml.empty("print", &[("new-page", "yes")]),
            None => {}
        }
        self.attributes(bar, before);
        self.left_barline(at, signs);
        let marks = self.marks(bar, before);
        self.music(bar, before, marks);
        // The jumps themselves are at the bar's end, by their own: a program
        // that takes a sign from its sound (MuseScore) would otherwise lose
        // where "D.S. al Coda" leaves off.
        for sign in bar.measure.road_signs().filter(|sign| sign.at_bar_end()) {
            sign_sound(&mut self.xml, sign);
        }
        self.right_barline(at, signs);
        self.xml.close();
    }

    fn attributes(&mut self, bar: &Bar, before: Option<&Bar>) {
        let key = bar.key.and_then(signature);
        let new_key = before.is_none_or(|before| before.key.and_then(signature) != key);
        let new_meter = before.is_none_or(|before| before.shown != bar.shown);
        let new_clef = before.is_none_or(|before| before.clef != bar.clef);
        let long_rest = bar.measure.rest_run.filter(|run| run.is_first() && run.bars > 1);
        let similes = (before.map_or(0, |before| repeated(before.measure)), repeated(bar.measure));
        if !(new_key || new_meter || new_clef || long_rest.is_some() || similes.0 != similes.1) {
            return;
        }
        let xml = &mut self.xml;
        xml.open("attributes", &[]);
        if before.is_none() {
            xml.number("divisions", DIVISIONS);
        }
        if new_key {
            let (fifths, mode) = key.unwrap_or((0, "major"));
            xml.open("key", &[]);
            xml.number("fifths", fifths);
            xml.text("mode", &[], mode);
            xml.close();
        }
        if new_meter {
            xml.open("time", &[]);
            xml.number("beats", bar.shown.0);
            xml.number("beat-type", bar.shown.1);
            xml.close();
        }
        if new_clef {
            let (sign, line) = match bar.clef {
                ChartClef::Treble => ("G", Some(2)),
                ChartClef::Bass => ("F", Some(4)),
                ChartClef::Alto => ("C", Some(3)),
                ChartClef::Tenor => ("C", Some(4)),
                ChartClef::Percussion => ("percussion", None),
            };
            xml.open("clef", &[]);
            xml.text("sign", &[], sign);
            if let Some(line) = line {
                xml.number("line", line);
            }
            xml.close();
        }
        if let Some(Transposed { steps, semitones }) = self.written.filter(|_| new_key) {
            // In letters it's by the key: up from G to A is one, where up
            // from B to D♭ was two.
            let steps = if let Some((fifths, _)) = key {
                let sounds = |steps: i32| i32::from(fifths) - (7 * semitones - 12 * steps);
                let ways = [steps, steps - 1, steps + 1];
                ways.into_iter().min_by_key(|steps| sounds(*steps).abs()).unwrap_or(steps)
            } else {
                steps
            };
            xml.open("transpose", &[]);
            xml.number("diatonic", -steps);
            xml.number("chromatic", -semitones);
            xml.close();
        }
        if let Some(run) = long_rest {
            xml.open("measure-style", &[]);
            xml.number("multiple-rest", run.bars);
            xml.close();
        }
        if similes.0 != similes.1 {
            xml.open("measure-style", &[]);
            if similes.1 > 0 {
                xml.text("measure-repeat", &[("type", "start")], &similes.1.to_string());
            } else {
                xml.empty("measure-repeat", &[("type", "stop")]);
            }
            xml.close();
        }
        xml.close();
    }

    fn left_barline(&mut self, at: usize, signs: &Signs) {
        let ending = signs.endings.iter().find(|ending| ending.from == at);
        if !signs.forward[at] && ending.is_none() {
            return;
        }
        self.xml.open("barline", &[("location", "left")]);
        if signs.forward[at] {
            self.xml.text("bar-style", &[], "heavy-light");
        }
        if let Some(ending) = ending {
            self.xml
                .text("ending", &[("number", &ending.numbers), ("type", "start")], &ending.label);
        }
        if signs.forward[at] {
            self.xml.empty("repeat", &[("direction", "forward")]);
        }
        self.xml.close();
    }

    fn right_barline(&mut self, at: usize, signs: &Signs) {
        let measure = self.score.bars[at].measure;
        let last = at + 1 == self.score.bars.len();
        let back = measure.end_repeat == RepeatMark::Backward;
        let ending = signs.endings.iter().find(|ending| ending.to == at);
        let style = match measure.end_barline {
            _ if back || last => Some("light-heavy"),
            BarlineStyle::Normal => None,
            BarlineStyle::LightHeavy => Some("light-heavy"),
            BarlineStyle::HeavyLight => Some("heavy-light"),
            BarlineStyle::LightLight => Some("light-light"),
            BarlineStyle::HeavyHeavy => Some("heavy-heavy"),
            BarlineStyle::Dashed => Some("dashed"),
            BarlineStyle::None => Some("none"),
        };
        if style.is_none() && ending.is_none() {
            return;
        }
        self.xml.open("barline", &[("location", "right")]);
        if let Some(style) = style {
            self.xml.text("bar-style", &[], style);
        }
        if let Some(ending) = ending {
            self.xml.empty(
                "ending",
                &[("number", &ending.numbers), ("type", if back { "stop" } else { "discontinue" })],
            );
        }
        if back {
            let times = measure.repeat_count.max(2).to_string();
            let attributes: &[(&str, &str)] = &[("direction", "backward"), ("times", &times)];
            self.xml.empty("repeat", &attributes[..if times == "2" { 1 } else { 2 }]);
        }
        self.xml.close();
    }

    /// Everything over and under a bar, in the order it stands there.
    fn marks(&mut self, bar: &Bar, before: Option<&Bar>) -> Vec<(Ticks, Mark)> {
        let unit = QUARTER * 4 / i64::from(bar.meter.1);
        let on_beat = |beat: u8| (i64::from(beat.max(1)) - 1).saturating_mul(unit).min(bar.length - 1);
        let measure = bar.measure;
        let mut out: Vec<(Ticks, Mark)> = Vec::new();
        let plain = |text: &str, above: bool| {
            Mark::Words(Words {
                text: text.to_owned(),
                above,
                ..Words::default()
            })
        };
        for sign in measure.staff_text.iter() {
            if let Some(road) = RoadSign::of(sign) {
                out.push((
                    if road.at_bar_end() { over_end(0, bar.length, unit) } else { 0 },
                    Mark::Sign(road, sign.text.clone()),
                ));
            }
        }
        if let Some(section) = bar.opens.filter(|section| !section.implicit) {
            out.push((0, Mark::Rehearsal(section.section.display_name())));
            if let Some(comment) = &section.section.comment {
                out.push((
                    0,
                    Mark::Words(Words {
                        text: format!("({comment})"),
                        above: true,
                        italic: true,
                        ..Words::default()
                    }),
                ));
            }
        }
        if before.is_none() {
            out.extend(self.score.tempo.map(|tempo| (0, Mark::Tempo(tempo))));
            out.extend(
                self.score
                    .chart
                    .settings
                    .swing
                    .filter(|swing| *swing > 0.5 && *swing < 1.0)
                    .map(|swing| (0, Mark::Swing(Some(swing)))),
            );
        }
        if measure.staff_text.iter().any(|text| Feel::of(text).is_some()) {
            let swung = self.score.chart.swung();
            let share = swung.get(bar.section).and_then(|bars| bars.get(bar.index)).copied().flatten();
            out.push((0, Mark::Swing(share)));
        }
        out.extend(bar.tempos.iter().map(|&(at, tempo)| (at, Mark::Tempo(tempo))));
        for text in words(measure) {
            out.push((
                on_beat(text.beat),
                Mark::Words(Words {
                    text: text.text.clone(),
                    above: text.placement == Placement::Above,
                    bold: text.bold,
                    italic: text.italic,
                    boxed: text.boxed,
                    ..Words::default()
                }),
            ));
        }
        for cue in &measure.text_cues {
            out.push((
                on_beat(cue.beat.unwrap_or(1)),
                Mark::Words(Words {
                    text: cue.text.clone(),
                    cue: Some(cue.group.clone()),
                    ..Words::default()
                }),
            ));
        }
        for marking in &measure.dynamics {
            out.push((
                on_beat(marking.beat.unwrap_or(1)),
                Mark::Words(Words {
                    text: marking.text.clone(),
                    above: true,
                    bold: true,
                    ..Words::default()
                }),
            ));
        }
        for figure in &measure.suspensions {
            out.push((on_beat(figure.beat), plain(&figure.figure, figure.placement == Placement::Above)));
        }
        for figure in &measure.figured_bass {
            let rows: Vec<String> = figure.rows.iter().map(|row| format!("{}{}", row.accidental, row.text)).collect();
            out.push((on_beat(figure.beat), plain(&rows.join("\n"), figure.placement == Placement::Above)));
        }
        for dynamic in &measure.classical_dynamics {
            out.push((
                on_beat(dynamic.beat),
                Mark::Dynamic(dynamic.level, dynamic.placement == Placement::Above),
            ));
        }
        self.wedges(bar, &mut out);
        self.paces(bar, &mut out);
        self.stops(bar, &mut out);
        self.harmonies(bar, &mut out);
        out.sort_by_key(|(at, _)| *at);
        out
    }

    fn wedges(&mut self, bar: &Bar, out: &mut Vec<(Ticks, Mark)>) {
        let unit = QUARTER * 4 / i64::from(bar.meter.1);
        for hairpin in &bar.measure.hairpins {
            let start = (i64::from(hairpin.start_beat.max(1)) - 1) * unit;
            let place = self.score.bars.iter().position(|other| other.at == bar.at).unwrap_or(0);
            let ends = hairpin_end(self.score, place, hairpin);
            let number = (1..)
                .find(|number| self.wedges.iter().all(|open| open.number != *number))
                .unwrap_or(1);
            self.wedges.push(Wedge { number, ends });
            out.push((
                start.min(bar.length - 1),
                Mark::WedgeStarts(hairpin.kind, number, hairpin.placement == Placement::Above),
            ));
        }
        let to = bar.at + bar.length;
        let last = self.score.bars.last().is_some_and(|last| last.at == bar.at);
        self.wedges.retain(|wedge| {
            let ends_here = wedge.ends <= to || last;
            if ends_here {
                out.push(((wedge.ends - bar.at).min(bar.length), Mark::WedgeStops(wedge.number)));
            }
            !ends_here
        });
    }

    /// `rit.` with its dashes, and `a tempo`.
    fn paces(&mut self, bar: &Bar, out: &mut Vec<(Ticks, Mark)>) {
        let unit = QUARTER * 4 / i64::from(bar.meter.1);
        let place = self.score.bars.iter().position(|other| other.at == bar.at).unwrap_or(0);
        let tempos: Vec<TempoStretch> = self
            .tempos
            .get(bar.section)
            .and_then(|bars| bars.get(bar.index))
            .cloned()
            .unwrap_or_default();
        for pace in &bar.measure.pace {
            let start = ((i64::from(pace.beat().max(1)) - 1) * unit).min(bar.length - 1);
            match pace {
                Pace::ATempo { .. } => {
                    let tempo = tempos.iter().find(|stretch| exact(stretch.at) >= start).or(tempos.last());
                    out.extend(tempo.map(|tempo| (start, Mark::ATempo(tempo.from))));
                }
                Pace::Gradual(gradual) => {
                    let ends = span_end(
                        self.score,
                        place,
                        gradual.start_beat,
                        (gradual.end_measure_offset, gradual.end_beat),
                    );
                    let number = (1..)
                        .find(|number| self.gradual.iter().all(|open| open.number != *number))
                        .unwrap_or(1);
                    self.gradual.push(Wedge { number, ends });
                    out.push((start, Mark::Gradual(gradual.kind, number)));
                }
            }
        }
        let to = bar.at + bar.length;
        let last = place + 1 == self.score.bars.len();
        self.gradual.retain(|open| {
            let ends_here = open.ends <= to || last;
            if ends_here {
                let at = (open.ends - bar.at).min(bar.length);
                let reached = tempos
                    .iter()
                    .rfind(|stretch| exact(stretch.at) < at)
                    .map_or(DEFAULT_BPM, |last| last.to);
                out.push((at, Mark::GradualStops(open.number, reached)));
            }
            !ends_here
        });
    }

    fn stops(&mut self, bar: &Bar, out: &mut Vec<(Ticks, Mark)>) {
        for sounding in &bar.chords {
            for command in sounding.chord.commands.iter().filter(|command| command.is_stop()) {
                self.said.stops += 1;
                let text = if command.is_stop_groove() { "STOP GROOVE" } else { "STOP" };
                let at = if command.is_stop_after() {
                    over_end(sounding.start, sounding.end.min(bar.length), beat(bar.meter))
                } else {
                    sounding.start
                };
                out.push((
                    at,
                    Mark::Words(Words {
                        text: text.into(),
                        above: true,
                        bold: true,
                        boxed: true,
                        ..Words::default()
                    }),
                ));
            }
        }
    }

    fn harmonies(&mut self, bar: &Bar, out: &mut Vec<(Ticks, Mark)>) {
        let always = self.score.chart.settings.get(ChartSetting::RepeatChordSymbols).is_some()
            && self.score.chart.settings.repeat_chord_symbols() == RepeatChordSymbols::Always;
        // A bar the tune rests in would read as a silent one without its chord.
        let rests = bar
            .lanes()
            .0
            .is_some_and(|lane| lane.iter().all(|tone| matches!(tone.head, Head::Rest)));
        // Under a tune the chords' own rests aren't written, and a chord is held
        // until something ends it.
        let sung = bar.lanes().0.is_some()
            && (!bar.chords.is_empty()
                || bar
                    .voices
                    .iter()
                    .flatten()
                    .any(|tone| !tone.cue && matches!(tone.head, Head::Pitches(_) | Head::Slash)));
        let silences = bar.strokes.iter().filter(|stroke| sung && stroke.kind != Kind::Chord);
        let mut silences = silences.map(|stroke| stroke.start).peekable();
        for (nth, sounding) in bar.chords.iter().enumerate() {
            while let Some(at) = silences.next_if(|at| *at < sounding.start) {
                if self.current.take().is_some() {
                    out.push((at, Mark::NoChord));
                }
            }
            let chord = sounding.chord;
            self.said.pushes += usize::from(chord.push_pull.is_some());
            let Some(harmony) = Harmony::of(&chord.parsed, sounding.key) else {
                self.said.rootless += 1;
                continue;
            };
            self.said.numbers += usize::from(chord.root.is_key_relative());
            let still = self
                .current
                .as_ref()
                .is_some_and(|(before, ends)| *before == harmony && *ends >= bar.at + sounding.start);
            let opens = nth == 0 && bar.opens.is_some();
            self.current = Some((harmony.clone(), bar.at + sounding.end));
            if !still || opens || always || (nth == 0 && rests) {
                out.push((
                    sounding.start,
                    Mark::Harmony {
                        harmony,
                        hidden: sounding.simile,
                    },
                ));
            }
        }
        for at in silences {
            if self.current.take().is_some() {
                out.push((at, Mark::NoChord));
            }
        }
    }

    /// The bar's voices, with `marks` among the first one's notes.
    fn music(&mut self, bar: &Bar, before: Option<&Bar>, marks: Vec<(Ticks, Mark)>) {
        let (own, others) = bar.lanes();
        let lead: Vec<Stretch> = match own {
            Some(lane) => lane.iter().map(tone_stretch).collect(),
            None => {
                let held_in = before
                    .filter(|before| before.lanes().0.is_none())
                    .and_then(|before| before.strokes.last())
                    .is_some_and(|last| last.tied);
                stroke_stretches(bar, held_in)
            }
        };
        let sings = |at: Ticks| {
            lead.iter()
                .any(|note| note.start == at && matches!(note.head, Head::Pitches(_) | Head::Slash))
        };
        let on_notes = bar.sung.iter().all(|sung| sings(sung.at));
        let lead = lead.into_iter().map(|mut note| {
            if on_notes {
                note.sung = bar.sung.iter().filter(|sung| sung.at == note.start).collect();
            }
            note
        });
        let own_rhythm = |stroke: &Stroke| match stroke.kind {
            Kind::Chord => !stroke.beat || !stroke.marks.is_empty(),
            Kind::Rest => true,
            Kind::Space => false,
        };
        self.said.under_melody += usize::from(own.is_some() && bar.strokes.iter().any(own_rhythm));
        // The words may need the last of a staff's four voices.
        let lanes = if on_notes { WORDS_VOICE } else { WORDS_VOICE - 1 };
        self.said.lanes += (bar.voices.len() + usize::from(own.is_none())).saturating_sub(lanes);
        let mut accidentals = Accidentals::of(bar);
        self.voice(1, &lead.collect::<Vec<_>>(), bar, marks, &mut accidentals);
        for (voice, lane) in (2..).zip(others.take(lanes - 1)) {
            self.back(bar.length);
            self.voice(
                voice,
                &lane.iter().map(tone_stretch).collect::<Vec<_>>(),
                bar,
                Vec::new(),
                &mut accidentals,
            );
        }
        if !on_notes {
            self.said.hidden_words += 1;
            self.back(bar.length);
            self.words_voice(bar);
        }
    }

    fn back(&mut self, by: Ticks) {
        self.xml.open("backup", &[]);
        self.xml.number("duration", by);
        self.xml.close();
    }

    /// The hidden notes a bar's words are on.
    fn words_voice(&mut self, bar: &Bar) {
        // From the bar's start: a held word's line is measured by the notes.
        let mut places: Vec<Ticks> = bar.sung.iter().map(|sung| sung.at.min(bar.length - 1)).chain([0]).collect();
        places.sort_unstable();
        places.dedup();
        let ends = places.iter().skip(1).copied().chain([bar.length]);
        let stretches: Vec<Stretch> = places
            .iter()
            .zip(ends)
            .map(|(&start, end)| Stretch {
                hidden: true,
                sung: bar.sung.iter().filter(|sung| sung.at.min(bar.length - 1) == start).collect(),
                ..stretch(start, end, Head::Slash)
            })
            .collect();
        self.voice(WORDS_VOICE, &stretches, bar, Vec::new(), &mut Accidentals::of(bar));
    }

    fn voice(&mut self, voice: usize, notes: &[Stretch], bar: &Bar, marks: Vec<(Ticks, Mark)>, accidentals: &mut Accidentals) {
        let mut marks = marks.into_iter().peekable();
        let whole = match notes {
            [] => Some(false),
            [only] if only.head == Head::Rest && only.marks.is_empty() && only.end - only.start == bar.length => Some(true),
            _ => None,
        };
        if let Some(shown) = whole {
            while let Some((at, mark)) = marks.next_if(|(at, _)| *at < bar.length) {
                self.mark(&mark, at, bar);
            }
            // A bar with nothing in it is left blank: a rest that isn't shown.
            self.xml.open("note", if shown { &[] } else { &[("print-object", "no")] });
            self.xml.empty("rest", &[("measure", "yes")]);
            self.xml.number("duration", bar.length);
            self.xml.number("voice", voice);
            self.xml.close();
        } else {
            let places: Vec<(Ticks, Ticks)> = notes.iter().map(|note| (note.start, note.end)).collect();
            let tuplets: Vec<Option<(u8, u8)>> = notes.iter().map(|note| note.tuplet).collect();
            let pieces = rhythm::write(&places, &tuplets, bar.length);
            let stands = |written: &Written| {
                let note = &notes[written.of];
                !note.stemless && !note.hidden && matches!(note.head, Head::Pitches(_) | Head::Slash)
            };
            let by_hand = pieces.iter().map(|written| {
                let (begins, stops) = notes[written.of].beam;
                (begins && written.first, stops && written.last)
            });
            let by_hand = chord_chart::chart::melody::beams(by_hand);
            for (written, beams) in pieces.iter().zip(beams(&pieces, bar.meter, &by_hand, stands)) {
                let note = &notes[written.of];
                while let Some((at, mark)) = marks.next_if(|(at, _)| *at < written.start + written.length) {
                    self.mark(&mark, at - written.start, bar);
                }
                self.note(voice, note, (written, &beams), bar, accidentals);
            }
        }
        for (_, mark) in marks {
            self.mark(&mark, 0, bar);
        }
    }

    fn note(&mut self, voice: usize, note: &Stretch, (written, beams): (&Written, &[&str]), bar: &Bar, accidentals: &mut Accidentals) {
        if note.head == Head::Space {
            self.xml.open("forward", &[]);
            self.xml.number("duration", written.length);
            self.xml.number("voice", voice);
            self.xml.close();
            return;
        }
        let pitches: Vec<Option<(Spelling, u8)>> = match &note.head {
            Head::Pitches(pitches) => pitches.iter().copied().map(Some).collect(),
            Head::Slash => vec![Some(middle(bar))],
            Head::Rest | Head::Space => vec![None],
        };
        let sounds = note.head != Head::Rest;
        let shown = sounds && !note.hidden;
        if written.first {
            self.graces(voice, note, accidentals);
        }
        for (nth, pitch) in pitches.into_iter().enumerate() {
            let on = |side: fn(&(Vec<(Spelling, u8)>, Vec<(Spelling, u8)>)) -> &Vec<(Spelling, u8)>| {
                let slash = note.head == Head::Slash;
                slash
                    || note
                        .held
                        .as_ref()
                        .is_none_or(|held| pitch.is_some_and(|pitch| side(held).contains(&pitch)))
            };
            let stops = shown && (!written.first || (note.tied_from && on(|held| &held.0)));
            let starts = shown && (!written.last || (note.tied && on(|held| &held.1)));
            self.xml.open(
                "note",
                if note.hidden {
                    &[("print-object", "no"), ("print-lyric", "yes")]
                } else {
                    &[]
                },
            );
            if note.hidden || note.cue {
                self.xml.empty("cue", &[]);
            }
            if nth > 0 {
                self.xml.empty("chord", &[]);
            }
            match pitch {
                Some((name, octave)) => self.pitch(name, octave),
                None => self.xml.empty("rest", &[]),
            }
            self.xml.number("duration", written.length);
            // A cue has no sound to tie.
            if stops && !note.cue {
                self.xml.empty("tie", &[("type", "stop")]);
            }
            if starts && !note.cue {
                self.xml.empty("tie", &[("type", "start")]);
            }
            self.xml.number("voice", voice);
            self.xml.text("type", &[], written.value);
            for _ in 0..written.dots {
                self.xml.empty("dot", &[]);
            }
            if let (Some((name, octave)), Head::Pitches(_)) = (pitch, &note.head)
                && let Some(accidental) = accidentals.needed(name, octave, stops)
            {
                self.xml.text("accidental", &[], accidental);
            }
            if let Some(tuplet) = written.tuplet {
                self.xml.open("time-modification", &[]);
                self.xml.number("actual-notes", tuplet.actual);
                self.xml.number("normal-notes", tuplet.normal);
                self.xml.close();
            }
            if note.stemless {
                self.xml.text("stem", &[], "none");
            } else if let Some(way) = note.stem {
                self.xml.text("stem", &[], way);
            } else if bar.voices.len() > 1 && sounds && !note.hidden {
                self.xml.text("stem", &[], if voice % 2 == 1 { "up" } else { "down" });
            }
            match note.shape {
                Some(Shape::Cross) => self.xml.text("notehead", &[], "x"),
                Some(Shape::Ghost) => self.xml.text("notehead", &[("parentheses", "yes")], "normal"),
                None if note.head == Head::Slash => self.xml.text("notehead", &[], "slash"),
                None => {}
            }
            // A chord has one stem, so its first note's beams.
            for (level, beam) in (1..).zip(beams.iter().filter(|_| nth == 0)) {
                self.xml.text("beam", &[("number", &i32::to_string(&level))], beam);
            }
            self.notations(voice, note, written, nth == 0, (stops, starts));
            if nth == 0 && written.first {
                for sung in &note.sung {
                    self.lyric(sung);
                }
            }
            self.xml.close();
        }
    }

    /// The small notes before `note`.
    fn graces(&mut self, voice: usize, note: &Stretch, accidentals: &mut Accidentals) {
        for &(name, octave) in &note.graces {
            self.xml.open("note", &[]);
            self.xml
                .empty("grace", &[("slash", if note.graces.len() == 1 { "yes" } else { "no" })]);
            self.pitch(name, octave);
            self.xml.number("voice", voice);
            self.xml.text("type", &[], if note.graces.len() == 1 { "eighth" } else { "16th" });
            if let Some(accidental) = accidentals.needed(name, octave, false) {
                self.xml.text("accidental", &[], accidental);
            }
            self.xml.close();
        }
    }

    fn pitch(&mut self, name: Spelling, octave: u8) {
        self.xml.open("pitch", &[]);
        self.xml.text("step", &[], &name.letter.name().to_string());
        if name.accidental != 0 {
            self.xml.number("alter", name.accidental);
        }
        self.xml.number("octave", octave);
        self.xml.close();
    }

    fn notations(&mut self, voice: usize, note: &Stretch, written: &Written, first: bool, (stops, starts): (bool, bool)) {
        let tuplet = written
            .tuplet
            .filter(|tuplet| first && !note.hidden && (tuplet.starts || tuplet.stops));
        let slur_stops = first && note.slur_stops && written.last;
        let slur_starts = first && note.slur_starts && written.first;
        let marks: &[&str] = if first && written.first { &note.marks } else { &[] };
        let rings = note.rings && written.last;
        let tremolo = note.tremolo.filter(|_| first);
        if !(stops || starts || rings || tremolo.is_some() || tuplet.is_some() || slur_stops || slur_starts || !marks.is_empty()) {
            return;
        }
        let xml = &mut self.xml;
        xml.open("notations", &[]);
        if stops {
            xml.empty("tied", &[("type", "stop")]);
        }
        if starts {
            xml.empty("tied", &[("type", "start")]);
        }
        if rings {
            xml.empty("tied", &[("type", "let-ring")]);
        }
        // Slurs open together have a number each (MusicXML has six), and one
        // starting where another ends takes a different one.
        let slurs = &mut self.slurs[voice.min(4)];
        let stopped = if slur_stops { slurs.pop() } else { None };
        if let Some(number) = stopped {
            xml.empty("slur", &[("type", "stop"), ("number", &number.to_string())]);
        }
        if slur_starts && let Some(number) = (1..=6).find(|n| !slurs.contains(n) && stopped != Some(*n)) {
            slurs.push(number);
            xml.empty("slur", &[("type", "start"), ("number", &number.to_string())]);
        }
        if let Some(tuplet) = tuplet {
            if tuplet.starts {
                xml.empty("tuplet", &[("type", "start"), ("bracket", "yes")]);
            }
            if tuplet.stops {
                xml.empty("tuplet", &[("type", "stop")]);
            }
        }
        if let Some(strokes) = tremolo {
            xml.open("ornaments", &[]);
            xml.text("tremolo", &[("type", "single")], &strokes.to_string());
            xml.close();
        }
        if marks.iter().any(|mark| *mark != "fermata") {
            xml.open("articulations", &[]);
            for mark in marks.iter().filter(|mark| **mark != "fermata") {
                if *mark == "strong-accent" {
                    xml.empty(mark, &[("type", "up")]);
                } else {
                    xml.empty(mark, &[]);
                }
            }
            xml.close();
        }
        if marks.contains(&"fermata") {
            xml.empty("fermata", &[("type", "upright")]);
        }
        xml.close();
    }

    fn lyric(&mut self, sung: &Sung) {
        let verse = sung.verse.to_string();
        let syllabic = match (sung.continues, sung.hyphen) {
            (false, false) => "single",
            (false, true) => "begin",
            (true, true) => "middle",
            (true, false) => "end",
        };
        self.xml.open("lyric", &[("number", &verse)]);
        self.xml.text("syllabic", &[], syllabic);
        self.xml.text("text", &[], &sung.text);
        if sung.held {
            self.xml.empty("extend", &[]);
        }
        if sung.ends_line {
            self.xml.empty("end-line", &[]);
        }
        self.xml.close();
    }

    /// One thing over or under the staff, `offset` after the note it's
    /// written before.
    fn mark(&mut self, mark: &Mark, offset: Ticks, bar: &Bar) {
        if let Mark::Harmony { harmony, hidden } = mark {
            self.harmony(harmony, *hidden, offset);
            return;
        }
        if matches!(mark, Mark::NoChord) {
            let xml = &mut self.xml;
            xml.open("harmony", &[("print-object", "no")]);
            // The format asks for a root even of no chord; this one isn't shown.
            xml.open("root", &[]);
            xml.text("root-step", &[("text", "")], "C");
            xml.close();
            xml.text("kind", &[("text", "")], "none");
            if offset > 0 {
                xml.number("offset", offset);
            }
            xml.close();
            return;
        }
        let placed = |above: bool| if above { "above" } else { "below" };
        let id;
        let attributes: Vec<(&str, &str)> = match mark {
            Mark::Words(Words {
                above, cue: Some(group), ..
            }) => {
                id = format!(
                    "cue-{}-{}-{}",
                    bar.number + 1000,
                    group.to_string().replace(|c: char| !c.is_alphanumeric(), "-"),
                    self.cues
                );
                self.cues += 1;
                vec![("placement", placed(*above)), ("id", &id)]
            }
            Mark::Words(Words { above, .. }) | Mark::Dynamic(_, above) | Mark::WedgeStarts(_, _, above) => {
                vec![("placement", placed(*above))]
            }
            Mark::WedgeStops(_) | Mark::GradualStops(..) => Vec::new(),
            Mark::Rehearsal(_)
            | Mark::Tempo(_)
            | Mark::Gradual(..)
            | Mark::ATempo(_)
            | Mark::Swing(_)
            | Mark::Sign(..)
            | Mark::NoChord
            | Mark::Harmony { .. } => vec![("placement", "above")],
        };
        let xml = &mut self.xml;
        xml.open("direction", &attributes);
        xml.open("direction-type", &[]);
        direction_type(xml, mark, bar.meter);
        xml.close();
        if let Mark::Gradual(_, number) = mark {
            xml.open("direction-type", &[]);
            xml.empty("dashes", &[("type", "start"), ("number", &number.to_string())]);
            xml.close();
        }
        if offset > 0 {
            xml.number("offset", offset);
        }
        match mark {
            Mark::Tempo(tempo) => xml.empty("sound", &[("tempo", &trimmed(*tempo))]),
            Mark::GradualStops(_, tempo) | Mark::ATempo(tempo) => xml.empty("sound", &[("tempo", &trimmed(*tempo))]),
            Mark::Swing(None) => {
                xml.open("sound", &[]);
                xml.open("swing", &[]);
                xml.empty("straight", &[]);
                xml.close();
                xml.close();
            }
            Mark::Swing(Some(swing)) => {
                // In twelfths of the beat, where it is so many: 2:1 is a triplet's.
                let twelfths = (swing * 12.0).round();
                let (first, whole) = if (swing * 12.0 - twelfths).abs() < 0.01 {
                    (twelfths as i64, 12)
                } else {
                    ((swing * 100.0).round() as i64, 100)
                };
                let by = match (first, whole) {
                    (8, 12) => 4,
                    (9, 12) => 3,
                    (10, 12) => 2,
                    _ => 1,
                };
                xml.open("sound", &[]);
                xml.open("swing", &[]);
                xml.number("first", first / by);
                xml.number("second", (whole - first) / by);
                xml.text("swing-type", &[], "eighth");
                xml.close();
                xml.close();
            }
            Mark::Sign(sign, _) if !sign.at_bar_end() => sign_sound(xml, *sign),
            _ => {}
        }
        xml.close();
    }

    fn harmony(&mut self, harmony: &Harmony, hidden: bool, offset: Ticks) {
        let xml = &mut self.xml;
        xml.open("harmony", if hidden { &[("print-object", "no")] } else { &[] });
        let note = |xml: &mut Xml, step: &'static str, alter: &'static str, name: Spelling| {
            xml.text(step, &[], &name.letter.name().to_string());
            if name.accidental != 0 {
                xml.number(alter, name.accidental);
            }
        };
        xml.open("root", &[]);
        note(xml, "root-step", "root-alter", harmony.root);
        xml.close();
        xml.text("kind", &[("text", &harmony.text)], harmony.kind);
        if let Some(bass) = harmony.bass {
            xml.open("bass", if harmony.bass_below { &[("arrangement", "vertical")] } else { &[] });
            note(xml, "bass-step", "bass-alter", bass);
            xml.close();
        }
        for degree in &harmony.degrees {
            xml.open("degree", &[]);
            xml.number("degree-value", degree.value);
            xml.number("degree-alter", degree.alter);
            xml.text("degree-type", &[], degree.change.name());
            xml.close();
        }
        if offset > 0 {
            xml.number("offset", offset);
        }
        xml.close();
    }
}

/// Where words about the end of `start` to `end` stand: from the first
/// beat of its second half, so they end near it and aren't read with what
/// comes after.
fn over_end(start: Ticks, end: Ticks, beat: Ticks) -> Ticks {
    let half = (end - start) / 2;
    (start + (half + beat - 1) / beat * beat).min(end)
}

fn sign_sound(xml: &mut Xml, sign: RoadSign) {
    let (name, value) = match sign {
        RoadSign::Segno => ("segno", "segno"),
        RoadSign::Coda => ("coda", "coda"),
        RoadSign::ToCoda => ("tocoda", "coda"),
        RoadSign::Fine => ("fine", "yes"),
        RoadSign::DalSegno(_) => ("dalsegno", "segno"),
        RoadSign::DaCapo(_) => ("dacapo", "yes"),
    };
    xml.empty("sound", &[(name, value)]);
}

fn direction_type(xml: &mut Xml, mark: &Mark, meter: (u8, u8)) {
    match mark {
        Mark::Rehearsal(name) => xml.text("rehearsal", &[("enclosure", "square"), ("font-weight", "bold")], name),
        Mark::Tempo(tempo) => {
            xml.open("metronome", &[("parentheses", "no")]);
            xml.text("beat-unit", &[], "quarter");
            if beat(meter) > QUARTER {
                xml.empty("beat-unit-dot", &[]);
            }
            xml.text("per-minute", &[], &trimmed(tempo * QUARTER as f64 / beat(meter) as f64));
            xml.close();
        }
        Mark::Swing(share) => xml.text("words", &[], if share.is_some() { "Swing" } else { "Straight" }),
        Mark::Words(Words {
            text,
            bold,
            italic,
            boxed,
            cue,
            ..
        }) => {
            let colour = cue.as_ref().map(|group| {
                let (r, g, b, _) = group.color_rgba();
                format!("#{r:02X}{g:02X}{b:02X}")
            });
            let mut attributes: Vec<(&str, &str)> = vec![
                ("font-weight", if *bold { "bold" } else { "normal" }),
                ("font-style", if *italic { "italic" } else { "normal" }),
            ];
            if *boxed {
                attributes.push(("enclosure", "rectangle"));
            }
            attributes.extend(colour.as_deref().map(|colour| ("color", colour)));
            xml.text("words", &attributes, text);
        }
        Mark::Sign(RoadSign::Segno, _) => xml.empty("segno", &[]),
        Mark::Sign(RoadSign::Coda, _) => xml.empty("coda", &[]),
        Mark::Sign(_, words) => xml.text("words", &[("font-weight", "bold")], words),
        Mark::Dynamic(level, _) => {
            xml.open("dynamics", &[]);
            xml.empty(level.as_str(), &[]);
            xml.close();
        }
        Mark::WedgeStarts(kind, number, _) => {
            let kind = match kind {
                HairpinKind::Crescendo => "crescendo",
                HairpinKind::Decrescendo => "diminuendo",
            };
            xml.empty("wedge", &[("type", kind), ("number", &number.to_string())]);
        }
        Mark::WedgeStops(number) => xml.empty("wedge", &[("type", "stop"), ("number", &number.to_string())]),
        Mark::Gradual(kind, _) => xml.text("words", &[("font-weight", "normal"), ("font-style", "italic")], kind.printed()),
        Mark::ATempo(_) => xml.text("words", &[("font-weight", "normal"), ("font-style", "italic")], "a tempo"),
        Mark::GradualStops(number, _) => xml.empty("dashes", &[("type", "stop"), ("number", &number.to_string())]),
        Mark::Harmony { .. } | Mark::NoChord => {}
    }
}

/// A number without a `.0` it doesn't need.
fn trimmed(number: f64) -> String {
    let text = format!("{number:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// The pitch on the staff's middle line, as the key has it (so no
/// accidental stands before a slash).
fn middle(bar: &Bar) -> (Spelling, u8) {
    let (letter, octave) = match bar.clef {
        ChartClef::Treble | ChartClef::Percussion => ('B', 4),
        ChartClef::Bass => ('D', 3),
        ChartClef::Alto => ('C', 4),
        ChartClef::Tenor => ('A', 3),
    };
    let letter = spelling::Letter::from_char(letter).expect("a note's letter");
    (Spelling::new(letter, in_key(letter, bar)), octave)
}

/// The accidental the bar's key signature gives `letter`.
fn in_key(letter: spelling::Letter, bar: &Bar) -> i8 {
    const SHARPS: &str = "FCGDAEB";
    let fifths = bar.key.and_then(signature).map_or(0, |(fifths, _)| fifths);
    let place = SHARPS.find(letter.name()).unwrap_or(0) as i8;
    if fifths > place {
        1
    } else if -fifths > 6 - place {
        -1
    } else {
        0
    }
}

/// The accidentals in force in a bar.
struct Accidentals {
    key: [i8; 7],
    here: Vec<(Spelling, u8)>,
}

impl Accidentals {
    fn of(bar: &Bar) -> Accidentals {
        let mut key = [0; 7];
        for letter in spelling::Letter::ALL {
            key[letter.index() as usize] = in_key(letter, bar);
        }
        Accidentals { key, here: Vec::new() }
    }

    /// The accidental to write before a note, if it needs one.
    fn needed(&mut self, name: Spelling, octave: u8, held: bool) -> Option<&'static str> {
        let before = self
            .here
            .iter()
            .rev()
            .find(|(there, at)| there.letter == name.letter && *at == octave);
        let now = before.map_or(self.key[name.letter.index() as usize], |(there, _)| there.accidental);
        if held || now == name.accidental {
            return None;
        }
        self.here.push((name, octave));
        Some(match name.accidental {
            -2 => "flat-flat",
            -1 => "flat",
            0 => "natural",
            1 => "sharp",
            _ => "double-sharp",
        })
    }
}

fn stretch<'b>(start: Ticks, end: Ticks, head: Head) -> Stretch<'b> {
    Stretch {
        start,
        end,
        head,
        stemless: false,
        hidden: false,
        tied_from: false,
        tied: false,
        held: None,
        tuplet: None,
        rings: false,
        slur_starts: false,
        slur_stops: false,
        beam: (false, false),
        marks: Vec::new(),
        graces: Vec::new(),
        tremolo: None,
        shape: None,
        stem: None,
        cue: false,
        sung: Vec::new(),
    }
}

fn tone_stretch<'b>(tone: &Tone) -> Stretch<'b> {
    let has = |name: &str| tone.marks.iter().any(|mark| mark == name);
    // A drum's flam and drag are strokes on the note's own line.
    let own = match &tone.head {
        Head::Pitches(pitches) => pitches.first().copied(),
        Head::Slash | Head::Rest | Head::Space => None,
    };
    let strokes = if has("drag") { 2 } else { usize::from(has("flam")) };
    let written = tone.marks.iter().filter_map(|mark| grace_pitches(mark)).flatten();
    let graces = written
        .filter_map(|(name, octave)| Some((Spelling::parse(name.trim_end_matches('n'))?, octave)))
        .chain(own.into_iter().cycle().take(strokes))
        .collect();
    let marks = tone.marks.iter().filter_map(|mark| articulation(mark)).collect();
    Stretch {
        tied_from: tone.tied_from,
        tied: tone.tied && !tone.rings,
        held: Some((tone.held_from.clone(), tone.held_on.clone())),
        tuplet: tone.tuplet,
        rings: tone.rings || has("let-ring"),
        slur_starts: tone.slur_starts,
        slur_stops: tone.slur_stops,
        beam: tone.beam,
        marks,
        cue: tone.cue,
        graces,
        tremolo: (1..=3).find(|strokes| has(&format!("tremolo{strokes}"))),
        shape: if has("cross") {
            Some(Shape::Cross)
        } else {
            has("ghost").then_some(Shape::Ghost)
        },
        stem: if has("stem-up") {
            Some("up")
        } else {
            has("stem-down").then_some("down")
        },
        ..stretch(tone.start, tone.end, tone.head.clone())
    }
}

/// A bar's strokes, `held_in` when the bar before ties into the first.
fn stroke_stretches<'b>(bar: &Bar, held_in: bool) -> Vec<Stretch<'b>> {
    let mut tied_from = held_in;
    let unit = QUARTER * 4 / i64::from(bar.meter.1);
    bar.strokes
        .iter()
        .map(|stroke: &Stroke| {
            let head = match stroke.kind {
                Kind::Chord => Head::Slash,
                Kind::Rest => Head::Rest,
                Kind::Space => Head::Space,
            };
            let length = stroke.end - stroke.start;
            let whole_beat = length == unit || length == beat(bar.meter);
            let held = std::mem::replace(&mut tied_from, stroke.tied);
            Stretch {
                stemless: stroke.beat && whole_beat,
                tied_from: held && stroke.kind == Kind::Chord,
                tied: stroke.tied,
                marks: stroke.marks.iter().filter_map(stroke_mark).collect(),
                ..stretch(stroke.start, stroke.end, head)
            }
        })
        .collect()
}

fn stroke_mark(command: &Command) -> Option<&'static str> {
    match command {
        Command::Fermata => Some("fermata"),
        Command::Accent | Command::AccentOnPush => Some("accent"),
        Command::Marcato => Some("strong-accent"),
        Command::Staccato => Some("staccato"),
        Command::Stop | Command::StopAfter | Command::StopGroove | Command::StopGrooveAfter => None,
    }
}

fn articulation(name: &str) -> Option<&'static str> {
    match name {
        "staccato" => Some("staccato"),
        "accent" => Some("accent"),
        "tenuto" => Some("tenuto"),
        "marcato" => Some("strong-accent"),
        "staccatissimo" => Some("staccatissimo"),
        "fall" => Some("falloff"),
        "fermata" => Some("fermata"),
        _ => None,
    }
}

/// An ending bracket over the bars `from` to `to`.
struct Ending {
    from: usize,
    to: usize,
    numbers: String,
    label: String,
}

/// The chart's repeats, over the score's bars. A chart's `:|` goes back to
/// its section's start when no `|:` opens it; a score's needs one there.
struct Signs {
    forward: Vec<bool>,
    endings: Vec<Ending>,
}

impl Signs {
    fn of(score: &Score) -> Signs {
        let mut forward = vec![false; score.bars.len()];
        let mut endings: Vec<Ending> = Vec::new();
        // Where a `:|` with no `|:` of its own goes back to.
        let mut from = 0;
        let mut after_repeat = false;
        for (at, bar) in score.bars.iter().enumerate() {
            let measure = bar.measure;
            // After a repeat and the endings that follow it.
            let past = after_repeat && measure.volta_start.is_none() && endings.last().is_none_or(|ending| at > ending.to);
            if bar.opens.is_some() || past {
                from = at;
                after_repeat = false;
            }
            if measure.start_repeat == RepeatMark::Forward {
                from = at;
                forward[at] = true;
            }
            if measure.end_repeat == RepeatMark::Backward {
                forward[from] = true;
                after_repeat = true;
            }
            if let Some(volta) = &measure.volta_start {
                let long = usize::from(volta.length_measures.max(1));
                let to = (at..(at + long).min(score.bars.len()))
                    .take_while(|other| {
                        *other == at || (score.bars[*other].opens.is_none() && score.bars[*other].measure.volta_start.is_none())
                    })
                    .last()
                    .unwrap_or(at);
                let numbers: Vec<String> = volta.numbers.iter().map(u8::to_string).collect();
                let label = if volta.label.is_empty() {
                    format!("{}.", numbers.join(", "))
                } else {
                    volta.label.clone()
                };
                endings.push(Ending {
                    from: at,
                    to,
                    numbers: numbers.join(","),
                    label,
                });
            }
        }
        Signs { forward, endings }
    }
}

/// How many bars the repeat sign over `measure` stands for: none, one, or
/// several.
fn repeated(measure: &Measure) -> usize {
    match measure.simile_run {
        Some(run) => run.bars,
        None => usize::from(measure.simile),
    }
}
