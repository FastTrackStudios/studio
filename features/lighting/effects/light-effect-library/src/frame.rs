//! What a per-frame effect is given, and what it gives back.

use fixture::Attribute;
use serde::Serialize;

/// The audio a frame hears: levels from 0 to 1, each against its own
/// loudest in the song (the song's analysis, gathered by half beat).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Audio<'a> {
    /// Every track together.
    pub level: f32,
    /// The tracks grouped by how bright they are: bass and kick, the
    /// middle, cymbals and air.
    pub low: f32,
    pub mid: f32,
    pub high: f32,
    /// Each track's own level, by its name. In Luau, `ctx.audio.tracks`.
    pub tracks: &'a [(&'a str, f32)],
}

/// One kit piece's hits around now. In Luau, `ctx.hits.<piece>`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Hit<'a> {
    /// `kick`, `snare`, `hat`… (a session's hit items), or a track's name
    /// in lower case (the song's analysis).
    pub piece: &'a str,
    /// The last hit's strength, 0 to 1, falling to 0 over [`HIT_FADE_BEATS`].
    pub level: f32,
    /// Beats since the last hit (infinite before the first).
    pub since: f32,
    /// Where the last hit is, in beats of the song (0 before the first): the
    /// same for as long as it rings, so what an effect picks by it stays.
    pub at: f32,
    /// The last hit's strength, 0 to 1 (0 before the first).
    pub strength: f32,
    /// Beats to the next hit (infinite after the last).
    pub next: f32,
    /// The next hit's strength (0 after the last).
    pub next_strength: f32,
}

/// Beats a hit's `level` falls over.
pub const HIT_FADE_BEATS: f32 = 1.0;

impl Hit<'_> {
    /// A hit's level `since` beats after it, at `strength`.
    #[must_use]
    pub fn level_of(strength: f32, since: f32) -> f32 {
        strength * (1.0 - since / HIT_FADE_BEATS).clamp(0.0, 1.0)
    }
}

/// The song section playing. In Luau, `ctx.section`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Section<'a> {
    /// Its name (`Chorus 2`).
    pub name: &'a str,
    /// Which section it is, from 1.
    pub index: usize,
    /// How far through it, 0 to 1.
    pub phase: f32,
    /// Beats since it began, and how many it lasts.
    pub beats: f32,
    pub length: f32,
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
    /// The song section playing, if there is one.
    pub section: Option<Section<'a>>,
    pub audio: Audio<'a>,
    /// Each kit piece's hits around now.
    pub hits: &'a [Hit<'a>],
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
    /// Added to what is set, rather than setting it.
    pub relative: bool,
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
