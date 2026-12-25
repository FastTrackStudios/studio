//! The page by finger. [`Fingers`] reads what the fingers mean (a tap, a
//! hold, a pinch, a tap of two or three), and never takes a scroll for an
//! edit: one that moves before it has rested is the browser's, to scroll.
//! [`Held`] is what a finger that rested does to the chart until it lifts: a
//! note placed, notes moved, a chord moved, the selection drawn along. What it does goes
//! through the same steps the mouse and the keys use.

use chart::ChartAction;
use keyflow_lang::edit::{Change, Mode, Pick, Pitch, Pos, Put, Score, Target};
use tool::{Anchor, Geometry, Point, Rect};

use crate::gesture::{self, Editing, Selected};
use crate::modes::{self, Model};
use crate::picks::{self, Drag};
use crate::shadow::Shadow;
use crate::tools::Context;

pub mod drawn;

/// How long a finger rests before it edits, milliseconds.
pub const HOLD: u64 = 180;
/// How far it may tremble meanwhile, pixels.
const STILL: f64 = 9.0;
/// How long two or three fingers may be down to be a tap, milliseconds.
const TAP: f64 = 400.0;
/// How near a finger takes what it means, on screen.
pub const REACH: f64 = 22.0;
/// The least a finger travels for a staff step, on screen.
const STEP: f64 = 9.0;
/// How near zoom comes and goes.
pub const ZOOM: (f64, f64) = (1.0, 5.0);
/// A staff space wide enough to aim at, on screen.
pub const SPACE: f64 = 9.0;

/// How the page is held while it's edited by finger.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aim {
    /// A staff space, on screen, at least. None: the whole line, as it's read.
    pub space: Option<f64>,
    /// Whether what's selected has its two handles.
    pub handles: bool,
    /// The section this is in, shown as large as goes whole.
    pub section: Option<Selected>,
    /// Whether the chart's text is being typed beside it: a press leaves the
    /// keyboard there.
    pub typed: bool,
}

/// What the fingers just said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Said {
    Nothing,
    /// One is down: ask [`Fingers::rested`] with this after [`HOLD`].
    Wait(u32),
    /// It took hold of a handle of the selection.
    Grabbed(End, Point),
    /// It rested there: an edit begins.
    Rested(Point),
    /// It moved by this much since.
    Moved(Point),
    /// It lifted: the edit is made.
    Lifted,
    /// Another came, or the browser took it: no edit.
    Dropped,
    Tapped(Point),
    /// This many tapped together.
    TappedBy(usize),
    /// Two moved: so much nearer than before they began, and where the
    /// middle of them was and is.
    Pinched {
        by: f64,
        from: Point,
        to: Point,
    },
    PinchEnded,
}

/// An end of the selection, by its handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    First,
    Last,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Doing {
    #[default]
    Nothing,
    /// One down, not moved yet; since.
    Waiting(Point, f64),
    /// The browser's: a scroll.
    Scrolling,
    /// One holding what it edits. Since when, while only the wait says that
    /// it rests: a busy page hears late that it lifted long before.
    Holding(Point, Option<f64>),
    /// Two or more down, not moved yet; since.
    Several {
        count: usize,
        since: f64,
        apart: f64,
        middle: Point,
    },
    Pinching {
        apart: f64,
        middle: Point,
    },
}

/// The fingers on the page.
#[derive(Debug, Default)]
pub struct Fingers {
    doing: Doing,
    turn: u32,
}

fn middle(fingers: &[Point]) -> Point {
    let n = fingers.len().max(1) as f64;
    Point {
        x: fingers.iter().map(|at| at.x).sum::<f64>() / n,
        y: fingers.iter().map(|at| at.y).sum::<f64>() / n,
    }
}

fn apart(fingers: &[Point]) -> f64 {
    match fingers {
        [a, b, ..] => (a.x - b.x).hypot(a.y - b.y).max(1.0),
        _ => 1.0,
    }
}

fn far(a: Point, b: Point) -> bool {
    (a.x - b.x).hypot(a.y - b.y) > STILL
}

impl Fingers {
    /// The fingers down now, one more of them than before, at `now`
    /// milliseconds; `handle`: the handle under the first.
    pub fn down(&mut self, fingers: &[Point], now: f64, handle: Option<End>) -> Said {
        self.turn = self.turn.wrapping_add(1);
        match fingers {
            [] => Said::Nothing,
            [one] => {
                if let Some(end) = handle {
                    self.doing = Doing::Holding(*one, None);
                    return Said::Grabbed(end, *one);
                }
                self.doing = Doing::Waiting(*one, now);
                Said::Wait(self.turn)
            }
            several => {
                let held = matches!(self.doing, Doing::Holding(..));
                let since = match self.doing {
                    Doing::Several { since, .. } => since,
                    _ => now,
                };
                self.doing = Doing::Several {
                    count: several.len(),
                    since,
                    apart: apart(several),
                    middle: middle(several),
                };
                if held { Said::Dropped } else { Said::Nothing }
            }
        }
    }

    /// [`HOLD`] after [`Said::Wait`] of `turn`: whether it still rests.
    pub fn rested(&mut self, turn: u32) -> Said {
        match self.doing {
            Doing::Waiting(at, since) if turn == self.turn => {
                self.doing = Doing::Holding(at, Some(since));
                Said::Rested(at)
            }
            _ => Said::Nothing,
        }
    }

