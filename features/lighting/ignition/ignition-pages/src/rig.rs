//! Rig: every group and who has each part of it (the show, the auto mode,
//! a hand), every fixture's address, and what goes out on the wire.

use dioxus::prelude::*;
use dmx_out::{OutputStatus, Protocol, UniverseStatus};
use launcher_model::address::{AddressPress, Draft, PatchedFixture, PhonePatch, Slot, UNIVERSE};
use launcher_model::busk::BuskPress;
use launcher_model::desk::{DeskColumn, DeskPress, Family, Whose};
use launcher_model::live_fx::LightAsk;
use launcher_model::navigation::Tab;
use launcher_view::{FixtureTester, I, Icon, RigAddresses, RigTest};

use crate::groups::{Hands, NoDesk, value_of};
use crate::parts::{Guarded, Seg};
use crate::picture::lamp_colour;
use crate::shell::Output;

/// What a group's row has a place for.
const FAMILIES: [(Family, &str); 5] = [
    (Family::Level, "Level"),
    (Family::Colour, "Colour"),
    (Family::Position, "Pos"),
    (Family::Beam, "Beam"),
    (Family::Fx, "FX"),
];
/// How long taking a fixture off the wire is held, ms.
const UNPATCH_MS: f64 = 800.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Groups,
    Addresses,
    Outputs,
}

/// The page.
#[component]
pub fn RigPage(
    hands: Hands,
    on_light: Callback<LightAsk>,
    #[props(default)] patch: Option<PhonePatch>,
    on_address: Callback<AddressPress>,
    /// The fixture being tested, read by the app; none: not testing.
    #[props(default)]
    tested: Option<fixture_test::TestedFixture>,
    on_test: Callback<playback::PlaybackAction>,
    /// What each universe is doing on the wire.
    #[props(default)]
    wire: Option<ReadSignal<Option<OutputStatus>>>,
    output: Output,
    on_output: Callback<()>,
) -> Element {
    let own = use_signal(|| false);
    let mut addresses = try_use_context::<RigAddresses>().map_or(own, |shown| shown.0);
    let mut outputs = use_signal(|| false);
    let testing = try_use_context::<RigTest>().map(|RigTest(chan)| chan);
    if let (Some(mut testing), Some(fixture)) = (testing, tested)
        && testing().is_some()
    {
        return rsx! {
            div { class: "gn-scroll", FixtureTester { key: "{fixture.chan}", fixture, on_test, on_close: move |()| testing.set(None) } }
        };
    }
    let part = if outputs() {
        Part::Outputs
    } else if addresses() && patch.is_some() {
        Part::Addresses
    } else {
        Part::Groups
    };
    let mut options = vec![(Part::Groups, "Groups".to_owned())];
    if patch.is_some() {
        options.push((Part::Addresses, "Addresses".to_owned()));
    }
    options.push((Part::Outputs, "Outputs".to_owned()));
    rsx! {
        div { class: "gn-program", "data-rig": "{part:?}",
            div { class: "gn-pad-row",
                Seg { mark: "rig", options, on: part, pick: move |each| {
                    outputs.set(each == Part::Outputs);
                    addresses.set(each == Part::Addresses);
                } }
            }
            match part {
                Part::Groups => rsx! { Groups { hands, on_light } },
                Part::Addresses => rsx! { if let Some(patch) = patch { Addresses { patch, press: on_address } } },
                Part::Outputs => rsx! { Outputs { wire, output, on_output, patch } },
            }
        }
    }
}

/// Who has a column, as its cell shows it.
fn holder(column: &DeskColumn) -> &'static str {
    match (&column.whose, column.active) {
        (_, false) | (Whose::Show, _) => "show",
        (Whose::Auto, _) => "auto",
        (Whose::Hand(_), _) if column.locked => "locked",
        (Whose::Hand(_), _) => "you",
    }
}

