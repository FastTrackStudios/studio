//! Published geometry: the boxes of what a view draws, each with a stable
//! id and the facts a tool needs, so a tool, an overlay, an annotation or
//! another person's presence finds a bar or a chord without the view's
//! types.
//!
//! This is the shape drafted for the shared tool interface (#1138, the
//! `tool` contract being built on `rw/frame-presence-tools`): the same
//! names and fields, so when that crate lands these types are replaced by
//! its own and nothing else here changes. Until then they live here, used
//! by the engraved page only. Not a second channel: one view, one
//! publication.

/// A box in a view's own coordinates: logical pixels from the top left of
/// its content (scroll included, so a box doesn't move when it scrolls).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, at: Point) -> bool {
        at.x >= self.x && at.x < self.x + self.w && at.y >= self.y && at.y < self.y + self.h
    }

    pub fn area(&self) -> f64 {
        self.w.max(0.0) * self.h.max(0.0)
    }

    /// The box around both.
    pub fn union(&self, other: &Rect) -> Rect {
        let (x0, y0) = (self.x.min(other.x), self.y.min(other.y));
        let (x1, y1) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Rect { x: x0, y: y0, w: x1 - x0, h: y1 - y0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A fact about an anchor.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Flag(bool),
    Num(f64),
    Text(String),
}

/// One thing a view draws.
#[derive(Debug, Clone, PartialEq)]
pub struct Anchor {
    /// The view's own name for it, stable across updates: `bar:17`,
    /// `chord:5.1` (bar 5, beat 1), `beat:5.3`.
    pub id: String,
    /// What kind of thing, in the view's vocabulary: `page`, `bar`,
    /// `beat`, `chord`, `rest`, `cue`…
    pub kind: String,
    pub rect: Rect,
    /// What it's inside (`bar:5` for a chord), for queries.
    pub parent: Option<String>,
    pub fields: Vec<(String, Value)>,
}

impl Anchor {
    fn field(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// False when missing.
    pub fn flag(&self, name: &str) -> bool {
        matches!(self.field(name), Some(Value::Flag(true)))
    }

    /// 0 when missing.
    pub fn num(&self, name: &str) -> f64 {
        match self.field(name) {
            Some(Value::Num(n)) => *n,
            _ => 0.0,
        }
    }

    /// "" when missing.
    pub fn text(&self, name: &str) -> &str {
        match self.field(name) {
            Some(Value::Text(t)) => t,
            _ => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Along {
    X,
    Y,
}

/// How one axis maps to a unit of the document, if it does: piecewise
/// linear, increasing in pixels. The engraved page has none (its bars are
/// placed by the engraver, on several systems), so it publishes none.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub axis: Along,
    pub unit: String,
    pub points: Vec<(f64, f64)>,
}

/// What a view publishes: a whole snapshot, replaced (revision + 1) on
/// every change.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Geometry {
    pub view: String,
    pub revision: u64,
    pub size: (f64, f64),
    pub visible: Rect,
    pub anchors: Vec<Anchor>,
    pub axes: Vec<Axis>,
}

impl Geometry {
    pub fn get(&self, id: &str) -> Option<&Anchor> {
        self.anchors.iter().find(|a| a.id == id)
    }

    pub fn of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Anchor> {
        self.anchors.iter().filter(move |a| a.kind == kind)
    }

    /// Every anchor under `at`, the topmost first: the smallest box first
    /// (a chord over its beat over its bar over its page).
    pub fn at(&self, at: Point) -> Vec<&Anchor> {
        let mut under: Vec<&Anchor> = self.anchors.iter().filter(|a| a.rect.contains(at)).collect();
        under.sort_by(|a, b| a.rect.area().total_cmp(&b.rect.area()));
        under
    }

    /// The box around every anchor `keep` keeps: a selection's bounds.
    pub fn bounds(&self, keep: impl Fn(&Anchor) -> bool) -> Option<Rect> {
        self.anchors.iter().filter(|a| keep(a)).map(|a| a.rect).reduce(|a, b| a.union(&b))
    }
}