    /// They moved, at `now` as the browser saw it.
    pub fn moved(&mut self, fingers: &[Point], now: f64) -> Said {
        let Some(first) = fingers.first().copied() else {
            return Said::Nothing;
        };
        match self.doing {
            Doing::Waiting(from, _) if far(from, first) => {
                self.doing = Doing::Scrolling;
                Said::Nothing
            }
            // It never rested: a scroll heard of late.
            Doing::Holding(from, Some(since)) if far(from, first) && now - since < HOLD as f64 => {
                self.doing = Doing::Scrolling;
                Said::Dropped
            }
            Doing::Holding(from, since) => {
                self.doing = Doing::Holding(from, since.filter(|_| !far(from, first)));
                Said::Moved(Point {
                    x: first.x - from.x,
                    y: first.y - from.y,
                })
            }
            Doing::Several {
                apart: was, middle: from, ..
            } if fingers.len() > 1 && (far(from, middle(fingers)) || (was - apart(fingers)).abs() > STILL) => {
                self.doing = Doing::Pinching { apart: was, middle: from };
                Said::Pinched {
                    by: apart(fingers) / was,
                    from,
                    to: middle(fingers),
                }
            }
            Doing::Pinching { apart: was, middle: from } if fingers.len() > 1 => Said::Pinched {
                by: apart(fingers) / was,
                from,
                to: middle(fingers),
            },
            _ => Said::Nothing,
        }
    }

    /// One lifted at `now` as the browser saw it, `left` still down.
    pub fn up(&mut self, left: usize, now: f64) -> Said {
        match self.doing {
            Doing::Waiting(at, _) => {
                self.doing = Doing::Nothing;
                Said::Tapped(at)
            }
            // It never rested: a tap heard of late.
            Doing::Holding(at, Some(since)) if now - since < HOLD as f64 => {
                self.doing = Doing::Nothing;
                Said::Tapped(at)
            }
            Doing::Holding(..) => {
                self.doing = Doing::Nothing;
                Said::Lifted
            }
            Doing::Several { count, since, .. } if left == 0 => {
                self.doing = Doing::Nothing;
                if now - since <= TAP { Said::TappedBy(count) } else { Said::Nothing }
            }
            // One finger of a pinch left on the page does nothing more.
            Doing::Pinching { .. } => {
                self.doing = if left == 0 { Doing::Nothing } else { Doing::Scrolling };
                Said::PinchEnded
            }
            Doing::Scrolling if left == 0 => {
                self.doing = Doing::Nothing;
                Said::Nothing
            }
            _ => Said::Nothing,
        }
    }

    /// The browser took them (a scroll, a call).
    pub fn cancelled(&mut self) -> Said {
        match std::mem::take(&mut self.doing) {
            Doing::Holding(..) => Said::Dropped,
            Doing::Pinching { .. } => Said::PinchEnded,
            _ => Said::Nothing,
        }
    }

    /// Whether what they do is the page's: the browser neither scrolls nor
    /// makes a click of it.
    #[must_use]
    pub fn are_ours(&self) -> bool {
        matches!(self.doing, Doing::Holding(..) | Doing::Several { .. } | Doing::Pinching { .. })
    }
}

/// What one end of a selection stays at while the other is drawn along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Pivot {
    Note(Pick),
    Bar(u32),
}

/// What a finger that rested is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    /// A note put where it lifts.
    Placing { from: Point },
    /// Notes moved: `picks` with `note` under the finger, up or down `by`
    /// steps, or `carried` to another place (and the line drawn there).
    Moving {
        picks: Vec<Pick>,
        note: Pick,
        shown: Shadow,
        by: i32,
        carried: Option<(Pos, Rect)>,
    },
    /// The chord on a beat taken to another.
    Chord { from: (u32, u32), to: (u32, u32) },
    /// The selection drawn along from its other end.
    Selecting { pivot: Pivot, from: Point },
}

/// What it does when it lifts.
#[derive(Debug, Clone, PartialEq)]
pub enum Made {
    Nothing,
    Edit(ChartAction),
    /// The chord on a beat moved to another.
    ChordMoved {
        from: (u32, u32),
        to: (u32, u32),
    },
}

/// How far `rect` is from `at`.
fn away(rect: &Rect, at: Point) -> f64 {
    let x = (rect.x - at.x).max(at.x - rect.x - rect.w).max(0.0);
    let y = (rect.y - at.y).max(at.y - rect.y - rect.h).max(0.0);
    x.hypot(y)
}

/// Where a finger at `at` means, within `reach` of it: the chord symbol,
/// section, note or mark it is on or nearest; else where it is.
#[must_use]
pub fn aimed(geometry: &Geometry, at: Point, reach: f64) -> Point {
    let near = |kinds: &[&str], reach: f64| {
        geometry
            .anchors
            .iter()
            .filter(|anchor| kinds.contains(&anchor.kind.as_str()))
            .map(|anchor| (away(&anchor.rect, at), anchor.rect))
            .filter(|(far, _)| *far <= reach)
            .min_by(|(a, _), (b, _)| a.total_cmp(b))
    };
    // A line's key and meter stand under everything else there, and a bar's
    // repeat sign is the bar.
    const SMALL: [&str; 11] = [
        "chord", "section", "note", "rest", "cue", "text", "dynamic", "mark", "hairpin", "volta", "tempo",
    ];
    near(&SMALL, 0.0)
        .or_else(|| near(&SMALL, reach / 2.0))
        .map_or(at, |(_, rect)| Point {
            x: rect.x + rect.w / 2.0,
            y: rect.y + rect.h / 2.0,
        })
}

