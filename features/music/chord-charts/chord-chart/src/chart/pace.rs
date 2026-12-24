//! A tempo that moves little by little: `rit 1..+2 ->70bpm`, `accel 3..+1`,
//! `a tempo`, written as a hairpin is (a line before the bar, or in it), and
//! the one reading of every tempo a chart writes ([`bar_tempos`]) that its
//! playing, its song's tempo map and its MIDI file all go by.

use facet::Facet;

use super::Chart;
use crate::time::Tempo;

/// Which way a [`GradualTempo`] goes, and the word it is written with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Facet)]
#[repr(u8)]
pub enum GradualKind {
    Ritardando,
    Rallentando,
    Accelerando,
}

impl GradualKind {
    /// The kind a word says (`rit`, `rit.`, `ritardando`…).
    #[must_use]
    pub fn parse(word: &str) -> Option<GradualKind> {
        match word.strip_suffix('.').unwrap_or(word) {
            "rit" | "ritardando" => Some(GradualKind::Ritardando),
            "rall" | "rallentando" => Some(GradualKind::Rallentando),
            "accel" | "accelerando" => Some(GradualKind::Accelerando),
            _ => None,
        }
    }

    /// As a chart writes it.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            GradualKind::Ritardando => "rit",
            GradualKind::Rallentando => "rall",
            GradualKind::Accelerando => "accel",
        }
    }

    /// As it's printed over the staff.
    #[must_use]
    pub const fn printed(self) -> &'static str {
        match self {
            GradualKind::Ritardando => "rit.",
            GradualKind::Rallentando => "rall.",
            GradualKind::Accelerando => "accel.",
        }
    }

    /// The tempo it gets to, of the one it leaves, when none is written.
    const fn reaches(self) -> f64 {
        match self {
            GradualKind::Ritardando | GradualKind::Rallentando => 0.75,
            GradualKind::Accelerando => 4.0 / 3.0,
        }
    }
}

/// The tempo moving little by little from the start of a beat to the end of
/// another, in its own bar or some bars on: a hairpin for the tempo.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct GradualTempo {
    pub kind: GradualKind,
    /// 1-based beat of its own bar.
    pub start_beat: u8,
    /// How many bars on it ends (0: in its own).
    pub end_measure_offset: u16,
    /// 1-based beat it ends with there; `u8::MAX`: that bar's last.
    pub end_beat: u8,
    /// The tempo it gets to, when one is written.
    pub to: Option<Tempo>,
}

/// What a bar says about how the tempo moves.
#[derive(Debug, Clone, PartialEq, Facet)]
#[repr(u8)]
pub enum Pace {
    Gradual(GradualTempo),
    /// `a tempo`: from this beat (1-based) as it was before it moved.
    ATempo {
        beat: u8,
    },
}

impl Pace {
    /// The pace `words` open with, and how many of them say it: `rit`, its
    /// span (`1..+2:3`) and the tempo it gets to (`->70bpm`), or `a tempo`
    /// (`a tempo@3`). A word alone runs over its bar.
    #[must_use]
    pub fn read(words: &[&str]) -> Option<(Pace, usize)> {
        if let ["a", tempo, ..] = words {
            let beat = match tempo.strip_prefix("tempo")? {
                "" => 1,
                at => at.strip_prefix('@')?.parse().ok().filter(|beat| *beat > 0)?,
            };
            return Some((Pace::ATempo { beat }, 2));
        }
        let kind = GradualKind::parse(words.first()?)?;
        let mut read = 1;
        let (mut start_beat, mut end) = (1, (0, u8::MAX));
        if let Some((from, to)) = words.get(1).and_then(|span| span.split_once("..")) {
            start_beat = from.parse().ok().filter(|beat| *beat > 0)?;
            end = span_end(to)?;
            read += 1;
        }
        let to = words
            .get(read)
            .and_then(|word| word.strip_prefix("->"))
            .and_then(Tempo::parse_text)
            .filter(|tempo| tempo.bpm > 0.0);
        read += usize::from(to.is_some());
        let gradual = GradualTempo {
            kind,
            start_beat,
            end_measure_offset: end.0,
            end_beat: end.1,
            to,
        };
        Some((Pace::Gradual(gradual), read))
    }

    /// The pace a whole line says.
    #[must_use]
    pub fn of_line(line: &str) -> Option<Pace> {
        let words: Vec<&str> = line.split_whitespace().collect();
        Pace::read(&words).filter(|(_, read)| *read == words.len()).map(|(pace, _)| pace)
    }

    /// The beat it starts on, from 1.
    #[must_use]
    pub const fn beat(&self) -> u8 {
        match self {
            Pace::Gradual(gradual) => gradual.start_beat,
            Pace::ATempo { beat } => *beat,
        }
    }

