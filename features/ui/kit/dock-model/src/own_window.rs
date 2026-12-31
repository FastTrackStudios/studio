//! Panels in windows of their own: which are open beside a screenset, and
//! where each was last on each display and desktop it has been on.
//!
//! A display that goes away takes no place with it: its windows open where
//! they last were on one that's still there, else wherever the desktop puts
//! them at the size they had, and go back once it's connected again. Pure:
//! the host opens the windows and says where they went ([`OwnWindows::moved`]).

use facet::Facet;

/// Where a window stands: on one display and one of its desktops.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct WindowPlace {
    /// The display's name as the system says it (`DP-4`).
    pub display: String,
    /// The desktop it's on there, by its name; none where the system says none.
    #[facet(default)]
    pub desktop: Option<String>,
    /// Laid out by the desktop beside others, not floating.
    #[facet(default)]
    pub tiled: bool,
    /// Its corner, in logical points from the display's top left; none where
    /// the system doesn't say (Wayland tells a window its display alone).
    #[facet(default)]
    pub at: Option<(f32, f32)>,
    /// Logical points.
    pub size: (f32, f32),
}

/// A display that's connected, and its size in logical points.
#[derive(Debug, Clone, PartialEq)]
pub struct Display {
    pub name: String,
    pub size: (f32, f32),
    /// Its top left among all of them.
    pub corner: (f32, f32),
}

/// One panel's own window beside one screenset.
#[derive(Debug, Clone, PartialEq, Facet)]
pub struct OwnWindow {
    /// The screenset's name.
    pub set: String,
    /// The panel's kind.
    pub kind: String,
    pub open: bool,
    /// Where it has been, one a display and desktop, the last one first.
    pub places: Vec<WindowPlace>,
}

/// Where a window opens.
#[derive(Debug, Clone, PartialEq)]
pub enum Opens {
    /// Where it was, on a display that's connected.
    At(WindowPlace),
    /// Wherever the desktop puts it, this large.
    Sized(f32, f32),
}

/// The size a window has that never was anywhere.
pub const FIRST_SIZE: (f32, f32) = (1100.0, 700.0);
/// The least of a window, in points each way, that's left on its display.
const REACHABLE: f32 = 120.0;

/// What a panel's key does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Shown in the main window.
    Dock,
    /// Out of the main window, into one of its own.
    OwnWindow,
    Close,
}

/// A panel's key pressed again and again: in the main window, in a window of
/// its own, closed. Where no window can be opened (`windows`), docked and
/// closed.
#[must_use]
pub const fn next(docked: bool, own: bool, windows: bool) -> Next {
    match (docked, own) {
        (_, true) => Next::Close,
        (true, false) if windows => Next::OwnWindow,
        (true, false) => Next::Close,
        (false, false) => Next::Dock,
    }
}

/// Every screenset's panels in windows of their own.
#[derive(Debug, Clone, PartialEq, Default, Facet)]
pub struct OwnWindows {
    #[facet(default)]
    pub windows: Vec<OwnWindow>,
}

impl OwnWindows {
    fn window(&self, set: &str, kind: &str) -> Option<&OwnWindow> {
        self.windows.iter().find(|w| w.set == set && w.kind == kind)
    }

    fn window_mut(&mut self, set: &str, kind: &str) -> &mut OwnWindow {
        let at = self.windows.iter().position(|w| w.set == set && w.kind == kind).unwrap_or_else(|| {
            self.windows.push(OwnWindow {
                set: set.to_owned(),
                kind: kind.to_owned(),
                open: false,
                places: Vec::new(),
            });
            self.windows.len() - 1
        });
        &mut self.windows[at]
    }

    #[must_use]
    pub fn is_open(&self, set: &str, kind: &str) -> bool {
        self.window(set, kind).is_some_and(|w| w.open)
    }

