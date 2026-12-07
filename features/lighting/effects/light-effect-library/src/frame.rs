//! What a per-frame effect is given, and what it gives back.

use fixture::Attribute;
use serde::Serialize;

/// The audio a frame hears: levels from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Audio {
    pub level: f32,
    pub low: f32,
    pub mid: f32,
    pub high: f32,
}

/// The clock and the music at one frame. In Luau, `ctx`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Frame<'a> {
    /// Seconds since the effect started.
    pub secs: f32,
    /// Beats since the effect started, on the song's tempo map.
    pub beats: f32,
    /// How far through the beat, 0 to 1.
    pub beat_phase: f32,
    /// How far through the bar, 0 to 1.
    pub bar_phase: f32,
    /// Beats a minute.
    pub tempo: f32,
    /// The song section playing (`Chorus 2`), if there is one.
    pub section: Option<&'a str>,
    pub audio: Audio,
    /// Drum hits this frame: each instrument (`kick`, `snare`…) and its
    /// strength, 0 to 1, fading after the hit.
    pub hits: &'a [(&'a str, f32)],
}

/// One fixture the effect lights. In Luau, `fixture`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Fixture<'a> {
    pub chan: u32,
    /// Its place in the selection, from 0, and how many there are.
    pub index: usize,
    pub count: usize,
    /// Where it hangs in the room, metres.
    pub place: [f32; 3],
    /// Its place on the selection's grid (MAtricks), each 0 to 1.
    pub grid: [f32; 3],
    /// The groups it is in.
    pub groups: &'a [&'a str],
    /// What it can do.
    pub can: &'a [Attribute],
}

/// One attribute of one fixture, as the effect set it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrameValue {
    pub chan: u32,
    pub attr: Attribute,
    pub value: f32,
}

/// An attribute by the name an effect writes: `Dimmer`, `Pan`,
/// `ColorAdd.Red`, `GoboWheel.2`, or anything else as `Custom`.
#[must_use]
pub fn attribute(name: &str) -> Attribute {
    let (head, tail) = name.split_once('.').unwrap_or((name, ""));
    let unit = serde_json::from_value::<Attribute>(serde_json::Value::String(head.to_string()));
    match (head, unit) {
        (_, Ok(attr)) if tail.is_empty() => attr,
        ("ColorAdd", _) => serde_json::from_value(serde_json::json!({ "ColorAdd": { "channel": tail } }))
            .unwrap_or_else(|_| Attribute::Custom(name.into())),
        ("ColorWheel" | "GoboWheel", _) => match tail.parse::<u16>() {
            Ok(slot) if head == "ColorWheel" => Attribute::ColorWheel { slot },
            Ok(slot) => Attribute::GoboWheel { slot },
            Err(_) => Attribute::Custom(name.into()),
        },
        _ => Attribute::Custom(name.into()),
    }
}

/// The name an effect reads an attribute by: [`attribute`] backwards.
#[must_use]
pub fn attribute_name(attr: &Attribute) -> String {
    match attr {
        Attribute::ColorAdd { channel } => format!("ColorAdd.{channel:?}"),
        Attribute::ColorWheel { slot } => format!("ColorWheel.{slot}"),
        Attribute::GoboWheel { slot } => format!("GoboWheel.{slot}"),
        Attribute::Custom(name) => name.to_string(),
        other => format!("{other:?}"),
    }
}
