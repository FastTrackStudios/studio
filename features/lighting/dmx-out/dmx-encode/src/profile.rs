//! A fixture type as the output stage sees it: its channel map, the
//! emitters it mixes with, its colour wheel, which of the two a colour
//! lands on, the space its RGB channels are declared in, and where every
//! attribute rests.
//!
//! Moved as it was from old Studio's `ignition-viz` (`fixture_profile.rs`,
//! the "Emitters" and "Fixture profile" halves, 6985ad98f lines 907 to
//! 1373); the renderer's half of that file (shapes, beams, lumens) stays
//! with the stage. Types are the rewrite's: `fixture` for attributes and
//! maps, `light-colour` for intents and the solve.

use std::collections::HashMap;

use fixture::{Attribute, ChannelMap, ColorChannel};
use light_colour::color::{ColorPreference, ColorSpace, Emitter, Intent, Xyz, emitter, solve};

/// The colour emitters a fixture type mixes with, in the order its
/// `ChannelMap` lists them.
///
/// What `light_colour::color::solve` needs to turn a colour intent into
/// this fixture's levels.
///
/// A real GDTF profile carries measured chromaticities; every map made
/// from a fixture document gets [`typical_emitter`]'s class-of-LED values
/// instead, which are close enough that a pale colour on an RGBW par
/// lands on its white and a saturated one on its primaries.
#[derive(Debug, Clone, PartialEq)]
// r[impl color.emitter-solve] - the fixture type's emitter data
pub struct FixtureEmitters {
    pub channels: Vec<(ColorChannel, Emitter)>,
    /// The emitters alone, in `channels` order, made once: what the solve reads.
    emitters: Vec<Emitter>,
}

/// A typical LED of this colour:
///
/// chromaticity from the common stage-LED bins (red 625 nm, green 525 nm,
/// blue 465 nm, amber 595 nm, 400 nm UV, a lime phosphor, a ~5600 K white),
/// output relative to the white.
#[must_use]
pub fn typical_emitter(channel: ColorChannel) -> Emitter {
    use ColorChannel::{Amber, Blue, Green, Lime, Red, Uv, White};
    match channel {
        Red => emitter("Red", 0.690, 0.310, 0.25),
        Green => emitter("Green", 0.200, 0.700, 0.60),
        Blue => emitter("Blue", 0.140, 0.060, 0.10),
        White => emitter("White", 0.330, 0.340, 1.00),
        Amber => emitter("Amber", 0.580, 0.415, 0.40),
        Uv => emitter("UV", 0.170, 0.010, 0.02),
        Lime => emitter("Lime", 0.380, 0.560, 0.80),
    }
}

impl FixtureEmitters {
    /// Every `ColorAdd` channel in `map`, with a typical emitter for
    /// each — `None` for a fixture with no additive colour at all (a
    /// colour-wheel mover, a hazer).
    #[must_use]
    pub fn from_channel_map(map: &ChannelMap) -> Option<Self> {
        let mut channels: Vec<_> = map
            .channels
            .iter()
            .filter_map(|(_, attr)| match attr {
                Attribute::ColorAdd { channel } => Some((*channel, typical_emitter(*channel))),
                _ => None,
            })
            .collect();
        // More than the solve takes (a bar of many sections, one fixture): each
        // colour once. A level goes to every channel of its colour anyway.
        if channels.len() > light_colour::color::MAX_EMITTERS {
            let mut seen = Vec::new();
            channels.retain(|(channel, _)| {
                let first = !seen.contains(channel);
                if first {
                    seen.push(*channel);
                }
                first
            });
        }
        let emitters = channels.iter().map(|(_, e)| e.clone()).collect();
        (!channels.is_empty()).then_some(Self { channels, emitters })
    }

    /// Whether solving is worth it: any emitter that is not one of the
    /// three the RGB triple already addresses directly.
    #[must_use]
    pub fn beyond_rgb(&self) -> bool {
        use ColorChannel::{Blue, Green, Red};
        self.channels.iter().any(|(c, _)| !matches!(c, Red | Green | Blue))
    }

    #[must_use]
    pub fn emitters(&self) -> Vec<Emitter> {
        self.channels.iter().map(|(_, e)| e.clone()).collect()
    }

