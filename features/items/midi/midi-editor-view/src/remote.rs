//! The MIDI editor from outside it: an agent's pointer (`session point`,
//! MCP's `studio.point`) given to the same tool host (`fts.midi`) the
//! mouse's events go through.
//!
//! A pointer target is a window point, an anchor of the editor's geometry
//! by id (`note:7`, `note:7@end`, `stem:7`, `key:60`, `row:60`, `grid:480`,
//! `control:snap`; `midi:<id>` for any, `midi:ruler`), or found by words:
//!
//! - `midi.note[pitch=60]`: a note drawn, by `pitch` (a number or a name,
//!   `C4`), `name`, `note` (its id or its name), `bar` (the bar it starts
//!   in; `at=bar 3` says the same) or `selected`; at its middle.
//! - `midi.empty[pitch=64,t=2.5]`: the roll at a pitch and a time: `t`
//!   quarter notes into the item, `ticks`, `bar=3` (its start), `beat=3.2`
//!   (bar 3, beat 2), or `at=` either (`at=bar 3`, `at=3.2`). Refused when
//!   a note is there.
//! - `midi.velocity[note=…]`: the note's stem in the velocity lane, near
//!   its top (the note found as `midi.note` finds it).
//! - `midi.<kind>[field=value,…]` for the rest (`midi.key[pitch=60]`,
//!   `midi.grid[grid=1/8]`, `midi.control[control=snap]`,
//!   `midi.point[point_index=2]`): the first of that kind reading every
//!   field, at its middle.
//!
//! [`place`] puts any of them in the editor's pixels, as a pure function.

use std::cell::RefCell;
use std::rc::Rc;

use tool::{Along, Anchor, Geometry, Point};

use crate::model::TPQ;
use crate::model::pointer::Edit;

/// Where an agent's pointer goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Aim {
    /// Window pixels, as a mouse event's client coordinates.
    Window { x: f64, y: f64 },
    /// An anchor of the editor's geometry by its id, at its middle.
    Anchor(String),
    /// `midi.<kind>` whose every field reads its value (the module's words).
    Find { kind: String, fields: Vec<(String, String)> },
}

/// One input to the editor's pointer.
#[derive(Debug, Clone, PartialEq)]
pub enum PointerInput {
    /// Pressed at `at`: `clicks` 2 is a double-click (pressed and let go).
    Press { at: Aim, held: tool::Held, clicks: u8 },
    /// Moved to `to`, the button held if it was pressed.
    Move { to: Aim, held: tool::Held },
    /// Let go, where it is unless `at` says.
    Release { at: Option<Aim>, held: tool::Held },
    /// The wheel turned `lines` (down), where it is unless `at` says; what
    /// it does with which keys `held` is the mouse map's.
    Wheel { at: Option<Aim>, lines: f64, held: tool::Held },
    /// Only where `at` is in the window now: nothing done.
    Place { at: Aim },
}

/// What an input did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pointed {
    /// Where the pointer was before, in the window (none before its first input).
    pub from: Option<(f64, f64)>,
    /// Where it is now, in the window.
    pub at: (f64, f64),
    /// What the editor's tool committed, in order, each sent as the mouse's are.
    pub committed: Vec<Edit>,
    /// Whether a drag is under way after it (the button held on something).
    pub dragging: bool,
}

/// What the editor answers a pointer input with.
pub(crate) type Feed = Rc<dyn Fn(PointerInput) -> Result<Pointed, String>>;

/// The editor shown: its pointer, and where it is in the window.
#[derive(Default)]
struct Served {
    feed: Option<Feed>,
    /// The editor's box in the window: left, top, width, height.
    surface: Option<(f64, f64, f64, f64)>,
}

/// A host's hold on the MIDI editor shown ([`crate::MidiEditor`]'s
/// `remote`): set each time the editor renders, empty before.
#[derive(Clone, Default)]
pub struct MidiRemote(Rc<RefCell<Served>>);

impl PartialEq for MidiRemote {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl MidiRemote {
    /// `input` given to the editor's tool host, as the mouse's would be.
    ///
    /// # Errors
    ///
    /// No MIDI editor is drawn in this window, or the target isn't on it.
    pub fn feed(&self, input: PointerInput) -> Result<Pointed, String> {
        // Out of the cell first: what the input does may render the
        // editor, which serves again.
        let feed = self
            .0
            .borrow()
            .feed
            .clone()
            .ok_or_else(|| "no MIDI editor is drawn in this window".to_owned())?;
        feed(input)
    }

    /// Whether the window point `(x, y)` is over the editor.
    #[must_use]
    pub fn holds(&self, (x, y): (f64, f64)) -> bool {
        self.0
            .borrow()
            .surface
            .is_some_and(|(left, top, w, h)| x >= left && y >= top && x < left + w && y < top + h)
    }

