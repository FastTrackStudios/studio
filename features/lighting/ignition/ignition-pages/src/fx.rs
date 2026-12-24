//! FX: effects on the picked groups, with their rate, size, spread and
//! level under the thumbs; the hits, on while held; and what's running, a
//! tap on it putting its group under the faders.

use dioxus::prelude::*;
use launcher_model::busk::BuskPress;
use launcher_model::desk::{DeskColumn, DeskParam, DeskPress, Family, PhoneDesk};
use launcher_model::live_fx::{FxItem, LightAsk, tags_typed};
use launcher_view::{I, Icon, now_ms, use_busk};

use crate::groups::{Hands, Holding, NoDesk, Palettes, Picker};
use crate::parts::{Fader, Seg};
use crate::picture::{FxPicture, worded};

/// An effect's slowest and fastest rate against the tempo: three doublings
/// either side of it.
const DOUBLINGS: f32 = 3.0;
/// How near a named place a fader holds to it.
const NEAR: f32 = 0.02;
/// How an effect spreads across the group, degrees.
const SPREADS: [(f32, &str); 4] = [(0.0, "Together"), (90.0, "Chase"), (180.0, "Odd/even"), (360.0, "Fan")];

/// The rates marked along the fader.
const RATES: [(f32, &str); 5] = [(0.25, "¼"), (0.5, "½"), (1.0, "1"), (2.0, "2"), (4.0, "4")];

/// A rate's place on its fader, the tempo's own in the middle.
fn rate_at(rate: f32) -> f32 {
    ((rate.max(f32::EPSILON).log2() + DOUBLINGS) / (2.0 * DOUBLINGS)).clamp(0.0, 1.0)
}

/// The rate at a place on the fader, held to each halving and doubling.
fn rate_of(at: f32) -> f32 {
    let doublings = at * 2.0 * DOUBLINGS - DOUBLINGS;
    let whole = doublings.round();
    let held = if (doublings - whole).abs() < NEAR * 2.0 * DOUBLINGS {
        whole
    } else {
        doublings
    };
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
    SPREADS
        .iter()
        .map(|(each, _)| *each)
        .find(|each| (each - degrees).abs() < NEAR * 360.0)
        .unwrap_or(degrees)
}

