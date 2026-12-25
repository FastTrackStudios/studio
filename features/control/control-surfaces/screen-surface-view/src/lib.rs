//! **A screen surface, drawn** (AbleSet's Canvas, Studio's way): each
//! element of a `screen_surface` document placed on the pane, reading
//! Studio's state live, each press handed to the window as the action it
//! names (`studio do`'s, MCP's). The look is the theme's: every colour a
//! token the window's theme answers ([`Palette`]), so a surface looks like
//! the rest of Studio and like anything its author writes.
//!
//! Laid out for Blitz: the pane is measured, every element placed in
//! pixels from the grid, so a phone and a 4K desk draw one document.

pub mod model;

use std::collections::BTreeMap;

use action_call::Call;
use dioxus::prelude::*;
use futures_util::StreamExt;
use model::Cells;
use screen_surface::{
    document::{Element as Placed, Kind, Surface},
    press::Press,
    readings::{Reading, Readings, Record, Shared},
    template::{Colour, holds, render},
};

/// The theme's colours by token (`accent`, `surface.raised`), as CSS.
#[derive(Debug, Clone, PartialEq)]
pub struct Palette(pub BTreeMap<String, String>);

impl Default for Palette {
    fn default() -> Self {
        let tokens = [
            ("surface", "#1b1d21"),
            ("surface.raised", "#25282e"),
            ("surface.sunken", "#16181c"),
            ("surface.deep", "#0f1013"),
            ("surface.bar", "#1e2126"),
            ("border", "#3a3e46"),
            ("text", "#d8d6d1"),
            ("text.dim", "#9a9ca3"),
            ("text.faint", "#6b6f78"),
            ("text.bright", "#f2f0eb"),
            ("accent", "#4aa3ff"),
            ("control", "#2c3037"),
            ("control.active", "#4aa3ff"),
        ];
        Palette(tokens.into_iter().map(|(token, css)| (token.to_owned(), css.to_owned())).collect())
    }
}

impl Palette {
    /// `text` (a token, CSS, or `${path}`) as CSS; a token the theme
    /// doesn't have is drawn as `fallback`.
    pub fn css(&self, text: &str, readings: &Readings, fallback: &str) -> String {
        match Colour::read(text, readings) {
            Colour::Css(css) => css,
            Colour::Token(token) => self.0.get(&token).cloned().unwrap_or_else(|| self.token(fallback)),
        }
    }

    fn token(&self, token: &str) -> String {
        self.0.get(token).cloned().unwrap_or_else(|| "#888".to_owned())
    }
}

/// What a [`SurfaceView`]'s names point at, for scripts.
pub const POINTING: &[(&str, &str)] = &[
    ("data-surface", "the surface, by its name"),
    ("data-element", "an element, by its id; data-kind its kind"),
    ("data-lit", "a lit button"),
    ("data-entry", "a desk entry's button, by its name; data-live"),
    ("data-song", "a song of the set, by its title"),
    ("data-refused", "the last press's refusal"),
];

/// The size drawn at before the pane is measured (and in a test).
const UNMEASURED: (f64, f64) = (960.0, 640.0);

