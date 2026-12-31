//! An agent's pointer in the window itself: a press, a move, a release, a
//! double click and the wheel delivered to the window's live document as
//! the mouse's own events (Blitz's event driver: hover, press, click,
//! capture, focus, then the view's handlers), so whatever a mouse can do in
//! the window an agent can do the same way, on the window the owner is
//! looking at (never `look`'s drawn copy).
//!
//! The arrangement and the mixer keep their own pointers (their canvases
//! draw what isn't an element, and answer with what their tools
//! committed); this one takes the rest: a window point anywhere else (the
//! title bar's tempo, the dock's dividers, a bay, a browser chip dragged
//! onto a lane), and any element named by the `look --press` selectors
//! (`[data-mode]`, `[data-strip][data-track-name=Bass] [data-control=fader]`).

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

use blitz_dom::BaseDocument;
use blitz_traits::events::{
    BlitzPointerEvent, BlitzPointerId, BlitzWheelDelta, BlitzWheelEvent, Modifiers, MouseEventButton, MouseEventButtons, PointerCoords,
    PointerDetails, UiEvent,
};
use timeline_view::PointerInput;
use timeline_view_model::pointing::Target;

/// What an anchor id that names an element of the window by its
/// attributes starts with: `dom:[data-mode]`. A place written `[…]` is one.
pub const ELEMENT: &str = "dom:";

/// The element of the window a place names (`[data-mode]`, or
/// `dom:<selector>`), as a target; none: the place isn't one.
#[must_use]
pub fn element_target(words: &str) -> Option<Target> {
    let words = words.trim();
    let selector = words.strip_prefix(ELEMENT).or_else(|| words.starts_with('[').then_some(words))?;
    Some(Target::Anchor(format!("{ELEMENT}{}", selector.trim())))
}

/// The selector a target names an element by, when it does.
fn selector_of(target: &Target) -> Option<&str> {
    match target {
        Target::Anchor(id) => id.strip_prefix(ELEMENT),
        _ => None,
    }
}

/// Where an input says it goes, if it says.
fn place_of(input: &PointerInput) -> Option<&Target> {
    match input {
        PointerInput::Press { at, .. } | PointerInput::Place { at } => Some(at),
        PointerInput::Move { to, .. } => Some(to),
        PointerInput::Release { at, .. } | PointerInput::Wheel { at, .. } => at.as_ref(),
    }
}

/// Whose a press still down is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pressed {
    #[default]
    Up,
    /// Pressed through the window's document: what follows is its.
    Here,
    /// Pressed on the arrangement or the mixer: what follows is theirs.
    Elsewhere,
}

/// The button state after `input`, which went to the window's document
/// (`here`) or not.
#[must_use]
pub fn pressed_after(input: &PointerInput, here: bool, was: Pressed) -> Pressed {
    match input {
        // A double click is pressed and let go.
        PointerInput::Press { clicks, .. } if *clicks >= 2 => Pressed::Up,
        PointerInput::Press { .. } if here => Pressed::Here,
        PointerInput::Press { .. } => Pressed::Elsewhere,
        PointerInput::Release { .. } => Pressed::Up,
        PointerInput::Move { .. } | PointerInput::Wheel { .. } | PointerInput::Place { .. } => was,
    }
}

/// Whether `input` is the window document's before the mixer or the
/// arrangement are asked: it names an element, or follows a press made
/// here, or (a release or the wheel with no place of its own) the last
/// input went here.
#[must_use]
pub fn held_here(input: &PointerInput, pressed: Pressed, last_here: bool) -> bool {
    if place_of(input).is_some_and(|target| selector_of(target).is_some()) {
        return true;
    }
    match input {
        PointerInput::Move { .. } | PointerInput::Release { .. } => pressed == Pressed::Here || (place_of(input).is_none() && last_here),
        PointerInput::Wheel { at: None, .. } => last_here,
        _ => false,
    }
}

/// Whether `input`, after the mixer passed on it, is the window
/// document's: a window point not over the arrangement's lanes
/// (`over_lanes`), with no press of the arrangement's still down.
#[must_use]
pub fn point_here(input: &PointerInput, pressed: Pressed, over_lanes: impl Fn((f64, f64)) -> bool) -> bool {
    match place_of(input) {
        Some(Target::Window { x, y }) => pressed != Pressed::Elsewhere && !over_lanes((*x, *y)),
        _ => false,
    }
}