    /// Levels per channel for `intent`, in `channels` order.
    // r[impl color.emitter-solve]
    #[must_use]
    pub fn solve(&self, intent: &Intent, quality: f32) -> Vec<(ColorChannel, f32)> {
        let levels = solve(intent, &self.emitters(), quality);
        self.channels.iter().zip(levels).map(|((c, _), v)| (*c, v)).collect()
    }

    /// [`solve`](Self::solve), in a frame's working memory: the same
    /// levels, nothing else allocated.
    #[must_use]
    pub fn solve_in<'a>(&self, intent: &Intent, quality: f32, alloc: light_arena::Alloc<'a>) -> light_arena::List<'a, (ColorChannel, f32)> {
        let mut levels = [0.0; light_colour::color::MAX_EMITTERS];
        let n = light_colour::color::solve_into(intent, &self.emitters, quality, &mut levels);
        alloc.collect(self.channels.iter().zip(&levels[..n]).map(|((c, _), v)| (*c, *v)))
    }
}

/// One slot on a colour wheel: the byte that selects it and the colour it
/// makes.
///
/// The colour is an `Intent` so the nearest-slot search
/// (`light_colour::color::nearest_wheel_slot`) can compare it with the
/// preset's intent in xy — a cheap mover's gel-like wheel is a list of
/// approximate chromaticities, a GDTF wheel a list of measured ones.
// r[impl color.mix-or-wheel] - the per-model slot table
#[derive(Debug, Clone, PartialEq)]
pub struct ColorWheelSlot {
    pub name: String,
    pub byte: u8,
    pub color: Intent,
}

impl ColorWheelSlot {
    #[must_use]
    pub fn xy(name: &str, byte: u8, x: f32, y: f32) -> Self {
        Self {
            name: name.to_string(),
            byte,
            color: Intent::Xy { x, y, luminance: 1.0 },
        }
    }
}

/// The colour space a fixture type's RGB-shaped channels are declared in:
///
/// one of the spaces the colour library names, or GDTF's own primaries (a
/// `Custom` space, or the `ProPhoto` / ANSI E1.54 presets), which it does
/// not carry by name and so are converted here from their xy.
// r[impl color.spaces] - the fixture type's GDTF colour space
#[derive(Debug, Clone, PartialEq)]
pub enum DeclaredColorSpace {
    Known(ColorSpace),
    Primaries {
        red: (f32, f32),
        green: (f32, f32),
        blue: (f32, f32),
        white: (f32, f32),
    },
}

impl Default for DeclaredColorSpace {
    fn default() -> Self {
        Self::Known(ColorSpace::Srgb)
    }
}

impl DeclaredColorSpace {
    /// `intent`, with an RGB triple re-read in this space. Anything but
    /// an `Rgb` is already space-independent and passes through; an sRGB
    /// space passes an `Rgb` through unchanged too.
    // r[impl color.spaces] - an RGB intent is interpreted in the fixture's space
    #[must_use]
    pub fn interpret(&self, intent: &Intent) -> Intent {
        let Intent::Rgb(rgb) = intent else {
            return intent.clone();
        };
        let triple = [rgb.red, rgb.green, rgb.blue];
        match self {
            Self::Known(ColorSpace::Srgb) => intent.clone(),
            Self::Known(space) => Intent::from_space(*space, triple),
            Self::Primaries { red, green, blue, white } => {
                // Standard RGB->XYZ from primaries: columns are the
                // primaries' XYZ (at Y-free scale) scaled so the white
                // point comes out at Y = 1.
                let col = |(x, y): (f32, f32)| [x / y, 1.0, (1.0 - x - y) / y];
                let [red_xyz, green_xyz, blue_xyz] = [col(*red), col(*green), col(*blue)];
                let white_xyz = col(*white);
                // Solve [r g b] * s = w for the per-primary scales.
                let m = [
                    [red_xyz[0], green_xyz[0], blue_xyz[0]],
                    [red_xyz[1], green_xyz[1], blue_xyz[1]],
                    [red_xyz[2], green_xyz[2], blue_xyz[2]],
                ];
                let s = solve3(m, white_xyz).unwrap_or([1.0, 1.0, 1.0]);
                let [rr, gg, bb] = triple;
                let xyz = Xyz {
                    x: (blue_xyz[0] * s[2]).mul_add(bb, (red_xyz[0] * s[0]).mul_add(rr, green_xyz[0] * s[1] * gg)),
                    y: (blue_xyz[1] * s[2]).mul_add(bb, (red_xyz[1] * s[0]).mul_add(rr, green_xyz[1] * s[1] * gg)),
                    z: (blue_xyz[2] * s[2]).mul_add(bb, (red_xyz[2] * s[0]).mul_add(rr, green_xyz[2] * s[1] * gg)),
                };
                let xyy = xyz.to_xyy();
                Intent::Xy {
                    x: xyy.x,
                    y: xyy.y,
                    luminance: xyy.luminance,
                }
            }
        }
    }
}