/// `surface` drawn with `readings` (Studio's state now); each press `run`'s.
#[component]
pub fn SurfaceView(
    surface: Surface,
    readings: Readings,
    #[props(default)] palette: Palette,
    run: Callback<Call, Result<(), String>>,
) -> Element {
    let mut size = use_signal(|| None::<(f64, f64)>);
    let mut origin = use_signal(|| (0.0f64, 0.0f64));
    let mut mounted = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut variables = use_signal(|| model::starting(&surface.variables));
    let refused = use_signal(|| None::<String>);
    let mut dragging = use_signal(|| None::<String>);
    // A surface edited or reloaded keeps the variables it still has.
    let carried = model::carried(&surface, &variables.peek());
    if carried != *variables.peek() {
        variables.set(carried);
    }
    // Measured as it's laid out, and twice a second after: a dock pane
    // resizes when a divider moves, and nothing tells it.
    use_future(move || async move {
        let mut ticks = ticks(std::time::Duration::from_millis(500));
        loop {
            if let Some(node) = mounted.peek().clone()
                && let Ok(rect) = node.get_client_rect().await
                && rect.size.width > 0.0
            {
                let now = (rect.size.width, rect.size.height);
                if *size.peek() != Some(now) {
                    size.set(Some(now));
                }
                if *origin.peek() != (rect.origin.x, rect.origin.y) {
                    origin.set((rect.origin.x, rect.origin.y));
                }
            }
            if ticks.next().await.is_none() {
                return;
            }
        }
    });
    let (width, height) = size().unwrap_or(UNMEASURED);
    let cells = Cells {
        width,
        height,
        grid: surface.grid,
    };
    let all = model::all(&readings, &variables.read());
    let ground = surface
        .ground
        .as_deref()
        .map_or_else(|| palette.token("surface.deep"), |ground| palette.css(ground, &all, "surface.deep"));
    let ink = palette.token("text");
    let fire = move |press: Result<Press, screen_surface::SurfaceError>| fire(press, run, variables, refused);
    // What lets go of the button each finger is on, as it was when it went
    // down, once: lifted, slid off, or the surface gone from under it.
    let mut held: Held = use_signal(Vec::new);
    let let_go = use_callback(move |pointer: i32| {
        let n = held.peek().iter().position(|(each, _)| *each == pointer);
        if let Some(n) = n {
            let (_, up) = held.write().remove(n);
            up.into_iter().for_each(fire);
        }
    });
    use_drop(move || held.take().into_iter().filter_map(|(_, up)| up).for_each(fire));
    // A fader follows the pointer from its press to its letting go.
    let faders: Vec<Placed> = surface
        .elements
        .iter()
        .filter(|element| matches!(element.kind, Kind::Fader { .. }))
        .cloned()
        .collect();
    let fader_at = {
        let faders = faders.clone();
        move |x: f64, y: f64, only: Option<String>| {
            faders
                .iter()
                .find(|fader| {
                    let r = cells.rect(fader.at);
                    only.as_ref()
                        .map_or(x >= r.left && x <= r.left + r.width && y >= r.top && y <= r.top + r.height, |id| {
                            *id == fader.id
                        })
                })
                .cloned()
        }
    };
    let moved = {
        let readings = readings.clone();
        move |fader: &Placed, y: f64| {
            let Kind::Fader {
                value,
                min,
                max,
                moves,
                each,
                ..
            } = &fader.kind
            else {
                return;
            };
            let r = cells.rect(fader.at);
            let to = model::fader_value(y - r.top - LABEL, r.height - LABEL, *min, *max);
            if let Some(name) = value.strip_prefix("var.") {
                variables.write().set(format!("var.{name}"), Reading::Number(f64::from(to)));
            }
            let all = model::all(&readings, &variables.peek());
            for one in model::move_readings(&all, to, each.as_deref()) {
                fire(Press::read(moves, &one));
            }
        }
    };
    let (down_at, move_at) = (fader_at.clone(), fader_at);
    // A press on the song's progress goes there.
    let progress = surface
        .elements
        .iter()
        .find(|element| matches!(element.kind, Kind::SongProgress))
        .map(|element| cells.rect(element.at));
    let seek_readings = all.clone();
    let (mut down_moved, mut move_moved) = (moved.clone(), moved);
    let elements = surface.elements.iter().filter(|element| element.visible.as_deref().is_none_or(|visible| holds(visible, &all))).map(|element| {
        let r = cells.rect(element.at);
        let body = draw(element, &all, &palette, fire, (held, let_go), run, refused);
        rsx! {
            div {
                key: "{element.id}",
                "data-element": "{element.id}",
                "data-kind": "{element.kind.word()}",
                style: "position:absolute; left:{r.left}px; top:{r.top}px; width:{r.width}px; height:{r.height}px; display:flex; overflow:hidden; box-sizing:border-box;",
                {body}
            }
        }
    });
    rsx! {
        div {
            "data-surface": "{surface.name}",
            style: "position:relative; width:100%; height:100%; overflow:hidden; background:{ground}; color:{ink}; font-size:12px; user-select:none;",
            onmounted: move |event: MountedEvent| mounted.set(Some(event.data())),
            onpointerdown: move |event: PointerEvent| {
                let (ox, oy) = origin();
                let point = event.client_coordinates();
                let (x, y) = (point.x - ox, point.y - oy);
                if let Some(fader) = down_at(x, y, None) {
                    dragging.set(Some(fader.id.clone()));
                    down_moved(&fader, y);
                } else if let Some(r) = progress.filter(|r| x >= r.left && x <= r.left + r.width && y >= r.top && y <= r.top + r.height) {
                    fire(model::seek_press(&seek_readings, (x - r.left) / r.width).map(Press::Run).ok_or(screen_surface::SurfaceError::NoAction));
                }
            },
            onpointermove: move |event: PointerEvent| {
                let Some(id) = dragging() else { return };
                if event.held_buttons().is_empty() {
                    dragging.set(None);
                    return;
                }
                let (ox, oy) = origin();
                let point = event.client_coordinates();
                if let Some(fader) = move_at(point.x - ox, point.y - oy, Some(id)) {
                    move_moved(&fader, point.y - oy);
                }
            },
            onpointerup: move |event: PointerEvent| {
                dragging.set(None);
                let_go.call(event.pointer_id());
            },
            {elements}
            if let Some(why) = refused() {
                div {
                    "data-refused": "true",
                    style: "position:absolute; left:8px; bottom:8px; right:8px; padding:4px 8px; border-radius:4px; background:{palette.token(\"surface.raised\")}; color:{palette.token(\"accent\")}; font-size:11px;",
                    "{why}"
                }
            }
        }
    }
}