/// The clef-free place of `pick`'s note on the page, moved `by` steps up.
fn shadow_of(geometry: &Geometry, model: &Model, pick: Pick, by: i32) -> Option<Shadow> {
    let event = keyflow_lang::edit::notes::event_of(&model.score, pick)?;
    let pitches = event.notes();
    let pitch = pick
        .head
        .and_then(|head| pitches.get(usize::from(head)).copied())
        .or(event.pitch())?;
    let drawn = picks::drawn(geometry, &model.score, &[pick]);
    let anchor = drawn.first()?;
    let bar = geometry.of_kind("bar").find(|bar| bar.num("number") as usize == pick.bar + 1)?;
    let space = bar.rect.h / 4.0;
    // Where it is drawn says its line, whatever the clef.
    let line = ((anchor.rect.y + anchor.rect.h / 2.0 - bar.rect.y) / (space / 2.0)).round() as i32;
    let step = pitch.step() + by;
    let natural = Pitch::from_step(step);
    Some(Shadow {
        at: pick.pos(),
        line: line - by,
        step,
        x: anchor.rect.x,
        top: bar.rect.y,
        space,
        duration: event.duration,
        accidental: (by == 0 && pitch.alter != model.score.key_alter(pick.bar, natural.letter)).then_some(pitch.alter),
        rest: false,
    })
}

/// How far across a finger goes before notes are carried to another place.
const SIDEWAYS: f64 = 24.0;

/// How far down the page a finger's `dy` on screen goes at `zoom`: a staff
/// step of `space` for each [`STEP`] at least.
fn eased(dy: f64, space: f64, zoom: f64) -> f64 {
    let half = space / 2.0;
    dy * half / (half * zoom).max(STEP)
}

/// The chord symbol at `at` taken hold of, selected.
fn chord_under(context: &mut Context, geometry: &Geometry, at: Point) -> Option<Held> {
    let chord = geometry
        .of_kind("chord")
        .find(|chord| chord.num("bar") > 0.0 && away(&chord.rect, at) <= 0.0)?;
    let from = (chord.num("bar") as u32, (chord.num("beat").floor() as u32).max(1));
    context.editing = Editing {
        selected: Selected::Beat { bar: from.0, beat: from.1 },
        typing: None,
    };
    context.input.state.picks.clear();
    Some(Held::Chord { from, to: from })
}

impl Held {
    /// Whether it rested and lifted where it was with one bar selected by
    /// it: a slow tap, which means what a quick one does (a mark by the
    /// finger, not its bar).
    #[must_use]
    pub fn only_tapped(&self, context: &Context, by: (f64, f64)) -> bool {
        by.0.hypot(by.1) <= STILL
            && matches!(self, Held::Selecting { .. })
            && matches!(context.editing.selected, Selected::Bar(_))
            && !context.has_notes()
    }

    /// What a finger resting at `at` begins (`reach`: how near it takes
    /// something, on the page).
    #[must_use]
    pub fn begin(context: &mut Context, geometry: &Geometry, at: Point, reach: f64) -> Option<Held> {
        let model = context.model.clone()?;
        if context.input.mode() == Mode::Syntax || context.editing.typing.is_some() {
            return None;
        }
        // Chords entered: one held is taken elsewhere, as when none are.
        if context.input.state.by_degree == Some(keyflow_lang::edit::Kind::Chords) {
            return chord_under(context, geometry, aimed(geometry, at, reach));
        }
        if context.input.mode().is_input() {
            // The note entered last: held, it is moved, not joined.
            if let Some(last) = context.input.state.selected.filter(|_| context.input.state.target == Target::Notes)
                && let Some(pick) = keyflow_lang::edit::notes::drawn(&model.score, last, context.input.state.voice, None)
                && let Some(shown) = shadow_of(geometry, &model, pick, 0)
                && picks::drawn(geometry, &model.score, &[pick])
                    .iter()
                    .any(|anchor| away(&anchor.rect, at) <= reach / 2.0)
            {
                return Some(Held::Moving {
                    picks: vec![pick],
                    note: pick,
                    shown,
                    by: 0,
                    carried: None,
                });
            }
            return context.rested(geometry, at).map(|_| Held::Placing { from: at });
        }
        let at = aimed(geometry, at, reach);
        if let Some((pick, _)) = picks::at(geometry, &model.score, at)
            && picks::is_pitched(&model.score, pick)
        {
            // One of the notes selected: all of them; another: it alone.
            let selected = context.has_notes() && context.input.state.picks.iter().any(|had| had.covers(pick));
            if selected && let Some(shown) = shadow_of(geometry, &model, pick, 0) {
                return Some(Held::Moving {
                    picks: context.input.state.picks.clone(),
                    note: pick,
                    shown,
                    by: 0,
                    carried: None,
                });
            }
        }
        if let Some(chord) = chord_under(context, geometry, at) {
            return Some(chord);
        }
        // Something selected: to here from it. Nothing: from here.
        let pivot = pivot_of(context, End::First).or_else(|| {
            select_to(context, geometry, &model, None, at);
            pivot_of(context, End::First)
        })?;
        select_to(context, geometry, &model, Some(pivot), at);
        Some(Held::Selecting { pivot, from: at })
    }

    /// The handle at `end` taken hold of: the other end stays.
    #[must_use]
    pub fn grab(context: &Context, end: End, at: Point) -> Option<Held> {
        let stays = if end == End::First { End::Last } else { End::First };
        Some(Held::Selecting {
            pivot: pivot_of(context, stays)?,
            from: at,
        })
    }

