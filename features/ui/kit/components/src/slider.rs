//! A slider: a thumb on a rail. Taken hold of anywhere it never jumps: it
//! moves as far as the hand does, a tenth of that with Shift. A double-click
//! puts back what it starts with; focused, the arrow keys move it.
//!
//! It stands in for the page's `<input type="range">`: the apps' own windows
//! draw nothing for that one. A browser draws both, so one screen serves both.
//!
//! Held, it's followed over all of the [`DropdownRoom`](crate::DropdownRoom)
//! round it; with none round it, over itself.

use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;

/// How wide the thumb is, px: the rail is that much longer than its way.
const THUMB: f64 = 14.0;
/// What Shift leaves of a move.
const FINE: f64 = 0.1;

/// How a hand moves a thumb.
#[derive(Clone, Copy)]
struct Reach {
    /// Where the pointer was last, px in the window.
    x: f64,
    /// Where the hand has it. Past an end too: a hand that went too far
    /// comes back the way it went before the thumb leaves the end.
    at: f64,
    /// The thumb's way, px.
    way: f64,
}

impl Reach {
    /// The pointer went to `x`: where that puts the thumb, if it moves it.
    fn to(&mut self, x: f64, fine: bool) -> Option<f64> {
        let was = self.at.clamp(0.0, 1.0);
        self.at += (x - self.x) / self.way * if fine { FINE } else { 1.0 };
        self.x = x;
        let now = self.at.clamp(0.0, 1.0);
        (now != was).then_some(now)
    }
}

/// The slider in a hand.
#[derive(Clone, Copy)]
pub(crate) struct Held {
    of: ScopeId,
    pointer: i32,
    reach: Reach,
    onmove: EventHandler<f64>,
}

/// The hand a page's sliders are in.
#[derive(Clone, Copy)]
pub(crate) struct Hand(pub(crate) Signal<Option<Held>>);

impl Hand {
    pub(crate) fn moved(mut self, event: &PointerEvent) {
        if self
            .0
            .try_peek()
            .map_or(true, |held| held.is_none_or(|held| held.pointer != event.pointer_id()))
        {
            return;
        }
        // Let go outside the window, where nobody was told.
        if event.held_buttons().is_empty() {
            self.0.set(None);
            return;
        }
        let to = self.0.write().as_mut().and_then(|held| {
            let to = held.reach.to(event.client_coordinates().x, event.modifiers().shift())?;
            Some((held.onmove, to))
        });
        if let Some((onmove, to)) = to {
            onmove.call(to);
        }
    }

    pub(crate) fn gone(mut self, event: &PointerEvent) {
        if self
            .0
            .try_peek()
            .is_ok_and(|held| held.is_some_and(|held| held.pointer == event.pointer_id()))
        {
            self.0.set(None);
        }
    }
}