/// A fader's label row, pixels.
const LABEL: f64 = 18.0;

/// A tick every `every`, from a thread (Dioxus's runtime has no timer).
fn ticks(every: std::time::Duration) -> futures_channel::mpsc::UnboundedReceiver<()> {
    let (tick, ticks) = futures_channel::mpsc::unbounded::<()>();
    std::thread::spawn(move || {
        while tick.unbounded_send(()).is_ok() {
            std::thread::sleep(every);
        }
    });
    ticks
}

/// A press run: an action handed to the window (its refusal shown), or a
/// variable of the surface's set.
fn fire(
    press: Result<Press, screen_surface::SurfaceError>,
    run: Callback<Call, Result<(), String>>,
    mut variables: Signal<Readings>,
    mut refused: Signal<Option<String>>,
) {
    let outcome = match press {
        Ok(Press::Run(call)) => run.call(call),
        Ok(Press::Variable { name, to }) => {
            let path = format!("var.{name}");
            let to = to.unwrap_or_else(|| Reading::Bool(!variables.peek().get(&path).is_some_and(Reading::truthy)));
            variables.write().set(path, to);
            Ok(())
        }
        Err(why) => Err(why.to_string()),
    };
    let now = outcome.err();
    if *refused.peek() != now {
        refused.set(now);
    }
}

/// The buttons fingers are on (by pointer), and what lets each go.
type Held = Signal<Vec<(i32, Option<Result<Press, screen_surface::SurfaceError>>)>>;

