//! A mark selected on the page itself, as MuseScore selects one: a dynamic,
//! a hairpin, a cue, a tempo or meter change, an ending, a road sign, a
//! chord's accent. Pressed, it alone is selected; Delete takes it off;
//! a double-click (or Enter) types it again; Shift+→ / ← makes a hairpin
//! longer or shorter.

use chart::{Articulation, BarMark, ChartAction, ChartPage, ChartViewAction, Feel, Navigation, Swell};
use chord_chart::chart::notations::HairpinKind;
use tool::{Anchor, Geometry, Point, Rect};

use crate::gesture::{Editing, Entry, Selected, Typing};
use crate::modes::Model;
use crate::tools::Context;

/// A mark selected, and the bar it is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marked {
    pub bar: u32,
    pub what: What,
}

/// Which of its bar's marks it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Mark(BarMark),
    /// Words for the band, over the bar or under it.
    Cue {
        words: String,
        over: bool,
    },
    /// An instrument's cue (`drums`, `drums:3`).
    Whose {
        who: String,
        words: String,
    },
    /// The key from the bar on.
    Key(String),
    /// What the chord on `beat` is marked with.
    Chord {
        beat: u32,
        articulation: Articulation,
    },
    /// The chord on `beat` played early or late.
    Push {
        beat: u32,
    },
}

/// The kinds of anchor that are marks, beside those a press already takes.
const KINDS: [&str; 10] = [
    "cue", "text", "dynamic", "hairpin", "volta", "tempo", "time", "key", "mark", "simile",
];

/// The mark `anchor` draws, or none: something else, or a line's opening
/// key or meter, which is the chart's own and not a change.
fn of(anchor: &Anchor, page: &ChartPage, model: Option<&Model>) -> Option<Marked> {
    let bar = anchor.num("bar") as u32;
    let drawn = page.bar(bar)?;
    let words = || anchor.text("mark_words").to_owned();
    let number = || anchor.text("mark_number").parse::<u32>().ok();
    let mark = |mark: BarMark| Some(What::Mark(mark));
    let what = match anchor.kind.as_ref() {
        "dynamic" => mark(BarMark::Dynamic {
            level: anchor.text("dynamic_level").to_owned(),
            beat: anchor.text("dynamic_beat").parse().unwrap_or(1),
        }),
        "tempo" => mark(BarMark::Tempo { bpm: number()? }),
        "volta" => mark(BarMark::Ending {
            number: u8::try_from(number()?).ok()?,
        }),
        "simile" => mark(BarMark::RepeatBar),
        "hairpin" => return hairpin(anchor, bar, model?),
        "text" if anchor.text("mark_words").is_empty() => None,
        "text" if let Some(feel) = Feel::from_words(anchor.text("mark_words")) => mark(BarMark::Feel { feel }),
        "text" => match Navigation::from_words(anchor.text("mark_words")) {
            Some(sign) => mark(BarMark::Navigation { sign }),
            None => Some(What::Cue {
                words: words(),
                over: anchor.text("mark_over") == "true",
            }),
        },
        "cue" => Some(What::Whose {
            who: anchor.text("mark_whose").to_owned(),
            words: words(),
        }),
        "time" if drawn.meter_change => mark(BarMark::Meter {
            numerator: drawn.meter.0,
            denominator: drawn.meter.1,
            once: false,
        }),
        "key" => drawn.key.clone().filter(|_| bar > 1).map(What::Key),
        "mark" => on_a_chord(anchor.text("is"), (anchor.num("beat") as u32).max(1)),
        _ => None,
    }?;
    Some(Marked { bar, what })
}

/// The mark over a chord the engraver names `is`.
fn on_a_chord(is: &str, beat: u32) -> Option<What> {
    let articulation = match is {
        "accent" => Articulation::Accent,
        "staccato" => Articulation::Staccato,
        "marcato" => Articulation::Marcato,
        "fermata" => Articulation::Fermata,
        "stop_sign" => Articulation::Stop,
        "push_marker" => return Some(What::Push { beat }),
        _ => return None,
    };
    Some(What::Chord { beat, articulation })
}

