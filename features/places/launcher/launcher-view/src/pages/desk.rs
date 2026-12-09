//! Ignition's Looks, FX and Rig tabs on a phone, as a programmer works a
//! desk: pick the groups (tiles showing each one's live colour and level,
//! as many as wanted), then paint them (a level, a colour, a position, a
//! beam, an effect, a hit) from a grid big enough for a thumb. What's
//! picked stays picked from Looks to FX. A strip says who has what's being
//! painted (the show, the auto mode, a hand), holds a hand's choice past
//! the show's next clip when locked, and gives it back. Under the stage's
//! feed, so a press is seen as it's pressed.

use dioxus::prelude::*;
use launcher_model::desk::{DeskEntry, DeskGroup, DeskParam, DeskPress, Family, Hold, PhoneDesk};
use launcher_model::live_fx::LightAsk;

use crate::icons::{I, Icon};

/// The rates an effect runs at against the tempo.
const RATES: [(f32, &str); 5] = [(0.25, "¼"), (0.5, "½"), (1.0, "1×"), (2.0, "2×"), (4.0, "4×")];
/// How an effect spreads across the group, degrees.
const SPREADS: [(f32, &str); 4] = [(0.0, "Together"), (90.0, "Chase"), (180.0, "Odd/even"), (360.0, "Fan")];
/// The steps of a level or a size.
const STEPS: u8 = 10;
/// What the FX tab paints.
const FX: [Family; 2] = [Family::Fx, Family::Hit];

/// The groups picked on the phone's desk, shared by its Looks and FX tabs
/// (indexes into [`PhoneDesk::groups`]).
#[derive(Clone, Copy)]
pub struct Picked(pub Signal<Vec<usize>>);

/// The picked groups: the shared ones when the launcher keeps them, else
/// this page's own.
fn use_picked() -> Signal<Vec<usize>> {
    let own = use_signal(|| vec![0]);
    try_use_context::<Picked>().map_or(own, |picked| picked.0)
}

/// A desk with no columns: the one press that makes it.
#[component]
pub(crate) fn NoDesk(press: Callback<DeskPress>) -> Element {
    rsx! {
        div { class: "dk-none", "data-desk": "none",
            Icon { name: I::Sliders, size: 28 }
            p { class: "dk-none-words", "This show has no desk yet. Make one from the rig: every group's level, colour, position, beam, effects and hits, from the show's palettes." }
            button { class: "dk-make", "data-desk-press": "make", onclick: move |_| press.call(DeskPress::MakeDesk), "Make the desk from the rig" }
        }
    }
}

/// The FX tab: what's running (each stopped or nudged: rate, size,
/// spread), then the picked groups' effects, from the show's desk or the
/// effect library (a library effect a group's column hasn't is added to
/// it, one undo step), and their hits. A selection is state: it lands as
/// GO MODE says.
#[component]
pub fn PhoneFx(desk: PhoneDesk, press: Callback<DeskPress>, on_light: Callback<LightAsk>) -> Element {
    let picked = use_picked();
    let family = use_signal(|| Family::Fx);
    let mut source = use_signal(|| false);
    let busk = crate::pages::live::use_busk();
    let gate = use_callback(move |presses: Vec<DeskPress>| {
        let mut busk = busk;
        let drives = busk.write().press(launcher_model::busk::BuskPress::Change { change: launcher_model::busk::Change::Desk(presses), at: crate::pages::live::now_ms() });
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    });
    if desk.groups.is_empty() {
        return rsx! { NoDesk { press } };
    }
    let of = groups_with(&desk, &FX);
    let chosen = picked();
    rsx! {
        Running { desk: desk.clone(), press }
        Picker { desk: desk.clone(), of, picked }
        div { class: "dk-seg", role: "tablist",
            button { class: "dk-seg-btn", "aria-selected": if source() { "false" } else { "true" }, "data-fx-source": "show", onclick: move |_| source.set(false), "The show's" }
            button { class: "dk-seg-btn", "aria-selected": if source() { "true" } else { "false" }, "data-fx-source": "library", onclick: move |_| source.set(true), "Library" }
        }
        if source() {
            Library { desk: desk.clone(), chosen, on_light }
        } else {
            Paint { desk, picked: picked(), families: FX.to_vec(), family, press, gate: Some(gate) }
        }
    }
}

