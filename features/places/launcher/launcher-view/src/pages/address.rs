//! The rig's addresses on a phone, half of the Rig tab: a universe at a
//! time as a map of its 512 channels (each fixture a run of cells, an
//! overlap red), the fixtures on it in address order, and the one picked
//! moved by steps, to the next free channel, or off the wire.

use dioxus::prelude::*;
use launcher_model::address::{AddressPress, Draft, PhonePatch, Slot, UNIVERSE};

use crate::icons::{I, Icon};

/// Which universe the page shows: a number, or the fixtures off the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Showing {
    Universe(u16),
    Unpatched,
}

/// The Address page.
#[component]
pub fn PhoneAddresses(patch: PhonePatch, press: Callback<AddressPress>) -> Element {
    let universes = patch.universes();
    let unpatched = patch.unpatched().len();
    let conflicts = patch.conflicts();
    let first = universes.first().map_or(Showing::Unpatched, |(universe, _)| Showing::Universe(*universe));
    let mut showing = use_signal(move || first);
    let mut picked = use_signal(|| None::<u32>);
    let now = match showing() {
        Showing::Universe(universe) if universes.iter().any(|(each, _)| *each == universe) => Showing::Universe(universe),
        Showing::Unpatched if unpatched > 0 => Showing::Unpatched,
        _ => first,
    };
    let total = patch.fixtures.len();
    let clashing = conflicts.len();
    rsx! {
        div { class: "ad-head", "data-address-fixtures": "{total}",
            div { class: "ad-head-words",
                span { class: "ad-head-big", "{total} fixtures" }
                span { class: "ad-head-small", if universes.len() == 1 { "1 universe · {patch.venue}" } else { "{universes.len()} universes · {patch.venue}" } }
            }
            span { class: if clashing == 0 { "ad-ok" } else { "ad-ok bad" }, "data-address-conflicts": "{clashing}",
                if clashing == 0 { "No overlaps" } else if clashing == 1 { "1 overlap" } else { "{clashing} overlaps" }
            }
        }
        div { class: "ad-unis",
            for (universe , count) in universes.iter().copied() {
                button { key: "{universe}", class: "ad-uni", "aria-pressed": if now == Showing::Universe(universe) { "true" } else { "false" }, "data-address-universe": "{universe}",
                    onclick: move |_| { showing.set(Showing::Universe(universe)); picked.set(None); },
                    "Universe {universe}"
                    span { class: "ad-uni-n", "{count}" }
                }
            }
            if unpatched > 0 {
                button { class: "ad-uni off", "aria-pressed": if now == Showing::Unpatched { "true" } else { "false" }, "data-address-universe": "off",
                    onclick: move |_| { showing.set(Showing::Unpatched); picked.set(None); },
                    "Off the wire"
                    span { class: "ad-uni-n", "{unpatched}" }
                }
            }
        }
        match now {
            Showing::Universe(universe) => rsx! {
                UniverseMap { patch: patch.clone(), universe, picked }
                FixtureRows { patch: patch.clone(), universe: Some(universe), picked, press }
            },
            Showing::Unpatched => rsx! {
                FixtureRows { patch: patch.clone(), universe: None, picked, press }
            },
        }
    }
}

/// A universe's 512 channels, 32 to a row: free dark, each fixture's run
/// in one of two tones (so neighbours part), its first channel brighter,
/// an overlap red, the picked fixture orange. A press picks the fixture.
#[component]
fn UniverseMap(patch: PhonePatch, universe: u16, picked: Signal<Option<u32>>) -> Element {
    let slots = patch.slots(universe);
    let order: Vec<u32> = patch.on(universe).into_iter().map(|(_, fixture)| fixture.chan).collect();
    let used = slots.iter().filter(|slot| **slot != Slot::Free).count();
    let chosen = picked();
    rsx! {
        div { class: "ad-map-head",
            span { class: "ad-map-words", "{used} of {UNIVERSE} channels used" }
        }
        div { class: "ad-map", "data-address-map": "{universe}",
            for (n , slot) in slots.into_iter().enumerate() {
                match slot {
                    Slot::Free => rsx! { span { key: "{n}", class: "ad-cell" } },
                    Slot::Clash => rsx! { span { key: "{n}", class: "ad-cell clash" } },
                    Slot::Taken { chan, first } => {
                        let tone = order.iter().position(|each| *each == chan).unwrap_or(0) % 2;
                        let class = match (chosen == Some(chan), first) {
                            (true, true) => "ad-cell pick first".to_owned(),
                            (true, false) => "ad-cell pick".to_owned(),
                            (false, true) => format!("ad-cell t{tone} first"),
                            (false, false) => format!("ad-cell t{tone}"),
                        };
                        rsx! { button { key: "{n}", class: "{class}", onclick: move |_| picked.set(Some(chan)) } }
                    }
                }
            }
        }
    }
}

