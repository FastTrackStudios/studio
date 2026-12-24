//! FX: effects on the picked groups, with their rate, size, spread and
//! level under the thumbs; the hits, on while held; and what's running, a
//! tap on it putting its group under the faders.

use dioxus::prelude::*;
use launcher_model::desk::{DeskColumn, DeskParam, DeskPress, Family, PhoneDesk};
use launcher_model::live_fx::{FxItem, LightAsk, tags_typed};
use launcher_view::{I, Icon};

use crate::groups::{Hands, Holding, NoDesk, Palettes, Picker};
use crate::parts::{Fader, Seg};

/// An effect's slowest and fastest rate against the tempo: three doublings
/// either side of it.
const DOUBLINGS: f32 = 3.0;
/// How near a named place a fader holds to it.
const NEAR: f32 = 0.02;
/// How an effect spreads across the group, degrees.
const SPREADS: [(f32, &str); 4] = [(0.0, "Together"), (90.0, "Chase"), (180.0, "Odd/even"), (360.0, "Fan")];

/// A rate's place on its fader, the tempo's own in the middle.
fn rate_at(rate: f32) -> f32 {
    ((rate.max(f32::EPSILON).log2() + DOUBLINGS) / (2.0 * DOUBLINGS)).clamp(0.0, 1.0)
}

/// The rate at a place on the fader, held to each halving and doubling.
fn rate_of(at: f32) -> f32 {
    let doublings = at * 2.0 * DOUBLINGS - DOUBLINGS;
    let whole = doublings.round();
    let held = if (doublings - whole).abs() < NEAR * 2.0 * DOUBLINGS { whole } else { doublings };
    held.exp2()
}

fn rate_reads(rate: f32) -> String {
    match rate {
        r if (r - 0.125).abs() < 1e-3 => "⅛".to_owned(),
        r if (r - 0.25).abs() < 1e-3 => "¼".to_owned(),
        r if (r - 0.5).abs() < 1e-3 => "½".to_owned(),
        r if (r - r.round()).abs() < 1e-3 => format!("{}×", r.round()),
        r => format!("{r:.2}×"),
    }
}

/// The spread at a place on the fader, held to the named ones.
fn spread_of(at: f32) -> f32 {
    let degrees = at * 360.0;
    SPREADS.iter().map(|(each, _)| *each).find(|each| (each - degrees).abs() < NEAR * 360.0).unwrap_or(degrees)
}

fn spread_reads(degrees: f32) -> String {
    SPREADS.iter().find(|(each, _)| (each - degrees).abs() < 0.5).map_or_else(|| format!("{degrees:.0}°"), |(_, word)| (*word).to_owned())
}

/// What the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Effects,
    Library,
    Hits,
    Running,
}

#[component]
pub fn FxPage(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let mut part = use_signal(|| Part::Effects);
    let mut picking = use_signal(|| false);
    let desk = hands.desk.read();
    if desk.groups.is_empty() {
        return rsx! { NoDesk { press: hands.press } };
    }
    let running = desk.running().len();
    let options = vec![
        (Part::Effects, "Effects".to_owned()),
        (Part::Library, "Library".to_owned()),
        (Part::Hits, "Hits".to_owned()),
        (Part::Running, if running == 0 { "Running".to_owned() } else { format!("Running {running}") }),
    ];
    let names = picked_words(&desk, &hands.picked.read());
    rsx! {
        div { class: "gn-program fx", "data-fx-running": "{running}",
            div { class: "gn-pad-row", Seg { mark: "fx", options, on: part(), pick: move |each| part.set(each) } }
            if part() == Part::Running {
                Running { hands, on_pick: move |()| part.set(Part::Effects) }
            } else {
                div { class: "gn-fx",
                    div { class: "gn-fx-pick",
                        button { class: if picking() { "gn-picked on" } else { "gn-picked" }, "data-desk-press": "pick", "aria-expanded": "{picking()}", onclick: move |_| picking.toggle(),
                            b { "{names}" }
                            Icon { name: I::ChevDown, size: 18 }
                        }
                        if picking() {
                            Picker { hands, families: vec![Family::Fx, Family::Hit] }
                        } else {
                            match part() {
                                Part::Hits => rsx! { Palettes { hands, family: Family::Hit } },
                                Part::Library => rsx! { Library { hands, on_light } },
                                _ => rsx! { Palettes { hands, family: Family::Fx } },
                            }
                        }
                    }
                    div { class: "gn-fx-shape",
                        if part() != Part::Hits {
                            Shape { hands }
                            Holding { hands, family: Family::Fx }
                        } else {
                            Holding { hands, family: Family::Hit }
                        }
                    }
                }
            }
        }
    }
}

/// The groups picked, by name: a few named, more counted.
fn picked_words(desk: &PhoneDesk, picked: &[usize]) -> String {
    let names: Vec<&str> = picked.iter().filter_map(|n| desk.groups.get(*n)).map(|group| group.name.as_str()).collect();
    match names.as_slice() {
        [] => "Pick groups".to_owned(),
        [one] => (*one).to_owned(),
        [one, two] => format!("{one}, {two}"),
        [one, rest @ ..] => format!("{one} and {} more", rest.len()),
    }
}