    /// The finger moved by `by` on screen since it rested.
    pub fn moved(&mut self, context: &mut Context, geometry: &Geometry, by: Point, zoom: f64) {
        let Some(model) = context.model.clone() else { return };
        match self {
            Held::Placing { .. } => {}
            Held::Moving {
                picks,
                note,
                shown,
                by: steps,
                carried,
            } => {
                // Sideways, to another place in the music: the phrase goes there.
                let sideways = !context.input.mode().is_input() && by.x.abs() > SIDEWAYS.max(by.y.abs());
                // From the middle of its head, about 1.2 spaces wide.
                let at = Point {
                    x: shown.x + 0.6 * shown.space + by.x / zoom,
                    y: shown.top + 2.0 * shown.space + by.y / zoom,
                };
                *carried = sideways
                    .then(|| context.place_under(geometry, *note, at))
                    .flatten()
                    .filter(|(to, _)| *to != note.pos());
                let to = if carried.is_some() {
                    0
                } else {
                    -(eased(by.y, shown.space, zoom) / (shown.space / 2.0)).round() as i32
                };
                shown.line -= to - *steps;
                shown.step += to - *steps;
                if to != *steps {
                    shown.accidental = None;
                }
                *steps = to;
                if !context.input.mode().is_input() {
                    context.input.state.picks.clone_from(picks);
                    context.dragging = Some(match *carried {
                        Some((to, line)) => Drag::Carry {
                            from: note.pos(),
                            to,
                            copy: false,
                            line,
                        },
                        None => Drag::Notes {
                            by: to,
                            step: shown.space / 2.0,
                        },
                    });
                }
            }
            Held::Chord { from, to } => {
                let Some(chord) = geometry
                    .of_kind("chord")
                    .find(|a| (a.num("bar") as u32, (a.num("beat").floor() as u32).max(1)) == *from)
                else {
                    return;
                };
                let at = Point {
                    x: chord.rect.x + chord.rect.w / 2.0 + by.x / zoom,
                    y: chord.rect.y + chord.rect.h / 2.0 + by.y / zoom,
                };
                if by.x.hypot(by.y) <= STILL {
                    *to = *from;
                } else if let Some(beat) = beat_under(geometry, &context.page, at) {
                    *to = beat;
                }
            }
            Held::Selecting { pivot, from } => {
                let at = Point {
                    x: from.x + by.x / zoom,
                    y: from.y + by.y / zoom,
                };
                select_to(context, geometry, &model, Some(*pivot), at);
            }
        }
    }

    /// The note to be drawn for it, moved `by` on screen.
    #[must_use]
    pub fn shadow(&self, context: &Context, geometry: &Geometry, by: Point, zoom: f64) -> Option<Shadow> {
        match self {
            Held::Placing { from } => {
                let space = context.rested(geometry, *from)?.space;
                context.rested(
                    geometry,
                    Point {
                        x: from.x + by.x / zoom,
                        y: from.y + eased(by.y, space, zoom),
                    },
                )
            }
            // Where it goes, on the staff there.
            Held::Moving {
                shown,
                carried: Some((to, line)),
                ..
            } => Some(Shadow {
                at: *to,
                x: line.x + line.w / 2.0,
                top: line.y + line.h / 4.0,
                ..shown.clone()
            }),
            Held::Moving { shown, .. } => Some(shown.clone()),
            Held::Chord { .. } | Held::Selecting { .. } => None,
        }
    }

    /// Where the chord or the notes held go, to be lit.
    #[must_use]
    pub fn goes_to(&self, geometry: &Geometry) -> Option<Rect> {
        if let Held::Moving {
            carried: Some((_, line)), ..
        } = self
        {
            return Some(Rect {
                x: line.x - 2.0,
                w: line.w + 4.0,
                ..*line
            });
        }
        let Held::Chord { from, to: (bar, beat) } = self else { return None };
        if from == &(*bar, *beat) {
            return None;
        }
        let bar_rect = geometry.of_kind("bar").find(|anchor| anchor.num("number") as u32 == *bar)?.rect;
        let slot = geometry
            .of_kind("beat")
            .find(|a| a.num("bar") as u32 == *bar && a.num("beat").floor() as u32 == *beat)
            .map(|a| a.rect);
        let slot = slot.unwrap_or(Rect {
            w: bar_rect.w / 4.0,
            ..bar_rect
        });
        let lift = bar_rect.h;
        Some(Rect {
            x: slot.x,
            y: bar_rect.y - lift,
            w: slot.w.max(bar_rect.h / 2.0),
            h: bar_rect.h + lift,
        })
    }

    /// Lifted, `shadow` drawn: the edit.
    #[must_use]
    pub fn lifted(self, context: &mut Context, shadow: Option<&Shadow>) -> Made {
        context.dragging = None;
        match self {
            Held::Placing { .. } => {
                let (Some(shadow), Some(model)) = (shadow, context.model.clone()) else {
                    return Made::Nothing;
                };
                let step = modes::put(&model, &context.input, shadow.at, shadow.step, Put::Add);
                context.take(step).map_or(Made::Nothing, Made::Edit)
            }
            Held::Moving {
                picks,
                note,
                carried: Some((to, _)),
                ..
            } => {
                context.input.state.picks = picks;
                context.carry(note.pos(), to, false).map_or(Made::Nothing, Made::Edit)
            }
            Held::Moving { by: 0, .. } | Held::Selecting { .. } => Made::Nothing,
            Held::Moving { picks, by, .. } => {
                let entering = context.input.mode().is_input();
                context.input.state.picks = picks;
                let made = context.change(Change::Steps(by));
                if entering {
                    context.input.state.picks.clear();
                }
                made.map_or(Made::Nothing, Made::Edit)
            }
            Held::Chord { from, to } if from != to => Made::ChordMoved { from, to },
            Held::Chord { .. } => Made::Nothing,
        }
    }
}

