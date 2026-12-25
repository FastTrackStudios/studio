//! What the pages are built of: a pointer followed past the control it
//! went down on, faders, and buttons that must be held to fire.

use std::rc::Rc;
use std::time::Duration;

use dioxus::prelude::*;
use launcher_view::now_ms;

/// Two presses this close are a double press, ms.
const DOUBLE_MS: f64 = 350.0;
/// A drag shorter than this is a press that didn't move, px.
const STILL: f64 = 3.0;
/// A track this short wasn't laid out yet, px.
const TRACK_MIN: f64 = 24.0;
/// How long a said line stays, ms.
const SAID_MS: u64 = 1800;

/// What a pointer is holding: told where it goes and when it lets go.
#[derive(Clone, Copy, PartialEq)]
pub struct Held {
    pub moved: Callback<(f64, f64)>,
    pub done: Callback<()>,
}

/// The pointers held on a page, each followed wherever it goes until it's
/// let go: a pad held with one finger, a fader moved with another.
#[derive(Clone, Copy)]
pub struct Grab(Signal<Vec<(i32, Held)>>);

impl Grab {
    /// The page's, else one of this component's own (a control drawn alone).
    #[must_use]
    pub fn here() -> Grab {
        let own = use_signal(Vec::new);
        try_use_context::<Grab>().unwrap_or(Grab(own))
    }

    pub fn hold(mut self, pointer: i32, held: Held) {
        let mut all = self.0.write();
        all.retain(|(each, _)| *each != pointer);
        all.push((pointer, held));
    }

    /// `held` is drawn no more: what its finger does now isn't its.
    pub fn forget(mut self, held: Held) {
        if let Ok(mut all) = self.0.try_write() {
            all.retain(|(_, each)| *each != held);
        }
    }

    fn moved(self, pointer: i32, at: (f64, f64)) {
        let held = self.0.peek().iter().find(|(each, _)| *each == pointer).map(|(_, held)| *held);
        if let Some(held) = held {
            held.moved.call(at);
        }
    }

    fn done(mut self, pointer: i32) {
        let held = self.0.peek().iter().position(|(each, _)| *each == pointer);
        if let Some(n) = held {
            let (_, held) = self.0.write().remove(n);
            held.done.call(());
        }
    }
}

/// The room a page's controls share: pointers followed across all of it,
/// and the line it says when a press can't do what it asks.
#[component]
pub fn Room(class: String, children: Element) -> Element {
    let held = use_signal(Vec::new);
    let grab = use_context_provider(|| Grab(held));
    let own = use_signal(|| (String::new(), 0_u64));
    let said = use_context_provider(|| try_consume_context::<Say>().unwrap_or(Say(own)));
    let words = said.0.read().0.clone();
    rsx! {
        div { class,
            onpointermove: move |event: PointerEvent| {
                let at = event.client_coordinates();
                grab.moved(event.pointer_id(), (at.x, at.y));
            },
            onpointerup: move |event: PointerEvent| grab.done(event.pointer_id()),
            onpointercancel: move |event: PointerEvent| grab.done(event.pointer_id()),
            onpointerleave: move |event: PointerEvent| grab.done(event.pointer_id()),
            {children}
            div { class: if words.is_empty() { "gn-said" } else { "gn-said on" }, "data-said": "{words}", "{words}" }
        }
    }
}

/// Says one line over the page for a moment.
#[derive(Clone, Copy)]
pub struct Say(Signal<(String, u64)>);

impl Say {
    /// For a page above its [`Room`], to say its own.
    #[must_use]
    pub fn new() -> Say {
        Say(Signal::new((String::new(), 0)))
    }

    #[must_use]
    pub fn here() -> Say {
        let own = use_signal(|| (String::new(), 0));
        try_use_context::<Say>().unwrap_or(Say(own))
    }

    pub fn say(mut self, words: impl Into<String>) {
        let n = self.0.peek().1 + 1;
        self.0.set((words.into(), n));
        spawn(async move {
            futures_timer::Delay::new(Duration::from_millis(SAID_MS)).await;
            if self.0.peek().1 == n {
                self.0.write().0.clear();
            }
        });
    }
}

/// `from` moved by `by` px along a track `length` px long, within 0 to 1.
#[must_use]
pub fn slid(from: f32, by: f64, length: f64) -> f32 {
    (from + (by / length.max(TRACK_MIN)) as f32).clamp(0.0, 1.0)
}

/// A typed value: `50`, `50%` and `0.5` are all half of `full`'s range of 100.
#[must_use]
pub fn typed(words: &str) -> Option<f32> {
    let words = words.trim();
    let bare = words.trim_end_matches('%').trim();
    let value: f32 = bare.parse().ok()?;
    let whole = words.ends_with('%') || value > 1.0 || !bare.contains('.');
    Some(if whole { value / 100.0 } else { value }.clamp(0.0, 1.0))
}

