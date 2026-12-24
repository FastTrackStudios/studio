//! Picking a colour: LEE's gels by number and name, any hue on a pad, and
//! the last few picked. A gel's colour is what it looks like on a screen,
//! near enough to choose by; the rig mixes it from there.

use std::rc::Rc;

use dioxus::prelude::*;
use launcher_model::desk::{DeskPress, Family};
use launcher_model::live_fx::LightAsk;
use launcher_view::{I, Icon};

use crate::groups::Hands;
use crate::parts::{Grab, Held, bands};

/// How many picked colours are kept.
const RECENT: usize = 6;

/// How finely the pad steps, so a drag back finds the colour it had:
/// degrees of hue, tenths of strength.
const HUE_STEP: f32 = 10.0;
const STRENGTHS: f32 = 10.0;

/// LEE's gels: number, name, swatch.
#[rustfmt::skip]
pub const GELS: [(u16, &str, &str); 72] = [
    (2, "Rose Pink", "#ff7fc4"), (3, "Lavender Tint", "#eadfff"), (4, "Medium Bastard Amber", "#ffc09a"), (7, "Pale Yellow", "#fdfac0"), (8, "Dark Salmon", "#ff7a58"), (9, "Pale Amber Gold", "#ffd79b"),
    (10, "Medium Yellow", "#fff200"), (13, "Straw Tint", "#ffdf9f"), (15, "Deep Straw", "#ffbe0a"), (19, "Fire", "#ff3a0f"), (20, "Medium Amber", "#ffaa3c"), (21, "Gold Amber", "#ff8a1c"),
    (22, "Dark Amber", "#ff5f10"), (24, "Scarlet", "#ff1c33"), (26, "Bright Red", "#e4001f"), (27, "Medium Red", "#b8001a"), (35, "Light Pink", "#ffc2d6"), (36, "Medium Pink", "#ff93b8"),
    (46, "Dark Magenta", "#d8004f"), (48, "Rose Purple", "#cf6cf0"), (49, "Medium Purple", "#b400d8"), (52, "Light Lavender", "#d3b0ff"), (58, "Lavender", "#a070f8"), (61, "Mist Blue", "#cbe6ff"),
    (63, "Pale Blue", "#a9d9ff"), (68, "Sky Blue", "#3f9dff"), (71, "Tokyo Blue", "#1c0fb4"), (79, "Just Blue", "#1a3fd0"), (88, "Lime Green", "#c9f06a"), (89, "Moss Green", "#5cc83c"),
    (90, "Dark Yellow Green", "#1a9a2a"), (100, "Spring Yellow", "#f4fb20"), (101, "Yellow", "#ffee00"), (102, "Light Amber", "#ffe04a"), (103, "Straw", "#fde6b0"), (104, "Deep Amber", "#ffd000"),
    (105, "Orange", "#ff9412"), (106, "Primary Red", "#d8001c"), (107, "Light Rose", "#ff9ea8"), (110, "Middle Rose", "#ffa3cf"), (111, "Dark Pink", "#ff78b2"), (113, "Magenta", "#ff1657"),
    (115, "Peacock Blue", "#00d8c4"), (116, "Medium Blue-Green", "#00b8a4"), (117, "Steel Blue", "#a4ecec"), (118, "Light Blue", "#1fc4f4"), (119, "Dark Blue", "#0838e0"), (120, "Deep Blue", "#0a1fb8"),
    (121, "LEE Green", "#8cf03c"), (122, "Fern Green", "#4be04a"), (124, "Dark Green", "#00a24c"), (126, "Mauve", "#d010c8"), (128, "Bright Pink", "#ff36a4"), (132, "Medium Blue", "#1a78f0"),
    (134, "Golden Amber", "#ff9e4a"), (135, "Deep Golden Amber", "#ff6a14"), (139, "Primary Green", "#00981c"), (147, "Apricot", "#ffb070"), (152, "Pale Gold", "#ffdcbc"), (158, "Deep Orange", "#ff7a10"),
    (161, "Slate Blue", "#5a9cf4"), (164, "Flame Red", "#f42a1c"), (172, "Lagoon Blue", "#00a8c8"), (180, "Dark Lavender", "#7a2ce8"), (181, "Congo Blue", "#3a00a0"), (182, "Light Red", "#e80f24"),
    (195, "Zenith Blue", "#0a14a0"), (201, "Full CT Blue", "#b4d4ff"), (202, "Half CT Blue", "#d6e8ff"), (204, "Full CT Orange", "#ffb868"), (205, "Half CT Orange", "#ffd8a4"), (707, "Ultimate Violet", "#5a08c8"),
];

