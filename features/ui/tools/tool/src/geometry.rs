//! What a view publishes of what it draws.

use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A point in a view's own coordinates: logical pixels from the top left of
/// its content, scroll included (a point doesn't move when the view scrolls).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// A box in a view's own coordinates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    #[must_use]
    pub fn contains(&self, at: Point) -> bool {
        at.x >= self.x && at.x < self.x + self.w && at.y >= self.y && at.y < self.y + self.h
    }

    /// The box round both.
    #[must_use]
    pub fn union(&self, other: &Rect) -> Rect {
        let (x0, y0) = (self.x.min(other.x), self.y.min(other.y));
        let (x1, y1) = ((self.x + self.w).max(other.x + other.w), (self.y + self.h).max(other.y + other.h));
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }
}

/// A name in a view's geometry: an anchor's id, kind and parent, a field's
/// name and text. Shared, not copied: a view keeps what it published of a
/// part that didn't change (166 track rows, their hit areas) and publishes
/// it again with every edit elsewhere, copying no text. Reads as a `str`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Name(Arc<str>);

impl Name {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Default for Name {
    fn default() -> Name {
        Name::from("")
    }
}

impl core::ops::Deref for Name {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl core::borrow::Borrow<str> for Name {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl AsRef<str> for Name {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl core::fmt::Debug for Name {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Debug::fmt(&*self.0, f)
    }
}

impl core::fmt::Display for Name {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        core::fmt::Display::fmt(&*self.0, f)
    }
}

impl From<&str> for Name {
    fn from(name: &str) -> Name {
        Name(Arc::from(name))
    }
}

impl From<String> for Name {
    fn from(name: String) -> Name {
        Name(Arc::from(name))
    }
}

impl From<&String> for Name {
    fn from(name: &String) -> Name {
        Name::from(name.as_str())
    }
}

impl From<&Name> for Name {
    fn from(name: &Name) -> Name {
        name.clone()
    }
}

impl From<Name> for String {
    fn from(name: Name) -> String {
        String::from(&*name.0)
    }
}

impl PartialEq<str> for Name {
    fn eq(&self, other: &str) -> bool {
        *self.0 == *other
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, other: &&str) -> bool {
        *self.0 == **other
    }
}

impl PartialEq<String> for Name {
    fn eq(&self, other: &String) -> bool {
        *self.0 == **other
    }
}

impl PartialEq<Name> for str {
    fn eq(&self, other: &Name) -> bool {
        *self == *other.0
    }
}

impl PartialEq<Name> for &str {
    fn eq(&self, other: &Name) -> bool {
        **self == *other.0
    }
}

impl PartialEq<Name> for String {
    fn eq(&self, other: &Name) -> bool {
        **self == *other.0
    }
}

impl Serialize for Name {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Name {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Name, D::Error> {
        String::deserialize(deserializer).map(Name::from)
    }
}

impl JsonSchema for Name {
    fn schema_name() -> alloc::borrow::Cow<'static, str> {
        String::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }

    fn inline_schema() -> bool {
        String::inline_schema()
    }
}

/// A field's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Value {
    Flag(bool),
    Num(f64),
    Text(Name),
}

/// One thing a view draws, published so a tool, an overlay or an
/// annotation can find it without the view's types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Anchor {
    /// The view's own name for it, stable across updates: `item:12`,
    /// `note:4`, `bar:17`, `selection`.
    pub id: Name,
    /// What kind of thing, in the view's vocabulary: `item`, `lane`,
    /// `note`, `bar`, `selection`; a theme's hit area on a page is
    /// `<kind>@<area>` (`item@trim-start`), under the page's anchor.
    pub kind: Name,
    pub rect: Rect,
    /// What it's inside, by id.
    #[serde(default)]
    pub parent: Option<Name>,
    /// What a tool may need without the view's types: `selected`,
    /// `pitch`, `name`.
    #[serde(default)]
    pub fields: Vec<(Name, Value)>,
}

