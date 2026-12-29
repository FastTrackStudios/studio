//! The mixer from outside its panel: an agent's pointer (`session point`,
//! MCP's `studio.point`) given to the same tool host the mouse's events
//! go through, and the strips' scroll (`mixer_view.*`) moved as the wheel
//! moves it.
//!
//! A pointer target is a window point, an anchor of the mixer's
//! geometry by id (`strip:<guid>@fader`), or a control found by its
//! strip (`mixer.fader[track=Bass]`, `mixer.strip[name=Keys]`): [`place`]
//! puts any of them in the strips' coordinates, as a pure function.

use std::cell::RefCell;
use std::rc::Rc;

use mixer::{MixerViewAction, MixerViewError};
use tool::{Geometry, Point};

/// Where an agent's pointer goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Aim {
    /// Window pixels, as a mouse event's client coordinates.
    Window { x: f64, y: f64 },
    /// An anchor of the mixer's geometry by its id, at its middle.
    Anchor(String),
    /// `mixer.<control>` (or `mixer.strip`) on the strip whose `field`
    /// (`track` or `name`: the track's name, or its number) reads `value`.
    Find { kind: String, field: String, value: String },
}

/// One input to the mixer's pointer.
#[derive(Debug, Clone, PartialEq)]
pub enum PointerInput {
    /// Pressed at `at`: `clicks` 2 is a double-click (pressed and let go).
    /// The right button opens the strip's own list.
    Press {
        at: Aim,
        held: tool::Held,
        button: tool::Button,
        clicks: u8,
    },
    /// Moved to `to`, the button held if it was pressed.
    Move { to: Aim, held: tool::Held },
    /// Let go, where it is unless `at` says.
    Release { at: Option<Aim>, held: tool::Held },
    /// The wheel turned `lines` (down or right), where it is unless `at` says.
    Wheel { at: Option<Aim>, lines: f64 },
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
    /// What the mixer's tool committed, by name (`set_volume`, `fold`…).
    pub committed: Vec<String>,
}

/// What the panel answers a pointer input with.
pub(crate) type Feed = Rc<dyn Fn(PointerInput) -> Result<Pointed, String>>;

/// What the panel does with a view action.
pub(crate) type Scroll = Rc<dyn Fn(MixerViewAction) -> Result<(), MixerViewError>>;

/// The mixer shown: its pointer, its scroll, and where its strips are in
/// the window.
#[derive(Default)]
struct Served {
    feed: Option<Feed>,
    scroll: Option<Scroll>,
    /// The strips' box in the window: left, top, width, height.
    surface: Option<(f64, f64, f64, f64)>,
    /// The strip that stays in view as the panel gets narrower.
    kept: Option<track::TrackId>,
}

/// A host's hold on the mixer shown ([`crate::MixerPanel`]'s `remote`):
/// set each time the panel renders, empty before.
#[derive(Clone, Default)]
pub struct MixerRemote(Rc<RefCell<Served>>);

impl PartialEq for MixerRemote {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl MixerRemote {
    /// `input` given to the mixer's tool host, as the mouse's would be.
    ///
    /// # Errors
    ///
    /// No mixer is drawn in this window, or the target isn't on it.
    pub fn feed(&self, input: PointerInput) -> Result<Pointed, String> {
        // Out of the cell first: what the input does may render the
        // panel, which serves again.
        let feed = self
            .0
            .borrow()
            .feed
            .clone()
            .ok_or_else(|| "no mixer is drawn in this window".to_owned())?;
        feed(input)
    }

    /// The strips scrolled as `action` says.
    ///
    /// # Errors
    ///
    /// No mixer is drawn in this window, or the distance isn't a number.
    pub fn scroll(&self, action: MixerViewAction) -> Result<(), String> {
        let scroll = self
            .0
            .borrow()
            .scroll
            .clone()
            .ok_or_else(|| "no mixer is drawn in this window".to_owned())?;
        scroll(action).map_err(|why| why.to_string())
    }

    /// Whether the window point `(x, y)` is over the mixer's strips.
    #[must_use]
    pub fn holds(&self, (x, y): (f64, f64)) -> bool {
        self.0
            .borrow()
            .surface
            .is_some_and(|(left, top, w, h)| x >= left && y >= top && x < left + w && y < top + h)
    }

    /// The strips' box in the window as it was last laid out: left, top,
    /// width, height; none while no mixer is drawn.
    #[must_use]
    pub fn surface(&self) -> Option<(f64, f64, f64, f64)> {
        self.0.borrow().surface
    }

    /// `track`'s strip stays in view as the panel gets narrower: the one
    /// something is being shown beside the mixer for.
    pub fn keep(&self, track: Option<track::TrackId>) {
        self.0.borrow_mut().kept = track;
    }

    pub(crate) fn kept(&self) -> Option<track::TrackId> {
        self.0.borrow().kept
    }

    pub(crate) fn serve(&self, feed: Feed, scroll: Scroll) {
        let mut served = self.0.borrow_mut();
        served.feed = Some(feed);
        served.scroll = Some(scroll);
    }