/// Cramer's rule for a 3x3 system; `None` when singular.
fn solve3(m: [[f32; 3]; 3], v: [f32; 3]) -> Option<[f32; 3]> {
    let det = |m: [[f32; 3]; 3]| {
        m[0][2].mul_add(
            m[1][0].mul_add(m[2][1], -(m[1][1] * m[2][0])),
            m[0][0].mul_add(
                m[1][1].mul_add(m[2][2], -(m[1][2] * m[2][1])),
                -(m[0][1] * m[1][0].mul_add(m[2][2], -(m[1][2] * m[2][0]))),
            ),
        )
    };
    let d = det(m);
    if d.abs() < 1e-9 {
        return None;
    }
    let mut out = [0.0; 3];
    for (i, slot) in out.iter_mut().enumerate() {
        let mut mi = m;
        for (row, &v_row) in v.iter().enumerate() {
            if let Some(cell) = mi.get_mut(row).and_then(|r| r.get_mut(i)) {
                *cell = v_row;
            }
        }
        *slot = det(mi) / d;
    }
    Some(out)
}

/// A fixture type as the output stage sees it:
///
/// its channel layout, its colour system (emitters, wheel, which of the two
/// a preset lands on, the space its RGB channels are declared in) and the
/// value every attribute rests at.
// r[impl color.mix-or-wheel] - preference per fixture type
// r[impl color.spaces] - the fixture type's declared colour space
// r[impl playback.defaults] - every attribute has a default
#[derive(Debug, Clone, PartialEq)]
pub struct FixtureProfile {
    pub map: ChannelMap,
    pub emitters: Option<FixtureEmitters>,
    pub wheel: Vec<ColorWheelSlot>,
    pub color_preference: ColorPreference,
    pub color_space: DeclaredColorSpace,
    pub defaults: HashMap<Attribute, f32>,
    /// Where its strobe channel strobes; empty: nobody said.
    pub strobes: Vec<fixture::StrobeRange>,
}

impl FixtureProfile {
    /// A profile from a channel map alone: emitters from the map's colour
    /// channels ([`typical_emitter`]), no wheel table, mixing preferred where
    /// mixing exists and the wheel otherwise, sRGB, and [`rest_defaults`].
    #[must_use]
    pub fn from_channel_map(map: ChannelMap) -> Self {
        let emitters = FixtureEmitters::from_channel_map(&map);
        let defaults = rest_defaults(&map);
        Self {
            color_preference: preference_for(emitters.is_some(), false),
            emitters,
            wheel: Vec::new(),
            color_space: DeclaredColorSpace::default(),
            defaults,
            strobes: Vec::new(),
            map,
        }
    }

    /// The same profile, its strobe channel strobing in `strobes`.
    #[must_use]
    pub fn with_strobes(mut self, strobes: Vec<fixture::StrobeRange>) -> Self {
        self.strobes = strobes;
        self
    }

    /// The same profile with a wheel table, re-deciding the preference
    /// now that there is a wheel to prefer.
    #[must_use]
    pub fn with_wheel(mut self, wheel: Vec<ColorWheelSlot>) -> Self {
        self.color_preference = preference_for(self.emitters.is_some(), !wheel.is_empty());
        self.wheel = wheel;
        self
    }