/// Every effect running: its group and name, stopped, or nudged.
#[component]
fn Running(desk: PhoneDesk, press: Callback<DeskPress>) -> Element {
    let running = desk.running();
    let count = running.len();
    if running.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "fx-running", "data-fx-running": "{count}",
            span { class: "lk-label", "Running" }
            for each in running {
                div { key: "{each.column}", class: "fx-run",
                    div { class: "fx-run-head",
                        span { class: "fx-run-lamp" }
                        span { class: "fx-run-name", "{each.name}" }
                        span { class: "fx-run-group", "{each.group}" }
                        button { class: "fx-stop", "data-fx-stop": "{each.group}", onclick: move |_| press.call(DeskPress::Release { column: each.column }), Icon { name: I::X, size: 16 } }
                    }
                    div { class: "fx-nudges",
                        Nudge { word: "Rate", shown: format!("{:.2}×", each.rate), down: DeskPress::Param { column: each.column, param: DeskParam::Rate, value: (each.rate / 2.0).max(0.125) }, up: DeskPress::Param { column: each.column, param: DeskParam::Rate, value: (each.rate * 2.0).min(8.0) }, press }
                        Nudge { word: "Size", shown: format!("{:.0}%", each.size * 100.0), down: DeskPress::Param { column: each.column, param: DeskParam::Size, value: (each.size - 0.1).max(0.0) }, up: DeskPress::Param { column: each.column, param: DeskParam::Size, value: (each.size + 0.1).min(1.0) }, press }
                        Nudge { word: "Spread", shown: format!("{:.0}°", each.phase), down: DeskPress::Param { column: each.column, param: DeskParam::Phase, value: (each.phase - 45.0).max(0.0) }, up: DeskPress::Param { column: each.column, param: DeskParam::Phase, value: (each.phase + 45.0).min(360.0) }, press }
                    }
                }
            }
        }
    }
}

/// A parameter nudged down or up.
#[component]
fn Nudge(word: &'static str, shown: String, down: DeskPress, up: DeskPress, press: Callback<DeskPress>) -> Element {
    rsx! {
        div { class: "fx-nudge",
            button { class: "fx-nudge-b", onclick: move |_| press.call(down), Icon { name: I::ChevLeft, size: 16 } }
            span { class: "fx-nudge-words", span { class: "fx-nudge-word", "{word}" } span { class: "fx-nudge-value", "{shown}" } }
            button { class: "fx-nudge-b", onclick: move |_| press.call(up), Icon { name: I::ChevRight, size: 16 } }
        }
    }
}

/// The effect library: each effect and its tags (edited by typing), run
/// on the picked groups.
#[component]
fn Library(desk: PhoneDesk, chosen: Vec<usize>, on_light: Callback<LightAsk>) -> Element {
    let mut tagging = use_signal(|| None::<String>);
    rsx! {
        div { class: "fx-library", "data-fx-library": "{desk.library.len()}",
            if desk.library.is_empty() {
                p { class: "lk-none", "The effect library is empty here." }
            }
            for (effect , tags) in desk.library.clone() {
                div { key: "{effect}", class: "fx-lib",
                    button { class: "fx-lib-run", disabled: chosen.is_empty(), "data-fx-effect": "{effect}",
                        onclick: { let (desk, chosen, effect) = (desk.clone(), chosen.clone(), effect.clone()); move |_| on_light.call(LightAsk::Fx(desk.library_run(&chosen, &effect))) },
                        span { class: "fx-lib-name", "{effect}" }
                        span { class: "fx-lib-tags", {tags.join(" · ")} }
                    }
                    if tagging().as_deref() == Some(effect.as_str()) {
                        input { class: "lk-input", value: tags.join(", "),
                            onchange: { let effect = effect.clone(); move |event: FormEvent| {
                                tagging.set(None);
                                on_light.call(LightAsk::Tags { item: launcher_model::live_fx::FxItem::Effect(effect.clone()), tags: launcher_model::live_fx::tags_typed(&event.value()) });
                            } },
                        }
                    } else {
                        button { class: "lk-edit", title: "Tags", onclick: { let effect = effect.clone(); move |_| tagging.set(Some(effect.clone())) }, Icon { name: I::Tag, size: 16 } }
                    }
                }
            }
        }
    }
}

/// The groups with a column of one of `families`.
fn groups_with(desk: &PhoneDesk, families: &[Family]) -> Vec<usize> {
    (0..desk.groups.len()).filter(|n| families.iter().any(|family| desk.groups[*n].column(*family).is_some())).collect()
}