/// One element's insides.
fn draw(
    element: &Placed,
    all: &Readings,
    palette: &Palette,
    fire: impl Fn(Result<Press, screen_surface::SurfaceError>) + Copy + 'static,
    (mut held, let_go): (Held, Callback<i32>),
    run: Callback<Call, Result<(), String>>,
    refused: Signal<Option<String>>,
) -> Element {
    let style = &element.style;
    let colour = |text: &Option<String>, fallback: &str| {
        text.as_deref()
            .map_or_else(|| palette.token(fallback), |text| palette.css(text, all, fallback))
    };
    let size = style.size.unwrap_or(12.0);
    let ink = colour(&style.ink, "text");
    let accent = colour(&style.accent, "accent");
    let card = colour(&style.background, "surface.raised");
    let faint = palette.token("text.faint");
    let rule = palette.token("border");
    let on_accent = palette.token("surface.deep");
    let colours = || Colours {
        card: card.clone(),
        accent: accent.clone(),
        on_accent: on_accent.clone(),
        ink: ink.clone(),
        faint: faint.clone(),
        rule: rule.clone(),
    };
    let run_call = move |call: Option<Call>| {
        let mut refused = refused;
        if let Some(call) = call {
            let now = run.call(call).err();
            if *refused.peek() != now {
                refused.set(now);
            }
        }
    };
    let text_style = format!(
        "width:100%; height:100%; display:flex; align-items:center; padding:0 6px; font-size:{size}px; color:{ink}; white-space:nowrap; overflow:hidden;"
    );
    match &element.kind {
        Kind::Panel => {
            let edge = if style.accent.is_some() {
                format!("border:2px solid {accent};")
            } else {
                String::new()
            };
            rsx! { div { style: "width:100%; height:100%; background:{card}; border-radius:6px; box-sizing:border-box; {edge}" } }
        }
        Kind::Label { text } => rsx! { div { style: "{text_style}", "{render(text, all)}" } },
        Kind::Button {
            label,
            press,
            release,
            lit,
        } => {
            let lit = lit.as_deref().is_some_and(|lit| holds(lit, all));
            let fill = if lit {
                format!("background:{accent}; color:{on_accent};")
            } else {
                format!("background:{card}; color:{ink};")
            };
            // Read now: the press as it would run this frame.
            let (down, up) = (
                press.as_deref().map(|line| Press::read(line, all)),
                release.as_deref().map(|line| Press::read(line, all)),
            );
            rsx! {
                div {
                    "data-lit": "{lit}",
                    style: "width:100%; height:100%; display:flex; align-items:center; justify-content:center; border:1px solid {rule}; border-radius:6px; cursor:pointer; font-size:{size}px; font-weight:600; box-sizing:border-box; {fill}",
                    onpointerdown: move |event: PointerEvent| {
                        held.write().push((event.pointer_id(), up.clone()));
                        if let Some(press) = down.clone() { fire(press) }
                    },
                    onpointerup: move |event: PointerEvent| let_go.call(event.pointer_id()),
                    onpointerleave: move |event: PointerEvent| let_go.call(event.pointer_id()),
                    onpointercancel: move |event: PointerEvent| let_go.call(event.pointer_id()),
                    "{render(label, all)}"
                }
            }
        }
        Kind::Fader {
            label, value, min, max, ..
        } => {
            let shown = all.number(value).unwrap_or(f64::from(*min));
            let fill = model::fader_fill(shown, *min, *max) * 100.0;
            rsx! {
                div { style: "width:100%; height:100%; display:flex; flex-direction:column; align-items:stretch;",
                    div { style: "height:{LABEL}px; font-size:10px; color:{faint}; text-align:center; white-space:nowrap; overflow:hidden;", "{render(label, all)}" }
                    div { style: "flex:1 1 0; position:relative; background:{card}; border:1px solid {rule}; border-radius:6px; overflow:hidden; cursor:ns-resize;",
                        div { style: "position:absolute; left:0; right:0; bottom:0; height:{fill}%; background:{accent}; opacity:0.85;" }
                        div { style: "position:absolute; left:0; right:0; bottom:4px; text-align:center; font-size:11px; color:{ink};", "{format_value(shown)}" }
                    }
                }
            }
        }
        Kind::Meter { label, value } => {
            let level = all.number(value).unwrap_or(0.0).clamp(0.0, 1.0) * 100.0;
            rsx! {
                div { style: "width:100%; height:100%; display:flex; flex-direction:row; align-items:center; gap:6px; padding:0 4px; box-sizing:border-box;",
                    span { style: "font-size:10px; color:{faint}; white-space:nowrap;", "{render(label, all)}" }
                    div { style: "flex:1 1 0; height:60%; position:relative; background:{card}; border-radius:3px; overflow:hidden;",
                        div { style: "position:absolute; left:0; top:0; bottom:0; width:{level}%; background:{accent};" }
                    }
                }
            }
        }
        Kind::SongProgress | Kind::SectionProgress => {
            let song = matches!(element.kind, Kind::SongProgress);
            let (progress, name, left) = if song {
                ("song.progress", "song.title", "song.remaining")
            } else {
                ("section.progress", "section.name", "section.remaining")
            };
            let done = all.number(progress).unwrap_or(0.0).clamp(0.0, 1.0) * 100.0;
            let words = format!(
                "{}  −{}",
                all.get(name).map(Reading::text).unwrap_or_default(),
                render(&format!("${{{left} | time}}"), all)
            );
            rsx! {
                div {
                    style: "width:100%; height:100%; position:relative; background:{card}; border-radius:4px; overflow:hidden; cursor:pointer;",
                    div { style: "position:absolute; left:0; top:0; bottom:0; width:{done}%; background:{accent}; opacity:0.55;" }
                    div { style: "position:absolute; left:8px; top:0; bottom:0; display:flex; align-items:center; font-size:11px; color:{ink}; white-space:nowrap;", "{words}" }
                }
            }
        }
        Kind::CurrentMeasure => {
            let bar = all.number("transport.bar").unwrap_or(1.0);
            let beat = all.number("transport.beat").unwrap_or(1.0);
            rsx! { div { style: "{text_style} justify-content:center; font-variant-numeric:tabular-nums; font-weight:600;", "{bar:.0}.{beat:.0}" } }
        }
        Kind::Metronome => {
            let beats = all.number("transport.beats_in_bar").unwrap_or(4.0).clamp(1.0, 16.0) as u32;
            let beat = all.number("transport.beat").unwrap_or(0.0) as u32;
            let playing = all.get("transport.playing").is_some_and(Reading::truthy);
            let pulse = 1.0 - all.number("transport.beat_fraction").unwrap_or(1.0).clamp(0.0, 1.0);
            let dots = (1..=beats).map(|n| {
                let on = playing && n == beat;
                let (fill, opacity) = if on { (if n == 1 { palette.token("text.bright") } else { accent.clone() }, 0.35 + 0.65 * pulse) } else { (card.clone(), 1.0) };
                rsx! { div { key: "{n}", "data-beat": "{n}", "data-on": "{on}", style: "flex:1 1 0; height:70%; border-radius:4px; background:{fill}; opacity:{opacity};" } }
            });
            rsx! { div { style: "width:100%; height:100%; display:flex; flex-direction:row; align-items:center; gap:4px; padding:0 4px; box-sizing:border-box;", {dots} } }
        }
        Kind::Clock => {
            let time = all.get("clock.time").map(Reading::text).unwrap_or_default();
            rsx! { div { style: "{text_style} justify-content:flex-end; font-variant-numeric:tabular-nums;", "{time}" } }
        }
        Kind::Setlist => {
            let songs = all.list("setlist.songs").iter().enumerate().map(|(n, song)| {
                let title = song.get("title").map(Reading::text).unwrap_or_default();
                let current = song.get("current").is_some_and(Reading::truthy);
                let hue = song.get("colour").map(Reading::text).unwrap_or_else(|| rule.clone());
                let fill = if current { format!("background:{accent}; color:{on_accent};") } else { format!("background:{card};") };
                let press = model::song_press(song);
                rsx! {
                    div {
                        key: "{n}",
                        "data-song": "{title}",
                        style: "flex:0 0 auto; padding:2px 10px; border-left:3px solid {hue}; border-radius:3px; white-space:nowrap; cursor:pointer; {fill}",
                        onpointerdown: move |_| run_call(press.clone()),
                        "{title}"
                    }
                }
            });
            rsx! { div { style: "width:100%; height:100%; display:flex; flex-direction:row; align-items:center; gap:4px; overflow:hidden;", {songs} } }
        }
        Kind::Looks { families } => {
            rsx! { Looks { columns: all.shared_list("lighting.columns"), entries: all.shared_list("lighting.entries"), families: families.clone(), colours: colours(), run, refused } }
        }
        Kind::Groups => rsx! { Groups { groups: all.shared_list("lighting.groups"), colours: colours() } },
    }
}

