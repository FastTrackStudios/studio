//! What "the same chart" means: a projection of a parsed chart that keeps
//! everything the chart says (header, settings, sections, bars, meters,
//! every chord with its spelling, length, push and marks, rests, spaces,
//! cues, dynamics, hairpins, key and tempo changes, lyrics, melodies,
//! repeats) and drops what only the source carries (spans, positions,
//! parser bookkeeping, comments, whitespace). Each fact is a line tagged
//! with its [`Feature`], so a difference names the feature that didn't
//! come through.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use chord_chart::Chart;
use chord_chart::chart::types::{Measure, RhythmElement};
use chord_chart::time::{MusicalPositionExt, TimeSignature};

/// A kind of thing a chart says, as the round trip reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Feature {
    Title,
    Header,
    Setting,
    Section,
    Bar,
    Meter,
    Chord,
    Rhythm,
    Push,
    Articulation,
    Rest,
    LongRest,
    LayoutBreak,
    Barline,
    Space,
    Cue,
    StaffText,
    Dynamic,
    Hairpin,
    KeyChange,
    TempoChange,
    Pace,
    Lyrics,
    Melody,
    Repeat,
    Simile,
}

impl Feature {
    pub fn name(self) -> &'static str {
        match self {
            Feature::Title => "title",
            Feature::Header => "header",
            Feature::Setting => "settings",
            Feature::Section => "sections",
            Feature::Bar => "bars",
            Feature::Meter => "meters",
            Feature::Chord => "chords",
            Feature::Rhythm => "rhythm",
            Feature::Push => "pushes",
            Feature::Articulation => "articulations",
            Feature::Rest => "rests",
            Feature::LongRest => "multi-measure rests",
            Feature::LayoutBreak => "layout breaks",
            Feature::Barline => "double, final and dashed barlines",
            Feature::Space => "spaces",
            Feature::Cue => "instrument cues",
            Feature::StaffText => "text cues",
            Feature::Dynamic => "dynamics",
            Feature::Hairpin => "hairpins",
            Feature::KeyChange => "key changes",
            Feature::TempoChange => "tempo changes",
            Feature::Pace => "gradual tempo changes",
            Feature::Lyrics => "lyrics",
            Feature::Melody => "melodies",
            Feature::Repeat => "repeats",
            Feature::Simile => "simile bars",
        }
    }
}

/// A chart as its facts, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub facts: Vec<(Feature, String)>,
}

fn beats(d: &chord_chart::time::MusicalDuration, ts: (u8, u8)) -> String {
    format!("{:.3}", d.to_beats(TimeSignature::new(u32::from(ts.0), u32::from(ts.1))))
}

/// A chord's spelling-bearing name and its root's spelling, for counting
/// spelling changes.
pub fn chord_names(chart: &Chart) -> Vec<String> {
    chart
        .sections
        .iter()
        .flat_map(|s| s.measures().iter())
        .flat_map(|m| m.chords.iter())
        .filter(|c| c.full_symbol != "s")
        .map(|c| c.full_symbol.clone())
        .collect()
}

fn bar_facts(m: &Measure, facts: &mut Vec<(Feature, String)>) {
    let ts = m.time_signature;
    facts.push((Feature::Bar, "bar".into()));
    facts.push((Feature::Meter, format!("{}/{}", ts.0, ts.1)));
    for element in &m.rhythm_elements {
        match element {
            RhythmElement::Chord(c) if c.full_symbol == "s" => facts.push((Feature::Space, format!("space@{}", beats(&c.duration, ts)))),
            RhythmElement::Chord(c) => {
                facts.push((Feature::Chord, c.full_symbol.clone()));
                facts.push((
                    Feature::Rhythm,
                    format!("{}@{} {:?}", c.full_symbol, beats(&c.duration, ts), c.rhythm),
                ));
                if let Some((push, amount)) = &c.push_pull {
                    facts.push((
                        Feature::Push,
                        format!("{} {} {amount}", c.full_symbol, if *push { "push" } else { "pull" }),
                    ));
                }
                let mut commands: Vec<String> = c.commands.iter().map(|k| format!("{k:?}")).collect();
                commands.sort();
                if !commands.is_empty() {
                    facts.push((Feature::Articulation, format!("{} {}", c.full_symbol, commands.join(" "))));
                }
            }
            RhythmElement::Rest(r) => facts.push((Feature::Rest, format!("rest@{} {:?}", beats(&r.duration, ts), r.rhythm))),
            RhythmElement::Space(s) => facts.push((Feature::Space, format!("space@{}", beats(&s.duration, ts)))),
        }
    }
    for cue in &m.text_cues {
        facts.push((Feature::Cue, format!("{:?} {:?} @{:?}", cue.group, cue.text, cue.beat)));
    }
    for text in &m.staff_text {
        facts.push((
            Feature::StaffText,
            format!(
                "{:?} @{} {:?} {}{}{}",
                text.text, text.beat, text.placement, text.boxed, text.bold, text.italic
            ),
        ));
    }
    for d in &m.dynamics {
        facts.push((Feature::Dynamic, format!("marking {:?} @{:?}", d.text, d.beat)));
    }
    for d in &m.classical_dynamics {
        facts.push((Feature::Dynamic, format!("{:?} @{} {:?}", d.level, d.beat, d.placement)));
    }
    for h in &m.hairpins {
        facts.push((
            Feature::Hairpin,
            format!(
                "{:?} {}..+{}:{} {:?}",
                h.kind, h.start_beat, h.end_measure_offset, h.end_beat, h.placement
            ),
        ));
    }
    for pace in &m.pace {
        facts.push((Feature::Pace, pace.written()));
    }
    for melody in &m.melodies {
        facts.push((Feature::Melody, format!("{melody:?}")));
    }
    if m.repeat_count > 1
        || !matches!(m.start_repeat, chord_chart::chart::RepeatMark::None)
        || !matches!(m.end_repeat, chord_chart::chart::RepeatMark::None)
        || m.volta_start.is_some()
    {
        facts.push((
            Feature::Repeat,
            format!("{} {:?} {:?} {:?}", m.repeat_count, m.start_repeat, m.end_repeat, m.volta_start),
        ));
    }
    if let Some(run) = m.rest_run {
        facts.push((Feature::LongRest, format!("{} of {}", run.index + 1, run.bars)));
    }
    if let Some(starts) = m.starts {
        facts.push((Feature::LayoutBreak, format!("{starts:?}")));
    }
    if let Some(line) = keyflow_lang::text::barlines::written(m.end_barline) {
        facts.push((Feature::Barline, line.into()));
    }
    if m.simile {
        facts.push((Feature::Simile, "%".into()));
    }
}