/// What delivering one input did.
#[derive(Debug, Clone, PartialEq)]
pub struct Delivered {
    /// Where the pointer was before (none before its first input here).
    pub from: Option<(f64, f64)>,
    /// Where it is now, in window points.
    pub at: (f64, f64),
    /// The `data-` attributes of the element under it: what it pressed.
    pub under: Vec<(String, String)>,
}

/// The window's live document and where its pointer is.
#[derive(Default)]
struct Live {
    document: RefCell<Option<Rc<RefCell<BaseDocument>>>>,
    at: Cell<Option<(f64, f64)>>,
    pressed: Cell<Pressed>,
    /// The button a press here holds.
    button: Cell<Option<tool::Button>>,
    last_here: Cell<bool>,
}

/// The window's own pointer for an agent: its live document, once the
/// host hands it over ([`WindowPointer::attach`]).
#[derive(Clone, Default)]
pub struct WindowPointer(Rc<Live>);

impl WindowPointer {
    /// The window's document: the desktop window's own (app-shell's), or a
    /// headless window's under test.
    pub fn attach(&self, document: Rc<RefCell<BaseDocument>>) {
        *self.0.document.borrow_mut() = Some(document);
    }

    /// Whose a press still down is.
    #[must_use]
    pub fn pressed(&self) -> Pressed {
        self.0.pressed.get()
    }

    /// Whether the last input went here.
    #[must_use]
    pub fn last_here(&self) -> bool {
        self.0.last_here.get()
    }

    /// Whether the window point `at` is over the arrangement's lanes (its
    /// canvas, `[data-pointer-capture=lanes]`); false with no document.
    #[must_use]
    pub fn over_lanes(&self, (x, y): (f64, f64)) -> bool {
        let Some(document) = self.0.document.borrow().clone() else {
            return false;
        };
        let document = document.borrow();
        // The nearest: what's edited inside an item has a capture of its own.
        under(&document, (x, y), |name, _| name == "data-pointer-capture")
            .is_some_and(|nearest| nearest.iter().any(|(_, whose)| whose == "lanes"))
    }

    /// `input` went to the arrangement or the mixer: what follows is theirs.
    pub fn went_elsewhere(&self, input: &PointerInput) {
        self.0.pressed.set(pressed_after(input, false, self.0.pressed.get()));
        self.0.last_here.set(false);
    }

    /// `input` given to the window's document as the mouse's events, its
    /// handlers run now (inside the window's runtime: its frame loop, or a
    /// test's `in_runtime`), what they change drawn on the next frame.
    ///
    /// # Errors
    /// When the window's document isn't reachable (a pop-out window, or a
    /// window drawn only to be looked at), a selector matches nothing
    /// shown, or a release or the wheel has no place and the pointer none.
    pub fn feed(&self, input: &PointerInput, held: tool::Held) -> Result<Delivered, String> {
        let document = self
            .0
            .document
            .borrow()
            .clone()
            .ok_or("this window's own document can't be reached (only the main window's is): point in the main window")?;
        let from = self.0.at.get();
        let at = match place_of(input) {
            Some(target) => place(&document.borrow(), target)?,
            None => from.ok_or("the pointer isn't anywhere in the window yet: say where")?,
        };
        let pressing = self.0.button.get();
        for event in events(input, Moment { from, at, pressing }, held) {
            if !dioxus_native_dom::handle_ui_event_in_runtime(&document, event) {
                return Err("the window's pointer was asked outside the window's runtime".into());
            }
        }
        if !matches!(input, PointerInput::Place { .. }) {
            self.0.at.set(Some(at));
            self.0.button.set(button_after(input, pressing));
            self.0.pressed.set(pressed_after(input, true, self.0.pressed.get()));
            self.0.last_here.set(true);
        }
        let under = under(&document.borrow(), at, |name, _| {
            name.starts_with("data-") && name != "data-dioxus-id"
        })
        .unwrap_or_default();
        Ok(Delivered { from, at, under })
    }
}