fn format_value(value: f64) -> String {
    if value.abs() >= 10.0 {
        format!("{value:.0}")
    } else {
        format!("{value:.2}")
    }
}

/// The colours a list element draws in.
#[derive(Debug, Clone, PartialEq)]
struct Colours {
    card: String,
    accent: String,
    on_accent: String,
    ink: String,
    faint: String,
    rule: String,
}

/// A press handed to the window, its refusal shown.
fn hand_over(call: Option<Call>, run: Callback<Call, Result<(), String>>, mut refused: Signal<Option<String>>) {
    if let Some(call) = call {
        let now = run.call(call).err();
        if *refused.peek() != now {
            refused.set(now);
        }
    }
}

/// The desk's columns, a button per entry, lit while live; a press fires
/// it. A component of its own, so a frame that changes nothing of the desk
/// (the playhead moved) doesn't draw it again.
#[component]
fn Looks(
    columns: Shared,
    entries: Shared,
    families: Vec<String>,
    colours: Colours,
    run: Callback<Call, Result<(), String>>,
    refused: Signal<Option<String>>,
) -> Element {
    let Colours {
        card,
        accent,
        on_accent,
        ink,
        faint,
        rule,
    } = &colours;
    // What lets go of the entry each finger is on, once: lifted, or slid off.
    let mut held = use_signal(Vec::<(i32, Option<Call>)>::new);
    let let_go = use_callback(move |pointer: i32| {
        let n = held.peek().iter().position(|(each, _)| *each == pointer);
        if let Some(n) = n {
            let (_, up) = held.write().remove(n);
            hand_over(up, run, refused);
        }
    });
    // Another page shown with a finger on one: let go too.
    use_drop(move || {
        for (_, up) in held.take() {
            hand_over(up, run, refused);
        }
    });
    let columns = model::columns(&columns, &entries, &families);
    if columns.is_empty() {
        return rsx! { div { style: "padding:10px; color:{faint}; font-size:12px;", "The show has no desk yet: Lighting ▸ Desk from rig makes one." } };
    }
    let text = |record: &Record, field: &str| record.get(field).map(Reading::text).unwrap_or_default();
    let cards = columns.iter().enumerate().map(|(n, desk)| {
        let column = &desk.column;
        let name = text(column, "name");
        let whose = text(column, "whose");
        let live = column.get("live").is_some_and(Reading::truthy);
        let edge = if live && whose != "timeline" { accent.clone() } else { rule.clone() };
        let buttons = desk.entries.iter().enumerate().map(|(m, entry)| {
            let on = entry.get("live").is_some_and(Reading::truthy) || entry.get("held").is_some_and(Reading::truthy);
            let fill = if on { format!("background:{accent}; color:{on_accent};") } else { format!("background:{card}; color:{ink};") };
            let (down, up) = (model::entry_press(entry, true), model::entry_press(entry, false));
            let label = text(entry, "name");
            let plays = text(entry, "plays");
            rsx! {
                div {
                    key: "{m}",
                    "data-entry": "{label}",
                    "data-live": "{on}",
                    style: "display:flex; flex-direction:column; padding:6px 8px; border:1px solid {rule}; border-radius:5px; cursor:pointer; min-width:0; {fill}",
                    onpointerdown: move |event: PointerEvent| {
                        held.write().push((event.pointer_id(), up.clone()));
                        hand_over(down.clone(), run, refused);
                    },
                    onpointerup: move |event: PointerEvent| let_go.call(event.pointer_id()),
                    onpointerleave: move |event: PointerEvent| let_go.call(event.pointer_id()),
                    onpointercancel: move |event: PointerEvent| let_go.call(event.pointer_id()),
                    span { style: "white-space:nowrap; overflow:hidden; font-weight:600;", "{label}" }
                    span { style: "white-space:nowrap; overflow:hidden; font-size:10px; opacity:0.7;", "{plays}" }
                }
            }
        });
        rsx! {
            div {
                key: "{n}",
                style: "display:flex; flex-direction:column; gap:4px; padding:6px; min-width:0; min-height:0; border:1px solid {edge}; border-radius:6px; overflow:hidden;",
                div { style: "font-weight:700; white-space:nowrap; overflow:hidden;", "{name}" }
                div { style: "font-size:10px; color:{faint}; white-space:nowrap; overflow:hidden;", "{text(column, \"family\")} · {whose}" }
                div { style: "display:flex; flex-direction:column; gap:4px; flex:1 1 0; min-height:0; overflow-y:scroll;", {buttons} }
            }
        }
    });
    rsx! {
        div { style: "width:100%; height:100%; display:grid; grid-auto-flow:column; grid-auto-columns:minmax(120px, 1fr); gap:6px; overflow-x:scroll; overflow-y:hidden;",
            {cards}
        }
    }
}