/// The effect's rate, size, spread and level, on every picked group.
#[component]
fn Shape(hands: Hands) -> Element {
    let desk = hands.desk.read();
    let columns = desk.columns(&hands.picked.read(), Family::Fx);
    let Some(first) = columns.first().copied() else { return rsx! {} };
    let (rate, size, phase, level) = (first.rate, first.size, first.phase, first.level);
    let put = move |param: DeskParam, read: fn(&DeskColumn) -> f32, value: f32, grain: f32| hands.param(Family::Fx, param, read, value, grain);
    rsx! {
        div { class: "gn-shape",
            Fader { name: "Rate", value: rate_at(rate), reads: rate_reads(rate), rest: rate_at(1.0), set: move |at| put(DeskParam::Rate, |column| column.rate, rate_of(at), 0.005) }
            Fader { name: "Size", value: size, reads: format!("{}%", (size * 100.0).round()), set: move |at| put(DeskParam::Size, |column| column.size, at, 0.01) }
            Fader { name: "Spread", value: phase / 360.0, reads: spread_reads(phase), rest: 0.0, set: move |at| put(DeskParam::Phase, |column| column.phase, spread_of(at), 1.0) }
            Fader { name: "Level", value: level, reads: format!("{}%", (level * 100.0).round()), set: move |at| put(DeskParam::Level, |column| column.level, at, 0.01) }
        }
    }
}

/// Every effect of the library, run on the picked groups by a tap; its
/// tags typed.
#[component]
fn Library(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let mut tagging = use_signal(|| None::<(String, String)>);
    let commit = use_callback(move |()| {
        if let Some((effect, words)) = tagging.take() {
            on_light.call(LightAsk::Tags { item: FxItem::Effect(effect), tags: tags_typed(&words) });
        }
    });
    let desk = hands.desk.read();
    let none = hands.picked.read().is_empty();
    rsx! {
        div { class: "gn-lines", "data-fx-library": "{desk.library.len()}",
            for (effect , tags) in desk.library.clone() {
                div { key: "{effect}", class: "gn-lineof",
                    if tagging.read().as_ref().is_some_and(|(each, _)| *each == effect) {
                        input { class: "gn-type", autofocus: true, value: tags.join(", "),
                            oninput: { let effect = effect.clone(); move |event: FormEvent| tagging.set(Some((effect.clone(), event.value()))) },
                            onkeydown: move |event: KeyboardEvent| {
                                event.stop_propagation();
                                if event.key().to_string() == "Enter" {
                                    commit.call(());
                                }
                            },
                            onblur: move |_| commit.call(()),
                        }
                    } else {
                        button { class: "gn-line", disabled: none, "data-fx-effect": "{effect}",
                            onclick: { let effect = effect.clone(); move |_| {
                                let runs = hands.desk.peek().library_run(&hands.picked.peek(), &effect);
                                if !runs.is_empty() {
                                    on_light.call(LightAsk::Fx(runs));
                                }
                            } },
                            b { "{effect}" }
                            i { {tags.join(" · ")} }
                        }
                        button { class: "gn-line-act", title: "Tags", "data-fx-tags": "{effect}", onclick: { let (effect, words) = (effect.clone(), tags.join(", ")); move |_| tagging.set(Some((effect.clone(), words.clone()))) }, Icon { name: I::Tag, size: 18 } }
                    }
                }
            }
        }
    }
}

/// What's running: a tap picks its group and opens its faders, the cross
/// stops it.
#[component]
fn Running(hands: Hands, on_pick: EventHandler<()>) -> Element {
    let desk = hands.desk.read();
    let mut picked = hands.picked;
    let running = desk.running();
    rsx! {
        div { class: "gn-lines",
            if running.is_empty() {
                div { class: "gn-empty small", b { "Nothing running" } }
            }
            for each in running {
                {
                    let place = desk.groups.iter().position(|group| group.name == each.group);
                    rsx! {
                        div { key: "{each.column}", class: "gn-lineof",
                            button { class: "gn-line", "data-fx-run": "{each.group}",
                                onclick: move |_| if let Some(place) = place {
                                    picked.set(vec![place]);
                                    on_pick.call(());
                                },
                                span { class: "gn-lamp on" }
                                b { "{each.group}" }
                                i { "{each.name}  ·  {rate_reads(each.rate)}  ·  {(each.size * 100.0).round()}%" }
                            }
                            button { class: "gn-line-act", title: "Stop it", "data-fx-stop": "{each.group}", onclick: move |_| hands.press.call(DeskPress::Release { column: each.column }), Icon { name: I::X, size: 20 } }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_rests_on_the_tempo_and_holds_to_its_doublings() {
        assert!((rate_at(1.0) - 0.5).abs() < 1e-6);
        assert!((rate_of(0.5) - 1.0).abs() < 1e-6);
        assert!((rate_of(0.51) - 1.0).abs() < 1e-6, "near the tempo is the tempo");
        for rate in [0.125, 0.25, 0.5, 2.0, 4.0, 8.0] {
            assert!((rate_of(rate_at(rate)) - rate).abs() < 1e-3);
        }
        assert_eq!((rate_reads(0.5), rate_reads(2.0), rate_reads(1.37)), ("½".to_owned(), "2×".to_owned(), "1.37×".to_owned()));
    }

    #[test]
    fn a_spread_is_named_where_it_has_a_name() {
        assert!((spread_of(0.255) - 90.0).abs() < 1e-3);
        assert_eq!(spread_reads(180.0), "Odd/even");
        assert_eq!(spread_reads(200.0), "200°");
    }
}