/// The hairpin `anchor` draws a piece of: the whole of it, from the bar it
/// starts in.
fn hairpin(anchor: &Anchor, bar: u32, model: &Model) -> Option<Marked> {
    let bar = bar.checked_sub(anchor.text("mark_bars_in").parse().unwrap_or(0))?;
    let beat: u8 = anchor.text("mark_beat").parse().ok()?;
    let bars = keyflow_lang::edit::bars(&model.chart);
    let hairpin = bars
        .get((bar as usize).checked_sub(1)?)?
        .hairpins
        .iter()
        .find(|hairpin| hairpin.start_beat.max(1) == beat)?;
    let mark = BarMark::Hairpin {
        swell: match hairpin.kind {
            HairpinKind::Crescendo => Swell::Crescendo,
            HairpinKind::Decrescendo => Swell::Diminuendo,
        },
        bars: u8::try_from(hairpin.end_measure_offset).ok()?.saturating_add(1),
        beat,
        until: if hairpin.end_beat == u8::MAX { 0 } else { hairpin.end_beat },
    };
    Some(Marked {
        bar,
        what: What::Mark(mark),
    })
}

/// The mark drawn at `at`, the topmost.
pub fn at(geometry: &Geometry, page: &ChartPage, model: Option<&Model>, at: Point) -> Option<Marked> {
    geometry
        .at(at)
        .into_iter()
        .filter(|anchor| KINDS.contains(&anchor.kind.as_ref()))
        .find_map(|anchor| of(anchor, page, model))
}