/// The button a press here holds after `input`.
fn button_after(input: &PointerInput, was: Option<tool::Button>) -> Option<tool::Button> {
    match input {
        PointerInput::Press { button, clicks, .. } if *clicks < 2 => Some(*button),
        PointerInput::Press { .. } | PointerInput::Release { .. } => None,
        PointerInput::Move { .. } | PointerInput::Wheel { .. } | PointerInput::Place { .. } => was,
    }
}

/// Where a target is in the window: a window point as it is, an element
/// by its middle.
fn place(document: &BaseDocument, target: &Target) -> Result<(f64, f64), String> {
    if let Target::Window { x, y } = target {
        return Ok((*x, *y));
    }
    let selector = selector_of(target).ok_or_else(|| format!("{target:?} isn't a place in the window: `x,y` or an element `[data-…]`"))?;
    let size = window_size(document);
    let tree = headless_window::tree_of(document, size);
    let found = headless_window::find_matching(&tree, selector, Some(size))
        .ok_or_else(|| format!("nothing shown matches {selector} (studio.look with elements: true lists what is)"))?;
    let (x, y, w, h) = tree.elements[found].shown;
    Ok((f64::from(x + w / 2.0), f64::from(y + h / 2.0)))
}

/// The window's size in points.
fn window_size(document: &BaseDocument) -> (u32, u32) {
    let viewport = document.viewport();
    let scale = viewport.scale().max(f32::EPSILON);
    let points = |pixels: u32| (pixels as f32 / scale).round() as u32;
    (points(viewport.window_size.0), points(viewport.window_size.1))
}