fn spread_reads(degrees: f32) -> String {
    SPREADS
        .iter()
        .find(|(each, _)| (each - degrees).abs() < 0.5)
        .map_or_else(|| format!("{degrees:.0}°"), |(_, word)| (*word).to_owned())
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
        (
            Part::Running,
            if running == 0 {
                "Running".to_owned()
            } else {
                format!("Running {running}")
            },
        ),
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
                        div { class: "gn-pad-row tight",
                            button { class: if picking() { "gn-picked on" } else { "gn-picked" }, "data-desk-press": "pick", "aria-expanded": "{picking()}", onclick: move |_| picking.toggle(),
                                b { "{names}" }
                                Icon { name: I::ChevDown, size: 18 }
                            }
                            TapKey { hands }
                        }
                        if picking() {
                            Picker { hands, families: vec![Family::Fx, Family::Hit], says: Family::Fx }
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
    let names: Vec<&str> = picked
        .iter()
        .filter_map(|n| desk.groups.get(*n))
        .map(|group| group.name.as_str())
        .collect();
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
    let put =
        move |param: DeskParam, read: fn(&DeskColumn) -> f32, value: f32, grain: f32| hands.param(Family::Fx, param, read, value, grain);
    rsx! {
        div { class: "gn-shape",
            Fader { name: "Rate", value: rate_at(rate), reads: rate_reads(rate), rest: rate_at(1.0), marks: RATES.iter().map(|(rate, word)| (rate_at(*rate), (*word).to_owned())).collect::<Vec<_>>(), set: move |at| put(DeskParam::Rate, |column| column.rate, rate_of(at), 0.005) }
            Fader { name: "Size", value: size, reads: format!("{}%", (size * 100.0).round()), set: move |at| put(DeskParam::Size, |column| column.size, at, 0.01) }
            Fader { name: "Spread", value: phase / 360.0, reads: spread_reads(phase), rest: 0.0, set: move |at| put(DeskParam::Phase, |column| column.phase, spread_of(at), 1.0) }
            Fader { name: "Level", value: level, reads: format!("{}%", (level * 100.0).round()), set: move |at| put(DeskParam::Level, |column| column.level, at, 0.01) }
        }
    }
}

/// How many tags the library offers to choose by: the ones most effects
/// carry.
const TAGS: usize = 14;

/// The library's tags, the commonest first.
fn common_tags(library: &[(String, Vec<String>)]) -> Vec<String> {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for tag in library.iter().flat_map(|(_, tags)| tags) {
        match counts.iter_mut().find(|(each, _)| each == tag) {
            Some((_, count)) => *count += 1,
            None => counts.push((tag.clone(), 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    counts.into_iter().take(TAGS).map(|(tag, _)| tag).collect()
}

/// The effects with `tag` whose name or tags have every word of `words`.
fn found<'a>(library: &'a [(String, Vec<String>)], tag: Option<&str>, words: &str) -> Vec<&'a (String, Vec<String>)> {
    let words = words.to_lowercase();
    library
        .iter()
        .filter(|(name, tags)| {
            tag.is_none_or(|tag| tags.iter().any(|each| each == tag))
                && words
                    .split_whitespace()
                    .all(|word| name.to_lowercase().contains(word) || tags.iter().any(|each| each.contains(word)))
        })
        .collect()
}

/// Every effect of the library, found by its tag or its name, run on the
/// picked groups by a tap; its tags typed with Tags on.
#[component]
fn Library(hands: Hands, on_light: Callback<LightAsk>) -> Element {
    let mut tag = use_signal(|| None::<String>);
    let mut words = use_signal(String::new);
    let mut editing = use_signal(|| false);
    let mut tagging = use_signal(|| None::<(String, String)>);
    let commit = use_callback(move |()| {
        if let Some((effect, words)) = tagging.take() {
            on_light.call(LightAsk::Tags {
                item: FxItem::Effect(effect),
                tags: tags_typed(&words),
            });
        }
    });
    let desk = hands.desk.read();
    let none = hands.picked.read().is_empty();
    let running: Vec<String> = desk
        .columns(&hands.picked.read(), Family::Fx)
        .iter()
        .flat_map(|column| {
            column
                .entries
                .iter()
                .filter(|entry| entry.live)
                .filter_map(|entry| entry.effect.clone())
        })
        .collect();
    let shown: Vec<(String, Vec<String>)> = found(&desk.library, tag.read().as_deref(), &words.read())
        .into_iter()
        .cloned()
        .collect();
    let count = shown.len();
    rsx! {
        div { class: "gn-chips", "data-fx-tags-shown": "{count}",
            input { class: "gn-type find", r#type: "text", placeholder: "Find", value: "{words}", "data-fx-find": "",
                oninput: move |event| words.set(event.value()),
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
            }
            button { class: "gn-chip act", "aria-pressed": "{editing()}", "data-fx-edit": "", onclick: move |_| { editing.toggle(); tagging.set(None); }, "Edit tags" }
            button { class: "gn-chip", "aria-pressed": "{tag.read().is_none()}", "data-fx-tag": "", onclick: move |_| tag.set(None), "All" }
            for each in common_tags(&desk.library) {
                button { key: "{each}", class: "gn-chip", "aria-pressed": "{tag.read().as_deref() == Some(each.as_str())}", "data-fx-tag": "{each}", onclick: { let each = each.clone(); move |_| tag.set(Some(each.clone())) }, "{each}" }
            }
        }
        if let Some((effect, typed)) = tagging() {
            div { class: "gn-pad-row",
                b { class: "gn-tagging", {worded(&effect)} }
                input { class: "gn-type", autofocus: true, value: "{typed}",
                    oninput: { let effect = effect.clone(); move |event: FormEvent| tagging.set(Some((effect.clone(), event.value()))) },
                    onkeydown: move |event: KeyboardEvent| {
                        event.stop_propagation();
                        if event.key().to_string() == "Enter" {
                            commit.call(());
                        }
                    },
                    onblur: move |_| commit.call(()),
                }
            }
        }
        div { class: "gn-palettes k-fx", "data-fx-library": "{desk.library.len()}",
            if shown.is_empty() {
                div { class: "gn-empty small", b { "No effects" } }
            }
            for (effect , tags) in shown {
                button { key: "{effect}", class: "gn-palette", disabled: none && !editing(), "aria-pressed": "{running.contains(&effect)}", "data-fx-effect": "{effect}",
                    onclick: { let (effect, words) = (effect.clone(), tags.join(", ")); move |_| {
                        if editing() {
                            tagging.set(Some((effect.clone(), words.clone())));
                            return;
                        }
                        let runs = hands.desk.peek().library_run(&hands.picked.peek(), &effect);
                        if !runs.is_empty() {
                            on_light.call(LightAsk::Fx(runs));
                        }
                    } },
                    FxPicture { name: effect.clone() }
                    b { {worded(&effect)} }
                }
            }
        }
    }
}

/// The tempo, tapped where the effects are.
#[component]
fn TapKey(hands: Hands) -> Element {
    let busk = use_busk();
    let bpm = use_memo(move || {
        let now = busk.read();
        (now.bpm * f64::from(now.time.factor())).round()
    });
    rsx! {
        button { class: "gn-tapkey", title: "Tap the tempo", "data-fx-press": "tap", onpointerdown: move |_| hands.send.call(BuskPress::Tap(now_ms())),
            b { "{bpm}" }
            span { class: "gn-k", "TAP" }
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
                                FxPicture { name: each.name.clone() }
                                i { "{worded(&each.name)}  ·  {rate_reads(each.rate)}  ·  {(each.size * 100.0).round()}%" }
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
        assert_eq!(
            (rate_reads(0.5), rate_reads(2.0), rate_reads(1.37)),
            ("½".to_owned(), "2×".to_owned(), "1.37×".to_owned())
        );
    }

    #[test]
    fn a_spread_is_named_where_it_has_a_name() {
        assert!((spread_of(0.255) - 90.0).abs() < 1e-3);
        assert_eq!(spread_reads(180.0), "Odd/even");
        assert_eq!(spread_reads(200.0), "200°");
    }

    #[test]
    fn the_library_is_found_by_tag_and_by_word() {
        let library: Vec<(String, Vec<String>)> = [("back-breathe", "calm back"), ("blast", "hit big"), ("beat-pulse", "hit beat")]
            .iter()
            .map(|(name, tags)| ((*name).to_owned(), tags.split(' ').map(str::to_owned).collect()))
            .collect();
        let names = |tag, words| {
            found(&library, tag, words)
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(common_tags(&library).first().map(String::as_str), Some("hit"));
        assert_eq!(names(Some("hit"), ""), ["blast", "beat-pulse"]);
        assert_eq!(names(None, "Back"), ["back-breathe"]);
        assert_eq!(names(Some("hit"), "beat"), ["beat-pulse"]);
        assert!(names(None, "nothing").is_empty());
    }
}