/// A fader, 0 to 1, moved by how far the finger goes (never jumping to it).
/// A double press puts it back to `rest`; Alt and a double press types it.
/// `queued`: a value waiting for GO, ringed. `marks`: named places along it.
#[component]
pub fn Fader(
    name: &'static str,
    value: f32,
    reads: String,
    set: EventHandler<f32>,
    #[props(default = 1.0)] rest: f32,
    #[props(default)] queued: Option<f32>,
    #[props(default)] marks: Vec<(f32, String)>,
    /// What fills it: a colour or a gradient; none: the accent.
    #[props(default)]
    fill: Option<String>,
    #[props(default)] upright: bool,
    #[props(default)] class: &'static str,
) -> Element {
    let grab = Grab::here();
    let mut length = use_signal(|| if upright { 200.0 } else { 300.0 });
    let mut track = use_signal(|| None::<Rc<MountedData>>);
    // The last press that didn't move (when), and the one under way: when,
    // Alt with it, moved. A drag straight after another is a drag.
    let mut last = use_signal(|| 0.0_f64);
    let mut press = use_signal(|| (0.0_f64, false, false));
    // What's being typed in its place; none: not typing.
    let mut typing = use_signal(|| None::<String>);
    let mut from = use_signal(|| (0.0_f32, 0.0_f64, 0.0_f64));
    let measure = move || {
        let Some(data) = track.peek().clone() else { return };
        spawn(async move {
            if let Ok(rect) = data.get_client_rect().await {
                let now = if upright { rect.size.height } else { rect.size.width };
                if now >= TRACK_MIN && (*length.peek() - now).abs() > 0.5 {
                    length.set(now);
                }
            }
        });
    };
    let moved = use_callback(move |(x, y): (f64, f64)| {
        let (start, x0, y0) = *from.peek();
        let by = if upright { y0 - y } else { x - x0 };
        if by.abs() >= STILL || press.peek().2 {
            press.write().2 = true;
            set.call(slid(start, by, *length.peek()));
        }
    });
    let done = use_callback(move |()| {
        let (at, alt, moved) = *press.peek();
        let twice = !moved && at - *last.peek() < DOUBLE_MS;
        last.set(if moved || twice { 0.0 } else { at });
        if twice {
            if alt { typing.set(Some(String::new())) } else { set.call(rest) }
        }
    });
    let commit = use_callback(move |()| {
        if let Some(value) = typing.take().as_deref().and_then(typed) {
            set.call(value);
        }
    });
    let shown = value.clamp(0.0, 1.0) * 100.0;
    let paint = fill.map_or_else(String::new, |fill| format!("background:{fill};"));
    let (grown, thumb) = if upright {
        (format!("height:{shown:.1}%;"), format!("bottom:{shown:.1}%;"))
    } else {
        (format!("width:{shown:.1}%;"), format!("left:{shown:.1}%;"))
    };
    rsx! {
        div { class: if upright { "gn-fader up {class}" } else { "gn-fader {class}" }, "data-fader": "{name}", "data-value": "{shown.round()}", role: "slider", aria_label: "{name}", aria_valuenow: "{shown.round()}",
            onmounted: move |event: MountedEvent| {
                track.set(Some(event.data()));
                measure();
            },
            onpointerdown: move |event: PointerEvent| {
                if typing.peek().is_some() {
                    return;
                }
                measure();
                press.set((now_ms(), event.modifiers().alt(), false));
                let at = event.client_coordinates();
                from.set((value, at.x, at.y));
                grab.hold(event.pointer_id(), Held { moved, done });
            },
            span { class: "gn-fader-fill", style: "{grown}{paint}" }
            for (at , word) in marks {
                span { key: "{word}", class: if (at - value).abs() < 0.13 { "gn-fader-mark on" } else { "gn-fader-mark" }, style: if upright { "bottom:{at * 100.0:.1}%;" } else { "left:{at * 100.0:.1}%;" }, "{word}" }
            }
            if let Some(waits) = queued {
                span { class: "gn-fader-queued", style: if upright { "bottom:{waits * 100.0:.1}%;" } else { "left:{waits * 100.0:.1}%;" } }
            }
            span { class: "gn-fader-thumb", style: "{thumb}" }
            if typing.read().is_some() {
                input { class: "gn-fader-type", r#type: "text", inputmode: "decimal", autofocus: true, placeholder: "{shown.round()}",
                    onpointerdown: move |event| event.stop_propagation(),
                    oninput: move |event| typing.set(Some(event.value())),
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        match event.key().to_string().as_str() {
                            "Escape" => typing.set(None),
                            "Enter" => commit.call(()),
                            _ => {}
                        }
                    },
                    onblur: move |_| commit.call(()),
                }
            } else {
                span { class: "gn-fader-name", "{name}" }
                span { class: "gn-fader-reads", "{reads}" }
            }
        }
    }
}