/// The rig's groups as lit now: a swatch of each one's colour at its level.
#[component]
fn Groups(groups: Shared, colours: Colours) -> Element {
    let Colours { card, ink, faint, .. } = &colours;
    if groups.is_empty() {
        return rsx! { div { style: "padding:10px; color:{faint}; font-size:12px;", "No rig: pair the session with a venue." } };
    }
    let tiles = groups.iter().enumerate().map(|(n, group)| {
        let name = group.get("name").map(Reading::text).unwrap_or_default();
        let colour = group.get("colour").map(Reading::text).unwrap_or_else(|| "#000".to_owned());
        let level = group.get("level").and_then(Reading::number).unwrap_or(0.0).clamp(0.0, 1.0);
        let percent = (level * 100.0).round();
        rsx! {
            div {
                key: "{n}",
                "data-group": "{name}",
                style: "display:flex; flex-direction:column; gap:4px; padding:6px; background:{card}; border-radius:6px; min-width:0; min-height:0;",
                div { style: "flex:1 1 0; min-height:12px; border-radius:4px; background:{colour};" }
                div { style: "display:flex; flex-direction:row; justify-content:space-between; gap:4px; font-size:10px; color:{ink}; white-space:nowrap; overflow:hidden;",
                    span { style: "overflow:hidden;", "{name}" }
                    span { style: "color:{faint};", "{percent}%" }
                }
            }
        }
    });
    rsx! {
        div { style: "width:100%; height:100%; display:grid; grid-auto-flow:column; grid-auto-columns:minmax(72px, 1fr); gap:6px; overflow:hidden;",
            {tiles}
        }
    }
}

#[cfg(test)]
mod tests;
