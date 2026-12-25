//! The programmer: groups picked, and their level, colour, position and
//! beam, from the show's palettes. The picker is the FX page's too, on the
//! same picked groups. Made for a rig of dozens: the groups in families,
//! each tile lit with its own colour and level.

use dioxus::prelude::*;
use launcher_model::busk::{BuskPress, Change};
use launcher_model::desk::{DeskColumn, DeskEntry, DeskGroup, DeskParam, DeskPress, Family, Hold, PhoneDesk};
use launcher_model::live_fx::LightAsk;
use launcher_view::{I, Icon, Picked, now_ms};

use crate::gels::{GelSheet, Recents, remember, short, use_painter};
use crate::parts::{Fader, Grab, Held, Seg, bands};
use crate::picture::{FxPicture, lamp_colour, worded};
use crate::stage::Positions;

/// What the programmer sets.
const FAMILIES: [Family; 6] = [
    Family::Level,
    Family::Colour,
    Family::Position,
    Family::Beam,
    Family::Look,
    Family::Special,
];

/// The groups picked, shared by the programmer and the FX page.
#[must_use]
pub fn use_picked() -> Signal<Vec<usize>> {
    let own = use_signal(|| vec![0]);
    try_use_context::<Picked>().map_or(own, |picked| picked.0)
}

/// The desk as a page presses it: `now` at once, `queue` as the view says
/// (Live at once, Queued on GO).
#[derive(Clone, Copy, PartialEq)]
pub struct Hands {
    pub desk: ReadSignal<PhoneDesk>,
    pub picked: Signal<Vec<usize>>,
    pub press: Callback<DeskPress>,
    pub send: Callback<BuskPress>,
    /// The last colours picked, newest first.
    pub recent: Signal<Vec<crate::gels::Picked>>,
}

impl Hands {
    /// Selections: state, so they land as the view says.
    pub fn queue(self, presses: Vec<DeskPress>) {
        if !presses.is_empty() {
            self.send.call(BuskPress::Change {
                change: Change::Desk(presses),
                at: now_ms(),
            });
        }
    }

    pub fn select(self, family: Family, name: &str) {
        let presses = self
            .desk
            .peek()
            .press_entry(&self.picked.peek(), family, name, |column, entry| DeskPress::Select {
                column,
                entry,
            });
        self.queue(presses);
    }

    /// `make` asked of each picked group's column of `family`.
    pub fn each(self, family: Family, make: impl Fn(&DeskColumn) -> DeskPress) {
        let presses = self.desk.peek().press_columns(&self.picked.peek(), family, make);
        for press in presses {
            self.press.call(press);
        }
    }

    /// A fader's `value` put on every picked column, once per whole
    /// percent: a drag doesn't flood the engine.
    pub fn param(self, family: Family, param: DeskParam, read: fn(&DeskColumn) -> f32, value: f32, grain: f32) {
        let columns: Vec<(u32, f32)> = self
            .desk
            .peek()
            .columns(&self.picked.peek(), family)
            .iter()
            .map(|column| (column.id, read(column)))
            .collect();
        for (column, was) in columns {
            if (was - value).abs() >= grain {
                self.press.call(DeskPress::Param { column, param, value });
            }
        }
    }
}

/// No desk: the one press that makes it.
#[component]
pub fn NoDesk(press: Callback<DeskPress>) -> Element {
    rsx! {
        div { class: "gn-empty", "data-desk": "none",
            b { "No desk in this show" }
            button { class: "gn-key on", "data-desk-press": "make", onclick: move |_| press.call(DeskPress::MakeDesk), "Make it from the rig" }
        }
    }
}

/// The groups with a column of one of `families`.
fn groups_with(desk: &PhoneDesk, families: &[Family]) -> Vec<usize> {
    (0..desk.groups.len())
        .filter(|n| families.iter().any(|family| desk.groups[*n].column(*family).is_some()))
        .collect()
}