    pub(crate) fn serve(&self, feed: Feed) {
        self.0.borrow_mut().feed = Some(feed);
    }

    /// The editor that served `feed` gone: nothing to point at (unless
    /// another has served since).
    pub(crate) fn leave(&self, feed: &Feed) {
        let mut served = self.0.borrow_mut();
        if served.feed.as_ref().is_some_and(|serving| Rc::ptr_eq(serving, feed)) {
            *served = Served::default();
        }
    }

    pub(crate) fn place_surface(&self, surface: (f64, f64, f64, f64)) {
        self.0.borrow_mut().surface = Some(surface);
    }
}

/// The anchor ids that are the editor's own (the arrangement draws none of them).
const IDS: &[&str] = &[
    "note:", "stem:", "key:", "row:", "point:", "grid:", "beat:", "control:", "readout:", "midi:",
];

impl Aim {
    /// `midi.<kind>` with its fields, from the words inside its brackets
    /// (`pitch=60,at=bar 3`): a part without `=` is a field with no value.
    #[must_use]
    pub fn find(kind: &str, inside: &str) -> Aim {
        let fields = inside
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(|part| match part.split_once('=') {
                Some((field, value)) => (field.trim().to_owned(), value.trim().to_owned()),
                None => (part.to_owned(), String::new()),
            })
            .collect();
        Aim::Find {
            kind: kind.trim().to_owned(),
            fields,
        }
    }

