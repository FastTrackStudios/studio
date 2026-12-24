//! The list of places worth a listen, the worst first, beside the lanes.

use dioxus::prelude::*;

use crate::controls::{Press, icon};

/// How wide it is.
pub const WIDE: f64 = 264.0;
/// How tall a place is: a finger's.
const ROW: f64 = 32.0;
/// Its head and its foot.
const HEAD: f64 = 36.0;
const FOOT: f64 = 44.0;

/// A place, as listed.
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    /// Bar, beat and hundredths.
    pub count: String,
    pub kind: &'static str,
    pub amount: String,
    /// Its drum's colour.
    pub ink: Option<String>,
    /// What there is to say of it.
    pub why: String,
    /// It could go to another line.
    pub other: bool,
}

/// The list, `tall` px of it on screen.
#[component]
pub fn Judging(
    places: ReadSignal<Vec<Listed>>,
    /// The row being heard.
    now: ReadSignal<Option<usize>>,
    tall: f64,
    looping: bool,
    /// There are more than are listed.
    #[props(default)]
    more: bool,
    /// Being judged again.
    #[props(default)]
    working: bool,
    onpick: EventHandler<usize>,
    onloop: EventHandler<bool>,
    onaccept: EventHandler<()>,
    onback: EventHandler<()>,
    onother: EventHandler<()>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let fit = (((tall - HEAD - FOOT) / ROW).floor().max(1.0)) as usize;
    let mut top = use_signal(|| 0usize);
    // The row being heard stays on screen.
    use_effect(use_reactive!(|(fit,)| {
        if let Some(row) = now() {
            let was = *top.peek();
            let to = if row < was { row } else if row >= was + fit { row + 1 - fit } else { was };
            if to != was {
                top.set(to);
            }
        }
    }));
    let places = places.read();
    let first = top().min(places.len().saturating_sub(fit));
    let chosen = now().and_then(|row| places.get(row));
    let (count, many) = (places.len(), places.len().saturating_sub(fit));
    let rows: Vec<(usize, Listed)> = places.iter().cloned().enumerate().skip(first).take(fit).collect();
    let said = match count {
        0 if working => "Listening\u{2026}".to_owned(),
        0 => "Nothing to hear".to_owned(),
        _ if more => format!("{count}+ to hear"),
        _ => format!("{count} to hear"),
    };
    let faded = if working { "0.55" } else { "1" };
    let other = chosen.is_some_and(|place| place.other);
    let any = chosen.is_some();
    rsx! {
        div {
            "data-judge": "{count}",
            style: "flex:none; width:{WIDE}px; min-height:0; display:flex; flex-direction:column; border-left:1px solid {chrome.border.css()}; background:{chrome.surface_sunken.css()};",
            div {
                style: "flex:none; height:{HEAD}px; box-sizing:border-box; padding:0 6px 0 12px; display:flex; align-items:center; border-bottom:1px solid {chrome.border.css()};",
                span { style: "flex:1 1 0; font-size:12px; font-weight:600; color:{chrome.text_bright.css()};", "{said}" }
                Press { name: "Loop round each", icon: icon::LOOP, on: looping, onpress: move |()| onloop.call(!looping) }
            }
            div {
                style: "flex:1 1 0; min-height:0; overflow:hidden; opacity:{faded};",
                onwheel: move |event| {
                    event.prevent_default();
                    event.stop_propagation();
                    let (_, lines) = crate::view::turned(event.delta());
                    let by = if lines > 0.0 { lines.ceil() } else { lines.floor() } as isize;
                    let to = first.saturating_add_signed(by).min(many);
                    if to != first {
                        top.set(to);
                    }
                },
                for (row, place) in rows {
                    Place { key: "{row}", row, place, on: now() == Some(row), onpick }
                }
            }
            div {
                style: "flex:none; height:{FOOT}px; box-sizing:border-box; padding:0 8px; display:flex; align-items:center; gap:4px; border-top:1px solid {chrome.border.css()};",
                Press { name: "Put back as recorded", word: "Put back", off: !any, onpress: move |()| onback.call(()) }
                Press { name: "To the other line", word: "Other line", off: !other, onpress: move |()| onother.call(()) }
                div { style: "flex:1 1 0;" }
                Press { name: "Accept", word: "Accept", on: any, off: !any, onpress: move |()| onaccept.call(()) }
            }
        }
    }
}

#[component]
fn Place(row: usize, place: Listed, on: bool, onpick: EventHandler<usize>) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let (ground, ink) = if on { (chrome.accent.css(), chrome.text_bright.css()) } else { ("transparent".to_owned(), chrome.text.css()) };
    let dot = place.ink.clone().unwrap_or_else(|| chrome.border_strong.css());
    rsx! {
        div {
            "data-place": "{row}",
            "data-on": "{on}",
            role: "option",
            "aria-label": "{place.kind} {place.count}",
            title: "{place.why}",
            style: "height:{ROW}px; box-sizing:border-box; padding:0 12px; display:flex; align-items:center; gap:8px; background:{ground}; color:{ink}; font-size:12px; font-variant-numeric:tabular-nums; white-space:nowrap; cursor:pointer;",
            onclick: move |_| onpick.call(row),
            div { style: "flex:none; width:8px; height:8px; border-radius:4px; background:{dot};" }
            span { style: "flex:none; width:70px;", "{place.count}" }
            span { style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis;", "{place.kind}" }
            span { style: "flex:none;", "{place.amount}" }
        }
    }
}