/// A gel's name as the show keeps it: `L201 Full CT Blue`.
#[must_use]
pub fn gel_name(number: u16, name: &str) -> String {
    format!("L{number:03} {name}")
}

/// A colour's name where there's little room: a gel's number, a mix's
/// `Mix`, any other whole.
#[must_use]
pub fn short(name: &str) -> &str {
    let word = name.split(' ').next().unwrap_or(name);
    let gel = word.len() == 4 && word.starts_with('L') && word[1..].bytes().all(|b| b.is_ascii_digit());
    let mix = word == "Mix" && name.len() == 10;
    if gel || mix { word } else { name }
}

/// The gels whose number or name has every one of `words`, round the
/// colour wheel, the near-whites first.
#[must_use]
pub fn found(words: &str) -> Vec<(u16, &'static str, &'static str)> {
    let words: Vec<String> = words.split_whitespace().map(str::to_lowercase).collect();
    let mut out: Vec<_> = GELS
        .into_iter()
        .filter(|(number, name, _)| {
            let said = gel_name(*number, name).to_lowercase();
            words.iter().all(|word| said.contains(word.as_str()))
        })
        .collect();
    out.sort_by(|a, b| wheel(a.2).partial_cmp(&wheel(b.2)).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Where a swatch sits in the list: whether it's a strong colour, its hue
/// (the reds together: the wheel is cut in the pinks).
fn wheel(css: &str) -> (bool, f32) {
    let part = |at: usize| {
        css.get(at..at + 2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .map_or(0.0, |v| f32::from(v) / 255.0)
    };
    let (r, g, b) = (part(1), part(3), part(5));
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let range = most - least;
    let hue = if range <= 0.0 {
        0.0
    } else if most == r {
        60.0 * ((g - b) / range).rem_euclid(6.0)
    } else if most == g {
        60.0 * ((b - r) / range + 2.0)
    } else {
        60.0 * ((r - g) / range + 4.0)
    };
    (range > 0.35, (hue + 15.0).rem_euclid(360.0))
}

/// The colour at a place on the pad: hue across, strength from white at the
/// foot (both 0 to 1). Its name says it, so the same place is the same colour.
#[must_use]
pub fn mix(across: f32, up: f32) -> (String, String) {
    let hue = ((across.clamp(0.0, 1.0) * 360.0 / HUE_STEP).round() * HUE_STEP).rem_euclid(360.0);
    let strength = (up.clamp(0.0, 1.0) * STRENGTHS).round() / STRENGTHS;
    let part = |n: f32| {
        let k = (n + hue / 60.0).rem_euclid(6.0);
        ((1.0 - strength * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u8
    };
    let hex = format!("{:02x}{:02x}{:02x}", part(5.0), part(3.0), part(1.0));
    (format!("Mix {}", hex.to_uppercase()), format!("#{hex}"))
}

/// A colour picked: its name and its swatches (a split has several).
pub type Picked = (String, Vec<String>);

/// `picked` put first among `recent`.
pub fn remember(recent: &mut Vec<Picked>, picked: Picked) {
    recent.retain(|(name, _)| *name != picked.0);
    recent.insert(0, picked);
    recent.truncate(RECENT);
}

/// Lights the picked groups in a colour. Where a group has no button of it
/// the app is asked for one first, and it's selected once it's there: as
/// the view says, like any other colour.
pub fn use_painter(hands: Hands, on_light: Callback<LightAsk>) -> Callback<Picked> {
    let mut waits = use_signal(|| None::<(String, Vec<usize>)>);
    let desk = hands.desk;
    use_effect(move || {
        let Some((name, groups)) = waits() else { return };
        let desk = desk.read();
        let presses = desk.press_entry(&groups, Family::Colour, &name, |column, entry| DeskPress::Select { column, entry });
        if presses.len() == desk.columns(&groups, Family::Colour).len() {
            waits.set(None);
            hands.queue(presses);
        }
    });
    use_callback(move |(name, swatch): Picked| {
        let groups = hands.picked.peek().clone();
        let columns: Vec<u32> = desk
            .peek()
            .columns(&groups, Family::Colour)
            .iter()
            .filter(|column| !column.entries.iter().any(|entry| entry.name == name))
            .map(|column| column.id)
            .collect();
        let mut recent = hands.recent;
        remember(&mut recent.write(), (name.clone(), swatch.clone()));
        if columns.is_empty() {
            waits.set(None);
            hands.select(Family::Colour, &name);
        } else {
            on_light.call(LightAsk::Gel {
                name: name.clone(),
                css: swatch.first().cloned().unwrap_or_default(),
                columns,
            });
            waits.set(Some((name, groups)));
        }
    })
}

/// The gels' key and the last colours picked.
#[component]
pub fn Recents(hands: Hands, on_pick: Callback<Picked>, on_open: EventHandler<()>) -> Element {
    rsx! {
        div { class: "gn-recents",
            button { class: "gn-key gn-gels-key", "data-gels": "open", onclick: move |_| on_open.call(()), span { class: "gn-wheel" } "Gels" }
            for (name , swatch) in hands.recent.read().iter().cloned() {
                button { key: "{name}", class: "gn-recent", title: "{name}", "data-recent": "{name}", style: "background:{bands(&swatch)};", onclick: move |_| on_pick.call((name.clone(), swatch.clone())) }
            }
        }
    }
}

/// Every colour: the pad, then the gels. It stays open, to try one after
/// another; `on`: the colours lit now, by name.
#[component]
pub fn GelSheet(on: Vec<String>, on_pick: Callback<Picked>, on_close: EventHandler<()>) -> Element {
    let mut words = use_signal(String::new);
    let gels = found(&words.read());
    rsx! {
        div { class: "gn-gels", "data-gel-sheet": "",
            div { class: "gn-edit-head",
                button { class: "gn-key", title: "Back", "data-gels": "close", onclick: move |_| on_close.call(()), Icon { name: I::ChevLeft, size: 20 } }
                input { class: "gn-type", r#type: "text", placeholder: "Number or name", value: "{words}", "data-gel-find": "",
                    oninput: move |event| words.set(event.value()),
                    onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                }
            }
            HuePad { on_pick }
            div { class: "gn-gel-list",
                if gels.is_empty() {
                    div { class: "gn-empty small", b { "No gel" } }
                }
                for (number , name , css) in gels {
                    {
                        let whole = gel_name(number, name);
                        let lit = on.contains(&whole);
                        rsx! {
                            button { key: "{number}", class: "gn-gel", "aria-pressed": "{lit}", "data-gel": "{number}", onclick: move |_| on_pick.call((whole.clone(), vec![css.to_owned()])),
                                span { style: "background:{css};" }
                                b { "{number:03}" }
                                i { "{name}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Any hue: across the wheel, white at the foot. Dragged to look, let go to
/// light it.
#[component]
fn HuePad(on_pick: Callback<Picked>) -> Element {
    let grab = Grab::here();
    let mut pad = use_signal(|| None::<Rc<MountedData>>);
    // Where the pad is on the screen: left, top, width, height.
    let mut place = use_signal(|| (0.0_f64, 0.0_f64, 0.0_f64, 0.0_f64));
    let mut at = use_signal(|| None::<(f32, f32)>);
    let measure = move || {
        let Some(data) = pad.peek().clone() else { return };
        spawn(async move {
            if let Ok(rect) = data.get_client_rect().await {
                let now = (rect.origin.x, rect.origin.y, rect.size.width, rect.size.height);
                if now.2 > 0.0 && *place.peek() != now {
                    place.set(now);
                }
            }
        });
    };
    let moved = use_callback(move |(x, y): (f64, f64)| {
        let (left, top, width, height) = *place.peek();
        if width > 0.0 && height > 0.0 {
            at.set(Some((
                ((x - left) / width).clamp(0.0, 1.0) as f32,
                (1.0 - (y - top) / height).clamp(0.0, 1.0) as f32,
            )));
        }
    });
    let done = use_callback(move |()| {
        if let Some((across, up)) = *at.peek() {
            let (name, css) = mix(across, up);
            on_pick.call((name, vec![css]));
        }
    });
    rsx! {
        div { class: "gn-hues", "data-hue-pad": "",
            onmounted: move |event: MountedEvent| {
                pad.set(Some(event.data()));
                measure();
            },
            onpointerdown: move |event: PointerEvent| {
                measure();
                let from = event.client_coordinates();
                moved.call((from.x, from.y));
                grab.hold(event.pointer_id(), Held { moved, done });
            },
            span { class: "gn-hues-white" }
            if let Some((across, up)) = at() {
                span { class: "gn-hues-at", style: "left:{across * 100.0:.1}%; bottom:{up * 100.0:.1}%; background:{mix(across, up).1};" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pad_is_the_wheel_white_at_its_foot() {
        assert_eq!(mix(0.0, 1.0).1, "#ff0000");
        assert_eq!(mix(1.0 / 3.0, 1.0).1, "#00ff00");
        assert_eq!(mix(2.0 / 3.0, 1.0).1, "#0000ff");
        assert_eq!(mix(0.4, 0.0), ("Mix FFFFFF".to_owned(), "#ffffff".to_owned()));
        assert_eq!(mix(0.500, 1.0), mix(0.505, 0.98), "a finger's wobble is the same colour");
    }

    #[test]
    fn a_gel_is_found_by_its_number_or_its_name() {
        assert_eq!(found("201").iter().map(|gel| gel.1).collect::<Vec<_>>(), ["Full CT Blue"]);
        assert_eq!(found("congo").iter().map(|gel| gel.0).collect::<Vec<_>>(), [181]);
        assert_eq!(found("").len(), GELS.len());
        assert!(found("nothing like it").is_empty());
    }

    #[test]
    fn every_gel_is_there_once_with_a_colour() {
        for (n, (number, _, css)) in GELS.iter().enumerate() {
            assert!(GELS[n + 1..].iter().all(|other| other.0 != *number), "{number} twice");
            assert!(
                css.len() == 7 && css.starts_with('#') && css[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "{css}"
            );
        }
    }

    #[test]
    fn a_colour_is_short_where_theres_no_room() {
        assert_eq!(short("L135 Deep Golden Amber"), "L135");
        assert_eq!(short("Mix 3FA0FF"), "Mix");
        assert_eq!(short("Lime Green"), "Lime Green");
        assert_eq!(short("Light Blue"), "Light Blue");
    }

    #[test]
    fn the_last_colours_are_kept_each_once() {
        let mut recent = Vec::new();
        for name in ["a", "b", "c", "a", "d", "e", "f", "g"] {
            remember(&mut recent, (name.to_owned(), Vec::new()));
        }
        assert_eq!(
            recent.iter().map(|each| each.0.as_str()).collect::<Vec<_>>(),
            ["g", "f", "e", "d", "a", "c"]
        );
    }
}