/// The `data-` attributes `wanted` keeps of the nearest element under `at`
/// (or its ancestors) that has any.
fn under(document: &BaseDocument, (x, y): (f64, f64), wanted: impl Fn(&str, &str) -> bool) -> Option<Vec<(String, String)>> {
    let hit = document.hit(x as f32, y as f32)?;
    let mut node = document.get_node(hit.node_id);
    while let Some(here) = node {
        let attrs: Vec<(String, String)> = here
            .element_data()
            .map(|element| {
                element
                    .attrs()
                    .iter()
                    .filter(|attr| wanted(&attr.name.local, &attr.value))
                    .map(|attr| (attr.name.local.to_string(), attr.value.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if !attrs.is_empty() {
            return Some(attrs);
        }
        node = here.parent.and_then(|parent| document.get_node(parent));
    }
    None
}

/// Where the pointer is for one input: before it, where it goes, and the
/// button a press here holds.
#[derive(Debug, Clone, Copy)]
struct Moment {
    from: Option<(f64, f64)>,
    at: (f64, f64),
    pressing: Option<tool::Button>,
}

/// The mouse's events for `input`: it goes to its place first (hovering
/// what's there, or dragging with the button held), then presses, lets go
/// or turns the wheel there. A double click is two presses and releases
/// at once, as Blitz counts one.
fn events(input: &PointerInput, moment: Moment, held: tool::Held) -> Vec<UiEvent> {
    let Moment { from, at, pressing } = moment;
    let mods = modifiers(held);
    let moved = from != Some(at);
    let held_buttons = pressing.map_or(MouseEventButtons::None, buttons_of);
    let pointer = |button: MouseEventButton, buttons: MouseEventButtons| pointer_event(at, button, buttons, mods);
    let go_there = moved.then(|| UiEvent::PointerMove(pointer(MouseEventButton::Main, held_buttons)));
    match input {
        PointerInput::Place { .. } => Vec::new(),
        PointerInput::Move { .. } => vec![UiEvent::PointerMove(pointer(MouseEventButton::Main, held_buttons))],
        PointerInput::Press { button, clicks, .. } => {
            let (which, flags) = (button_of(*button), buttons_of(*button));
            let down = || UiEvent::PointerDown(pointer(which, flags));
            let up = || UiEvent::PointerUp(pointer(which, MouseEventButtons::None));
            let presses = if *clicks >= 2 {
                vec![down(), up(), down(), up()]
            } else {
                vec![down()]
            };
            // A new press after a missed release ends the old gesture at
            // its last position, before moving to the new control.
            let release =
                pressing.map(|old| UiEvent::PointerUp(pointer_event(from.unwrap_or(at), button_of(old), MouseEventButtons::None, mods)));
            let hover = moved.then(|| UiEvent::PointerMove(pointer(MouseEventButton::Main, MouseEventButtons::None)));
            release.into_iter().chain(hover).chain(presses).collect()
        }
        PointerInput::Release { .. } => {
            let which = pressing.map_or(MouseEventButton::Main, button_of);
            go_there
                .into_iter()
                .chain([UiEvent::PointerUp(pointer(which, MouseEventButtons::None))])
                .collect()
        }
        PointerInput::Wheel { lines, across, .. } => {
            // As a real window sends it (winit's): positive is up and left.
            let wheel = BlitzWheelEvent {
                delta: BlitzWheelDelta::Lines(-across, -lines),
                coords: coords(at),
                buttons: held_buttons,
                mods,
                element: Default::default(),
            };
            go_there.into_iter().chain([UiEvent::Wheel(wheel)]).collect()
        }
    }
}

fn coords((x, y): (f64, f64)) -> PointerCoords {
    let (x, y) = (x as f32, y as f32);
    PointerCoords {
        page_x: x,
        page_y: y,
        screen_x: x,
        screen_y: y,
        client_x: x,
        client_y: y,
    }
}

fn pointer_event(at: (f64, f64), button: MouseEventButton, buttons: MouseEventButtons, mods: Modifiers) -> BlitzPointerEvent {
    BlitzPointerEvent {
        id: BlitzPointerId::Mouse,
        is_primary: true,
        coords: coords(at),
        button,
        buttons,
        mods,
        details: PointerDetails::default(),
        element: Default::default(),
        active_pointers: Arc::default(),
    }
}

fn button_of(button: tool::Button) -> MouseEventButton {
    match button {
        tool::Button::Left => MouseEventButton::Main,
        tool::Button::Middle => MouseEventButton::Auxiliary,
        tool::Button::Right => MouseEventButton::Secondary,
        tool::Button::Back => MouseEventButton::Fourth,
        tool::Button::Forward => MouseEventButton::Fifth,
    }
}

fn buttons_of(button: tool::Button) -> MouseEventButtons {
    match button {
        tool::Button::Left => MouseEventButtons::Primary,
        tool::Button::Middle => MouseEventButtons::Auxiliary,
        tool::Button::Right => MouseEventButtons::Secondary,
        tool::Button::Back => MouseEventButtons::Fourth,
        tool::Button::Forward => MouseEventButtons::Fifth,
    }
}

fn modifiers(held: tool::Held) -> Modifiers {
    let mut mods = Modifiers::empty();
    for (on, flag) in [
        (held.shift, Modifiers::SHIFT),
        (held.ctrl, Modifiers::CONTROL),
        (held.alt, Modifiers::ALT),
        (held.meta, Modifiers::META),
    ] {
        if on {
            mods |= flag;
        }
    }
    mods
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(at: Target, clicks: u8) -> PointerInput {
        PointerInput::Press {
            at,
            held: tool::Held::NONE,
            button: tool::Button::Left,
            clicks,
        }
    }

    #[test]
    fn a_place_written_as_a_selector_names_an_element() {
        assert_eq!(element_target("[data-mode]"), Some(Target::Anchor("dom:[data-mode]".into())));
        assert_eq!(
            element_target("dom:[data-a=b] [data-c]"),
            Some(Target::Anchor("dom:[data-a=b] [data-c]".into()))
        );
        assert_eq!(element_target("item:3"), None);
        assert_eq!(element_target("mixer.fader[track=Bass]"), None, "the mixer's target");
    }

    #[test]
    fn an_element_or_a_drag_begun_here_is_the_windows_before_anything_else() {
        let element = element_target("[data-mode]").expect("an element");
        assert!(held_here(&press(element, 1), Pressed::Up, false));
        let moved = PointerInput::Move {
            to: Target::Window { x: 10.0, y: 500.0 },
            held: tool::Held::NONE,
        };
        assert!(held_here(&moved, Pressed::Here, true), "dragged over the mixer, still the window's");
        assert!(!held_here(&moved, Pressed::Up, true), "a hover is placed by where it is");
        let released = PointerInput::Release {
            at: None,
            held: tool::Held::NONE,
        };
        assert!(held_here(&released, Pressed::Up, true));
        assert!(!held_here(&released, Pressed::Elsewhere, false));
    }

    #[test]
    fn a_window_point_off_the_lanes_is_the_windows_unless_the_arrangement_holds_a_press() {
        let lanes = |(_, y): (f64, f64)| y > 100.0;
        let title = press(Target::Window { x: 40.0, y: 12.0 }, 1);
        assert!(point_here(&title, Pressed::Up, lanes));
        assert!(
            !point_here(&press(Target::Window { x: 40.0, y: 300.0 }, 1), Pressed::Up, lanes),
            "the arrangement's"
        );
        let moved = PointerInput::Move {
            to: Target::Window { x: 40.0, y: 12.0 },
            held: tool::Held::NONE,
        };
        assert!(
            !point_here(&moved, Pressed::Elsewhere, lanes),
            "an arrangement drag over the title bar stays its"
        );
        assert!(!point_here(&press(Target::Anchor("item:3".into()), 1), Pressed::Up, lanes));
    }

    #[test]
    fn a_press_holds_until_let_go_and_a_double_click_holds_nothing() {
        let at = Target::Window { x: 0.0, y: 0.0 };
        assert_eq!(pressed_after(&press(at.clone(), 1), true, Pressed::Up), Pressed::Here);
        assert_eq!(pressed_after(&press(at.clone(), 1), false, Pressed::Up), Pressed::Elsewhere);
        assert_eq!(pressed_after(&press(at, 2), true, Pressed::Up), Pressed::Up);
        assert_eq!(
            pressed_after(
                &PointerInput::Release {
                    at: None,
                    held: tool::Held::NONE
                },
                true,
                Pressed::Here
            ),
            Pressed::Up
        );
    }

    #[test]
    fn the_mouse_goes_there_first_then_presses_and_a_double_click_is_two_clicks() {
        let moment = Moment {
            from: Some((0.0, 0.0)),
            at: (5.0, 5.0),
            pressing: None,
        };
        let once = events(&press(Target::Window { x: 5.0, y: 5.0 }, 1), moment, tool::Held::NONE);
        assert!(
            matches!(once.as_slice(), [UiEvent::PointerMove(_), UiEvent::PointerDown(_)]),
            "{once:?}"
        );
        let twice = events(
            &press(Target::Window { x: 5.0, y: 5.0 }, 2),
            Moment {
                from: Some((5.0, 5.0)),
                ..moment
            },
            tool::Held::NONE,
        );
        assert!(
            matches!(
                twice.as_slice(),
                [
                    UiEvent::PointerDown(_),
                    UiEvent::PointerUp(_),
                    UiEvent::PointerDown(_),
                    UiEvent::PointerUp(_)
                ]
            ),
            "{twice:?}"
        );
        let dragged = events(
            &PointerInput::Move {
                to: Target::Window { x: 5.0, y: 5.0 },
                held: tool::Held::NONE,
            },
            Moment {
                pressing: Some(tool::Button::Left),
                ..moment
            },
            tool::Held::NONE,
        );
        let [UiEvent::PointerMove(drag)] = dragged.as_slice() else {
            panic!("{dragged:?}")
        };
        assert_eq!(drag.buttons, MouseEventButtons::Primary, "dragged with the button held");
        let wheel = events(
            &PointerInput::Wheel {
                at: None,
                lines: 2.0,
                across: 0.0,
                held: tool::Held::NONE,
            },
            Moment {
                from: Some((5.0, 5.0)),
                ..moment
            },
            tool::Held {
                shift: true,
                ..tool::Held::NONE
            },
        );
        let [UiEvent::Wheel(turned)] = wheel.as_slice() else {
            panic!("{wheel:?}")
        };
        assert!(
            matches!(turned.delta, BlitzWheelDelta::Lines(across, down) if across == 0.0 && down == -2.0),
            "winit's sign: {:?}",
            turned.delta
        );
        assert_eq!(turned.mods, Modifiers::SHIFT);
    }
}