/// Every group: its light now, and who has each part of it. A group opens
/// in the programmer; a part taken is given back by a press.
#[component]
fn Groups(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let desk = hands.desk.read();
    let mut picked = hands.picked;
    if desk.groups.is_empty() {
        return rsx! { NoDesk { press: hands.press } };
    }
    let taken = desk.taken();
    rsx! {
        div { class: "gn-own head",
            span { class: "gn-own-name", span { class: "gn-own-key you", "You" } span { class: "gn-own-key auto", "Auto" } }
            for (_ , word) in FAMILIES {
                span { key: "{word}", "{word}" }
            }
        }
        div { class: "gn-lines", "data-desk-taken": "{taken}",
            for (n , group) in desk.groups.iter().enumerate() {
                {
                    let level = group.level().unwrap_or(0.0).clamp(0.0, 1.0) * 100.0;
                    let fill = lamp_colour(&group.colour());
                    rsx! {
                        div { key: "{group.name}", class: "gn-own",
                            button { class: "gn-own-name", "data-rig-group": "{group.name}",
                                onclick: move |_| {
                                    picked.set(vec![n]);
                                    on_light.call(LightAsk::Open(Tab::LightMacros));
                                },
                                b { "{group.name}" }
                                span { class: "gn-own-bar", span { style: "width:{level:.0}%; background:{fill};" } }
                            }
                            for (family , word) in FAMILIES {
                                match group.column(family) {
                                    None => rsx! { span { key: "{word}", class: "gn-own-part none" } },
                                    Some(column) => {
                                        let (id, who) = (column.id, holder(column));
                                        let value = value_of(group, family);
                                        rsx! {
                                            button { key: "{word}", class: "gn-own-part {who}", disabled: who == "show", title: if who == "show" { "The show's" } else { "Give it back to the show" }, "data-rig-part-of": "{group.name}/{word}", "data-whose": who,
                                                onclick: move |_| if who != "show" { hands.press.call(DeskPress::Release { column: id }) },
                                                if family == Family::Colour && !value.is_empty() {
                                                    span { class: "gn-own-swatch", style: "background:{fill};" }
                                                } else {
                                                    span { class: "gn-own-value", {value.trim_end_matches('%')} }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        div { class: "gn-foot-row",
            button { class: "gn-key wide", disabled: taken == 0, "data-desk-press": "release-all", onclick: move |_| if taken > 0 { hands.send.call(BuskPress::BackToSong) }, if taken == 0 { "Show has it all" } else { "Give back all {taken}" } }
            button { class: "gn-key wide", "data-desk-press": "refresh", onclick: move |_| hands.press.call(DeskPress::RefreshDesk), Icon { name: I::Scan, size: 18 } "Read the rig" }
        }
    }
}

/// A universe's fixtures, and how many of its channels they take.
fn load_of(patch: &PhonePatch, universe: u16) -> (usize, usize) {
    (
        patch.on(universe).len(),
        patch.slots(universe).iter().filter(|slot| !matches!(slot, Slot::Free)).count(),
    )
}

fn wire_words(universe: &UniverseStatus) -> (bool, String) {
    let by: Vec<&str> = universe
        .protocols
        .iter()
        .map(|protocol| match protocol {
            Protocol::Sacn => "sACN",
            Protocol::Artnet => "Art-Net",
            Protocol::Usb => "USB",
        })
        .collect();
    match &universe.usb {
        Some(usb) if !usb.connected => (false, "USB unplugged".to_owned()),
        _ if by.is_empty() => (false, "Not open".to_owned()),
        _ => (true, by.join(", ")),
    }
}

/// What goes out: each universe and how, what's wrong, and the output held
/// or live.
#[component]
fn Outputs(
    wire: Option<ReadSignal<Option<OutputStatus>>>,
    output: Output,
    on_output: Callback<()>,
    #[props(default)] patch: Option<PhonePatch>,
) -> Element {
    let status = wire.and_then(|wire| wire()).unwrap_or_default();
    let held = output == Output::Blind;
    let head = match &output {
        Output::Live => "Going out",
        Output::Blind => "Held",
        Output::Off => "Nothing goes out",
        Output::Fault(_) => "Fault",
        Output::Linked => "The lights machine sends",
        Output::Linking => "Linking",
        Output::Lost(_) => "No link",
    };
    // Another machine's output is held there.
    let here = !matches!(output, Output::Linked | Output::Linking | Output::Lost(_));
    rsx! {
        div { class: "gn-wire {output.class()}", "data-rig-output": output.class(),
            span { class: "gn-lamp on" }
            b { "{head}" }
            if here {
                button { class: "gn-key", "aria-pressed": "{held}", "data-rig-press": "hold-output", onclick: move |_| on_output.call(()), if held { "Go live" } else { "Hold" } }
            }
        }
        div { class: "gn-lines", "data-rig-universes": "{status.universes.len()}",
            for why in status.errors.iter() {
                div { key: "{why}", class: "gn-line fault", "data-rig-fault": "{why}", b { "{why}" } }
            }
            for universe in status.universes.iter() {
                {
                    let (well, how) = wire_words(universe);
                    let (fixtures, used) = patch.as_ref().map_or((0, 0), |patch| load_of(patch, universe.universe));
                    let lamp = if !well { "#e5484d" } else if status.enabled { "#46c46a" } else { "#7c818b" };
                    rsx! {
                        div { key: "{universe.universe}", class: if well { "gn-universe" } else { "gn-universe bad" }, "data-rig-universe": "{universe.universe}",
                            span { class: "gn-lamp on", style: "--c:{lamp};" }
                            div { class: "gn-universe-words",
                                span { b { "Universe {universe.universe}" } i { "{how}" } }
                                if patch.is_some() {
                                    span { class: "gn-universe-load", span { style: "width:{used as f64 / 5.12:.1}%;" } }
                                    span { i { if fixtures == 1 { "1 fixture" } else { "{fixtures} fixtures" } } i { "{used} of 512" } }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The fixtures by universe: its 512 channels drawn, its fixtures under
/// them, the one picked open to move.
#[component]
fn Addresses(patch: PhonePatch, press: Callback<AddressPress>) -> Element {
    let universes = patch.universes();
    let off = patch.unpatched().len();
    // A universe, or those off the wire.
    let first = universes.first().map(|(universe, _)| *universe);
    let mut showing = use_signal(|| first);
    let mut picked = use_signal(|| None::<u32>);
    let now = showing()
        .filter(|now| universes.iter().any(|(each, _)| each == now))
        .or_else(|| if off > 0 && showing().is_none() { None } else { first });
    let conflicts = patch.conflicts().len();
    let rows: Vec<(Option<u16>, PatchedFixture)> = match now {
        Some(universe) => patch
            .on(universe)
            .into_iter()
            .map(|(start, fixture)| (Some(start), fixture.clone()))
            .collect(),
        None => patch.unpatched().into_iter().map(|fixture| (None, fixture.clone())).collect(),
    };
    let count = rows.len();
    rsx! {
        div { class: "gn-chips", "data-address-fixtures": "{patch.fixtures.len()}", "data-address-conflicts": "{conflicts}",
            for (universe , count) in universes.iter().copied() {
                button { key: "{universe}", class: "gn-chip", "aria-pressed": "{now == Some(universe)}", "data-address-universe": "{universe}", onclick: move |_| { showing.set(Some(universe)); picked.set(None); }, "Universe {universe}  ·  {count}" }
            }
            if off > 0 {
                button { class: "gn-chip", "aria-pressed": "{now.is_none()}", "data-address-universe": "off", onclick: move |_| { showing.set(None); picked.set(None); }, "No address  ·  {off}" }
            }
        }
        if patch.fixtures.is_empty() {
            div { class: "gn-empty", b { "No fixtures" } }
        }
        if let Some(universe) = now {
            Channels { patch: patch.clone(), universe, picked }
        }
        if conflicts > 0 {
            div { class: "gn-line fault", b { if conflicts == 1 { "1 overlap" } else { "{conflicts} overlaps" } } }
        }
        div { class: "gn-lines", "data-address-rows": "{count}",
            for (start , fixture) in rows {
                {
                    let chan = fixture.chan;
                    let open = picked() == Some(chan);
                    let range = start.map_or_else(|| "—".to_owned(), |start| format!("{start:03}–{:03}", fixture.end(start).min(UNIVERSE)));
                    rsx! {
                        button { key: "{chan}-{start:?}", class: if open { "gn-line on" } else { "gn-line" }, "data-address-fixture": "{chan}", onclick: move |_| picked.set((!open).then_some(chan)),
                            span { class: "gn-line-range", "{range}" }
                            b { "{fixture.name}" }
                            i { "{fixture.kind}" }
                        }
                        if open {
                            Mover { key: "{chan}", patch: patch.clone(), chan, press }
                        }
                    }
                }
            }
        }
    }
}

/// A universe's channels, 64 to a row: free, taken in two tones by turns,
/// overlapping, the fixture picked.
#[component]
fn Channels(patch: PhonePatch, universe: u16, picked: Signal<Option<u32>>) -> Element {
    let order: Vec<u32> = patch.on(universe).into_iter().map(|(_, fixture)| fixture.chan).collect();
    let chosen = picked();
    // Runs of the same thing, so a universe is a few dozen boxes, not 512.
    let mut runs: Vec<(Slot, Option<u32>, usize)> = Vec::new();
    for (n, slot) in patch.slots(universe).into_iter().enumerate() {
        let who = if let Slot::Taken { chan, .. } = slot { Some(chan) } else { None };
        let starts = n % 64 == 0;
        match runs.last_mut() {
            Some((last, chan, count)) if !starts && *chan == who && (who.is_some() || *last == slot) => *count += 1,
            _ => runs.push((slot, who, 1)),
        }
    }
    rsx! {
        div { class: "gn-channels", "data-address-map": "{universe}",
            for (n , (slot , who , count)) in runs.into_iter().enumerate() {
                span { key: "{n}", style: "width:{count as f64 / 0.64}%;",
                    class: match (slot, who) {
                        (Slot::Clash, _) => "clash",
                        (_, Some(chan)) if chosen == Some(chan) => "pick",
                        (_, Some(chan)) if order.iter().position(|each| *each == chan).unwrap_or(0) % 2 == 0 => "taken",
                        (_, Some(_)) => "taken other",
                        _ => "",
                    },
                }
            }
        }
    }
}

/// The picked fixture's address, moved by steps; what it would overlap.
#[component]
fn Mover(patch: PhonePatch, chan: u32, press: Callback<AddressPress>) -> Element {
    let testing = try_use_context::<RigTest>();
    let Some(fixture) = patch.fixture(chan).cloned() else {
        return rsx! {};
    };
    let was = fixture.addresses.first().copied();
    let footprint = fixture.footprint.max(1);
    let mut draft = use_signal(|| {
        let (universe, start) = was.unwrap_or((1, 1));
        Draft { universe, start }
    });
    let now = draft();
    let over: Vec<String> = patch
        .clashes(chan, now.universe, now.start)
        .iter()
        .filter_map(|other| patch.fixture(*other))
        .map(|other| other.name.clone())
        .collect();
    let free = patch.next_free(chan, now.universe);
    let moved = was != Some((now.universe, now.start));
    let settable = moved && over.is_empty();
    let by = i32::from(footprint);
    rsx! {
        div { class: "gn-mover", "data-address-editor": "{chan}",
            if fixture.addresses.len() > 1 {
                b { "Patched lamp by lamp: move it on the desktop" }
            } else {
                div { class: "gn-mover-row",
                    span { class: "gn-k", "Universe" }
                    button { class: "gn-key", title: "Universe down", onclick: move |_| draft.set(draft().universe_by(-1)), "−" }
                    b { "{now.universe}" }
                    button { class: "gn-key", title: "Universe up", onclick: move |_| draft.set(draft().universe_by(1)), "+" }
                }
                div { class: "gn-mover-row",
                    span { class: "gn-k", "Start" }
                    button { class: "gn-key", title: "Back by its footprint", onclick: move |_| draft.set(draft().start_by(-by, footprint)), "−{footprint}" }
                    button { class: "gn-key", title: "Back one", onclick: move |_| draft.set(draft().start_by(-1, footprint)), "−" }
                    b { "{now.start:03}" }
                    button { class: "gn-key", title: "On one", onclick: move |_| draft.set(draft().start_by(1, footprint)), "+" }
                    button { class: "gn-key", title: "On by its footprint", onclick: move |_| draft.set(draft().start_by(by, footprint)), "+{footprint}" }
                }
                div { class: if over.is_empty() { "gn-mover-says" } else { "gn-mover-says bad" }, "data-address-clashes": "{over.len()}",
                    if over.is_empty() { "{now.universe}.{now.start:03}–{fixture.end(now.start):03} is free" } else { "Overlaps {over.join(\", \")}" }
                }
                div { class: "gn-mover-row",
                    button { class: "gn-key wide", disabled: free.is_none(), "data-address-press": "next-free", onclick: move |_| if let Some(start) = free { draft.set(Draft { start, ..draft() }) }, "Next free" }
                    button { class: "gn-key wide on", disabled: !settable, "data-address-press": "set", onclick: move |_| if settable { press.call(AddressPress::Set { chan, universe: now.universe, start: now.start }) }, if was.is_none() { "Patch" } else { "Move" } }
                }
            }
            div { class: "gn-mover-row",
                if let Some(RigTest(mut testing)) = testing {
                    button { class: "gn-key wide", "data-address-press": "test", onclick: move |_| testing.set(Some(chan)), Icon { name: I::Bulb, size: 18 } "Test" }
                }
                if was.is_some() {
                    Guarded { class: "gn-key wide danger", ms: UNPATCH_MS, hint: "Hold to take it off the wire", title: "Hold to take it off the wire", "data-address-press": "unpatch", on_fire: move |()| press.call(AddressPress::Unpatch { chan }), "Unpatch" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_universe_says_how_it_goes_out_or_why_not() {
        let mut universe = UniverseStatus {
            universe: 1,
            protocols: vec![Protocol::Sacn, Protocol::Artnet],
            sent: 9,
            usb: None,
        };
        assert_eq!(wire_words(&universe), (true, "sACN, Art-Net".to_owned()));
        universe.protocols.clear();
        assert_eq!(wire_words(&universe), (false, "Not open".to_owned()));
        universe.usb = Some(dmx_out::UsbStatus::default());
        assert_eq!(wire_words(&universe), (false, "USB unplugged".to_owned()));
    }
}