/// The slider. `onmove` is told where it's put, 0 to 1.
#[component]
pub fn Slider(
    /// Where it stands, 0 to 1.
    at: f64,
    /// Where its filling starts: 0.5 for one that goes both ways.
    #[props(default)]
    from: f64,
    /// How far an arrow key moves it (a tenth of that with Shift).
    #[props(default = 0.01)]
    step: f64,
    #[props(default)] disabled: bool,
    /// The colour of its filling and its thumb.
    #[props(default = "#7aa2f7".to_owned(), into)]
    ink: String,
    /// A taller thumb alone, with no rail, and only the thumb takes a press:
    /// for more than one of them over one picture.
    #[props(default)]
    bare: bool,
    /// Its size and its place, over the plain ones.
    #[props(default, into)]
    style: String,
    onmove: EventHandler<f64>,
    /// A double-click: back to what it starts with. With none, the
    /// double-click is left to what's round it.
    #[props(default)]
    onreset: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes, extends = div)] attributes: Vec<Attribute>,
) -> Element {
    let own = use_signal(|| None);
    let round = try_use_context::<Hand>();
    let mut hand = round.unwrap_or(Hand(own));
    let mut face = use_signal(|| None::<Rc<MountedData>>);
    let me = use_hook(|| dioxus::core::current_scope_id());
    use_drop(move || {
        // Held as it goes, it would be told of the rest of the drag.
        if hand.0.try_peek().is_ok_and(|held| held.is_some_and(|held| held.of == me)) {
            hand.0.set(None);
        }
    });
    let at = if at.is_finite() { at.clamp(0.0, 1.0) } else { 0.0 };
    // As it was last drawn, and where the keys put it since: more than one
    // can come between two pictures.
    let stands = use_hook(|| Rc::new(Cell::new(at)));
    stands.set(at);
    let by_key = stands.clone();
    let (percent, left, wide) = (at * 100.0, at.min(from) * 100.0, (at - from).abs() * 100.0);
    let (tall, round_by, border) = if bare {
        (25.0, "4px", "none")
    } else {
        (THUMB, "50%", "2px solid #ffffff")
    };
    let up = -tall / 2.0;
    let (takes, thumb_takes) = if bare { ("none", "auto") } else { ("auto", "none") };
    let dim = if disabled { "opacity:0.45;" } else { "cursor:ew-resize;" };
    rsx! {
        div {
            role: "slider",
            tabindex: "0",
            aria_valuemin: "0",
            aria_valuemax: "100",
            aria_valuenow: "{percent.round()}",
            aria_disabled: "{disabled}",
            style: "position:relative; box-sizing:border-box; min-width:30px; height:18px; user-select:none; touch-action:pan-y; pointer-events:{takes}; {dim} {style}",
            onmounted: move |event| face.set(Some(event.data())),
            onpointerdown: move |event: PointerEvent| {
                if disabled || event.trigger_button().is_some_and(|button| button != dioxus::html::input_data::MouseButton::Primary) {
                    return;
                }
                let (pointer, x, at) = (event.pointer_id(), event.client_coordinates().x, stands.get());
                spawn(async move {
                    let Some(face) = face.peek().clone() else { return };
                    let Ok(rect) = face.get_client_rect().await else { return };
                    let way = (rect.width() - THUMB).max(1.0);
                    hand.0.set(Some(Held { of: me, pointer, reach: Reach { x, at, way }, onmove }));
                });
            },
            onpointermove: move |event: PointerEvent| if round.is_none() { hand.moved(&event) },
            onpointerup: move |event: PointerEvent| if round.is_none() { hand.gone(&event) },
            onpointercancel: move |event: PointerEvent| if round.is_none() { hand.gone(&event) },
            ondoubleclick: move |event| {
                let Some(reset) = onreset.filter(|_| !disabled) else { return };
                event.stop_propagation();
                hand.0.set(None);
                reset.call(());
            },
            onkeydown: move |event| {
                let by = match event.key().to_string().as_str() {
                    "ArrowRight" | "ArrowUp" => step,
                    "ArrowLeft" | "ArrowDown" => -step,
                    _ => return,
                };
                event.prevent_default();
                event.stop_propagation();
                if disabled {
                    return;
                }
                let was = by_key.get();
                let to = (was + by * if event.modifiers().shift() { FINE } else { 1.0 }).clamp(0.0, 1.0);
                if to != was {
                    by_key.set(to);
                    onmove.call(to);
                }
            },
            ..attributes,
            if !bare {
                div { style: "position:absolute; left:0; right:0; top:50%; height:4px; margin-top:-2px; border-radius:2px; background:#ffffff24; pointer-events:none;" }
            }
            div { style: "position:absolute; left:{THUMB / 2.0}px; right:{THUMB / 2.0}px; top:0; bottom:0; pointer-events:none;",
                if !bare {
                    div { style: "position:absolute; left:{left}%; width:{wide}%; top:50%; height:4px; margin-top:-2px; border-radius:2px; background:{ink};" }
                }
                div { "data-thumb": "",
                    style: "position:absolute; box-sizing:border-box; left:{percent}%; margin-left:{-THUMB / 2.0}px; top:50%; margin-top:{up}px; width:{THUMB}px; height:{tall}px; border-radius:{round_by}; border:{border}; background:{ink}; pointer-events:{thumb_takes};"
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::DropdownRoom;

    #[derive(Clone, Default)]
    struct Told(Rc<RefCell<Vec<f64>>>);

    /// Two sliders 114 px wide, their thumbs' way 100: one on its rail, and a
    /// bare one over a picture that takes presses itself.
    #[component]
    fn Page() -> Element {
        let told = use_context::<Told>();
        let mut at = use_signal(|| 0.5_f64);
        let mut split = use_signal(|| 0.25_f64);
        let mut pressed = use_signal(|| 0);
        rsx! {
            DropdownRoom { style: "position:absolute; inset:0; background:#101010;",
                div { style: "position:absolute; left:40px; top:20px; width:114px;",
                    Slider {
                        "data-drive": "{at()}",
                        at: at(),
                        onmove: move |to| {
                            at.set(to);
                            told.0.borrow_mut().push(to);
                        },
                        onreset: move |()| at.set(0.2),
                    }
                }
                div { "data-picture": "{pressed}", style: "position:absolute; left:40px; top:80px; width:114px; height:60px;",
                    onmousedown: move |_| pressed += 1,
                    Slider { "data-split": "{split()}", bare: true, at: split(), style: "position:absolute; inset:0; height:auto;", onmove: move |to| split.set(to) }
                }
            }
        }
    }

    fn page() -> (headless_window::Headless, Told) {
        let told = Told::default();
        let vdom = VirtualDom::new(Page).with_root_context(told.clone());
        let mut window = headless_window::Headless::new(vdom, (300, 200), 0.0);
        window.settle(16.0);
        (window, told)
    }

    fn drag(window: &mut headless_window::Headless, from: (f32, f32), to: (f32, f32), now: f64) {
        window.down(from, now);
        window.settle(now + 10.0);
        window.move_to(((from.0 + to.0) / 2.0, to.1), true, now + 20.0);
        window.move_to(to, true, now + 30.0);
        window.up(to, now + 40.0);
        window.settle(now + 50.0);
    }

    fn close(told: &Told, to: f64) -> bool {
        told.0.borrow().last().is_some_and(|last| (last - to).abs() < 0.001)
    }

    #[test]
    fn it_goes_as_far_as_the_hand_and_doesnt_jump_to_it() {
        let (mut window, told) = page();
        let (x, y, ..) = window.find("[data-drive]").expect("drawn");
        // Taken at its left end, off its thumb.
        window.down((x + 10.0, y + 9.0), 100.0);
        window.settle(110.0);
        assert!(told.0.borrow().is_empty(), "a press alone moves nothing");
        window.up((x + 10.0, y + 9.0), 120.0);
        // Down and off the slider: the room follows.
        drag(&mut window, (x + 20.0, y + 9.0), (x + 50.0, y + 40.0), 1000.0);
        assert!(close(&told, 0.8), "30 px of 100: {:?}", told.0.borrow());
        // Let go, it stays.
        window.move_to((x + 90.0, y + 9.0), false, 1100.0);
        assert!(close(&told, 0.8));
        drag(&mut window, (x + 50.0, y + 9.0), (x + 180.0, y + 9.0), 2000.0);
        assert!(close(&told, 1.0), "and stops at its end: {:?}", told.0.borrow());
    }

    #[test]
    fn only_a_bare_ones_thumb_takes_a_press() {
        let (mut window, _) = page();
        let (x, y, ..) = window.find("[data-picture]").expect("drawn");
        drag(&mut window, (x + 80.0, y + 30.0), (x + 100.0, y + 30.0), 100.0);
        assert!(window.find("[data-split=0.25]").is_some(), "beside its thumb it's the picture's");
        assert!(window.find("[data-picture=1]").is_some());
        // Its thumb's middle is 7 + 25 px in.
        drag(&mut window, (x + 32.0, y + 30.0), (x + 82.0, y + 30.0), 1000.0);
        assert!(window.find("[data-split=0.75]").is_some());
    }

    #[test]
    fn the_arrow_keys_move_it_and_a_double_click_puts_it_back() {
        let (mut window, told) = page();
        let at = window.middle("[data-drive]").unwrap();
        window.down(at, 100.0);
        window.up(at, 110.0);
        window.settle(120.0);
        window.key("ArrowRight", 200.0);
        window.key("ArrowRight", 201.0);
        window.settle(210.0);
        assert!(close(&told, 0.52), "{:?}", told.0.borrow());
        window.down(at, 1000.0);
        window.up(at, 1000.0);
        window.down(at, 1000.0);
        window.up(at, 1000.0);
        window.settle(1050.0);
        assert!(window.find("[data-drive=0.2]").is_some());
    }

    #[test]
    fn a_hand_past_the_end_comes_back_the_way_it_went() {
        let mut held = Reach {
            x: 0.0,
            at: 0.9,
            way: 100.0,
        };
        assert_eq!(held.to(50.0, false), Some(1.0));
        assert_eq!(held.to(20.0, false), None, "still past it");
        assert!((held.to(0.0, false).unwrap() - 0.9).abs() < 1e-9);
        assert!((held.to(50.0, true).unwrap() - 0.95).abs() < 1e-9, "a tenth of it with Shift");
    }
}