    /// As a chart writes it.
    #[must_use]
    pub fn written(&self) -> String {
        match self {
            Pace::ATempo { beat: 1 } => "a tempo".to_owned(),
            Pace::ATempo { beat } => format!("a tempo@{beat}"),
            Pace::Gradual(gradual) => {
                let end = match (gradual.end_measure_offset, gradual.end_beat) {
                    (on, u8::MAX) => format!("+{on}"),
                    (0, beat) => beat.to_string(),
                    (on, beat) => format!("+{on}:{beat}"),
                };
                let to = gradual.to.map_or_else(String::new, |to| format!(" ->{}", to.to_text((4, 4))));
                format!("{} {}..{end}{to}", gradual.kind.word(), gradual.start_beat)
            }
        }
    }
}

/// `4`: beat 4 of its own bar; `+2:3`: beat 3 two bars on; `+2`: all of it.
fn span_end(end: &str) -> Option<(u16, u8)> {
    let beat = |beat: &str| beat.parse().ok().filter(|beat| *beat > 0);
    match end.strip_prefix('+') {
        None => Some((0, beat(end)?)),
        Some(later) => match later.split_once(':') {
            Some((bars, at)) => Some((bars.parse().ok()?, beat(at)?)),
            None => Some((later.parse().ok()?, u8::MAX)),
        },
    }
}

/// A stretch of a bar at one tempo, or moving from one to another evenly in
/// time. Places are quarter notes from the barline, tempos quarters a minute.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoStretch {
    pub at: f64,
    pub until: f64,
    pub from: f64,
    pub to: f64,
}

impl TempoStretch {
    #[must_use]
    pub fn seconds(&self) -> f64 {
        (self.until - self.at) * 120.0 / (self.from + self.to)
    }

    /// How fast the tempo moves, in beats a minute each second.
    #[must_use]
    pub fn slope(&self) -> f64 {
        let seconds = self.seconds();
        if seconds > 0.0 { (self.to - self.from) / seconds } else { 0.0 }
    }

    /// The part of it from `at` to `until`.
    #[must_use]
    pub fn part(&self, at: f64, until: f64) -> TempoStretch {
        let length = self.until - self.at;
        let tempo = |place: f64| along(self.from, self.to, (place - self.at) / length);
        TempoStretch {
            at,
            until,
            from: tempo(at),
            to: tempo(until),
        }
    }
}

/// The tempo `way` (0 to 1) of the music through a change from `from` to
/// `to` that is even in time: its square is what's even in the music.
fn along(from: f64, to: f64, way: f64) -> f64 {
    if way <= 0.0 {
        from
    } else if way >= 1.0 {
        to
    } else {
        (from * from + (to * to - from * from) * way).sqrt()
    }
}

/// What happens to the tempo at a place in a bar.
enum Turn {
    Step(f64),
    Back,
    Gradual { factor: f64, to: Option<f64>, over: f64 },
}

/// A change under way: from, to, the quarters it takes and has taken.
struct Moving {
    from: f64,
    to: f64,
    over: f64,
    done: f64,
}

