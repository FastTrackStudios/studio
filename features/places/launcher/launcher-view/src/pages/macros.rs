//! Ignition's Macros page, a console's playback page on a phone: stacked
//! rows (the groups, then their colours, FX, levels, positions and beams),
//! each a strip of big buttons paged left and right. The groups picked in
//! the top row are what a press below paints; a button is lit when it's
//! live on every picked group, badged when GO MODE holds it back. The live
//! deck at the foot.

use dioxus::prelude::*;
use launcher_model::busk::{BuskPress, Change};
use launcher_model::desk::{DeskPress, Family, PhoneDesk};
use launcher_model::live_fx::LightAsk;
use launcher_model::macros::{Row, page_of, pages, step};

use crate::icons::{I, Icon};
use crate::pages::desk::{Picked, gradient};
use crate::pages::live::{ActionBlock, MastersRow, now_ms, use_busk};

/// The picked groups: the shared ones when the launcher keeps them.
fn use_picked() -> Signal<Vec<usize>> {
    let own = use_signal(|| vec![0]);
    try_use_context::<Picked>().map_or(own, |picked| picked.0)
}

/// The Macros page.
#[component]
pub fn PhoneMacros(desk: PhoneDesk, press: Callback<DeskPress>, on_light: Callback<LightAsk>) -> Element {
    let picked = use_picked();
    let busk = use_busk();
    let mut paged = use_signal(|| [0usize; 6]);
    if desk.groups.is_empty() {
        return rsx! { crate::pages::desk::NoDesk { press } };
    }
    let chosen = picked();
    // A selection is state: it lands as GO MODE says.
    let paint = use_callback(move |presses: Vec<DeskPress>| {
        let mut busk = busk;
        let drives = busk.write().press(BuskPress::Change { change: Change::Desk(presses), at: now_ms() });
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    });
    let pending = busk.read().pending.clone();
    rsx! {
        div { class: "mc", "data-macros": "{chosen.len()}",
            for (n , row) in Row::ALL.into_iter().enumerate() {
                MacroRow { key: "{row.name()}", row, desk: desk.clone(), chosen: chosen.clone(), page: paged()[n], picked, paint,
                    pending: pending.desk.iter().filter_map(|p| if let DeskPress::Select { column, entry } = p { Some((*column, *entry)) } else { None }).collect::<Vec<_>>(),
                    turn: move |by: isize| {
                        let mut all = paged();
                        all[n] = by.max(0) as usize;
                        paged.set(all);
                    },
                }
            }
            ActionBlock { desk: desk.clone(), on_light }
            MastersRow { on_light }
        }
    }
}

/// One row: its name, its page of buttons, the arrows and dots.
#[component]
fn MacroRow(row: Row, desk: PhoneDesk, chosen: Vec<usize>, page: usize, picked: Signal<Vec<usize>>, paint: Callback<Vec<DeskPress>>, pending: Vec<(u32, u32)>, turn: EventHandler<isize>) -> Element {
    let per = row.per_page();
    let count = match row.family() {
        None => desk.groups.len(),
        Some(family) => desk.entries(&chosen, family).len(),
    };
    if row.family().is_some() && count == 0 {
        return rsx! {};
    }
    let total = pages(count, per);
    let range = page_of(page, count, per);
    let on = range.start / per.max(1);
    rsx! {
        div { class: "mc-row", "data-macro-row": "{row.name()}",
            div { class: "mc-head",
                span { class: "mc-name", "{row.name()}" }
                if total > 1 {
                    div { class: "mc-dots",
                        for n in 0..total {
                            span { key: "{n}", class: if n == on { "mc-dot on" } else { "mc-dot" } }
                        }
                    }
                }
            }
            div { class: "mc-strip",
                button { class: "mc-arrow", disabled: on == 0, title: "Page before", onclick: move |_| turn.call(step(on, -1, count, per) as isize), Icon { name: I::ChevLeft, size: 20 } }
                div { class: "mc-cells c{per}",
                    match row.family() {
                        None => rsx! {
                            for n in range.clone() {
                                GroupCell { key: "{n}", desk: desk.clone(), n, on: chosen.contains(&n),
                                    onclick: move |_| {
                                        let mut now = picked.write();
                                        match now.iter().position(|each| *each == n) {
                                            Some(at) => { now.remove(at); }
                                            None => now.push(n),
                                        }
                                    },
                                }
                            }
                        },
                        Some(family) => {
                            let entries = desk.entries(&chosen, family);
                            rsx! {
                                for entry in entries[range.clone()].iter().cloned() {
                                    {
                                        let presses = desk.press_entry(&chosen, family, &entry.name, |column, entry| DeskPress::Select { column, entry });
                                        let queued = presses.iter().any(|p| matches!(p, DeskPress::Select { column, entry } if pending.contains(&(*column, *entry))));
                                        let style = if family == Family::Colour { format!("--c:{};", if entry.off { "#1c1c21".to_owned() } else { gradient(&entry.swatch) }) } else { String::new() };
                                        rsx! {
                                            button { key: "{entry.id}", class: if family == Family::Colour { "mc-cell colour" } else { "mc-cell" },
                                                "aria-pressed": if entry.live { "true" } else { "false" },
                                                "data-queued": if queued { "true" } else { "false" },
                                                "data-macro-entry": "{entry.name}",
                                                style: "{style}",
                                                onclick: move |_| paint.call(presses.clone()),
                                                if family == Family::Colour {
                                                    span { class: "mc-swatch" }
                                                }
                                                if family == Family::Level && !entry.off {
                                                    span { class: "mc-meter", span { class: "mc-meter-fill", style: "width:{(entry.level.unwrap_or(1.0) * 100.0).round()}%;" } }
                                                }
                                                span { class: "mc-cell-name", if entry.off { "Out" } else { "{entry.name}" } }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                button { class: "mc-arrow", disabled: on + 1 >= total, title: "Page after", onclick: move |_| turn.call(step(on, 1, count, per) as isize), Icon { name: I::ChevRight, size: 20 } }
            }
        }
    }
}

/// A group in the top row: its name, lit with its live colour and level.
#[component]
fn GroupCell(desk: PhoneDesk, n: usize, on: bool, onclick: EventHandler<MouseEvent>) -> Element {
    let group = &desk.groups[n];
    let colour = group.colour();
    let width = group.level().map_or(0.0, |level| (level * 100.0).clamp(0.0, 100.0));
    let fill = if colour.is_empty() { "#d8d8de".to_owned() } else { gradient(&colour) };
    rsx! {
        button { class: "mc-cell group", "aria-pressed": if on { "true" } else { "false" }, "data-macro-group": "{group.name}", onclick: move |event| onclick.call(event),
            span { class: "mc-cell-name", "{group.name}" }
            span { class: "mc-bar", span { class: "mc-bar-fill", style: "width:{width:.0}%; background:{fill};" } }
        }
    }
}