    /// Whether it names something of the editor's (a `midi.` kind, one of
    /// its anchors), so it's the editor's to take whatever is under it.
    #[must_use]
    pub fn is_the_editors(&self) -> bool {
        match self {
            Aim::Window { .. } => false,
            Aim::Anchor(id) => id == crate::model::pointer::SURFACE || IDS.iter().any(|prefix| id.starts_with(prefix)),
            Aim::Find { kind, .. } => kind.starts_with("midi."),
        }
    }
}

/// Where `aim` is in the editor's pixels (its top left (0, 0)), the editor
/// at `origin` in the window.
///
/// # Errors
///
/// It names nothing the editor draws (no such note, row, bar or anchor),
/// or `midi.empty` lands on a note.
pub fn place(geometry: &Geometry, aim: &Aim, origin: (f64, f64)) -> Result<Point, String> {
    match aim {
        Aim::Window { x, y } => Ok(Point {
            x: x - origin.0,
            y: y - origin.1,
        }),
        Aim::Anchor(id) => {
            let id = id.strip_prefix("midi:").unwrap_or(id);
            geometry
                .get(id)
                .map(middle)
                .ok_or_else(|| format!("the MIDI editor draws nothing called {id}"))
        }
        Aim::Find { kind, fields } => match kind.strip_prefix("midi.") {
            Some("note") => note(geometry, fields).map(middle),
            Some("empty") => empty(geometry, fields),
            Some("velocity") => velocity(geometry, fields),
            Some(other) => {
                let kind = kind_of(other);
                geometry
                    .of_kind(kind)
                    .find(|anchor| fields.iter().all(|(field, value)| reads(anchor, field, value)))
                    .map(middle)
                    .ok_or_else(|| format!("the MIDI editor draws no {kind} with {}", said(fields)))
            }
            None => Err(format!(
                "{kind} isn't the MIDI editor's: say `midi.note`, `midi.empty`, `midi.velocity`…"
            )),
        },
    }
}

/// The window point a point of the editor's pixels is at.
#[must_use]
pub fn in_window(at: Point, origin: (f64, f64)) -> (f64, f64) {
    (at.x + origin.0, at.y + origin.1)
}

/// The anchor kind a word names: `row` the roll's rows, `cc` the
/// controller lane, `velocity` the velocity lane; the rest as drawn.
fn kind_of(word: &str) -> &str {
    match word {
        "row" => "roll-row",
        "cc" | "lane" => "cc-lane",
        other => other,
    }
}

fn middle(anchor: &Anchor) -> Point {
    Point {
        x: anchor.rect.x + anchor.rect.w / 2.0,
        y: anchor.rect.y + anchor.rect.h / 2.0,
    }
}

/// The fields as they were said, for a refusal.
fn said(fields: &[(String, String)]) -> String {
    fields
        .iter()
        .map(|(field, value)| format!("{field}={value}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The first note drawn reading every field (`at=bar 3` the same as `bar=3`).
fn note<'a>(geometry: &'a Geometry, fields: &[(String, String)]) -> Result<&'a Anchor, String> {
    let fields: Vec<(&str, &str)> = fields.iter().map(|(field, value)| bar_of_at(field, value)).collect();
    geometry
        .of_kind("note")
        .find(|anchor| fields.iter().all(|(field, value)| reads(anchor, field, value)))
        .ok_or_else(|| {
            format!(
                "the MIDI editor draws no note with {}",
                fields.iter().map(|(f, v)| format!("{f}={v}")).collect::<Vec<_>>().join(",")
            )
        })
}

/// A note's `at=bar 3` as `bar=3`; anything else as it is.
fn bar_of_at<'a>(field: &'a str, value: &'a str) -> (&'a str, &'a str) {
    match (field, value.strip_prefix("bar").map(str::trim)) {
        ("at", Some(bar)) => ("note_bar", bar),
        ("at" | "bar", None) => ("note_bar", value),
        _ => (field, value),
    }
}

/// A note's stem, near its top: where a press takes hold of its velocity.
fn velocity(geometry: &Geometry, fields: &[(String, String)]) -> Result<Point, String> {
    let note = note(geometry, fields)?;
    let id = note.id.as_str().trim_start_matches("note:");
    let stem = geometry
        .get(&format!("stem:{id}"))
        .ok_or_else(|| format!("note {id}'s stem isn't drawn"))?;
    Ok(Point {
        x: stem.rect.x + stem.rect.w / 2.0,
        y: stem.rect.y + (stem.rect.h / 2.0).min(2.0),
    })
}

/// The roll at a pitch and a time, where no note is.
fn empty(geometry: &Geometry, fields: &[(String, String)]) -> Result<Point, String> {
    let value = |name: &str| fields.iter().find(|(field, _)| field == name).map(|(_, value)| value.as_str());
    let pitch = value("pitch").ok_or("midi.empty needs `pitch=` (a number or a name, `E4`)")?;
    let row = geometry
        .of_kind("roll-row")
        .find(|row| reads(row, "pitch", pitch))
        .ok_or_else(|| format!("pitch {pitch}'s row isn't drawn in the MIDI editor"))?;
    let x = time_x(geometry, fields)?;
    let at = Point {
        x,
        y: row.rect.y + row.rect.h / 2.0,
    };
    match geometry.of_kind("note").find(|note| note.rect.contains(at)) {
        Some(note) => Err(format!("a note is there ({}): aim at midi.note", note.id.as_str())),
        None => Ok(at),
    }
}

/// Across the roll at the time `fields` say (`t`, `ticks`, `bar`, `beat`, `at`).
fn time_x(geometry: &Geometry, fields: &[(String, String)]) -> Result<f64, String> {
    let across = |ticks: f64| {
        geometry
            .to_px(Along::X, "ticks", ticks)
            .ok_or_else(|| "the MIDI editor maps no time across".to_owned())
    };
    let number = |value: &str| value.trim().parse::<f64>().map_err(|_| format!("{value} isn't a number"));
    let beat = |bar: &str, beat: &str| {
        let id = format!("beat:{bar}.{beat}");
        geometry
            .get(&id)
            .map(|mark| mark.rect.x)
            .ok_or_else(|| format!("bar {bar} beat {beat} isn't on the ruler drawn"))
    };
    let bar_beat = |value: &str| match value.trim().split_once('.') {
        Some((bar, at)) => beat(bar, at),
        None => beat(value.trim(), "1"),
    };
    for (field, value) in fields {
        match field.as_str() {
            "t" | "beats" => return across(number(value)? * TPQ),
            "ticks" => return across(number(value)?),
            "bar" | "beat" => return bar_beat(value),
            "at" => return bar_beat(value.strip_prefix("bar").unwrap_or(value)),
            _ => {}
        }
    }
    Err("say when: `t=<quarter notes into the item>`, `ticks=`, `bar=<n>` or `beat=<bar>.<beat>`".into())
}

/// Whether `anchor`'s `field` reads `value`: a text (any case) or a number.
/// `pitch` reads a pitch's number or its name, whichever the anchor has
/// (a note's, a key's, a row's); `note` a note's id or its name.
fn reads(anchor: &Anchor, field: &str, value: &str) -> bool {
    let is = |name: &str| match anchor.fields.iter().find(|(have, _)| have.as_str() == name).map(|(_, value)| value) {
        Some(tool::Value::Text(text)) => text.eq_ignore_ascii_case(value),
        Some(tool::Value::Num(n)) => value.parse::<f64>().is_ok_and(|asked| asked == *n),
        Some(tool::Value::Flag(flag)) => value.parse::<bool>().is_ok_and(|asked| asked == *flag),
        _ => false,
    };
    match field {
        "pitch" => ["pitch", "key", "roll_row", "note_name", "key_name"].into_iter().any(is),
        "note" | "id" => ["note", "stem", "note_name"].into_iter().any(is),
        "name" => ["note_name", "key_name"].into_iter().any(is),
        "bar" => is("note_bar"),
        field => is(field),
    }
}