/// The group picker: the families of groups across the top, the groups as
/// tiles (each lit with its live colour and level), a tap picks or unpicks.
#[component]
fn Picker(desk: PhoneDesk, of: Vec<usize>, picked: Signal<Vec<usize>>) -> Element {
    let mut cluster = use_signal(|| 0usize);
    let clusters = desk.clusters(&of);
    let at = cluster().min(clusters.len().saturating_sub(1));
    let members = clusters.get(at).map(|each| each.members.clone()).unwrap_or_default();
    let count = picked.read().iter().filter(|n| of.contains(n)).count();
    let everything = members.clone();
    rsx! {
        div { class: "dk-pick", "data-desk-picker": "{of.len()}",
            div { class: "dk-pick-head",
                span { class: "dk-pick-count", if count == 0 { "Pick groups" } else if count == 1 { "1 group" } else { "{count} groups" } }
                button { class: "dk-pick-act", "data-desk-pick": "all", onclick: move |_| picked.set(everything.clone()), "All" }
                button { class: "dk-pick-act", "data-desk-pick": "none", disabled: count == 0, onclick: move |_| picked.set(Vec::new()), "Clear" }
            }
            if clusters.len() > 1 {
                div { class: "dk-clusters",
                    for (n , each) in clusters.iter().enumerate() {
                        button { key: "{each.name}", class: "dk-cluster", "aria-pressed": if n == at { "true" } else { "false" }, "data-desk-cluster": "{each.name}",
                            onclick: move |_| cluster.set(n),
                            "{each.name}"
                            span { class: "dk-cluster-n", "{each.members.len()}" }
                        }
                    }
                }
            }
            div { class: "dk-tiles",
                for n in members {
                    GroupTile { key: "{n}", group: desk.groups[n].clone(), on: picked.read().contains(&n),
                        onclick: move |_| {
                            let mut now = picked.write();
                            match now.iter().position(|each| *each == n) {
                                Some(at) => { now.remove(at); }
                                None => now.push(n),
                            }
                        },
                    }
                }
            }
        }
    }
}

/// A group as a tile: its name, a bar lit with its live colour as far as
/// its level, a dot when a hand has some of it.
#[component]
fn GroupTile(group: DeskGroup, on: bool, onclick: Option<EventHandler<MouseEvent>>) -> Element {
    let colour = group.colour();
    let level = group.level();
    let width = level.map_or(0.0, |level| (level * 100.0).clamp(0.0, 100.0));
    let fill = if colour.is_empty() { "#d8d8de".to_owned() } else { gradient(&colour) };
    let taken = group.taken();
    rsx! {
        button { class: "dk-tile", "aria-pressed": if on { "true" } else { "false" }, "data-desk-group": "{group.name}",
            onclick: move |event| if let Some(handler) = onclick { handler.call(event) },
            span { class: "dk-tile-name", "{group.name}" }
            if taken {
                span { class: "dk-tile-taken" }
            }
            span { class: "dk-tile-bar",
                span { class: "dk-tile-fill", style: "width:{width:.0}%; background:{fill};" }
            }
        }
    }
}

