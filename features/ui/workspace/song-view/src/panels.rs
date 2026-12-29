//! The window's panels as they were left.

use dock_model::dockspace::{Axis, Dockspace, Node, Panel, Rect, Side};
use serde::{Deserialize, Serialize};

/// Room the centre always keeps beside the edges, px: across and down.
const CENTRE: (f32, f32) = (320.0, 160.0);
/// Between a floating window and the window's edge, px.
const RIM: f32 = 6.0;

/// The layout one of the window's screens showed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Panels {
    /// The screen's name (`Session`, `Mix`).
    pub screen: String,
    /// How that screen was made then ([`made_of`]): an app that makes it
    /// of other panels shows its own.
    made: String,
    layout: serde_json::Value,
    /// The effects whose windows stay when another's opens.
    #[serde(default)]
    pub pinned: Vec<u64>,
    /// The effects whose windows a hand put where they are; the others
    /// opened there by themselves. None in what was written before: any of
    /// them may be.
    #[serde(default)]
    pub placed: Option<Vec<u64>>,
}

impl Panels {
    /// `now`, on the screen `screen` the app makes as `made`.
    #[must_use]
    pub fn of(screen: &str, made: &Dockspace, now: &Dockspace, pinned: &[u64]) -> Option<Panels> {
        let text = facet_json::to_string(now).ok()?;
        Some(Panels {
            screen: screen.to_owned(),
            made: made_of(made),
            layout: serde_json::from_str(&text).ok()?,
            pinned: pinned.to_vec(),
            placed: None,
        })
    }

    /// These, `effects`' windows put where they are by hand and no others.
    #[must_use]
    pub fn placed(self, effects: Vec<u64>) -> Panels {
        Panels {
            placed: Some(effects),
            ..self
        }
    }

    /// Whether a hand may have put `effect`'s window where it is.
    #[must_use]
    pub fn is_placed(&self, effect: u64) -> bool {
        self.placed.as_ref().is_none_or(|placed| placed.contains(&effect))
    }

    /// The layout to put back on a screen the app makes as `made`, in a
    /// `window` this wide and high: without the panels `keeps` says no to
    /// (an effect the song no longer has), everything within the window.
    /// None when the app makes the screen of other panels now, or the
    /// layout isn't one: it's shown as the app makes it.
    #[must_use]
    pub fn layout(&self, made: &Dockspace, keeps: impl Fn(&Panel) -> bool, window: (f32, f32)) -> Option<Dockspace> {
        if self.made != made_of(made) {
            return None;
        }
        let mut space: Dockspace = facet_json::from_str(&self.layout.to_string()).ok()?;
        space.repair();
        let gone: Vec<_> = space.panels.iter().filter(|panel| !keeps(panel)).map(|panel| panel.id).collect();
        for panel in gone {
            space.close(panel).ok()?;
        }
        if made.center.is_some() && space.center.is_none() {
            return None;
        }
        fit(&mut space, window);
        Some(space)
    }
}

/// What `space` is made of: each area's panels and how they're split, not
/// how much room each has.
fn made_of(space: &Dockspace) -> String {
    fn node(space: &Dockspace, at: &Node, into: &mut String) {
        match at {
            Node::Stack(stack) => {
                let kinds = stack
                    .tabs
                    .iter()
                    .filter_map(|tab| space.panel(*tab))
                    .map(|panel| panel.kind.as_str());
                into.push_str(&kinds.collect::<Vec<_>>().join(","));
            }
            Node::Split { axis, first, second, .. } => {
                into.push('(');
                node(space, first, into);
                into.push(if *axis == Axis::Row { '|' } else { '/' });
                node(space, second, into);
                into.push(')');
            }
        }
    }
    let mut made = String::new();
    let edges = Side::ALL.map(|side| space.edges.get(side).root.as_ref());
    for root in [space.center.as_ref()].into_iter().chain(edges) {
        if let Some(root) = root {
            node(space, root, &mut made);
        }
        made.push(';');
    }
    made
}

/// `space` within a window this wide and high: one left on a big screen
/// comes back on a small one with its centre in sight and every floating
/// window in reach.
fn fit(space: &mut Dockspace, (width, height): (f32, f32)) {
    for (sides, room) in [
        ([Side::Left, Side::Right], width - CENTRE.0),
        ([Side::Top, Side::Bottom], height - CENTRE.1),
    ] {
        if room <= 0.0 {
            continue;
        }
        // A shut one too: it's opened at its size.
        for side in sides {
            space.set_edge_size(side, space.edges.get(side).size.min(room));
        }
        let open = sides.map(|side| space.edges.get(side)).into_iter().filter(|edge| edge.takes_room());
        let taken: f32 = open.map(|edge| edge.size).sum();
        if taken > room {
            for side in sides {
                space.set_edge_size(side, space.edges.get(side).size * room / taken);
            }
        }
    }
    if width > 0.0 && height > 0.0 {
        for float in &mut space.floats {
            float.bounds = within(float.bounds, (width, height));
        }
    }
}

/// `rect` within the window. One too big is made smaller in its own shape: an
/// effect's face fills it, with no empty bands beside or above it.
fn within(rect: Rect, (width, height): (f32, f32)) -> Rect {
    let (most_w, most_h) = ((width - 2.0 * RIM).max(1.0), (height - 2.0 * RIM).max(1.0));
    let (w, h) = (rect.w.max(1.0), rect.h.max(1.0));
    let smaller = (most_w / w).min(most_h / h).min(1.0);
    let (w, h) = (w * smaller, h * smaller);
    Rect::new(
        rect.x.clamp(RIM, (width - w - RIM).max(RIM)),
        rect.y.clamp(RIM, (height - h - RIM).max(RIM)),
        w,
        h,
    )
}