impl Marked {
    /// What the page draws it as: a hairpin over a line's end is two pieces.
    pub fn drawn<'a>(&self, geometry: &'a Geometry, page: &ChartPage, model: Option<&Model>) -> Vec<&'a Anchor> {
        geometry
            .anchors
            .iter()
            .filter(|anchor| KINDS.contains(&anchor.kind.as_ref()) && of(anchor, page, model).as_ref() == Some(self))
            .fold(Vec::new(), |mut drawn: Vec<&Anchor>, anchor| {
                // A meter is drawn as a sign in a sign: one of the two.
                if drawn.iter().all(|had| had.rect != anchor.rect) {
                    drawn.push(anchor);
                }
                drawn
            })
    }

    /// The beat of a dynamic that has no letters yet: its field is open.
    fn unwritten(&self) -> Option<u32> {
        match &self.what {
            What::Mark(BarMark::Dynamic { level, beat }) if level.is_empty() => Some(u32::from(*beat)),
            _ => None,
        }
    }

    /// The edit that takes it off its bar.
    fn off(&self) -> ChartAction {
        let bar = self.bar;
        match &self.what {
            What::Mark(mark) => ChartAction::SetBarMark {
                bar,
                mark: mark.clone(),
                on: false,
            },
            What::Cue { over: true, .. } => ChartAction::SetCue { bar, cue: "^".into() },
            What::Cue { over: false, .. } => ChartAction::SetCue {
                bar,
                cue: UNDER_GONE.into(),
            },
            What::Whose { who, .. } => ChartAction::SetCue {
                bar,
                cue: format!("@{who}"),
            },
            What::Key(_) => ChartAction::SetKey { bar, key: String::new() },
            What::Chord { beat, articulation } => ChartAction::SetArticulation {
                bar,
                beat: *beat,
                articulation: *articulation,
                on: false,
            },
            What::Push { beat } => ChartAction::SetPush {
                bar,
                beat: *beat,
                pushed: false,
                by: chart::Push::Eighth,
            },
        }
    }

    /// The field that types it again, with what it says now; none for a mark
    /// that has nothing to type.
    fn typing(&self) -> Option<Typing> {
        match &self.what {
            What::Mark(BarMark::Dynamic { level, .. }) => Typing::new(Entry::Mark, level),
            What::Mark(BarMark::Tempo { bpm }) => Typing::new(Entry::Mark, bpm.to_string()),
            What::Mark(BarMark::Meter {
                numerator, denominator, ..
            }) => Typing::new(Entry::Mark, format!("{numerator}/{denominator}")),
            What::Mark(BarMark::Ending { number }) => Typing::new(Entry::Mark, number.to_string()),
            What::Cue { words, over } => Typing::new(Entry::Cue, format!("{}{words}", if *over { "^" } else { "" })),
            What::Whose { who, words } => Typing::new(Entry::Cue, format!("@{who} {words}")),
            What::Key(key) => Typing::new(Entry::Key, key),
            What::Mark(_) | What::Chord { .. } | What::Push { .. } => None,
        }
        // The next key replaces it, an edit goes on from it (MuseScore's
        // text opened with a double-click has all of it selected).
        .map(|typing| Typing { selected: true, ..typing })
    }

    /// `typed` in its place: the edit, none when it says the same, or why it
    /// can't be read.
    fn retyped(&self, typed: &str) -> Result<Option<ChartAction>, String> {
        let typed = typed.trim();
        if self.typing().is_some_and(|had| had.text == typed) {
            return Ok(None);
        }
        if typed.is_empty() {
            return Ok(Some(self.off()));
        }
        let bar = self.bar;
        let mark = match &self.what {
            What::Mark(BarMark::Dynamic { beat, .. }) => {
                let level = typed.to_lowercase();
                if !chart::DYNAMICS.contains(&level.as_str()) {
                    return Err(format!("{typed} is no dynamic: {}", chart::DYNAMICS.join(" ")));
                }
                BarMark::Dynamic { level, beat: *beat }
            }
            What::Mark(BarMark::Tempo { .. }) => {
                let bpm = typed
                    .trim_end_matches("bpm")
                    .trim()
                    .parse()
                    .ok()
                    .filter(|bpm| (20..=400).contains(bpm))
                    .ok_or("A tempo is a number from 20 to 400")?;
                BarMark::Tempo { bpm }
            }
            What::Mark(BarMark::Meter { once, .. }) => {
                let read = typed
                    .split_once('/')
                    .and_then(|(over, under)| Some((over.trim().parse().ok()?, under.trim().parse().ok()?)));
                let (numerator, denominator) = read
                    .filter(|(over, under): &(u8, u8)| *over > 0 && [1, 2, 4, 8, 16, 32].contains(under))
                    .ok_or("A meter is two numbers: 6/8")?;
                BarMark::Meter {
                    numerator,
                    denominator,
                    once: *once,
                }
            }
            What::Mark(BarMark::Ending { .. }) => {
                let number = typed
                    .trim_end_matches('.')
                    .parse()
                    .ok()
                    .filter(|number| (1..=9).contains(number))
                    .ok_or("An ending is a number from 1 to 9")?;
                BarMark::Ending { number }
            }
            What::Whose { .. } | What::Cue { .. } => {
                return Ok(Some(ChartAction::SetCue {
                    bar,
                    cue: typed.to_owned(),
                }));
            }
            What::Key(_) => {
                return Ok(Some(ChartAction::SetKey {
                    bar,
                    key: typed.to_owned(),
                }));
            }
            What::Mark(_) | What::Chord { .. } | What::Push { .. } => return Ok(None),
        };
        Ok(Some(ChartAction::SetBarMark { bar, mark, on: true }))
    }

    /// The hairpin ending `by` beats later (or earlier): itself and the edit;
    /// none for another mark, or one that would be no hairpin.
    fn longer(&self, by: i32, page: &ChartPage) -> Option<Marked> {
        let What::Mark(BarMark::Hairpin { swell, bars, beat, until }) = &self.what else {
            return None;
        };
        let beats = |bar: u32| page.bar(bar).map(|bar| bar.beats() as i32);
        let mut last = self.bar + u32::from(*bars) - 1;
        let mut end = if *until == 0 { beats(last)? } else { i32::from(*until) } + by.signum();
        if end > beats(last)? {
            last += 1;
            end = 1;
            // In its section: a hairpin stops with it.
            if page.section_of(last) != page.section_of(self.bar) {
                return None;
            }
        } else if end < 1 {
            last = last.checked_sub(1)?;
            end = beats(last)?;
        }
        if (last, end) < (self.bar, i32::from(*beat)) {
            return None;
        }
        let until = if end == beats(last)? { 0 } else { u8::try_from(end).ok()? };
        let mark = BarMark::Hairpin {
            swell: *swell,
            bars: u8::try_from(last - self.bar + 1).ok()?,
            beat: *beat,
            until,
        };
        Some(Marked {
            bar: self.bar,
            what: What::Mark(mark),
        })
    }

    /// Whether it says something that can be typed again.
    #[must_use]
    pub fn retypes(&self) -> bool {
        self.typing().is_some()
    }

    /// Whether it ends somewhere, which can be moved.
    #[must_use]
    pub fn stretches(&self) -> bool {
        matches!(self.what, What::Mark(BarMark::Hairpin { .. }))
    }

    /// The beat it's on or starts on: 1 for what is the bar's.
    #[must_use]
    pub fn beat(&self) -> u32 {
        match &self.what {
            What::Mark(
                BarMark::Dynamic { beat, .. } | BarMark::Hairpin { beat, .. } | BarMark::Gradual { beat, .. } | BarMark::ATempo { beat },
            ) => u32::from(*beat),
            What::Chord { beat, .. } | What::Push { beat } => *beat,
            _ => 1,
        }
    }

    /// The status line's name for it.
    pub fn said(&self) -> String {
        let bar = self.bar;
        let what = match &self.what {
            What::Mark(BarMark::Dynamic { level, beat }) => return format!("{level} on beat {beat} of bar {bar}"),
            What::Mark(BarMark::Hairpin {
                swell: Swell::Crescendo, ..
            }) => "Crescendo from".to_owned(),
            What::Mark(BarMark::Hairpin { .. }) => "Diminuendo from".to_owned(),
            What::Mark(BarMark::Tempo { bpm }) => format!("Tempo {bpm} at"),
            What::Mark(BarMark::Meter {
                numerator, denominator, ..
            }) => format!("{numerator}/{denominator} at"),
            What::Mark(BarMark::Ending { number }) => format!("Ending {number} at"),
            What::Mark(BarMark::Navigation { sign }) => format!("{} at", sign.words()),
            What::Mark(BarMark::Feel { feel }) => format!("{} from", feel.words()),
            What::Mark(_) => "Repeat the bar before, at".to_owned(),
            What::Cue { words, .. } => format!("“{words}” at"),
            What::Whose { who, words } => format!("{who}: “{words}” at"),
            What::Key(key) => format!("Key of {key} from"),
            What::Chord { beat, articulation } => return format!("{articulation:?} on beat {beat} of bar {bar}"),
            What::Push { beat } => return format!("Push on beat {beat} of bar {bar}"),
        };
        format!("{what} bar {bar}")
    }
}