/// What the picked groups are painted with: a family at a time, who has
/// it, and its palettes.
#[component]
fn Paint(desk: PhoneDesk, picked: Vec<usize>, families: Vec<Family>, family: Signal<Family>, press: Callback<DeskPress>, #[props(default)] gate: Option<Callback<Vec<DeskPress>>>) -> Element {
    let offered = desk.families(&picked, &families);
    let Some(&first) = offered.first() else {
        return rsx! {
            div { class: "dk-empty", "data-desk-paint": "none",
                Icon { name: I::Bulb, size: 22 }
                span { "Pick a group to paint it." }
            }
        };
    };
    let now = if offered.contains(&family()) { family() } else { first };
    let columns = desk.columns(&picked, now);
    let hold = Hold::of(&columns);
    let ids: Vec<u32> = columns.iter().map(|column| column.id).collect();
    let entries = desk.entries(&picked, now);
    let at = |param: fn(&launcher_model::desk::DeskColumn) -> f32| columns.first().map_or(0.0, |column| param(column));
    let (level, rate, size, phase) = (at(|c| c.level), at(|c| c.rate), at(|c| c.size), at(|c| c.phase));
    let each = move |make: &dyn Fn(u32) -> DeskPress, ids: &[u32]| {
        for id in ids {
            press.call(make(*id));
        }
    };
    // Each palette's presses, to each picked group's own column (the same
    // palette has a different number in each).
    let rows: Vec<(DeskEntry, Vec<DeskPress>, Vec<DeskPress>, Vec<DeskPress>)> = entries
        .into_iter()
        .map(|entry| {
            let select = desk.press_entry(&picked, now, &entry.name, |column, entry| DeskPress::Select { column, entry });
            let down = desk.press_entry(&picked, now, &entry.name, |column, entry| DeskPress::Flash { column, entry, down: true });
            let up = desk.press_entry(&picked, now, &entry.name, |column, entry| DeskPress::Flash { column, entry, down: false });
            (entry, select, down, up)
        })
        .collect();
    // A selection lands as GO MODE says when gated; the rest at once.
    let send = move |all: &[DeskPress]| match gate {
        Some(gate) if all.iter().all(|one| matches!(one, DeskPress::Select { .. })) => gate.call(all.to_vec()),
        _ => {
            for one in all {
                press.call(*one);
            }
        }
    };
    let (lock_ids, back_ids, level_ids, rate_ids, spread_ids, size_ids, fx_level_ids) =
        (ids.clone(), ids.clone(), ids.clone(), ids.clone(), ids.clone(), ids.clone(), ids.clone());
    let locked = hold == Hold::Locked;
    rsx! {
        div { class: "dk-paint", "data-desk-family": "{now.name()}",
            if offered.len() > 1 {
                div { class: "dk-seg", role: "tablist",
                    for each_family in offered.iter().copied() {
                        button { key: "{each_family.name()}", class: "dk-seg-btn", role: "tab", "aria-selected": if each_family == now { "true" } else { "false" },
                            onclick: move |_| family.set(each_family),
                            "{each_family.name()}"
                        }
                    }
                }
            }
            div { class: "dk-hold", "data-desk-hold": "{hold:?}",
                span { class: match hold { Hold::Show => "dk-hold-dot", Hold::Auto => "dk-hold-dot auto", _ => "dk-hold-dot you" } }
                span { class: "dk-hold-words",
                    match hold {
                        Hold::Show => "The show has it",
                        Hold::Auto => "Auto has it",
                        Hold::Yours => "Yours until the next clip",
                        Hold::Locked => "Yours, locked",
                    }
                }
                if hold != Hold::Show {
                    button { class: "dk-hold-btn", "aria-pressed": if locked { "true" } else { "false" }, title: "Hold it past the show's next clips", "data-desk-press": "lock",
                        onclick: move |_| each(&|column| DeskPress::Lock { column, on: !locked }, &lock_ids),
                        Icon { name: I::Pin, size: 16 }
                        if locked { "Locked" } else { "Lock" }
                    }
                    button { class: "dk-hold-btn back", "data-desk-press": "release",
                        onclick: move |_| each(&|column| DeskPress::Release { column }, &back_ids),
                        "Give back"
                    }
                }
            }
            match now {
                Family::Colour => rsx! {
                    div { class: "dk-colours",
                        for (entry , select , _ , _) in rows {
                            ColourChip { key: "{entry.id}", entry: entry.clone(), onclick: move |_| send(&select) }
                        }
                    }
                },
                Family::Level => rsx! {
                    div { class: "dk-levels",
                        for (entry , select , _ , _) in rows {
                            LevelChip { key: "{entry.id}", entry: entry.clone(), onclick: move |_| send(&select) }
                        }
                    }
                    Steps { label: "Master", value: level, press: move |value| each(&|column| DeskPress::Param { column, param: DeskParam::Level, value }, &level_ids) }
                },
                Family::Hit => rsx! {
                    div { class: "dk-pads",
                        for (entry , _ , down , up) in rows {
                            button { key: "{entry.id}", class: "dk-pad", "aria-pressed": if entry.held { "true" } else { "false" }, "data-desk-entry": "{entry.name}",
                                style: "--c:{entry.swatch.first().cloned().unwrap_or_else(|| \"#ededf0\".to_owned())};",
                                onpointerdown: move |_| send(&down),
                                onpointerup: { let up = up.clone(); move |_| send(&up) },
                                onpointerleave: move |_| if entry.held { send(&up) },
                                span { class: "dk-pad-lamp" }
                                span { class: "dk-pad-name", "{entry.name}" }
                            }
                        }
                    }
                },
                _ => rsx! {
                    div { class: "dk-choicegrid",
                        for (entry , select , _ , _) in rows {
                            button { key: "{entry.id}", class: "dk-choicetile", "aria-pressed": if entry.live { "true" } else { "false" }, "data-desk-entry": "{entry.name}",
                                onclick: move |_| send(&select),
                                if entry.live {
                                    Icon { name: I::Check, size: 16 }
                                }
                                "{entry.name}"
                            }
                        }
                    }
                    if now == Family::Fx {
                        Choices { label: "Rate", options: RATES.to_vec(), value: rate,
                            press: move |value| each(&|column| DeskPress::Param { column, param: DeskParam::Rate, value }, &rate_ids) }
                        Choices { label: "Spread", options: SPREADS.to_vec(), value: phase,
                            press: move |value| each(&|column| DeskPress::Param { column, param: DeskParam::Phase, value }, &spread_ids) }
                        Steps { label: "Size", value: size, press: move |value| each(&|column| DeskPress::Param { column, param: DeskParam::Size, value }, &size_ids) }
                        Steps { label: "Level", value: level, press: move |value| each(&|column| DeskPress::Param { column, param: DeskParam::Level, value }, &fx_level_ids) }
                    }
                },
            }
        }
    }
}