    /// The kinds open in windows of their own beside screenset `set`.
    pub fn open<'a>(&'a self, set: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.windows.iter().filter(move |w| w.open && w.set == set).map(|w| w.kind.as_str())
    }

    /// `kind`'s own window beside `set`, open or not; its places are kept.
    pub fn set_open(&mut self, set: &str, kind: &str, open: bool) {
        self.window_mut(set, kind).open = open;
    }

    /// `kind`'s window is at `place` now. One that says nothing (a window
    /// with no size yet, a display with no name) is not where it is.
    pub fn moved(&mut self, set: &str, kind: &str, place: WindowPlace) {
        let (w, h) = place.size;
        let there = place.at.is_none_or(|(x, y)| x.is_finite() && y.is_finite());
        let is_whole = there && w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0;
        if !is_whole || place.display.is_empty() {
            return;
        }
        let places = &mut self.window_mut(set, kind).places;
        places.retain(|was| was.display != place.display || was.desktop != place.desktop);
        places.insert(0, place);
    }

    /// Where `kind`'s window opens beside `set` with `displays` connected:
    /// the last place it had on one of them, all of it within reach.
    #[must_use]
    pub fn opens(&self, set: &str, kind: &str, displays: &[Display]) -> Opens {
        let places = self.window(set, kind).map_or(&[][..], |w| &w.places);
        let there = places
            .iter()
            .find_map(|place| Some((place, displays.iter().find(|display| display.name == place.display)?)));
        match (there, places.first()) {
            (Some((place, display)), _) => Opens::At(within(place, display.size)),
            (None, Some(last)) => Opens::Sized(last.size.0, last.size.1),
            (None, None) => Opens::Sized(FIRST_SIZE.0, FIRST_SIZE.1),
        }
    }

    /// As JSON, for a file.
    ///
    /// # Errors
    /// The values couldn't be written as JSON.
    pub fn to_json(&self) -> Result<String, Box<dyn std::error::Error>> {
        Ok(facet_json::to_string(self)?)
    }

    /// Read back from [`OwnWindows::to_json`]; none for text that isn't one.
    #[must_use]
    pub fn from_json(json: &str) -> Option<Self> {
        facet_json::from_str(json).ok()
    }
}