    /// The same profile resting where its fixture document says: each
    /// `(0-based offset, byte)` becomes the default of the attribute at
    /// that offset, over [`rest_defaults`]'s guess. A Mini Gobo's shutter
    /// rests closed at byte 0, so without this a mover never lights however
    /// much dimmer is asked of it. Fine channels and offsets the map
    /// doesn't carry are skipped.
    // r[impl playback.defaults] - the fixture type's own rest wins
    #[must_use]
    pub fn with_rest(mut self, rest: &[(u16, u8)]) -> Self {
        for (offset, byte) in rest {
            let Some((_, attr)) = self.map.channels.iter().find(|(o, _)| o == offset) else {
                continue;
            };
            if matches!(attr, Attribute::PanFine | Attribute::TiltFine) {
                continue;
            }
            let value = crate::encode::attribute_value_of_byte(&self.map, attr, *byte);
            self.defaults.insert(attr.clone(), value);
        }
        self
    }

    /// The wheel as `nearest_wheel_slot` wants it.
    #[must_use]
    pub fn wheel_slots(&self) -> Vec<(u8, Intent)> {
        self.wheel.iter().map(|s| (s.byte, s.color.clone())).collect()
    }

    /// Whether this type can take a colour at all, one way or the other.
    #[must_use]
    pub const fn has_color(&self) -> bool {
        self.emitters.is_some() || !self.wheel.is_empty()
    }
}

/// Mixing where mixing exists, the wheel otherwise; a type with neither
/// keeps the default (`Mix`) and never gets asked.
// r[impl color.mix-or-wheel] - the default preference
#[must_use]
pub const fn preference_for(mixes: bool, has_wheel: bool) -> ColorPreference {
    if !mixes && has_wheel {
        ColorPreference::Wheel
    } else {
        ColorPreference::Mix
    }
}

