//! What the lanes draw, in project seconds.

use std::rc::Rc;

use item::Fade;
use peniko::Color;
use tempo_map::TempoMap;

use crate::spectrum::{Heard, Spectral};
use crate::trace::Trace;

/// The colours that aren't a lane's or a class's own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Inks {
    /// Behind the lanes, and the ruler's and hit rows' ground.
    pub ground: Color,
    pub head: Color,
    pub lane: Color,
    pub rule: Color,
    pub bar: Color,
    pub text: Color,
    pub text_dim: Color,
    pub accent: Color,
    pub playhead: Color,
}

/// A stretch of a recording as it plays.
#[derive(Clone)]
pub struct Piece {
    pub item: u64,
    /// Project seconds.
    pub from: f64,
    pub to: f64,
    /// Its recording, the second of it heard at `from`, and how many of its
    /// seconds pass in one.
    pub trace: Option<Rc<dyn Trace>>,
    pub heard_from: f64,
    pub rate: f64,
    /// Its frequencies, drawn as the sheet says ([`Sheet::spectral`]).
    pub spectrum: Option<Heard>,
    pub gain: f64,
    pub fade_in: Fade,
    pub fade_out: Fade,
    pub muted: bool,
    pub selected: bool,
    /// Slower or faster than it was recorded: 1.04, four percent faster.
    pub stretched: Option<f64>,
}

/// One track's row.
#[derive(Clone)]
pub struct Lane {
    pub ink: Color,
    pub pieces: Vec<Piece>,
    /// Edited on its own: a group's cut passes it by.
    pub alone: bool,
}

/// A class of hits: its row over the lanes, its colour, the lanes it's
/// heard on (its line is strongest there).
#[derive(Debug, Clone, PartialEq)]
pub struct Class {
    pub name: String,
    pub ink: Color,
    pub lanes: Vec<usize>,
}

/// How sure a hit is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Standing {
    Found,
    /// Checked or placed by hand: a new search keeps it.
    Locked,
    Unsure,
    Ghost,
}

/// A hit where it plays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub at: f64,
    /// Which of the sheet's classes.
    pub class: usize,
    pub standing: Standing,
    pub selected: bool,
}

/// Where a quantise would take a hit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Move {
    pub from: f64,
    pub to: f64,
    pub class: usize,
}

/// Everything the lanes draw.
#[derive(Clone)]
pub struct Sheet {
    pub inks: Inks,
    pub tempo: Rc<TempoMap>,
    /// The grid under the lanes, quarter notes a line; none, beats alone.
    pub grid: Option<f64>,
    pub lanes: std::rc::Rc<Vec<Lane>>,
    /// Whether waveforms are drawn, frequencies, or both.
    pub spectral: Spectral,
    pub classes: Vec<Class>,
    /// In time order.
    pub hits: Rc<[Hit]>,
    /// In time order of `to`.
    pub moves: Rc<[Move]>,
}

/// A rubber band: a stretch of time, and pixels down the box, ruler and all.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marquee {
    pub from: f64,
    pub to: f64,
    pub top: f64,
    pub bottom: f64,
}

/// The line over an item: its envelope, or its gain. Where it goes in
/// seconds of the song and how far up the lane, 0 to 1.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ridden {
    pub lane: usize,
    /// Where its item plays.
    pub from: f64,
    pub to: f64,
    pub line: Vec<(f64, f64)>,
    /// Its points, and whether each is picked.
    pub points: Vec<(f64, f64, bool)>,
    /// Kept, not played.
    pub off: bool,
}

/// What the tool in hand works on, drawn over the lanes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Marked {
    pub lines: Vec<Ridden>,
    /// Where the sound is pinned: the lane, and when.
    pub pins: Vec<(usize, f64)>,
    /// The parts of the take lanes the comp plays: the lane, from, to.
    pub used: Vec<(usize, f64, f64)>,
    /// The part being swiped into it.
    pub swiped: Option<(usize, f64, f64)>,
    /// What a drag comes to, in words: when, and how far down the box.
    pub said: Option<(f64, f64, String)>,
}

/// [`Marked`], shared: the same one is no change.
#[derive(Debug, Clone, Default)]
pub struct Marking(pub Rc<Marked>);

impl PartialEq for Marking {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// What moves over the lanes by itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Live {
    pub playhead: f64,
    /// The line under the pointer (where a slice would cut), its lanes
    /// (none: every one).
    pub line: Option<(f64, Option<usize>)>,
    pub marquee: Option<Marquee>,
    /// Where the hits being dragged would go, and each one's class.
    pub carried: Vec<(f64, usize)>,
    /// The stretch being auditioned or looped.
    pub looped: Option<(f64, f64)>,
    pub marked: Marking,
    pub inks: Option<Inks>,
}