/// A colour palette as a chip a thumb can hit, ringed when it's live on
/// every picked group.
#[component]
fn ColourChip(entry: DeskEntry, onclick: EventHandler<MouseEvent>) -> Element {
    rsx! {
        button { class: "dk-colour", "aria-pressed": if entry.live { "true" } else { "false" }, "data-desk-entry": "{entry.name}", onclick: move |event| onclick.call(event),
            span { class: if entry.off { "dk-colour-chip off" } else { "dk-colour-chip" }, style: "background:{gradient(&entry.swatch)};" }
            span { class: "dk-colour-name", "{entry.name}" }
        }
    }
}

/// A level palette as a tile with a meter of how bright it sets.
#[component]
fn LevelChip(entry: DeskEntry, onclick: EventHandler<MouseEvent>) -> Element {
    let level = if entry.off { 0.0 } else { entry.level.unwrap_or(1.0) };
    let pct = (level * 100.0).round();
    rsx! {
        button { class: "dk-level", "aria-pressed": if entry.live { "true" } else { "false" }, "data-desk-entry": "{entry.name}", onclick: move |event| onclick.call(event),
            span { class: "dk-level-meter",
                span { class: "dk-level-fill", style: "height:{pct}%;" }
            }
            span { class: "dk-level-words",
                span { class: "dk-level-name", "{entry.name}" }
                span { class: "dk-level-pct", if entry.off { "Out" } else { "{pct}%" } }
            }
        }
    }
}

/// A row of choices, the one nearest `value` on.
#[component]
fn Choices(label: &'static str, options: Vec<(f32, &'static str)>, value: f32, press: EventHandler<f32>) -> Element {
    rsx! {
        div { class: "dk-param",
            span { class: "dk-param-label", "{label}" }
            div { class: "dk-choices",
                for (option , word) in options {
                    button { key: "{word}", class: "dk-choice", "aria-pressed": if (value - option).abs() < 1e-3 { "true" } else { "false" },
                        onclick: move |_| press.call(option),
                        "{word}"
                    }
                }
            }
        }
    }
}

/// Whether the Rig tab shows the addresses (else the desk), kept by the
/// launcher so it stays as it was.
#[derive(Clone, Copy)]
pub struct RigAddresses(pub Signal<bool>);

/// The fixture the Rig tab tests (the Address editor's Test), kept by the
/// app so it can light the stage's feed close on it; none: not testing.
#[derive(Clone, Copy)]
pub struct RigTest(pub Signal<Option<u32>>);