/// The tempos of every written bar, by section and bar in it, each bar's
/// stretches in order and filling it. The chart opens at `opening`.
///
/// A tempo written inside a bar starts at its beat, off the beat too; one
/// written past the bar's end is the next bar's. A
/// gradual change ends at the next tempo mark or `a tempo`, or with its
/// section, and what it got to holds until one.
#[must_use]
pub fn bar_tempos(chart: &Chart, opening: f64) -> Vec<Vec<Vec<TempoStretch>>> {
    // The tempo now, and the one `a tempo` goes back to.
    let (mut bpm, mut steady) = (opening, opening);
    let mut moving: Option<Moving> = None;
    let mut sections = Vec::with_capacity(chart.sections.len());
    for (s, section) in chart.sections.iter().enumerate() {
        let lengths: Vec<f64> = section.measures().iter().map(|bar| quarters(bar.time_signature)).collect();
        let mut bars = Vec::with_capacity(lengths.len());
        for (i, measure) in section.measures().iter().enumerate() {
            let length = lengths[i];
            let beat = 4.0
                / f64::from(match measure.time_signature.1 {
                    0 => 4,
                    unit => unit,
                });
            let mut turns: Vec<(f64, Turn)> = chart
                .tempo_changes
                .iter()
                .filter(|change| change.to_tempo.bpm > 0.0 && change.section_index == s)
                .filter(|change| usize::try_from(change.position.total_duration.measure).unwrap_or(0) == i)
                .map(|change| {
                    let place = &change.position.total_duration;
                    let beats = f64::from(place.beat.max(0)) + f64::from(place.subdivision) / 1000.0;
                    (beats * beat, Turn::Step(change.to_tempo.bpm))
                })
                .collect();
            turns.extend(measure.pace.iter().map(|pace| {
                let at = f64::from(pace.beat().max(1) - 1) * beat;
                let turn = match pace {
                    Pace::ATempo { .. } => Turn::Back,
                    Pace::Gradual(gradual) => {
                        let last = i + usize::from(gradual.end_measure_offset);
                        let before: f64 = lengths[i..last.min(lengths.len())].iter().sum();
                        let into = lengths.get(last).map_or(0.0, |length| {
                            let unit = section.measures()[last].time_signature.1.max(1);
                            (f64::from(gradual.end_beat) * 4.0 / f64::from(unit)).min(*length)
                        });
                        Turn::Gradual {
                            factor: gradual.kind.reaches(),
                            to: gradual.to.map(|to| to.bpm),
                            over: (before + into - at).max(0.0),
                        }
                    }
                };
                (at, turn)
            }));
            // At one place: the tempo first, then what moves it.
            turns.sort_by(|(a, one), (b, other)| {
                let gradual = |turn: &Turn| matches!(turn, Turn::Gradual { .. });
                a.total_cmp(b).then(gradual(one).cmp(&gradual(other)))
            });
            let mut stretches = Vec::new();
            let mut at = 0.0;
            for (place, turn) in turns {
                run(&mut stretches, &mut moving, &mut bpm, at, place.min(length));
                at = place.min(length);
                match turn {
                    Turn::Step(to) => {
                        (bpm, steady) = (to, to);
                        moving = None;
                    }
                    Turn::Back => {
                        bpm = steady;
                        moving = None;
                    }
                    Turn::Gradual { factor, to, over } => {
                        moving = (over > 0.0).then(|| Moving {
                            from: bpm,
                            to: to.unwrap_or(bpm * factor),
                            over,
                            done: 0.0,
                        });
                    }
                }
            }
            run(&mut stretches, &mut moving, &mut bpm, at, length);
            bars.push(stretches);
        }
        sections.push(bars);
    }
    sections
}

/// The stretches from `at` to `until` of a bar, what's moving taken along.
fn run(out: &mut Vec<TempoStretch>, moving: &mut Option<Moving>, bpm: &mut f64, at: f64, until: f64) {
    let mut from = at;
    if let Some(change) = moving
        && until > from
    {
        let left = change.over - change.done;
        let to = until.min(from + left);
        change.done += to - from;
        let ends = change.done >= change.over - 1e-9;
        let reached = if ends {
            change.to
        } else {
            along(change.from, change.to, change.done / change.over)
        };
        out.push(TempoStretch {
            at: from,
            until: to,
            from: *bpm,
            to: reached,
        });
        (*bpm, from) = (reached, to);
        if ends {
            *moving = None;
        }
    }
    if until > from + 1e-9 {
        out.push(TempoStretch {
            at: from,
            until,
            from: *bpm,
            to: *bpm,
        });
    }
}

/// A bar's length in quarter notes, one with no meter read as 4/4.
fn quarters(meter: (u8, u8)) -> f64 {
    match meter {
        (0, _) | (_, 0) => 4.0,
        (beats, unit) => f64::from(beats) * 4.0 / f64::from(unit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pace_is_written_as_it_is_read() {
        for text in ["rit 1..+2:1 ->70bpm", "rall 3..4", "accel 1..+1", "a tempo", "a tempo@3"] {
            assert_eq!(Pace::of_line(text).map(|pace| pace.written()).as_deref(), Some(text));
        }
        assert_eq!(
            Pace::of_line("rit.").map(|pace| pace.written()).as_deref(),
            Some("rit 1..+0"),
            "alone, over its bar"
        );
        for other in ["ritual", "a", "a tempos", "rit 0..2", "rit 1..+1 C", "accel 1..x"] {
            assert_eq!(Pace::of_line(other), None, "{other}");
        }
    }

    #[test]
    fn a_change_even_in_time_is_the_sum_of_its_parts() {
        let whole = TempoStretch {
            at: 0.0,
            until: 8.0,
            from: 120.0,
            to: 60.0,
        };
        assert!((whole.seconds() - 8.0 * 60.0 / 90.0).abs() < 1e-9, "at its middle tempo");
        let parts = [whole.part(0.0, 3.0), whole.part(3.0, 8.0)];
        assert!((parts.iter().map(TempoStretch::seconds).sum::<f64>() - whole.seconds()).abs() < 1e-9);
        assert!((parts[0].slope() - whole.slope()).abs() < 1e-9);
    }
}
