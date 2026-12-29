//! Pages drawn over each other: one is in the hand, and what is seen of the
//! others can be taken there and then, which turns to theirs. A face says so
//! with a `Handle` or a `Curve` that, pressed, sets its own page's number
//! (`interact.press`); each page keeps what was picked on it.

use std::collections::BTreeMap;

use frame::document::proto::NodeId;
use frame::surface::proto::{Command, Control, ControlKind};
use frame::surface::runtime::{Runtime, plot};

/// This near to a line is on it.
const ON_IT: f64 = 7.0;

/// The pages of one face.
#[derive(Debug, Default)]
pub(crate) struct Pages {
    /// The address of which page is in the hand; none where a face has no
    /// such pages.
    address: Option<String>,
    /// What was picked on those that aren't, by their number.
    picked: BTreeMap<i64, Vec<NodeId>>,
}

/// What pressing `control` turns to: the page's address, and its number.
fn page_of(control: &Control) -> Option<(&str, f64)> {
    if !matches!(control.kind, ControlKind::Handle { .. } | ControlKind::Curve { .. }) {
        return None;
    }
    match control.interact.as_ref()?.press.as_slice() {
        [Command::Set { addr, value }] => Some((&addr.0, *value)),
        _ => None,
    }
}

impl Pages {
    /// Those of a face with `controls`.
    pub fn of<'a>(controls: impl IntoIterator<Item = &'a Control>) -> Pages {
        let address = controls.into_iter().find_map(page_of).map(|(address, _)| address.to_owned());
        Pages {
            address,
            picked: BTreeMap::new(),
        }
    }

    /// The page a press at (`x`, `y`) turns to: that of another page's
    /// handle, or of its line where there is nothing else. And whether that
    /// is all the press does: a handle is held by the same press.
    pub fn turned_to(&self, runtime: &Runtime, (x, y): (f64, f64)) -> Option<Turn> {
        let address = self.address.as_ref()?;
        let controls = &runtime.surface().controls;
        let hit = controls.get(&runtime.hit(x, y)?)?;
        let turn = |page: f64, only: bool| Turn {
            address: address.clone(),
            page,
            only,
        };
        if let Some((_, page)) = page_of(hit) {
            return Some(turn(page, false));
        }
        if !matches!(hit.kind, ControlKind::Canvas { .. }) {
            return None;
        }
        controls.iter().find_map(|(id, control)| {
            let (_, page) = page_of(control)?;
            (runtime.is_shown(*id) && is_on_line(runtime, *id, control, (x, y))?).then(|| turn(page, true))
        })
    }

    /// The page at `address` turned from one number to another: what was
    /// picked on the first is put away, and what was on the other is picked
    /// again.
    pub fn turned(&mut self, runtime: &mut Runtime, address: &str, (from, to): (f64, f64)) {
        let (from, to) = (from.round() as i64, to.round() as i64);
        if self.address.as_deref() != Some(address) || from == to {
            return;
        }
        self.picked.insert(from, runtime.selection().to_vec());
        let there = self.picked.remove(&to).unwrap_or_default();
        runtime.select(&there);
    }
}

/// What a press turns to.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Turn {
    pub address: String,
    pub page: f64,
    /// The press does nothing more.
    pub only: bool,
}

/// Whether (`x`, `y`) is on the line of the curve `id`.
fn is_on_line(runtime: &Runtime, id: NodeId, control: &Control, (x, y): (f64, f64)) -> Option<bool> {
    let ControlKind::Curve { x: across, y: up, .. } = &control.kind else {
        return None;
    };
    let place = runtime.hit_box(id)?;
    let line = runtime.curve(id)?;
    let height = |x: f64| {
        let value = plot::sample(&line.points, across.from_unit((x - place.x) / place.width))?;
        (up.min..=up.max)
            .contains(&value)
            .then(|| place.y + place.height * (1.0 - up.to_unit(value)))
    };
    // Where it is steep, the nearest of it is to a side.
    let near = |step: i32| {
        let aside = f64::from(step) * ON_IT / 4.0;
        height(x + aside).is_some_and(|line| aside.hypot(line - y) <= ON_IT)
    };
    Some((-4..=4).any(near))
}