impl Anchor {
    /// An anchor with no parent and no fields.
    #[must_use]
    pub fn new(id: impl Into<Name>, kind: impl Into<Name>, rect: Rect) -> Anchor {
        Anchor {
            id: id.into(),
            kind: kind.into(),
            rect,
            parent: None,
            fields: Vec::new(),
        }
    }

    #[must_use]
    pub fn inside(mut self, parent: impl Into<Name>) -> Anchor {
        self.parent = Some(parent.into());
        self
    }

    #[must_use]
    pub fn with(mut self, name: impl Into<Name>, value: Value) -> Anchor {
        self.fields.push((name.into(), value));
        self
    }

    fn field(&self, name: &str) -> Option<&Value> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, v)| v)
    }

    /// A flag field; false when missing.
    #[must_use]
    pub fn flag(&self, name: &str) -> bool {
        matches!(self.field(name), Some(Value::Flag(true)))
    }

    /// A number field; 0 when missing.
    #[must_use]
    pub fn num(&self, name: &str) -> f64 {
        match self.field(name) {
            Some(Value::Num(n)) => *n,
            _ => 0.0,
        }
    }

    /// A text field; empty when missing.
    #[must_use]
    pub fn text(&self, name: &str) -> &str {
        match self.field(name) {
            Some(Value::Text(t)) => t,
            _ => "",
        }
    }
}

/// Which way across the view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Along {
    X,
    Y,
}

/// How one axis of the view maps to a unit of the document: piecewise
/// linear through `points` (pixels, units), increasing in pixels; two
/// points for a linear axis, more for a tempo map or an engraver's uneven
/// bars. Past the ends it carries on along the last stretch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Axis {
    pub along: Along,
    /// `seconds`, `ticks`, `pitch`, `beat`, `value`.
    pub unit: String,
    pub points: Vec<(f64, f64)>,
}

/// `x` along the stretch through `points` it falls in (or the nearest end
/// stretch), each point (from, to).
fn through(points: &[(f64, f64)], x: f64) -> Option<f64> {
    let line = |(x0, y0): (f64, f64), (x1, y1): (f64, f64)| if x1 == x0 { y0 } else { y0 + (x - x0) * (y1 - y0) / (x1 - x0) };
    match points {
        [] => None,
        [one] => Some(one.1),
        _ => {
            let i = points.windows(2).position(|pair| x < pair[1].0).unwrap_or(points.len() - 2);
            Some(line(points[i], points[i + 1]))
        }
    }
}

/// What a view publishes: a whole snapshot, replaced (its `revision` one
/// more) on scroll, zoom, resize and every edit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Geometry {
    /// `arrangement`, `keyflow`, `midi-editor`.
    pub view: String,
    pub revision: u64,
    /// The content's size.
    pub size: (f64, f64),
    /// What's on screen of it.
    pub visible: Rect,
    /// In drawing order: a later anchor is drawn over an earlier one.
    pub anchors: Vec<Anchor>,
    #[serde(default)]
    pub axes: Vec<Axis>,
}

impl Geometry {
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Anchor> {
        self.anchors.iter().find(|anchor| anchor.id == id)
    }