/// The Rig tab, in two halves: the desk (the whole rig lit as it is, what's
/// taken from the show, where the lights go) and every fixture's address.
#[component]
pub fn PhoneRig(
    desk: PhoneDesk,
    press: Callback<DeskPress>,
    outputs: Vec<(String, bool)>,
    #[props(default)] patch: Option<launcher_model::address::PhonePatch>,
    #[props(default)] on_address: Option<EventHandler<launcher_model::address::AddressPress>>,
    /// The fixture being tested, read by the app; none: not testing.
    #[props(default)]
    tested: Option<fixture_test::TestedFixture>,
    /// Told each press of the tester (a test held, a release).
    #[props(default)]
    on_test: Option<EventHandler<playback::PlaybackAction>>,
) -> Element {
    let own = use_signal(|| false);
    let test_press = use_callback(move |press| {
        if let Some(on_test) = on_test {
            on_test.call(press);
        }
    });
    let testing = try_use_context::<RigTest>().map(|RigTest(chan)| chan);
    if let (Some(mut testing), Some(fixture)) = (testing, tested)
        && testing().is_some()
    {
        return rsx! {
            crate::pages::fixture_test::FixtureTester { key: "{fixture.chan}", fixture, on_test: test_press, on_close: move |()| testing.set(None) }
        };
    }
    let mut addresses = try_use_context::<RigAddresses>().map_or(own, |shown| shown.0);
    let address_press = use_callback(move |one| {
        if let Some(on_address) = on_address {
            on_address.call(one);
        }
    });
    let Some(patch) = patch else {
        return rsx! { RigDesk { desk, press, outputs } };
    };
    let on = addresses();
    rsx! {
        div { class: "dk-seg", role: "tablist",
            button { class: "dk-seg-btn", role: "tab", "aria-selected": if on { "false" } else { "true" }, "data-rig-part": "desk", onclick: move |_| addresses.set(false), "Desk" }
            button { class: "dk-seg-btn", role: "tab", "aria-selected": if on { "true" } else { "false" }, "data-rig-part": "addresses", onclick: move |_| addresses.set(true), "Addresses" }
        }
        if on {
            crate::pages::address::PhoneAddresses { patch, press: address_press }
        } else {
            RigDesk { desk, press, outputs }
        }
    }
}

/// The Rig tab's desk half.
#[component]
fn RigDesk(desk: PhoneDesk, press: Callback<DeskPress>, outputs: Vec<(String, bool)>) -> Element {
    let taken = desk.taken();
    let columns: usize = desk.groups.iter().map(|group| group.columns.len()).sum();
    rsx! {
        if desk.groups.is_empty() {
            NoDesk { press }
        } else {
            div { class: "dk-state", "data-desk-taken": "{taken}",
                div { class: "dk-state-words",
                    span { class: "dk-state-big", if taken == 0 { "The show has everything" } else if taken == 1 { "1 column is yours" } else { "{taken} columns are yours" } }
                    span { class: "dk-state-small", "{desk.groups.len()} groups, {columns} columns" }
                }
                button { class: "dk-giveback", disabled: taken == 0, "data-desk-press": "release-all", onclick: move |_| press.call(DeskPress::ReleaseAll), "Give it all back" }
            }
            div { class: "dk-tiles rig",
                for group in desk.groups.iter() {
                    GroupTile { key: "{group.name}", group: group.clone(), on: false }
                }
            }
            button { class: "dk-refresh", "data-desk-press": "refresh", onclick: move |_| press.call(DeskPress::RefreshDesk),
                Icon { name: I::Scan, size: 18 }
                "Add what's new in the rig to the desk"
            }
        }
        div { class: "dk-outputs",
            for (name , works) in outputs {
                div { key: "{name}", class: if works { "dk-output on" } else { "dk-output" }, "data-lights-output": "{name}",
                    span { class: "dk-output-dot" }
                    span { class: "dk-output-name", "{name}" }
                    span { class: "dk-output-state", if works { "Sending" } else { "Coming" } }
                }
            }
        }
    }
}

/// A level in ten steps, 0 to 1: a press sets it.
#[component]
fn Steps(label: &'static str, value: f32, press: EventHandler<f32>) -> Element {
    let on = (value * f32::from(STEPS)).round() as u8;
    rsx! {
        div { class: "dk-param",
            span { class: "dk-param-label", "{label}" }
            div { class: "ig-steps",
                for step in 1..=STEPS {
                    button { key: "{step}", class: if step <= on { "ig-step on" } else { "ig-step" },
                        onclick: move |_| press.call(if step == 1 && on == 1 { 0.0 } else { f32::from(step) / f32::from(STEPS) }),
                    }
                }
            }
            span { class: "dk-param-value", "{u32::from(on) * 10}%" }
        }
    }
}

/// A swatch's fill: one colour, or a split's as bands.
pub(crate) fn gradient(colours: &[String]) -> String {
    match colours {
        [] => "#26262c".to_owned(),
        [one] => one.clone(),
        many => {
            let band = 100.0 / many.len() as f64;
            let stops: Vec<String> =
                many.iter().enumerate().map(|(n, colour)| format!("{colour} {:.1}% {:.1}%", band * n as f64, band * (n + 1) as f64)).collect();
            format!("linear-gradient(90deg, {})", stops.join(", "))
        }
    }
}