/// The beat of the bar at `at`, by how far across the bar's beats it is.
fn beat_under(geometry: &Geometry, page: &chart::ChartPage, at: Point) -> Option<(u32, u32)> {
    let (bar, across, _) = gesture::pointer_at(geometry, at)?;
    let mut beats: Vec<(u32, f64)> = geometry
        .of_kind("beat")
        .filter(|a| a.num("bar") as u32 == bar)
        .map(|a| ((a.num("beat").floor() as u32).max(1), a.rect.x))
        .collect();
    beats.sort_by(|a, b| a.1.total_cmp(&b.1));
    let found = page.bar(bar)?;
    let count = u32::from(found.meter.0).max(1);
    // Every beat drawn on its own; else the bar shared out.
    let beat = if beats.len() >= count as usize {
        beats.iter().rfind(|(_, x)| *x <= at.x).or(beats.first())?.0
    } else {
        (across.clamp(0.0, 0.999) * f64::from(count)) as u32 + 1
    };
    Some((bar, beat.clamp(1, count)))
}

/// What the end of the selection at `end` is.
fn pivot_of(context: &Context, end: End) -> Option<Pivot> {
    if context.has_notes() {
        let picks = &context.input.state.picks;
        return if end == End::First { picks.first() } else { picks.last() }
            .copied()
            .map(Pivot::Note);
    }
    match context.editing.selected {
        Selected::Bars { from, to } => Some(Pivot::Bar(if end == End::First { from } else { to })),
        selected => selected.bar().map(Pivot::Bar),
    }
}

/// Everything from `pivot` to `at` selected; with none, what is at `at`.
fn select_to(context: &mut Context, geometry: &Geometry, model: &Model, pivot: Option<Pivot>, at: Point) {
    let note = note_near(geometry, &model.score, at);
    match (pivot, note) {
        (None, Some(pick)) => context.press_note(
            model,
            pick,
            crate::keys::Held {
                shift: false,
                ctrl: false,
                alt: false,
            },
        ),
        (Some(Pivot::Note(from)), Some(to)) => {
            context.input.state.pivot = Some(from);
            context.input.state.picks = vec![from];
            context.press_note(
                model,
                to,
                crate::keys::Held {
                    shift: true,
                    ctrl: false,
                    alt: false,
                },
            );
        }
        (pivot, _) => {
            let Some((to, ..)) = gesture::pointer_at(geometry, at) else {
                return;
            };
            let from = match pivot {
                Some(Pivot::Bar(bar)) => bar,
                Some(Pivot::Note(pick)) => pick.bar as u32 + 1,
                None => to,
            };
            let selected = if from == to {
                Selected::Bar(to)
            } else {
                Selected::Bars {
                    from: from.min(to),
                    to: from.max(to),
                }
            };
            if context.editing.selected != selected {
                context.editing = Editing { selected, typing: None };
                context.pick_bars();
            }
        }
    }
}

/// The note or rest written where `at` is, across: its line's staff is near
/// enough up and down for a finger.
fn note_near(geometry: &Geometry, score: &Score, at: Point) -> Option<Pick> {
    if let Some((pick, _)) = picks::at(geometry, score, at) {
        return Some(pick);
    }
    let (bar, ..) = gesture::pointer_at(geometry, at)?;
    let in_bar = |anchor: &&Anchor| anchor.num("bar") as u32 == bar;
    let across = |rect: &Rect| (rect.x + rect.w / 2.0 - at.x).abs();
    let nearest = geometry
        .of_kind("note")
        .chain(geometry.of_kind("rest"))
        .filter(in_bar)
        .min_by(|a, b| across(&a.rect).total_cmp(&across(&b.rect)))?;
    let middle = Point {
        x: nearest.rect.x + nearest.rect.w / 2.0,
        y: nearest.rect.y + nearest.rect.h / 2.0,
    };
    picks::at(geometry, score, middle).map(|(pick, _)| pick)
}

/// Where the selection's two handles stand: the staff at its first thing's
/// left and its last one's right.
#[must_use]
pub fn handles(context: &Context, geometry: &Geometry) -> Option<[Rect; 2]> {
    // A mark selected alone is no stretch of the chart.
    if context.marked().is_some() {
        return None;
    }
    if context.input.mode().is_input() || context.editing.typing.is_some() {
        return None;
    }
    let staff = |bar: u32| {
        geometry
            .of_kind("bar")
            .find(|anchor| anchor.num("number") as u32 == bar)
            .map(|anchor| anchor.rect)
    };
    if context.has_notes() {
        let model = context.model.as_ref()?;
        let picks = &context.input.state.picks;
        let end = |pick: &Pick| {
            let drawn = picks::drawn(geometry, &model.score, &[*pick]);
            let rect = drawn.first()?.rect;
            let bar = staff(pick.bar as u32 + 1)?;
            Some((rect, bar))
        };
        let ((first, one), (last, other)) = (end(picks.first()?)?, end(picks.last()?)?);
        let beside = one.h / 8.0;
        return Some([
            Rect {
                x: first.x - beside,
                w: 0.0,
                ..one
            },
            Rect {
                x: last.x + last.w + beside,
                w: 0.0,
                ..other
            },
        ]);
    }
    let (first, last) = match context.editing.selected {
        Selected::Bar(bar) => (staff(bar)?, staff(bar)?),
        Selected::Bars { from, to } => (staff(from)?, staff(to)?),
        selected @ Selected::Beat { bar, .. } => {
            let (rect, bar) = (gesture::rect_of(geometry, selected)?, staff(bar)?);
            let rect = Rect {
                y: bar.y,
                h: bar.h,
                ..rect
            };
            (rect, rect)
        }
        Selected::Nothing | Selected::Section(_) => return None,
    };
    Some([
        Rect { w: 0.0, ..first },
        Rect {
            x: last.x + last.w,
            w: 0.0,
            ..last
        },
    ])
}