/// [`ChartAction::SetCue`]'s cue that takes off the words under the bar and
/// nothing else.
const UNDER_GONE: &str = "\"\"";

impl Context {
    /// The mark selected, if one still is, or the one being typed.
    #[must_use]
    pub fn marked(&self) -> Option<&Marked> {
        let Editing { selected, typing } = &self.editing;
        self.marked
            .as_ref()
            .filter(|_| !self.input.mode().is_input())
            .filter(|marked| match marked.unwritten() {
                Some(beat) => {
                    let bar = marked.bar;
                    *selected == Selected::Beat { bar, beat } && typing.as_ref().is_some_and(|typing| typing.entry == Entry::Mark)
                }
                None => *selected == Selected::Bar(marked.bar),
            })
    }

    /// A dynamic's field opened on the beat selected, or where the notes
    /// selected start; in note input, at the note just entered.
    fn type_dynamic(&mut self) {
        let place = match self.editing.selected {
            Selected::Beat { bar, beat } => Some((bar, beat)),
            Selected::Bar(bar) | Selected::Bars { from: bar, .. } => Some((bar, 1)),
            Selected::Nothing | Selected::Section(_) => None,
        };
        let place = place.and_then(|(bar, beat)| Some((bar, beat, u8::try_from(beat).ok()?)));
        let Some((bar, beat, on)) = place else {
            self.said = Some("Select the beat, bar or notes the dynamic goes on first".into());
            return;
        };
        self.editing = Editing {
            selected: Selected::Beat { bar, beat },
            typing: Typing::new(Entry::Mark, ""),
        };
        self.input.state.picks.clear();
        self.input.state.pivot = None;
        self.said = None;
        self.marked = Some(Marked {
            bar,
            what: What::Mark(BarMark::Dynamic {
                level: String::new(),
                beat: on,
            }),
        });
    }