/// The fixtures on `universe` (none: those off the wire), in address
/// order; the picked one opens its editor.
#[component]
fn FixtureRows(patch: PhonePatch, universe: Option<u16>, picked: Signal<Option<u32>>, press: Callback<AddressPress>) -> Element {
    let rows: Vec<(Option<u16>, launcher_model::address::PatchedFixture)> = match universe {
        Some(universe) => patch.on(universe).into_iter().map(|(start, fixture)| (Some(start), fixture.clone())).collect(),
        None => patch.unpatched().into_iter().map(|fixture| (None, fixture.clone())).collect(),
    };
    let chosen = picked();
    let count = rows.len();
    rsx! {
        div { class: "ad-rows", "data-address-rows": "{count}",
            for (start , fixture) in rows {
                div { key: "{fixture.chan}-{start:?}", class: if chosen == Some(fixture.chan) { "ad-fix on" } else { "ad-fix" },
                    button { class: "ad-row", "data-address-fixture": "{fixture.chan}",
                        onclick: move |_| picked.set(if chosen == Some(fixture.chan) { None } else { Some(fixture.chan) }),
                        span { class: "ad-range",
                            match start {
                                Some(start) => rsx! { "{start:03}–{fixture.end(start).min(UNIVERSE):03}" },
                                None => rsx! { "—" },
                            }
                        }
                        span { class: "ad-row-words",
                            span { class: "ad-row-name", "{fixture.name}" }
                            span { class: "ad-row-kind",
                                if fixture.lamps.is_empty() { "{fixture.kind} · {fixture.footprint} ch" } else { "{fixture.kind} · {fixture.footprint} ch · {fixture.lamps.len() + 1} lamps" }
                            }
                        }
                        span { class: "ad-chan", "{fixture.chan}" }
                    }
                    if chosen == Some(fixture.chan) {
                        Editor { key: "{fixture.chan}", patch: patch.clone(), chan: fixture.chan, press }
                    }
                }
            }
        }
    }
}

/// The picked fixture's address, moved by steps: universe, start (by one,
/// by ten, by its footprint), what it would overlap, and the presses that
/// put it there, at the next free channel, or off the wire.
#[component]
fn Editor(patch: PhonePatch, chan: u32, press: Callback<AddressPress>) -> Element {
    let Some(fixture) = patch.fixture(chan).cloned() else { return rsx! {} };
    let was = fixture.addresses.first().copied();
    let split = fixture.addresses.len() > 1;
    let footprint = fixture.footprint.max(1);
    let mut draft = use_signal(move || {
        let (universe, start) = was.unwrap_or((1, 1));
        Draft { universe, start }
    });
    let now = draft();
    let clashes = patch.clashes(chan, now.universe, now.start);
    let names: Vec<String> = clashes.iter().filter_map(|other| patch.fixture(*other)).map(|other| other.name.clone()).collect();
    let free = patch.next_free(chan, now.universe);
    let moved = was != Some((now.universe, now.start));
    let step = i32::from(footprint);
    rsx! {
        div { class: "ad-edit", "data-address-editor": "{chan}",
            if split {
                p { class: "ad-note", "Patched in {fixture.addresses.len()} parts, lamp by lamp: change it on the desktop." }
            } else {
                div { class: "ad-step-row",
                    span { class: "ad-step-label", "Universe" }
                    button { class: "ad-step", title: "Universe down", onclick: move |_| draft.set(draft().universe_by(-1)), "−" }
                    span { class: "ad-step-value", "{now.universe}" }
                    button { class: "ad-step", title: "Universe up", onclick: move |_| draft.set(draft().universe_by(1)), "+" }
                }
                div { class: "ad-step-row",
                    span { class: "ad-step-label", "Start" }
                    button { class: "ad-step wide", title: "Back by its footprint", onclick: move |_| draft.set(draft().start_by(-step, footprint)), "−{footprint}" }
                    button { class: "ad-step", title: "Back one", onclick: move |_| draft.set(draft().start_by(-1, footprint)), "−" }
                    span { class: "ad-step-value", "{now.start:03}" }
                    button { class: "ad-step", title: "On one", onclick: move |_| draft.set(draft().start_by(1, footprint)), "+" }
                    button { class: "ad-step wide", title: "On by its footprint", onclick: move |_| draft.set(draft().start_by(step, footprint)), "+{footprint}" }
                }
                div { class: if clashes.is_empty() { "ad-verdict" } else { "ad-verdict bad" }, "data-address-clashes": "{clashes.len()}",
                    span { class: "ad-verdict-dot" }
                    span { class: "ad-verdict-words",
                        if clashes.is_empty() {
                            "{now.universe}.{now.start:03} to {now.universe}.{fixture.end(now.start):03} is free"
                        } else {
                            "Overlaps {names.join(\", \")}"
                        }
                    }
                }
                div { class: "ad-acts",
                    button { class: "ad-act", disabled: free.is_none(), "data-address-press": "next-free",
                        onclick: move |_| if let Some(start) = free { draft.set(Draft { start, ..draft() }) },
                        Icon { name: I::Scan, size: 16 }
                        "Next free"
                    }
                    button { class: "ad-act main", disabled: !moved || !clashes.is_empty(), "data-address-press": "set",
                        onclick: move |_| press.call(AddressPress::Set { chan, universe: now.universe, start: now.start }),
                        if was.is_none() { "Patch here" } else { "Move here" }
                    }
                }
            }
            if let Some(crate::pages::desk::RigTest(mut testing)) = try_use_context::<crate::pages::desk::RigTest>() {
                button { class: "ad-test", "data-address-press": "test", onclick: move |_| testing.set(Some(chan)),
                    Icon { name: I::Bulb, size: 18 }
                    "Test"
                }
            }
            if was.is_some() {
                button { class: "ad-unpatch", "data-address-press": "unpatch", onclick: move |_| press.call(AddressPress::Unpatch { chan }), "Take it off the wire" }
            }
        }
    }
}