/// The handle a finger at `at` takes, by its knob: under the staff, clear
/// of the chord symbols over it.
#[must_use]
pub fn handle_at(handles: Option<[Rect; 2]>, at: Point, zoom: f64) -> Option<End> {
    let [first, last] = handles?;
    let knob = |x: f64, y: f64| (x - at.x).hypot(y - at.y);
    let over = KNOB / zoom;
    let (first_foot, last_foot) = (first.y + first.h, last.y + last.h);
    let (first, last) = (knob(first.x, first_foot + over), knob(last.x, last_foot + over));
    let (near, end) = if first < last { (first, End::First) } else { (last, End::Last) };
    // On the staff a finger is on its notes, not on the knob under it.
    let under = at.y >= if end == End::First { first_foot } else { last_foot };
    (under && near <= REACH / zoom).then_some(end)
}

/// How far a handle's knob stands off its staff, on screen.
pub const KNOB: f64 = 12.0;

/// How near to go for a staff space to be `wanted` on screen. None when it
/// is that big.
#[must_use]
pub fn near_enough(geometry: &Geometry, wanted: f64) -> Option<f64> {
    let space = geometry.of_kind("bar").next()?.rect.h / 4.0;
    (space > 0.0 && space < wanted * 0.9).then(|| (wanted / space).clamp(ZOOM.0, ZOOM.1))
}

/// Where bar `bar`'s last beat for which `at` holds is drawn, on its staff;
/// a bar with none drawn, the bar.
fn drawn_at(geometry: &Geometry, bar: u32, at: impl Fn(&Anchor) -> bool) -> Option<Rect> {
    let staff = gesture::rect_of(geometry, Selected::Bar(bar))?;
    let drawn = geometry
        .of_kind("beat")
        .filter(|anchor| anchor.num("bar") as u32 == bar && at(anchor))
        .map(|anchor| anchor.rect)
        .max_by(|a, b| a.x.total_cmp(&b.x));
    Some(drawn.map_or(staff, |drawn| Rect {
        y: staff.y,
        h: staff.h,
        ..drawn
    }))
}

/// Beat `beat` of bar `bar` on its staff.
#[must_use]
pub fn beat_at(geometry: &Geometry, bar: u32, beat: u32) -> Option<Rect> {
    drawn_at(geometry, bar, |anchor| anchor.num("beat") < f64::from(beat.max(1)) + 0.01)
}

/// The place `tick` (as published) into bar `bar` on its staff.
#[must_use]
pub fn tick_at(geometry: &Geometry, bar: u32, tick: i32) -> Option<Rect> {
    drawn_at(geometry, bar, |anchor| anchor.num("tick") <= f64::from(tick) + 0.5)
}

/// `midi` as bar `bar`'s key spells it.
#[must_use]
pub fn spelled(score: &Score, bar: usize, midi: i32) -> Pitch {
    let near = |alter_of: &dyn Fn(char) -> i8| {
        (midi / 12 - 2..=midi / 12)
            .flat_map(|octave| ('A'..='G').map(move |letter| (letter, octave)))
            .map(|(letter, octave)| Pitch::new(letter, alter_of(letter), octave as i8))
            .find(|pitch| pitch.midi() == midi)
    };
    let flats = score.key_at(bar).iter().any(|alter| *alter < 0);
    near(&|letter| score.key_alter(bar, letter))
        .or_else(|| near(&|_| 0))
        .or_else(|| near(&|_| if flats { -1 } else { 1 }))
        .unwrap_or(score.middle)
}

/// The key `midi` of the piano pressed in note input: its note entered at
/// the cursor, or (`joined`) put in the chord of the one entered last.
pub fn play(context: &mut Context, midi: i32, joined: bool) -> Option<ChartAction> {
    let model = context.model.clone()?;
    if !context.input.mode().is_input() {
        return None;
    }
    let bar = context.input.state.cursor.bar;
    let pitch = spelled(&model.score, bar, midi);
    let plain = pitch.alter == model.score.key_alter(bar, pitch.letter);
    let step = modes::edit(&model, &context.input, move |state, score| {
        state.target = Target::Notes;
        // Only a note is joined: over a rest the key enters its own.
        let had = state.selected.filter(|_| joined).and_then(|at| {
            let pick = keyflow_lang::edit::notes::drawn(score, at, state.voice, None)?;
            let event = keyflow_lang::edit::notes::event_of(score, pick)?;
            (!event.notes().is_empty()).then_some((at, event.duration))
        });
        if let Some((at, length)) = had {
            let (cursor, duration) = (state.cursor, state.duration);
            // Joined whatever the next note's length is.
            state.duration = length;
            state.accidental = Some(pitch.alter);
            let out = state.put(score, at, pitch.step(), Put::Add);
            (state.cursor, state.duration) = (cursor, duration);
            return out;
        }
        state.accidental = (!plain || state.carried(score, state.cursor, pitch.letter, pitch.octave) != pitch.alter).then_some(pitch.alter);
        if state.repitch {
            return state.apply(score, keyflow_lang::edit::Op::Letter(pitch.letter));
        }
        // At its own octave, where a letter takes the nearest.
        state.put(score, state.cursor, pitch.step(), Put::Replace)
    });
    context.take(step)
}

