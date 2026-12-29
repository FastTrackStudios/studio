//! The tip beside a button: what it is, once the pointer has rested on it.
//!
//! Every button carries its words in `title`, and Blitz draws none of them.
//! One [`Tips`] in a window's root reads the `title` under the pointer and
//! draws it, and lights whatever button the pointer is over. No button needs
//! more than its `title`. One surface that takes the presses of many things
//! drawn under it is marked `data-tips`: a child of it carries the `title` of
//! the one the pointer is on, and in `data-tip-at` where in the surface that
//! is. It says nothing of one that was pressed; only the surface knows which.

use std::time::Duration;

use blitz_dom::{BaseDocument, LocalName, Node, NodeId};
use dioxus::prelude::*;
use dioxus_native_dom::NodeHandle;

/// How often the pointer's place is looked at, ms.
const LOOK_MS: u32 = 120;
/// How long the pointer rests on a button before its tip shows, ms.
const REST_MS: u32 = 480;
/// The most a tip is wide, px.
const WIDEST: f32 = 320.0;
/// From the button to its tip, px.
const GAP: f32 = 6.0;
/// Room a tip needs under its button before it goes above it, px.
const ROOM: f32 = 52.0;

/// A button under the pointer is lighter, whatever its own ground is: a layer
/// over its colour. (Blitz draws no inset shadow spread past the middle.)
const LIGHT: &str = "button:hover, [data-title-button]:hover, [data-toolbar-widget]:hover, [data-snap]:hover, [data-grid]:hover, \
                     [data-snap-relative]:hover, [data-grid-row]:hover \
                     { background-image: linear-gradient(rgba(255,255,255,0.09), rgba(255,255,255,0.09)) !important; }";

/// What the pointer is on that has something to say: which node, its words
/// and its box in the window (left, top, width, height).
#[derive(Debug, Clone, PartialEq)]
struct Named {
    node: NodeId,
    says: String,
    at: [f32; 4],
}

/// The pointer's rest on one button.
#[derive(Debug, Default)]
struct Rest {
    on: Option<Named>,
    rested: u32,
    shown: bool,
}