    pub fn of_kind<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Anchor> + 'a {
        self.anchors.iter().filter(move |anchor| anchor.kind == kind)
    }

    /// What's inside `parent`, directly.
    pub fn children<'a>(&'a self, parent: &'a str) -> impl Iterator<Item = &'a Anchor> + 'a {
        self.anchors.iter().filter(move |anchor| anchor.parent.as_deref() == Some(parent))
    }

    /// Every anchor under `at`, the topmost first (a fade handle over an
    /// item's edge over the item over its lane).
    #[must_use]
    pub fn at(&self, at: Point) -> Vec<&Anchor> {
        self.anchors.iter().rev().filter(|anchor| anchor.rect.contains(at)).collect()
    }

    /// The box round every anchor `keep` keeps: a selection's bounds.
    #[must_use]
    pub fn bounds(&self, keep: impl Fn(&Anchor) -> bool) -> Option<Rect> {
        self.anchors
            .iter()
            .filter(|anchor| keep(anchor))
            .map(|anchor| anchor.rect)
            .reduce(|a, b| a.union(&b))
    }

    fn axis(&self, along: Along, unit: &str) -> Option<&Axis> {
        self.axes.iter().find(|axis| axis.along == along && axis.unit == unit)
    }

    /// `px` along `along`, in `unit`, when the view maps it.
    #[must_use]
    pub fn to_unit(&self, along: Along, unit: &str, px: f64) -> Option<f64> {
        through(&self.axis(along, unit)?.points, px)
    }

    /// `value` in `unit`, as pixels along `along`, when the view maps it.
    #[must_use]
    pub fn to_px(&self, along: Along, unit: &str, value: f64) -> Option<f64> {
        let flipped: Vec<(f64, f64)> = self.axis(along, unit)?.points.iter().map(|(px, v)| (*v, *px)).collect();
        through(&flipped, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn lane_with_an_item() -> Geometry {
        Geometry {
            view: "arrangement".into(),
            revision: 1,
            size: (1000.0, 200.0),
            visible: rect(0.0, 0.0, 1000.0, 200.0),
            anchors: vec![
                Anchor::new("lane:1", "lane", rect(0.0, 0.0, 1000.0, 70.0)),
                Anchor::new("item:10", "item", rect(100.0, 1.0, 400.0, 67.0))
                    .inside("lane:1")
                    .with("selected", Value::Flag(true)),
                Anchor::new("item:10@trim-start", "item@trim-start", rect(100.0, 1.0, 6.0, 67.0)).inside("item:10"),
                Anchor::new("item:11", "item", rect(600.0, 1.0, 100.0, 67.0)).inside("lane:1"),
            ],
            axes: vec![Axis {
                along: Along::X,
                unit: "seconds".into(),
                points: vec![(0.0, 0.0), (100.0, 1.0)],
            }],
        }
    }

    #[test]
    fn what_is_under_a_point_comes_topmost_first() {
        let geometry = lane_with_an_item();
        let ids: Vec<&str> = geometry.at(Point { x: 103.0, y: 20.0 }).iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids, ["item:10@trim-start", "item:10", "lane:1"]);
        assert!(geometry.at(Point { x: 1200.0, y: 20.0 }).is_empty(), "nothing past the content");
    }

    #[test]
    fn a_selection_has_bounds_and_an_anchor_its_children_and_fields() {
        let geometry = lane_with_an_item();
        assert_eq!(geometry.bounds(|a| a.kind == "item"), Some(rect(100.0, 1.0, 600.0, 67.0)));
        assert_eq!(geometry.bounds(|a| a.kind == "note"), None);
        assert_eq!(geometry.children("lane:1").count(), 2);
        let item = geometry.get("item:10").expect("the item");
        assert!(item.flag("selected"));
        assert_eq!((item.num("pitch"), item.text("name")), (0.0, ""), "missing fields read as nothing");
    }

    #[test]
    fn an_axis_maps_both_ways_and_piecewise() {
        let mut geometry = lane_with_an_item();
        assert_eq!(geometry.to_unit(Along::X, "seconds", 250.0), Some(2.5));
        assert_eq!(geometry.to_px(Along::X, "seconds", 2.5), Some(250.0));
        assert_eq!(geometry.to_unit(Along::Y, "pitch", 10.0), None, "no such axis");
        // A tempo change at 4 s (400 px): twice as many pixels a second after.
        geometry.axes[0].points = vec![(0.0, 0.0), (400.0, 4.0), (800.0, 6.0)];
        assert_eq!(geometry.to_unit(Along::X, "seconds", 600.0), Some(5.0));
        assert_eq!(
            geometry.to_unit(Along::X, "seconds", 1000.0),
            Some(7.0),
            "past the end along the last stretch"
        );
        assert_eq!(geometry.to_px(Along::X, "seconds", 5.0), Some(600.0));
    }
}