    /// The mixer that served `feed` gone: nothing to point at or scroll
    /// (unless another has served since).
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

impl Aim {
    /// Whether it names something of the mixer's (a `mixer.` kind, a strip's
    /// anchor), so it's the mixer's to take whatever is under it.
    #[must_use]
    pub fn is_the_mixers(&self) -> bool {
        match self {
            Aim::Window { .. } => false,
            Aim::Anchor(id) => id.starts_with("strip:") || id.starts_with("step:"),
            Aim::Find { kind, .. } => kind.starts_with("mixer."),
        }
    }
}

/// The strips' scroll once they are laid out again: the `nth` strip still in
/// view if it was, moved as little as that takes. `before` and `now` are the
/// room there is and how wide a strip is.
pub(crate) fn still_in_view(scroll: f64, nth: usize, before: (f64, f64), now: (f64, f64)) -> f64 {
    let of = |width: f64| (nth as f64 * width, (nth + 1) as f64 * width);
    let (was, is) = (of(before.1), of(now.1));
    if was.0 < scroll + before.0 && was.1 > scroll {
        scroll.max(is.1 - now.0).min(is.0)
    } else {
        scroll
    }
}

/// Where `aim` is in the strips' coordinates (`geometry`'s: scrolled by
/// `geometry.visible.x`), the strips' box at `origin` in the window. None
/// when it names nothing the mixer draws.
#[must_use]
pub fn place(geometry: &Geometry, aim: &Aim, origin: (f64, f64)) -> Option<Point> {
    let middle = |rect: tool::Rect| Point {
        x: rect.x + rect.w / 2.0,
        y: rect.y + rect.h / 2.0,
    };
    match aim {
        Aim::Window { x, y } => Some(Point {
            x: x - origin.0 + geometry.visible.x,
            y: y - origin.1,
        }),
        Aim::Anchor(id) => geometry.get(id).map(|anchor| middle(anchor.rect)),
        Aim::Find { kind, field, value } => {
            let control = kind.strip_prefix("mixer.")?;
            let strip = geometry.of_kind("strip").find(|strip| reads(strip, field, value))?;
            if control == "strip" {
                return Some(middle(strip.rect));
            }
            let kind = format!("strip@{control}");
            geometry
                .children(&strip.id)
                .find(|anchor| anchor.kind == kind.as_str())
                .map(|anchor| middle(anchor.rect))
        }
    }
}

/// The window point a point of the strips' coordinates is at.
#[must_use]
pub fn in_window(geometry: &Geometry, at: Point, origin: (f64, f64)) -> (f64, f64) {
    (at.x - geometry.visible.x + origin.0, at.y + origin.1)
}

/// Whether `strip`'s `field` reads `value`: its name (any case), or its
/// track's number.
fn reads(strip: &tool::Anchor, field: &str, value: &str) -> bool {
    let named = strip.text("name").eq_ignore_ascii_case(value);
    let numbered = value.parse::<f64>().is_ok_and(|n| strip.num("track") == n);
    match field {
        "track" => named || numbered,
        "name" => named,
        _ => false,
    }
}

/// What the mixer's tool committed, by name.
#[must_use]
pub fn committed(act: &mixer_view_model::pointer::Act) -> String {
    use mixer_view_model::pointer::Act;
    match act {
        Act::Edit(_) | Act::EditAlone(_) => "edit".to_owned(),
        Act::Reset { drag, .. } => format!("reset_{drag:?}").to_lowercase(),
        Act::ClearClips => "clear_clips".to_owned(),
        Act::Set { drag, .. } => format!("set_{drag:?}").to_lowercase(),
        Act::Select { .. } => "select".to_owned(),
        Act::Fold { .. } => "fold".to_owned(),
        Act::OpenInput { .. } => "open_input".to_owned(),
        Act::Open { menu, .. } => format!("open_{}", menu.name().replace('-', "_")),
        Act::Type { entry, .. } => format!("type_{entry:?}").to_lowercase(),
    }
}

#[test]
fn a_strip_in_view_stays_in_view_as_the_panel_gets_narrower() {
    // The tenth of strips of 86 is from 774 to 860.
    let tenth = |scroll, before, now| still_in_view(scroll, 9, (before, 86.0), (now, 86.0));
    assert_eq!(tenth(0.0, 900.0, 500.0), 360.0);
    // Still seen whole: nothing moves, nor when the panel gets wide again.
    assert_eq!(tenth(500.0, 900.0, 500.0), 500.0);
    assert_eq!(tenth(360.0, 500.0, 900.0), 360.0);
    // Half out at the left is brought in; scrolled away from is left alone.
    assert_eq!(tenth(800.0, 900.0, 500.0), 774.0);
    assert_eq!(tenth(0.0, 500.0, 400.0), 0.0);
    // Narrower than a strip: its left side.
    assert_eq!(tenth(0.0, 900.0, 40.0), 774.0);
    // Strips that get narrower with the panel.
    assert_eq!(still_in_view(0.0, 9, (1200.0, 120.0), (500.0, 86.0)), 360.0);
}