/// The rest value of every attribute a channel map carries.
///
/// In the cue engine's own units: dimmer, strobe and colour off, pan and
/// tilt at 0° (centre), zoom and focus mid-travel, iris open, wheels at
/// their first slot. Fine channels are never programmed and get no
/// default.
// r[impl playback.defaults] - a sensible rest where the fixture type says nothing
#[must_use]
pub fn rest_defaults(map: &ChannelMap) -> HashMap<Attribute, f32> {
    use Attribute::{ColorAdd, ColorWheel, Custom, Dimmer, Focus, GoboWheel, Iris, Pan, PanFine, Strobe, Tilt, TiltFine, Zoom};
    map.channels
        .iter()
        .filter_map(|(_, attr)| {
            let value = match attr {
                Dimmer | Strobe | ColorAdd { .. } | ColorWheel { .. } | GoboWheel { .. } | Pan | Tilt | Custom(_) => 0.0,
                Zoom | Focus => 0.5,
                Iris => 1.0,
                PanFine | TiltFine => return None,
            };
            Some((attr.clone(), value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use light_colour::color::Rgb;

    fn rgbw() -> ChannelMap {
        let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
        ChannelMap::new(
            6,
            vec![
                (0, Attribute::Dimmer),
                colour(1, ColorChannel::Red),
                colour(2, ColorChannel::Green),
                colour(3, ColorChannel::Blue),
                colour(4, ColorChannel::White),
                (5, Attribute::Strobe),
            ],
        )
    }

    fn mover() -> ChannelMap {
        ChannelMap::new(
            4,
            vec![
                (0, Attribute::Pan),
                (1, Attribute::Tilt),
                (2, Attribute::ColorWheel { slot: 0 }),
                (3, Attribute::Dimmer),
            ],
        )
    }

    #[test]
    /// r[verify color.emitter-solve] - an RGBW map yields four emitters, an RGB map three
    fn emitters_follow_the_channel_map() {
        let e = FixtureEmitters::from_channel_map(&rgbw()).unwrap();
        assert_eq!(e.channels.len(), 4);
        assert!(e.beyond_rgb());
        let mut par = rgbw();
        par.channels.retain(|(_, a)| {
            *a != Attribute::ColorAdd {
                channel: ColorChannel::White,
            }
        });
        let e = FixtureEmitters::from_channel_map(&par).unwrap();
        assert_eq!(e.channels.len(), 3);
        assert!(!e.beyond_rgb());
        assert!(FixtureEmitters::from_channel_map(&mover()).is_none());
    }

    #[test]
    /// r[verify color.cct] - white on an RGBW fixture goes to the white emitter
    fn white_on_rgbw_uses_the_white() {
        let e = FixtureEmitters::from_channel_map(&rgbw()).unwrap();
        let levels = e.solve(&Intent::Rgb(Rgb::WHITE), 0.5);
        let w = levels.iter().find(|(c, _)| *c == ColorChannel::White).map(|(_, v)| *v).unwrap();
        assert!(w > 0.5, "{levels:?}");
    }

    /// r[verify playback.defaults] - every attribute a map carries rests somewhere sensible
    #[test]
    fn rest_defaults_cover_every_programmed_attribute() {
        let map = ChannelMap::new(
            8,
            vec![
                (0, Attribute::Pan),
                (1, Attribute::PanFine),
                (2, Attribute::Tilt),
                (3, Attribute::Dimmer),
                (4, Attribute::Zoom),
                (5, Attribute::Iris),
                (6, Attribute::Strobe),
                (7, Attribute::ColorWheel { slot: 0 }),
            ],
        );
        let d = rest_defaults(&map);
        assert!((d[&Attribute::Pan] - (0.0)).abs() < 1e-6);
        assert!((d[&Attribute::Zoom] - (0.5)).abs() < 1e-6);
        assert!((d[&Attribute::Iris] - (1.0)).abs() < 1e-6);
        assert!((d[&Attribute::Strobe] - (0.0)).abs() < 1e-6);
        assert!((d[&Attribute::Dimmer] - (0.0)).abs() < 1e-6);
        assert!(!d.contains_key(&Attribute::PanFine), "fine channels are derived");
        assert_eq!(d.len(), 7);
    }

    /// r[verify color.mix-or-wheel] - the default preference follows what the type has
    #[test]
    fn preference_defaults_to_mix_where_mixing_exists_and_wheel_otherwise() {
        assert_eq!(preference_for(true, true), ColorPreference::Mix);
        assert_eq!(preference_for(true, false), ColorPreference::Mix);
        assert_eq!(preference_for(false, true), ColorPreference::Wheel);
        let p = FixtureProfile::from_channel_map(rgbw());
        assert_eq!(p.color_preference, ColorPreference::Mix);
        let p = FixtureProfile::from_channel_map(mover()).with_wheel(vec![ColorWheelSlot::xy("Red", 20, 0.68, 0.31)]);
        assert_eq!(p.color_preference, ColorPreference::Wheel);
        assert_eq!(p.wheel_slots()[0].0, 20);
    }

    /// r[verify color.spaces] - the same triple means a different colour in a wider space
    #[test]
    fn an_rgb_intent_is_read_in_the_declared_space() {
        let red = Intent::Rgb(Rgb::new(1.0, 0.0, 0.0));
        assert_eq!(DeclaredColorSpace::default().interpret(&red), red);
        let wide = DeclaredColorSpace::Known(ColorSpace::Rec2020).interpret(&red);
        let Intent::Xy { x, .. } = wide else { panic!("{wide:?}") };
        assert!(x > 0.7, "Rec.2020 red is further out than sRGB's 0.64: {x}");
        // sRGB spelled out as primaries lands where the library's sRGB does.
        let srgb_primaries = DeclaredColorSpace::Primaries {
            red: (0.64, 0.33),
            green: (0.30, 0.60),
            blue: (0.15, 0.06),
            white: (0.3127, 0.3290),
        };
        let teal = Intent::Rgb(Rgb::new(0.2, 0.7, 0.6));
        let a = srgb_primaries.interpret(&teal).xyy().unwrap();
        let b = teal.xyy().unwrap();
        assert!((a.x - b.x).abs() < 2e-3 && (a.y - b.y).abs() < 2e-3, "{a:?} vs {b:?}");
        assert!((a.luminance - b.luminance).abs() < 2e-2, "{a:?} vs {b:?}");
        // A CCT is not a triple and is never reinterpreted.
        let cct = Intent::Cct { kelvin: 3200.0, tint: 0.0 };
        assert_eq!(srgb_primaries.interpret(&cct), cct);
    }
}