    /// `marked` selected, and nothing else; `again`, a double-click, types it.
    pub(crate) fn press_mark(&mut self, marked: Marked, again: bool) {
        let typing = marked.typing().filter(|_| again);
        self.editing = Editing {
            selected: Selected::Bar(marked.bar),
            typing,
        };
        self.input.state.picks.clear();
        self.input.state.pivot = None;
        self.said = None;
        self.marked = Some(marked);
    }

    /// Where the mark selected is drawn.
    pub(crate) fn marked_at(&self, geometry: &Geometry) -> Vec<(String, Rect)> {
        let Some(marked) = self.marked() else { return Vec::new() };
        marked
            .drawn(geometry, &self.page, self.model.as_deref())
            .into_iter()
            .map(|anchor| (anchor.id.to_string(), anchor.rect))
            .collect()
    }
}

/// `action` on the mark selected: None when it isn't about it (then it's
/// the bar's, and the mark is let go).
pub fn run(context: &mut Context, action: ChartViewAction) -> Option<Option<ChartAction>> {
    use ChartViewAction as A;
    if action == A::TypeDynamic {
        // Out of note input first, onto the note it was at.
        let left = context
            .input
            .mode()
            .is_input()
            .then(|| crate::tools::run(context, A::LeaveChartInput))
            .flatten();
        context.type_dynamic();
        return Some(left);
    }
    let marked = context.marked()?.clone();
    if context.editing.typing.is_some() {
        return None;
    }
    context.said = None;
    match action {
        A::ChartDelete => {
            let off = marked.off();
            context.marked = None;
            Some(Some(off))
        }
        A::RenameSection => {
            context.press_mark(marked, true);
            Some(None)
        }
        A::ExtendChartSelection { by } if matches!(marked.what, What::Mark(BarMark::Hairpin { .. })) => {
            let longer = marked.longer(by, &context.page)?;
            let What::Mark(mark) = longer.what.clone() else { return Some(None) };
            context.marked = Some(longer);
            Some(Some(ChartAction::SetBarMark {
                bar: marked.bar,
                mark,
                on: true,
            }))
        }
        _ => {
            context.marked = None;
            None
        }
    }
}

/// `key` in the field typing the mark selected again: None when it is only a
/// character of it.
pub fn typed(context: &mut Context, key: &str) -> Option<Option<ChartAction>> {
    if key != "Enter" {
        return None;
    }
    let marked = context.marked()?.clone();
    let typing = context.editing.typing.clone()?;
    match marked.retyped(&typing.text) {
        Ok(action) => {
            context.editing.typing = None;
            context.marked = None;
            context.said = None;
            Some(action)
        }
        // Left open, to be typed right.
        Err(why) => {
            context.said = Some(why);
            Some(None)
        }
    }
}

#[cfg(test)]
mod tests;