/// The facts a parsed chart says.
pub fn shape(chart: &Chart) -> Shape {
    let mut facts: Vec<(Feature, String)> = Vec::new();
    let meta = &chart.metadata;
    facts.push((Feature::Title, format!("{:?} {:?}", meta.title, meta.subtitle)));
    let mut header = String::new();
    let _ = write!(
        header,
        "artist {:?} transcriber {:?} composer {:?} writer {:?} tempo {:?} key {:?} meter {:?}",
        meta.artist,
        meta.transcriber,
        meta.composer,
        meta.writer,
        chart.tempo.as_ref().map(|t| format!("{:.2}", t.bpm)),
        chart.initial_key.as_ref().map(ToString::to_string),
        chart
            .initial_time_signature
            .as_ref()
            .or(chart.time_signature.as_ref())
            .map(|t| (t.numerator, t.denominator)),
    );
    facts.push((Feature::Header, header));
    let s = &chart.settings;
    let settings: Vec<String> = crate::SETTINGS.iter().map(|k| format!("{k:?}={:?}", s.get(*k))).collect();
    facts.push((
        Feature::Setting,
        format!(
            "{settings:?} push {:?} swing {:?} downbeat {:?} media {:?}",
            s.push_mode, s.swing, s.downbeat, s.media
        ),
    ));
    for (index, section) in chart.sections.iter().enumerate() {
        let head = &section.section;
        facts.push((
            Feature::Section,
            format!(
                "{:?} {:?}{:?} {:?} {:?} {}",
                head.section_type,
                head.number,
                head.split_letter,
                head.comment,
                head.name,
                section.measures().len()
            ),
        ));
        // A key change at the bar it names, counted over the whole chart
        // (`#D` after a section's last bar is the next one's first).
        for key in chart.key_changes.iter().filter(|k| k.section_index == index) {
            let before: usize = chart.sections.iter().take(index).map(|s| s.measures().len()).sum();
            let bar = before + usize::try_from(key.position.total_duration.measure.max(0)).unwrap_or(0);
            facts.push((
                Feature::KeyChange,
                format!("{} @bar {bar} beat {}", key.to_key, key.position.total_duration.beat),
            ));
        }
        for measure in section.measures() {
            bar_facts(measure, &mut facts);
        }
        for track in &section.tracks {
            if let Some(line) = &track.lyrics {
                for syllable in &line.syllables {
                    facts.push((
                        Feature::Lyrics,
                        format!(
                            "{:?} {:?} {} {:.3} {} {}",
                            track.name,
                            syllable.text,
                            syllable.measure_index,
                            syllable.beat,
                            syllable.hyphen_after,
                            syllable.line_break_after
                        ),
                    ));
                }
            }
            if track.melody.is_some() {
                facts.push((Feature::Melody, "melody track".into()));
            }
        }
    }
    for tempo in &chart.tempo_changes {
        facts.push((
            Feature::TempoChange,
            format!("{:.2} @{:?}", tempo.to_tempo.bpm, tempo.position.total_duration),
        ));
    }
    Shape { facts }
}

impl Shape {
    /// The features whose facts differ from `other`'s, and the first fact of each that differs.
    pub fn differences(&self, other: &Shape) -> Vec<(Feature, String)> {
        let features: BTreeSet<Feature> = self.facts.iter().chain(&other.facts).map(|(f, _)| *f).collect();
        let mut out = Vec::new();
        for feature in features {
            let mine: Vec<&String> = self.facts.iter().filter(|(f, _)| *f == feature).map(|(_, s)| s).collect();
            let theirs: Vec<&String> = other.facts.iter().filter(|(f, _)| *f == feature).map(|(_, s)| s).collect();
            if mine != theirs {
                let at = mine
                    .iter()
                    .zip(&theirs)
                    .position(|(a, b)| a != b)
                    .unwrap_or(mine.len().min(theirs.len()));
                out.push((
                    feature,
                    format!(
                        "#{at}: {:?} -> {:?} ({} vs {})",
                        mine.get(at),
                        theirs.get(at),
                        mine.len(),
                        theirs.len()
                    ),
                ));
            }
        }
        out
    }

    /// Which features it uses at all.
    pub fn features(&self) -> BTreeSet<Feature> {
        self.facts.iter().map(|(f, _)| *f).collect()
    }
}
