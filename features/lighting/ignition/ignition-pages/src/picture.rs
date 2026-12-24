//! Small pictures of what a press does: a look as its lamps light the
//! stage, an effect as its level moves.

use dioxus::prelude::*;
use ignition_library::{Library, Look};

use crate::parts::bands;

/// The colours the library's presets name, for a rig that has none of the
/// name.
const NAMED: [(&str, &str); 18] = [
    ("Red", "#ff2a2a"),
    ("Deep Red", "#c00a18"),
    ("Amber", "#ff8a1f"),
    ("Deep Amber", "#ff5f0a"),
    ("Gold", "#ffb733"),
    ("Warm White", "#ffd9a0"),
    ("Open White", "#ffffff"),
    ("Cool White", "#d6e6ff"),
    ("Green", "#2fd16a"),
    ("Deep Green", "#0c8f3c"),
    ("Turquoise", "#19d3c5"),
    ("Cyan", "#22d3ee"),
    ("Blue", "#2447ff"),
    ("Deep Blue", "#1220c8"),
    ("Purple", "#8a35ff"),
    ("Lavender", "#b79bff"),
    ("Magenta", "#e02bd0"),
    ("Pink", "#ff4fb8"),
];

/// What a rig's palette or the library calls `name`, as CSS.
fn css(name: &str, own: &[(String, String)]) -> String {
    own.iter()
        .find(|(each, _)| each == name)
        .map(|(_, css)| css.clone())
        .or_else(|| NAMED.iter().find(|(each, _)| *each == name).map(|(_, css)| (*css).to_owned()))
        .unwrap_or_else(|| "#ffffff".to_owned())
}

/// A role's lamps in a look: how bright, and what colour.
#[derive(Debug, Clone, PartialEq)]
struct Lit {
    role: &'static str,
    level: f32,
    colour: String,
}

/// The roles a picture has a place for, back to front.
const DRAWN: [&str; 7] = ["back", "towers", "wash", "bars", "beams", "floor", "key"];

/// How `look` lights the stage at `energy`, in its own preset's colours.
fn lit(library: &Library, look: &Look, energy: f32, own: &[(String, String)]) -> Vec<Lit> {
    let near = look
        .steps
        .iter()
        .min_by(|a, b| (a.at - energy).abs().total_cmp(&(b.at - energy).abs()));
    let slots = library.presets.get(&look.default_preset).map(|preset| &preset.slots);
    DRAWN
        .iter()
        .filter_map(|role| {
            let level = near?.levels.get(*role).copied().filter(|level| *level > 0.0)?;
            let colour = look
                .colour_slots
                .get(*role)
                .and_then(|slot| slots?.get(slot))
                .map_or_else(|| "#ffffff".to_owned(), |name| css(name, own));
            Some(Lit { role, level, colour })
        })
        .collect()
}

/// Where the energy sits when a look is drawn: near the top, where looks
/// differ most.
const DRAWN_AT: f32 = 0.75;

/// A look of the library by its name, drawn; nothing for one of the desk's
/// own.
#[component]
pub fn LookPicture(name: String, own: ReadSignal<Vec<(String, String)>>) -> Element {
    let lamps = use_memo(use_reactive((&name,), move |(name,)| {
        let library = Library::shared();
        library.look_named(&name).map(|(_, look)| lit(library, look, DRAWN_AT, &own.read()))
    }));
    let lamps = lamps.read();
    rsx! {
        span { class: "gn-pic", "data-picture": "{lamps.is_some()}",
            for lamp in lamps.iter().flatten() {
                span { key: "{lamp.role}", class: "gn-pic-{lamp.role}", style: "opacity:{lamp.level:.2}; --c:{lamp.colour};",
                    if matches!(lamp.role, "back" | "beams") {
                        for n in 0..5 { i { key: "{n}" } }
                    }
                }
            }
        }
    }
}

/// Whether `name` is a hold of the library's (Black Out, Walk-in): the
/// whole room changed, so its key is held.
#[must_use]
pub fn is_hold(name: &str) -> bool {
    Library::shared().look_named(name).is_some_and(|(_, look)| look.kind == "hold")
}

/// How an effect's level moves, from its name and its tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Off,
    Pulse,
    Chase,
    Wave,
    Sparkle,
    Move,
    Rise,
    Fall,
    Strobe,
    Colour,
    Flash,
}