/// A button that fires only once held `ms`: nothing a sleeve or a thumb
/// passing over can set off. Let go sooner it says how.
#[component]
pub fn Guarded(
    class: String,
    ms: f64,
    on_fire: Callback<()>,
    #[props(default)] hint: Option<String>,
    /// A press let go before it fired (in place of the hint).
    #[props(default)]
    on_tap: Option<Callback<()>>,
    #[props(default)] title: String,
    #[props(extends = GlobalAttributes, extends = button)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let say = Say::here();
    // Counted, so a press let go never fires a later one's.
    let mut arming = use_signal(|| (false, 0_u64));
    let mut let_go = move |hint: Option<String>| {
        if arming.peek().0 {
            arming.write().0 = false;
            if let Some(hint) = hint {
                say.say(hint);
            }
        }
    };
    let armed = arming().0;
    rsx! {
        button { class: if armed { "{class} arming" } else { "{class}" }, style: "--hold:{ms}ms;", title,
            onpointerdown: move |event: PointerEvent| {
                event.stop_propagation();
                let n = arming.peek().1 + 1;
                arming.set((true, n));
                spawn(async move {
                    futures_timer::Delay::new(Duration::from_millis(ms as u64)).await;
                    if *arming.peek() == (true, n) {
                        arming.write().0 = false;
                        on_fire.call(());
                    }
                });
            },
            onpointerup: move |_| {
                let early = arming.peek().0;
                let_go(hint.clone());
                if let Some(on_tap) = on_tap.filter(|_| early) {
                    on_tap.call(());
                }
            },
            onpointerleave: move |_| let_go(None),
            onpointercancel: move |_| let_go(None),
            ..attributes,
            {children}
            if armed {
                span { class: "gn-arm" }
            }
        }
    }
}

/// A row of choices, one on: `(what, its word, on)`.
#[component]
pub fn Seg<T: Clone + PartialEq + 'static>(
    options: Vec<(T, String)>,
    on: T,
    pick: EventHandler<T>,
    #[props(default)] mark: &'static str,
    #[props(default)] class: &'static str,
) -> Element {
    rsx! {
        div { class: "gn-seg {class}", role: "tablist", "data-seg": "{mark}",
            for (value , word) in options {
                button { key: "{word}", role: "tab", "aria-selected": if value == on { "true" } else { "false" }, "data-seg-option": "{word}",
                    onclick: {
                        let value = value.clone();
                        move |_| pick.call(value.clone())
                    },
                    "{word}"
                }
            }
        }
    }
}

/// A swatch's fill: one colour, or a split's as bands.
#[must_use]
pub fn bands(colours: &[String]) -> String {
    match colours {
        [] => "#3a3d44".to_owned(),
        [one] => one.clone(),
        many => {
            let band = 100.0 / many.len() as f64;
            let stops: Vec<String> = many
                .iter()
                .enumerate()
                .map(|(n, colour)| format!("{colour} {:.1}% {:.1}%", band * n as f64, band * (n + 1) as f64))
                .collect();
            format!("linear-gradient(90deg, {})", stops.join(", "))
        }
    }
}

/// `seconds` as m:ss.
#[must_use]
pub fn clock(seconds: f64) -> String {
    let whole = seconds.max(0.0).round() as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fader_moves_by_how_far_the_finger_goes() {
        assert!((slid(0.5, 100.0, 400.0) - 0.75).abs() < 1e-6);
        assert!((slid(0.5, -400.0, 400.0)).abs() < 1e-6, "never under nothing");
        assert!((slid(0.9, 400.0, 400.0) - 1.0).abs() < 1e-6, "never past full");
        assert!(slid(0.5, 1.0, 0.0) < 0.6, "a track not laid out yet doesn't throw it");
    }

    #[test]
    fn a_typed_value_is_a_percentage_or_a_fraction() {
        assert_eq!(typed("50"), Some(0.5));
        assert_eq!(typed(" 50 % "), Some(0.5));
        assert_eq!(typed("0.5"), Some(0.5));
        assert_eq!(typed("1"), Some(0.01));
        assert_eq!(typed("250"), Some(1.0));
        assert_eq!(typed("full"), None);
    }

    #[test]
    fn a_split_is_drawn_as_bands() {
        assert_eq!(bands(&["#f00".to_owned()]), "#f00");
        assert!(bands(&["#f00".to_owned(), "#00f".to_owned()]).starts_with("linear-gradient(90deg, #f00 0.0% 50.0%"));
    }

    #[test]
    fn time_is_minutes_and_seconds() {
        assert_eq!(clock(75.4), "1:15");
        assert_eq!(clock(-3.0), "0:00");
    }
}