/// What `group` is at in `family`, in a word: its level, its colour, its
/// position… (empty: nothing of it on).
#[must_use]
pub fn value_of(group: &DeskGroup, family: Family) -> String {
    if family == Family::Level {
        return group.level().map_or_else(String::new, |level| {
            if level > 0.0 {
                format!("{}%", (level * 100.0).round())
            } else {
                "Out".to_owned()
            }
        });
    }
    let on = group
        .column(family)
        .and_then(|column| column.entries.iter().find(|entry| entry.live && !entry.off));
    on.map_or_else(String::new, |entry| {
        if family == Family::Colour {
            short(&entry.name).to_owned()
        } else {
            worded(&entry.name)
        }
    })
}

/// The groups: their families across the top, a tile each; a tap picks or
/// unpicks, a family's second tap picks all of it.
#[component]
pub fn Picker(
    hands: Hands,
    families: Vec<Family>,
    /// The family whose value each tile says.
    says: Family,
) -> Element {
    let mut cluster = use_signal(|| None::<usize>);
    let desk = hands.desk.read();
    let mut picked = hands.picked;
    let of = groups_with(&desk, &families);
    let clusters = desk.clusters(&of);
    let at = cluster().filter(|n| *n < clusters.len());
    let members: Vec<usize> = at.map_or_else(|| of.clone(), |n| clusters[n].members.clone());
    let chosen = picked.read().clone();
    let all_on = !members.is_empty() && members.iter().all(|n| chosen.contains(n));
    let count = chosen.iter().filter(|n| of.contains(n)).count();
    let (every, shown) = (members.clone(), members.clone());
    rsx! {
        div { class: "gn-pick", "data-desk-picker": "{of.len()}",
            div { class: "gn-chips",
                button { class: "gn-chip act", "aria-pressed": "{all_on}", "data-desk-pick": "all",
                    onclick: move |_| {
                        let mut now = picked.write();
                        if all_on {
                            now.retain(|n| !every.contains(n));
                        } else {
                            for n in &every {
                                if !now.contains(n) {
                                    now.push(*n);
                                }
                            }
                        }
                    },
                    "All"
                }
                if count > 0 {
                    button { class: "gn-chip act", "data-desk-pick": "none", onclick: move |_| picked.set(Vec::new()), "Clear {count}" }
                }
                if clusters.len() > 1 {
                    button { class: "gn-chip", "aria-pressed": "{at.is_none()}", "data-desk-cluster": "", onclick: move |_| cluster.set(None), "Every group" }
                    for (n , each) in clusters.iter().enumerate() {
                        button { key: "{each.name}", class: "gn-chip", "aria-pressed": "{at == Some(n)}", "data-desk-cluster": "{each.name}", onclick: move |_| cluster.set(Some(n)), "{each.name}" }
                    }
                }
            }
            div { class: "gn-tiles",
                for n in shown {
                    {
                        let group = &desk.groups[n];
                        let level = group.level();
                        let fill = lamp_colour(&group.colour());
                        let value = value_of(group, says);
                        let on = chosen.contains(&n);
                        rsx! {
                            button { key: "{n}", class: if group.taken() { "gn-tile taken" } else { "gn-tile" }, "aria-pressed": "{on}", "data-desk-group": "{group.name}",
                                onclick: move |_| {
                                    let mut now = picked.write();
                                    match now.iter().position(|each| *each == n) {
                                        Some(at) => { now.remove(at); }
                                        None => now.push(n),
                                    }
                                },
                                b { "{group.name}" }
                                i { "data-says": "{value}", "{value}" }
                                span { class: "gn-tile-bar", span { style: "width:{level.unwrap_or(0.0).clamp(0.0, 1.0) * 100.0:.0}%; background:{fill};" } }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Who has the picked groups' columns, and the presses that lock them or
/// give them back.
#[component]
pub fn Holding(hands: Hands, family: Family) -> Element {
    let desk = hands.desk.read();
    let hold = Hold::of(&desk.columns(&hands.picked.read(), family));
    let locked = hold == Hold::Locked;
    let (class, words) = match hold {
        Hold::Show => ("gn-holding", "Show"),
        Hold::Auto => ("gn-holding auto", "Auto"),
        Hold::Yours => ("gn-holding you", "You"),
        Hold::Locked => ("gn-holding you", "You · locked"),
    };
    rsx! {
        div { class, "data-desk-hold": "{hold:?}",
            span { class: "gn-lamp on" }
            b { "{words}" }
            button { class: "gn-key", disabled: hold == Hold::Show, "aria-pressed": "{locked}", title: "Hold it past the show's next clips", "data-desk-press": "lock", onclick: move |_| if hold != Hold::Show { hands.each(family, |column| DeskPress::Lock { column: column.id, on: !locked }) }, "Lock" }
            button { class: "gn-key", disabled: hold == Hold::Show, "data-desk-press": "release", onclick: move |_| if hold != Hold::Show { hands.each(family, |column| DeskPress::Release { column: column.id }) }, "Give back" }
        }
    }
}

/// The palettes of `family` the picked groups have, as its kind wants: a
/// level's meters, a colour's swatches, a hit's pads held, else words.
#[component]
pub fn Palettes(hands: Hands, family: Family) -> Element {
    let entries = hands.desk.read().entries(&hands.picked.read(), family);
    let kind = match family {
        Family::Level => "level",
        Family::Colour => "colour",
        Family::Hit => "hit",
        Family::Fx => "fx",
        _ => "word",
    };
    // Six levels still fit across: one row, so the fader under it keeps its height.
    let across = if family == Family::Level && entries.len() == 6 { 6 } else { 5 };
    let rows = if entries.len() > across { "two" } else { "one" };
    rsx! {
        div { class: if across == 6 { "gn-palettes k-{kind} {rows} six" } else { "gn-palettes k-{kind} {rows}" }, "data-desk-family": "{family.name()}",
            for entry in entries {
                if family == Family::Hit {
                    HitPad { key: "{entry.id}", hands, entry }
                } else {
                    Palette { key: "{entry.id}", hands, family, entry }
                }
            }
        }
    }
}

#[component]
pub fn Palette(hands: Hands, family: Family, entry: DeskEntry) -> Element {
    let waits = {
        let busk = launcher_view::use_busk();
        let presses = hands
            .desk
            .read()
            .press_entry(&hands.picked.read(), family, &entry.name, |column, entry| DeskPress::Select {
                column,
                entry,
            });
        !presses.is_empty() && presses.iter().all(|press| busk.read().pending.desk.contains(press))
    };
    let level = if entry.off { 0.0 } else { entry.level.unwrap_or(1.0) };
    let (name, swatch) = (entry.name.clone(), entry.swatch.clone());
    let words = match (entry.off, family) {
        (true, Family::Fx) => "Off".to_owned(),
        (true, _) => "Out".to_owned(),
        (_, Family::Colour) => short(&entry.name).to_owned(),
        _ => entry.name.clone(),
    };
    rsx! {
        button { class: "gn-palette", "aria-pressed": "{entry.live}", "data-waits": "{waits}", "data-desk-entry": "{entry.name}",
            onclick: move |_| {
                if family == Family::Colour && !entry.off {
                    let mut recent = hands.recent;
                    remember(&mut recent.write(), (name.clone(), swatch.clone()));
                }
                hands.select(family, &name);
            },
            if family == Family::Colour {
                span { class: "gn-chipcolour", style: if entry.off { "background:#0b0c0e;".to_owned() } else { format!("background:{};", bands(&entry.swatch)) } }
            }
            if family == Family::Level {
                span { class: "gn-palette-level", style: "height:{level * 100.0:.0}%;" }
            }
            if family == Family::Fx {
                FxPicture { name: words.clone() }
            }
            b { {worded(&words)} }
        }
    }
}

/// A hit: on as long as it's held.
#[component]
fn HitPad(hands: Hands, entry: DeskEntry) -> Element {
    let grab = Grab::here();
    let mut held = use_signal(|| None::<Vec<DeskPress>>);
    let moved = use_callback(|_: (f64, f64)| {});
    let done = use_callback(move |()| {
        for press in held.take().unwrap_or_default() {
            hands.press.call(press);
        }
    });
    // Another page shown with a finger on it: let go, as lifting it does.
    use_drop(move || {
        grab.forget(Held { moved, done });
        for press in held.take().unwrap_or_default() {
            hands.press.call(press);
        }
    });
    let name = entry.name.clone();
    let on = held.read().is_some() || entry.held;
    rsx! {
        button { class: "gn-palette pad", "aria-pressed": "{on}", "data-desk-entry": "{entry.name}",
            onpointerdown: move |event: PointerEvent| {
                let flash = |down: bool| hands.desk.peek().press_entry(&hands.picked.peek(), Family::Hit, &name, move |column, entry| DeskPress::Flash { column, entry, down });
                // The same groups are let go, whatever is picked by then.
                let (down, up) = (flash(true), flash(false));
                for press in down {
                    hands.press.call(press);
                }
                held.set(Some(up));
                grab.hold(event.pointer_id(), Held { moved, done });
            },
            b { "{entry.name}" }
        }
    }
}

/// The programmer's page.
#[component]
pub fn GroupsPage(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let mut family = use_signal(|| Family::Level);
    let mut gels = use_signal(|| false);
    let paint = use_painter(hands, on_light);
    let desk = hands.desk.read();
    if desk.groups.is_empty() {
        return rsx! { NoDesk { press: hands.press } };
    }
    let offered = desk.families(&hands.picked.read(), &FAMILIES);
    let now = offered
        .iter()
        .copied()
        .find(|each| *each == family())
        .or_else(|| offered.first().copied());
    if gels() && now == Some(Family::Colour) {
        let on: Vec<String> = desk
            .entries(&hands.picked.read(), Family::Colour)
            .into_iter()
            .filter(|entry| entry.live)
            .map(|entry| entry.name)
            .collect();
        return rsx! { GelSheet { on, on_pick: paint, on_close: move |()| gels.set(false) } };
    }
    let master = now.and_then(|now| desk.columns(&hands.picked.read(), now).first().map(|column| column.level));
    rsx! {
        div { class: "gn-program", "data-macros": "{hands.picked.read().len()}",
            Picker { hands, families: FAMILIES.to_vec(), says: now.unwrap_or(Family::Level) }
            if let Some(now) = now {
                div { class: "gn-paint",
                    Seg { mark: "family", options: offered.iter().map(|each| (*each, each.name().to_owned())).collect::<Vec<_>>(), on: now, pick: move |each| family.set(each) }
                    if now == Family::Position {
                        Positions { hands }
                    } else {
                        Palettes { hands, family: now }
                    }
                    if now == Family::Colour {
                        Recents { hands, on_pick: paint, on_open: move |()| gels.set(true) }
                    }
                    if let (Family::Level, Some(master)) = (now, master) {
                        Fader { name: "Level", value: master, reads: format!("{}%", (master * 100.0).round()), set: move |value| hands.param(Family::Level, DeskParam::Level, |column| column.level, value, 0.01) }
                    }
                    Holding { hands, family: now }
                }
            } else {
                div { class: "gn-empty small", Icon { name: I::Bulb, size: 22 } b { "Pick a group" } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use launcher_model::desk::Whose;

    use super::*;

    fn entry(name: &str, live: bool) -> DeskEntry {
        DeskEntry {
            id: 1,
            name: name.to_owned(),
            swatch: Vec::new(),
            flash: false,
            live,
            held: false,
            off: false,
            level: Some(0.5),
            effect: None,
            tags: Vec::new(),
        }
    }

    fn column(family: Family, entries: Vec<DeskEntry>) -> DeskColumn {
        DeskColumn {
            id: 1,
            name: String::new(),
            family,
            whose: Whose::Show,
            locked: false,
            active: true,
            level: 1.0,
            rate: 1.0,
            size: 1.0,
            phase: 0.0,
            entries,
        }
    }

    #[test]
    fn a_tile_says_what_its_group_is_at() {
        let group = DeskGroup {
            name: "Movers".to_owned(),
            columns: vec![
                column(Family::Level, vec![entry("Half", true)]),
                column(Family::Position, vec![entry("Home", false), entry("fan-out", true)]),
                column(Family::Beam, vec![entry("Open", false)]),
            ],
        };
        assert_eq!(
            [Family::Level, Family::Position, Family::Beam, Family::Colour].map(|family| value_of(&group, family)),
            ["50%", "fan out", "", ""]
        );
    }
}