/// Each shape's words, the plainest first: the first that fits wins.
const SHAPES: [(Shape, &[&str]); 10] = [
    (Shape::Strobe, &["strobe", "stutter", "flicker", "chaos"]),
    (
        Shape::Sparkle,
        &["sparkle", "glimmer", "twinkle", "random", "candle", "ember", "rain", "fire"],
    ),
    (Shape::Rise, &["rise", "build", "climb", "swell", "surge", "bloom"]),
    (Shape::Fall, &["fall", "drop", "decay", "ring"]),
    (
        Shape::Move,
        &[
            "ballyhoo",
            "sweep",
            "circle",
            "fan",
            "figure",
            "can can",
            "searchlight",
            "drift",
            "nod",
        ],
    ),
    (
        Shape::Chase,
        &["chase", "knight", "alternate", "block", "bounce", "run", "step", "call"],
    ),
    (Shape::Colour, &["rainbow", "colour", "color", "hue"]),
    (Shape::Wave, &["wave", "breathe", "ripple", "sine", "breath", "tide"]),
    (Shape::Flash, &["flash", "hit", "blast", "stab", "blinder", "bump", "snap", "slam"]),
    (Shape::Pulse, &["pulse", "beat", "tick", "kick", "snare"]),
];

impl Shape {
    fn of(name: &str) -> Shape {
        let name = name.to_lowercase().replace('-', " ");
        if name == "off" {
            return Shape::Off;
        }
        SHAPES
            .iter()
            .find(|(_, words)| words.iter().any(|word| name.contains(word)))
            .map_or(Shape::Pulse, |(shape, _)| *shape)
    }

    /// Drawn in 48 by 20.
    fn path(self) -> &'static str {
        match self {
            Shape::Off => r#"<path d="M4 10h40"/>"#,
            Shape::Pulse => r#"<path d="M3 17h5l3-13 6 13h6l3-13 6 13h6l3-13 5 13"/>"#,
            Shape::Chase => r#"<path d="M4 17V9M12 17V5M20 17V3M28 17V5M36 17V9M44 17v-3"/>"#,
            Shape::Wave => r#"<path d="M3 10c4-9 7-9 11 0s7 9 11 0 7-9 11 0 6 8 9 3"/>"#,
            Shape::Sparkle => r#"<path d="M6 13v2M12 5v3M19 11v4M25 3v3M31 13v3M36 6v4M43 12v2"/>"#,
            Shape::Move => r#"<path d="M24 10c5-9 17-9 17 0s-12 9-17 0-17-9-17 0 12 9 17 0z"/>"#,
            Shape::Rise => r#"<path d="M4 17c18 0 30-4 38-14v14"/>"#,
            Shape::Fall => r#"<path d="M5 17V3c6 10 18 14 38 14"/>"#,
            Shape::Strobe => r#"<path d="M4 17V4h3v13h5V4h3v13h5V4h3v13h5V4h3v13h5V4h3v13h5"/>"#,
            Shape::Colour => {
                r#"<path d="M14 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM24 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12zM34 4a6 6 0 1 0 0 12 6 6 0 0 0 0-12z"/>"#
            }
            Shape::Flash => r#"<path d="M4 17h14l4-14 4 14h18"/>"#,
        }
    }
}

/// An effect, drawn.
#[component]
pub fn FxPicture(name: String) -> Element {
    rsx! {
        svg { class: "gn-shape-of", width: "48", height: "20", view_box: "0 0 48 20", fill: "none", stroke: "currentColor", stroke_width: "1.8", stroke_linecap: "round", stroke_linejoin: "round",
            dangerous_inner_html: Shape::of(&name).path(),
        }
    }
}

/// An effect's file name as words.
#[must_use]
pub fn worded(name: &str) -> String {
    name.replace('-', " ")
}

/// The ground a group's colour makes, as lit: none is an open white lamp.
#[must_use]
pub fn lamp_colour(colour: &[String]) -> String {
    if colour.is_empty() { "#d8d8de".to_owned() } else { bands(colour) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_look_of_the_library_is_drawn_but_the_dark_one() {
        let library = Library::shared();
        for look in library.looks.values().filter(|look| look.name != "Black Out") {
            let lamps = lit(library, look, DRAWN_AT, &[]);
            assert!(!lamps.is_empty(), "{} draws nothing", look.name);
            assert!(lamps.iter().all(|lamp| lamp.colour.starts_with('#')));
        }
    }

    #[test]
    fn a_presets_colours_all_have_a_look() {
        for preset in Library::shared().presets.values() {
            for name in preset.slots.values() {
                assert!(NAMED.iter().any(|(each, _)| each == name), "{name}");
            }
        }
    }

    #[test]
    fn an_effect_is_drawn_by_what_its_name_says() {
        assert_eq!(Shape::of("Random strobe"), Shape::Strobe);
        assert_eq!(Shape::of("blinder-chase"), Shape::Chase);
        assert_eq!(Shape::of("Off"), Shape::Off);
        assert_eq!(Shape::of("back-breathe"), Shape::Wave);
    }
}