/// `place` no larger than its display, `width` by `height`, and enough of it
/// on there to be taken hold of: the display may be smaller than it was.
fn within(place: &WindowPlace, (width, height): (f32, f32)) -> WindowPlace {
    let (w, h) = (place.size.0.min(width), place.size.1.min(height));
    let corner = |(x, y): (f32, f32)| {
        let across = x.clamp((REACHABLE - w).min(0.0), (width - REACHABLE).max(0.0));
        // Its title bar is at its top: never above the display.
        (across, y.clamp(0.0, (height - REACHABLE).max(0.0)))
    };
    WindowPlace {
        at: place.at.map(corner),
        size: (w, h),
        ..place.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SET: &str = "Session";

    fn display(name: &str, width: f32, height: f32) -> Display {
        Display {
            name: name.into(),
            size: (width, height),
            corner: (0.0, 0.0),
        }
    }

    fn at(display: &str, desktop: &str, x: f32) -> WindowPlace {
        WindowPlace {
            display: display.into(),
            desktop: Some(desktop.into()),
            tiled: false,
            at: Some((x, 40.0)),
            size: (900.0, 600.0),
        }
    }

    #[test]
    fn a_panels_key_docks_it_then_gives_it_a_window_then_closes_it() {
        let (mut docked, mut own, mut did) = (false, false, Vec::new());
        for _ in 0..4 {
            let step = next(docked, own, true);
            (docked, own) = (step == Next::Dock, step == Next::OwnWindow);
            did.push(step);
        }
        assert_eq!(did, [Next::Dock, Next::OwnWindow, Next::Close, Next::Dock]);
        assert_eq!(next(true, false, false), Next::Close, "no windows here: a phone, a browser");
        assert_eq!(next(true, true, true), Next::Close, "in both, its window goes first");
    }

    #[test]
    fn a_window_opens_where_it_was_on_that_display_and_desktop() {
        let mut windows = OwnWindows::default();
        windows.moved(SET, "mixer", at("LEFT", "music", 10.0));
        windows.moved(SET, "mixer", at("RIGHT", "music", 20.0));
        windows.moved(SET, "mixer", at("RIGHT", "video", 30.0));
        windows.moved(SET, "mixer", at("RIGHT", "music", 40.0));
        let both = [display("LEFT", 1440.0, 2560.0), display("RIGHT", 2560.0, 1440.0)];
        assert_eq!(windows.opens(SET, "mixer", &both), Opens::At(at("RIGHT", "music", 40.0)));
        assert_eq!(windows.windows[0].places.len(), 3, "one a display and desktop");
        assert_eq!(
            windows.opens("Mix", "mixer", &both),
            Opens::Sized(FIRST_SIZE.0, FIRST_SIZE.1),
            "another screenset's is another window"
        );
    }

    #[test]
    fn a_display_that_went_is_left_for_one_thats_there_and_returned_to() {
        let mut windows = OwnWindows::default();
        windows.moved(SET, "mixer", at("LEFT", "music", 10.0));
        windows.moved(SET, "mixer", at("RIGHT", "music", 20.0));
        let (left, right) = (display("LEFT", 1440.0, 2560.0), display("RIGHT", 2560.0, 1440.0));
        assert_eq!(
            windows.opens(SET, "mixer", std::slice::from_ref(&left)),
            Opens::At(at("LEFT", "music", 10.0)),
            "the right one is gone"
        );
        let laptop = [display("BUILT-IN", 1280.0, 800.0)];
        assert_eq!(
            windows.opens(SET, "mixer", &laptop),
            Opens::Sized(900.0, 600.0),
            "never been on this one"
        );
        assert_eq!(
            windows.opens(SET, "mixer", &[left, right]),
            Opens::At(at("RIGHT", "music", 20.0)),
            "back where it was"
        );
    }

    #[test]
    fn a_window_stays_within_reach_on_a_smaller_display() {
        let mut windows = OwnWindows::default();
        windows.moved(
            SET,
            "mixer",
            WindowPlace {
                at: Some((3_000.0, -300.0)),
                size: (4_000.0, 600.0),
                ..at("LEFT", "music", 0.0)
            },
        );
        let Opens::At(opens) = windows.opens(SET, "mixer", &[display("LEFT", 1280.0, 800.0)]) else {
            panic!("the display is there");
        };
        assert_eq!((opens.at, opens.size), (Some((1_160.0, 0.0)), (1_280.0, 600.0)));
    }

    #[test]
    fn a_place_that_says_nothing_isnt_kept() {
        let mut windows = OwnWindows::default();
        let was = at("LEFT", "music", 10.0);
        windows.moved(SET, "mixer", was.clone());
        for (x, w) in [(f32::NAN, 10.0), (0.0, 0.0), (0.0, f32::INFINITY)] {
            let place = WindowPlace {
                at: Some((x, 0.0)),
                size: (w, 10.0),
                ..was.clone()
            };
            windows.moved(SET, "mixer", place);
        }
        windows.moved(SET, "mixer", at("", "music", 5.0));
        assert_eq!(windows.windows[0].places, [was]);
    }

    #[test]
    fn whats_open_and_where_is_read_back() {
        let mut windows = OwnWindows::default();
        windows.moved(SET, "mixer", at("LEFT", "music", 10.0));
        windows.set_open(SET, "mixer", true);
        windows.set_open(SET, "editor", true);
        windows.set_open(SET, "editor", false);
        let back = OwnWindows::from_json(&windows.to_json().expect("it's written")).expect("and read");
        assert_eq!(back, windows);
        assert_eq!(back.open(SET).collect::<Vec<_>>(), ["mixer"]);
        assert!(!back.is_open(SET, "editor") && back.open("Mix").next().is_none());
        assert_eq!(OwnWindows::from_json("{not json"), None);
    }
}