/// How long a page that was busy is given to hear what its fingers did
/// meanwhile, milliseconds: a few frames, as moves are told once a frame.
const CATCH_UP: u64 = 48;

/// Whether a wait of `asked` milliseconds that took `took` says the page was
/// busy: a finger may have moved or lifted, and it isn't told yet.
fn was_busy(asked: u64, took: u128) -> bool {
    took > u128::from(asked) + 24
}

/// Waits [`HOLD`] for a finger to have rested, and longer on a busy page: a
/// swipe it hasn't heard of yet is no rest.
pub async fn rest() {
    let mut asked = HOLD;
    // A page that is always busy still comes to a rest.
    for _ in 0..6 {
        let from = web_time::Instant::now();
        futures_timer::Delay::new(std::time::Duration::from_millis(asked)).await;
        if !was_busy(asked, from.elapsed().as_millis()) {
            return;
        }
        asked = CATCH_UP;
    }
}

/// When the event being handled was made, in the browser's own time: a busy
/// page is told of a finger long after it came or went. None: not told by a
/// browser.
#[must_use]
pub fn made_at() -> Option<f64> {
    #[cfg(target_arch = "wasm32")]
    {
        use js_sys::Reflect;
        let event = Reflect::get(&js_sys::global(), &"event".into()).ok()?;
        Reflect::get(&event, &"timeStamp".into()).ok()?.as_f64().filter(|at| *at > 0.0)
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

/// Where the fingers of `event` are in the window, the one that came first first.
#[must_use]
pub fn points(event: &dioxus::prelude::TouchEvent) -> Vec<Point> {
    use dioxus::html::InteractionLocation as _;
    event
        .touches()
        .iter()
        .map(|finger| finger.client_coordinates())
        .map(|at| Point { x: at.x, y: at.y })
        .collect()
}

/// The chord written on `beat` of `bar`.
#[must_use]
pub fn chord_on(bar: &chart::PageBar, beat: u32) -> Option<String> {
    let at = beat.checked_sub(1)? * bar.beat_ticks();
    bar.slots.iter().find(|slot| slot.at == at).and_then(|slot| match &slot.kind {
        chart::SlotKind::Chord { symbol, .. } => Some(symbol.clone()),
        _ => None,
    })
}

/// The name of the note `shadow` enters (`F♯4`), or that it's a rest.
#[must_use]
pub fn said_note(context: &Context, shadow: &Shadow) -> String {
    if shadow.rest {
        return "Rest".to_owned();
    }
    let natural = Pitch::from_step(shadow.step);
    let alter = shadow.accidental.unwrap_or_else(|| {
        context
            .model
            .as_ref()
            .map_or(0, |model| model.score.key_alter(shadow.at.bar, natural.letter))
    });
    let sign = match alter {
        2.. => "𝄪",
        1 => "♯",
        0 => "",
        -1 => "♭",
        _ => "𝄫",
    };
    format!("{}{sign}{}", natural.letter, natural.octave)
}

/// The status line's words without its keys, which a finger hasn't got.
#[must_use]
pub fn without_keys(status: &str) -> String {
    let keys =
        |part: &&str| !["Normal mode", "A–G enter"].contains(part) && !["Esc", "Y:", "Enter "].iter().any(|key| part.starts_with(key));
    status.split(" · ").filter(keys).collect::<Vec<_>>().join(" · ")
}

/// How far across a view `width` wide, scrolled to `at`, goes to show what
/// starts at `left`: nowhere while that is well within it (a
/// page that went along with every note would take the next one from under
/// the finger), else to have it a little left of the middle, what comes
/// next in sight; there too when the page has just come `nearer`. `behind`:
/// how much before it stays in sight, as far as leaves room after it.
#[must_use]
pub fn brought_across(left: f64, at: f64, width: f64, nearer: bool, behind: f64) -> f64 {
    let within = left >= at + width * 0.12 && left <= at + width * 0.72;
    let before = behind.clamp(width * 0.4, width * 0.62);
    if within && !nearer { at } else { (left - before).max(0.0) }
}

/// How near the page may come for bar `bar` and any bar beside another on its
/// line to be seen together, whole, in a view `width` wide: in quarters, so
/// it doesn't stir with every note a bar grows by.
#[must_use]
pub fn two_bars_near(geometry: &Geometry, bar: u32, width: f64) -> Option<f64> {
    let on = gesture::rect_of(geometry, Selected::Bar(bar))?;
    let line: Vec<Rect> = geometry
        .of_kind("bar")
        .map(|bar| bar.rect)
        .filter(|rect| (rect.y - on.y).abs() < 2.0)
        .collect();
    let widest = line.windows(2).map(|pair| pair[1].x + pair[1].w - pair[0].x).fold(on.w, f64::max);
    Some((((width - 2.0 * BESIDE) / widest * 4.0).floor() / 4.0).max(ZOOM.0))
}

/// How near a section is shown: from all of a long one, to a short one large.
const SECTION: (f64, f64) = (0.75, 2.0);
/// The room kept over and under a section shown, on screen: its chord
/// symbols are over its bars.
const ROUND: f64 = 24.0;

/// The section `selected` is in: its name and its bars, together.
#[must_use]
pub fn section_of(geometry: &Geometry, selected: Selected) -> Option<Rect> {
    let bars = || geometry.of_kind("bar");
    let section = match selected {
        Selected::Section(section) => section,
        other => {
            let bar = other.bar()?;
            bars().find(|anchor| anchor.num("number") as u32 == bar)?.num("section") as u32
        }
    };
    bars()
        .filter(|anchor| anchor.num("section") as u32 == section)
        .map(|anchor| anchor.rect)
        .chain(gesture::rect_of(geometry, Selected::Section(section)))
        .reduce(|a, b| {
            let (x, y) = (a.x.min(b.x), a.y.min(b.y));
            Rect {
                x,
                y,
                w: (a.x + a.w).max(b.x + b.w) - x,
                h: (a.y + a.h).max(b.y + b.h) - y,
            }
        })
}

/// How near `section` is shown to be seen whole in a view of `view`, in
/// quarters: it doesn't stir with every letter typed.
#[must_use]
pub fn section_near(section: Rect, view: (f64, f64)) -> f64 {
    let fits = (view.0 / section.w.max(1.0)).min((view.1 - 2.0 * ROUND) / section.h.max(1.0));
    ((fits * 4.0).floor() / 4.0).clamp(SECTION.0, SECTION.1)
}

/// The room kept beside the bars being written, on screen.
const BESIDE: f64 = 8.0;

/// The bar being written and the one before it on its line: from where to
/// where across the page.
#[must_use]
pub fn being_written(geometry: &Geometry, bar: u32) -> Option<(f64, f64)> {
    let on = gesture::rect_of(geometry, Selected::Bar(bar))?;
    let before = bar
        .checked_sub(1)
        .and_then(|before| gesture::rect_of(geometry, Selected::Bar(before)));
    let left = before
        .filter(|before| (before.y - on.y).abs() < 2.0)
        .map_or(on.x, |before| before.x);
    Some((left, on.x + on.w))
}

/// How far across a view `width` wide, scrolled to `at`, goes for `bars`
/// (on screen) to be seen whole: no further than it takes. None when they
/// are wider than the view.
#[must_use]
pub fn brought_whole(bars: (f64, f64), at: f64, width: f64) -> Option<f64> {
    let (least, most) = (bars.1 + BESIDE - width, bars.0 - BESIDE);
    (least <= most).then(|| at.clamp(least, most).max(0.0))
}

/// Where a view `view` long, scrolled to `at`, goes with nothing to show as
/// the page goes from as near as `was` to `near`: from its corner nearer,
/// about its middle back.
#[must_use]
pub fn gone_back(at: f64, view: f64, was: f64, near: f64) -> f64 {
    let half = view / 2.0;
    if near > was {
        at
    } else {
        ((at + half) * near / was - half).max(0.0)
    }
}

/// The page taken to `to` (none: about where it is) as near as `near` from
/// as near as `was`, smoothly, as a browser does it. It is already laid out
/// and scrolled where it goes: what moves is only how it's drawn, from where
/// it was, so a press on the way finds what it will be on.
#[must_use]
pub fn glide(to: Option<(f64, f64)>, was: f64, near: f64) -> String {
    let to = to.map_or_else(|| "null".to_owned(), |(x, y)| format!("[{x:.1}, {y:.1}]"));
    format!(
        "
    const box = [...document.querySelectorAll('[data-engraved-scroll]')].find((e) => e.clientWidth > 0);
    const page = box?.querySelector('[data-engraved-sheets]');
    if (!page) return;
    const was = {was:.3}, near = {near:.3};
    // Where it was before the page was drawn at its new size, which may have
    // moved it: kept from the last time it was seen to scroll.
    const at = box.seenAt ?? [box.scrollLeft, box.scrollTop];
    if (!box.seenAt) box.addEventListener('scroll', () => {{ box.seenAt = [box.scrollLeft, box.scrollTop]; }}, {{ passive: true }});
    let from = [0, 0, was];
    const going = page.getAnimations?.().find((one) => one.id === 'glide');
    if (going) {{
        const drawn = new DOMMatrix(getComputedStyle(page).transform);
        from = [drawn.e, drawn.f, drawn.a];
        going.cancel();
    }}
    const half = [box.clientWidth / 2, box.clientHeight / 2];
    // With nothing to go to: from the page's corner nearer, about its middle back.
    const to = {to} ?? (near > was ? at : at.map((edge, i) => (edge + half[i]) * near / was - half[i]));
    box.scrollTo(to[0], to[1]);
    const now = box.seenAt = [box.scrollLeft, box.scrollTop];
    const by = [0, 1].map((i) => from[i] + now[i] - at[i]);
    if (!page.animate || matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    if (Math.abs(by[0]) + Math.abs(by[1]) < 1 && from[2] === near) return;
    // Drawn small still, the page ends sooner, and the browser would pull the
    // scroll back to its end: the end it will have is held until it's there.
    const end = document.createElement('i');
    end.style.cssText = `position:absolute; width:1px; height:1px; pointer-events:none; left:${{now[0] + box.clientWidth - 1}}px; top:${{now[1] + box.clientHeight - 1}}px`;
    box.append(end);
    const glide = page.animate(
        [{{ transform: `translate(${{by[0]}}px, ${{by[1]}}px) scale(${{from[2]}})` }}, {{ transform: `translate(0px, 0px) scale(${{near}})` }}],
        {{ id: 'glide', duration: from[2] === near ? 200 : 260, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' }},
    );
    glide.onfinish = glide.oncancel = () => end.remove();
"
    )
}

#[cfg(test)]
mod tests;