impl Rest {
    /// What to show after another look: `now` is under the pointer, and
    /// `pressed` when the last press was on it (it is known by then, and its
    /// menu may be open where the tip would be). Going from one button's tip
    /// to the next shows that one's at once.
    fn look(&mut self, now: Option<Named>, pressed: bool) -> Option<&Named> {
        let same = match (&self.on, &now) {
            (Some(was), Some(is)) => was.node == is.node && was.at == is.at,
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        let what = |named: &Option<Named>| named.as_ref().map(|is| (is.node, is.says.clone()));
        let moved_on = self.shown && what(&self.on) != what(&now);
        self.rested = match (same, moved_on) {
            (true, _) => self.rested.saturating_add(LOOK_MS),
            (false, true) => REST_MS,
            (false, false) => 0,
        };
        self.on = now;
        self.shown = self.on.is_some() && !pressed && self.rested >= REST_MS;
        self.on.as_ref().filter(|_| self.shown)
    }
}

/// Where a tip of the button at `at` goes in a window `width` by `height`:
/// under it, or over it at the window's foot; from its left edge, or up to
/// its right edge in the window's right half, so it never leaves the window.
fn place([x, y, w, h]: [f32; 4], (width, height): (f32, f32)) -> String {
    let across = if x + w / 2.0 > width / 2.0 {
        format!("right:{:.0}px;", (width - x - w).max(4.0))
    } else {
        format!("left:{:.0}px;", x.max(4.0))
    };
    let down = if y + h + GAP + ROOM > height {
        format!("bottom:{:.0}px;", height - y + GAP)
    } else {
        format!("top:{:.0}px;", y + h + GAP)
    };
    across + &down
}

/// The nearest node over or at the pointer with something to say, and
/// whether the last press was in it.
fn under_the_pointer(doc: &BaseDocument) -> Option<(Named, bool)> {
    let chain = doc.node_chain(doc.hovered_node_id()?);
    let (node, says, part) = chain.into_iter().find_map(|id| {
        let node = doc.get_node(id)?;
        if let Some(says) = title_of(node) {
            return Some((id, says, None));
        }
        node.attr(LocalName::from("data-tips"))?;
        node.children.iter().find_map(|child| {
            let child = doc.get_node(*child)?;
            let part = part_of(child.attr(LocalName::from("data-tip-at"))?)?;
            Some((id, title_of(child)?, Some(part)))
        })
    })?;
    let found = doc.get_node(node)?;
    let (at, size) = (found.absolute_position(0.0, 0.0), found.final_layout().size);
    let pressed = part.is_none()
        && doc
            .get_mousedown_node_id()
            .is_some_and(|press| doc.node_chain(press).contains(&node));
    let [x, y, width, height] = part.unwrap_or([0.0, 0.0, size.width, size.height]);
    let at = [at.x + x, at.y + y, width, height];
    Some((Named { node, says, at }, pressed))
}

/// The words of the tip a pointer resting where it is gets.
#[cfg(test)]
pub(crate) fn tip_in(doc: &BaseDocument) -> Option<String> {
    under_the_pointer(doc).filter(|(_, pressed)| !pressed).map(|(named, _)| named.says)
}

/// What a node's `title` says, when it says something.
fn title_of(node: &Node) -> Option<String> {
    let says = node.attr(LocalName::from("title"))?.trim();
    (!says.is_empty()).then(|| says.to_owned())
}

/// A `data-tip-at`: `left top width height`, px from the element's corner.
fn part_of(said: &str) -> Option<[f32; 4]> {
    let mut numbers = said.split_whitespace().map(|number| number.parse().ok());
    Some([numbers.next()??, numbers.next()??, numbers.next()??, numbers.next()??])
}

/// The window's tips. One in each window's root, over everything.
#[component]
pub fn Tips() -> Element {
    let mut page = use_signal(|| None::<NodeHandle>);
    let mut tip = use_signal(|| None::<(String, String)>);
    use_future(move || async move {
        let mut rest = Rest::default();
        loop {
            futures_timer::Delay::new(Duration::from_millis(u64::from(LOOK_MS))).await;
            let next = {
                let page = page.peek();
                // Busy (in the middle of an event): look again next time.
                let Some(doc) = page.as_ref().and_then(NodeHandle::try_doc) else {
                    continue;
                };
                let (now, pressed) = match under_the_pointer(&doc) {
                    Some((now, pressed)) => (Some(now), pressed),
                    None => (None, false),
                };
                rest.look(now, pressed)
                    .map(|named| (named.says.clone(), place(named.at, doc.viewport().logical_size())))
            };
            if *tip.peek() != next {
                tip.set(next);
            }
        }
    });
    rsx! {
        document::Style { {LIGHT} }
        div {
            style: "position:absolute; left:0; top:0; width:0; height:0; pointer-events:none;",
            onmounted: move |event: MountedEvent| page.set(event.data().downcast::<NodeHandle>().cloned()),
        }
        if let Some((says, at)) = tip() {
            div {
                "data-tip": "",
                style: "position:absolute; {at} z-index:9999; pointer-events:none; max-width:{WIDEST}px; box-sizing:border-box; padding:4px 8px; \
                        border-radius:6px; border:1px solid #34363c; background:#1d1e22; color:#e8e9ec; font-size:12px; line-height:16px; \
                        box-shadow:0 4px 14px rgba(0,0,0,0.45);",
                "{says}"
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(node: u64) -> Option<Named> {
        let says = format!("Button {node}");
        Some(Named {
            node: NodeId::from_u64(node),
            says,
            at: [10.0, 10.0, 20.0, 20.0],
        })
    }

    /// Looks as many times as the pointer rests before a tip.
    fn rest_on(rest: &mut Rest, node: u64) {
        for _ in 0..=REST_MS / LOOK_MS {
            rest.look(named(node), false);
        }
    }

    #[test]
    fn a_tip_shows_once_the_pointer_has_rested_and_goes_when_it_leaves() {
        let mut rest = Rest::default();
        assert_eq!(rest.look(named(1), false), None, "passing over it");
        rest_on(&mut rest, 1);
        assert_eq!(rest.look(named(1), false), named(1).as_ref());
        assert_eq!(rest.look(None, false), None);
        assert_eq!(rest.look(named(1), false), None, "and rests again from the start");
    }

    #[test]
    fn from_one_buttons_tip_to_the_next_is_at_once() {
        let mut rest = Rest::default();
        rest_on(&mut rest, 1);
        assert_eq!(rest.look(named(2), false), named(2).as_ref());
    }

    #[test]
    fn a_pressed_button_and_one_that_scrolled_away_say_nothing() {
        let mut rest = Rest::default();
        rest_on(&mut rest, 1);
        assert_eq!(rest.look(named(1), true), None, "its menu may be there");
        rest_on(&mut rest, 1);
        let scrolled = named(1).map(|is| Named {
            at: [10.0, 40.0, 20.0, 20.0],
            ..is
        });
        assert_eq!(rest.look(scrolled, false), None);
    }

    #[test]
    fn a_surface_says_where_in_itself_the_thing_is() {
        assert_eq!(part_of("86 20 86 20"), Some([86.0, 20.0, 86.0, 20.0]));
        assert_eq!(part_of("86 20"), None);
        assert_eq!(part_of(""), None);
        let mut rest = Rest::default();
        let row = |says: &str, y: f32| {
            Some(Named {
                node: NodeId::from_u64(1),
                says: says.into(),
                at: [0.0, y, 86.0, 20.0],
            })
        };
        for _ in 0..=REST_MS / LOOK_MS {
            rest.look(row("EQ", 0.0), false);
        }
        assert_eq!(
            rest.look(row("Comp", 20.0), false),
            row("Comp", 20.0).as_ref(),
            "the next row's at once"
        );
    }

    #[component]
    fn Buttons() -> Element {
        rsx! {
            style { {LIGHT} }
            div { style: "position:absolute; inset:0; background:#1b1c20;" }
            div { "data-title-button": "pill", style: "position:absolute; left:10px; top:10px; width:36px; height:26px; border-radius:999px; background:transparent;" }
            div { "data-snap": "", style: "position:absolute; left:60px; top:10px; width:28px; height:22px; border-radius:5px; background:#3b82f6;" }
        }
    }

    #[test]
    fn the_button_under_the_pointer_is_lighter_whatever_its_ground() {
        let mut window = headless_window::Headless::new(VirtualDom::new(Buttons), (100, 50), 0.0);
        window.settle(16.0);
        // The red of the pixel a few in from the button's left, where no
        // glyph is.
        let red = |window: &mut headless_window::Headless, selector: &str| {
            let (x, y, _, height) = window.find(selector).expect("drawn");
            let picture = window.pixels();
            i32::from(picture.rgba[4 * ((y + height / 2.0) as usize * picture.width as usize + x as usize + 6)])
        };
        for (selector, now) in [("[data-title-button]", 100.0), ("[data-snap]", 200.0)] {
            let before = red(&mut window, selector);
            let at = window.middle(selector).expect("drawn");
            window.move_to(at, false, now);
            window.settle(now + 16.0);
            let lit = red(&mut window, selector);
            assert!(lit > before + 8, "{selector}: {before}, then {lit}");
        }
    }

    #[test]
    fn a_tip_stays_in_its_window() {
        let window = (1440.0, 900.0);
        assert_eq!(place([20.0, 30.0, 36.0, 26.0], window), "left:20px;top:62px;");
        assert_eq!(
            place([1400.0, 30.0, 36.0, 26.0], window),
            "right:4px;top:62px;",
            "to its button's right edge"
        );
        assert_eq!(
            place([20.0, 880.0, 36.0, 16.0], window),
            "left:20px;bottom:26px;",
            "over a button at the foot"
        );
    }
}
