//! The stage as the lights leave the engine: each patched fixture, where
//! it hangs, and what its DMX bytes say it's doing (its level, its colour,
//! where a moving head points), **read from the bytes the engine sends**
//! (the lighting outlet's universes, what DMX out sends), never worked out
//! from the show again. So the stage shows exactly what the rig would.
//!
//! Each byte is read back through its fixture's mode (`fixture::ChannelMap`)
//! as `dmx-encode` wrote it, the literal inverse: pan is `(byte / 255 − ½) ×
//! 540°`, tilt the same over 270° (16 bits where the mode has a fine
//! channel), everything else `byte / 255`. A channel's curve isn't undone:
//! a fixture whose mode has one reads as its linear level (none here has).

use fixture::{Attribute, ChanId, ColorChannel, FixtureLibrary};
use patch::Patch;

/// Levels in a universe.
pub const CHANNELS: usize = 512;

/// The stage at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StagePicture {
    pub fixtures: Vec<StageFixture>,
}

/// What a fixture is, for drawing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A light that doesn't move: a par, a wash.
    Wash,
    /// A moving head: it points somewhere.
    Mover,
}

/// One fixture on the stage, as its bytes say.
#[derive(Debug, Clone, PartialEq)]
pub struct StageFixture {
    pub chan: ChanId,
    pub name: String,
    /// Metres across (stage left negative) and downstage, from its placement.
    pub x: f64,
    pub y: f64,
    pub kind: Kind,
    /// 0 to 1.
    pub intensity: f32,
    /// The colour it makes at full, 0 to 255 each.
    pub colour: [u8; 3],
    /// Degrees, for a mover: pan 0 points downstage; tilt 0 straight down.
    pub pan: Option<f32>,
    pub tilt: Option<f32>,
    /// It's in the patch at an address (else it's drawn dark, as unpatched).
    pub patched: bool,
    /// The lamp it is of a fixture patched lamp by lamp (from 1; 0 the
    /// fixture's own record): drawn beside its fixture, not on it.
    pub cell: Option<u8>,
}

impl StageFixture {
    /// Its colour at its level, as `#rrggbb`.
    pub fn lit(&self) -> String {
        let at = |c: u8| (f32::from(c) * self.intensity.clamp(0.0, 1.0)).round() as u8;
        format!("#{:02x}{:02x}{:02x}", at(self.colour[0]), at(self.colour[1]), at(self.colour[2]))
    }
}

/// The stage: every fixture of `patch` that hangs somewhere (a fixture with
/// no placement isn't on the plan), read from `universe` (each universe's
/// levels as the engine sent them; none: nothing has been sent, so dark).
pub fn picture<'u>(patch: &Patch, library: &FixtureLibrary, universe: impl Fn(u16) -> Option<&'u [u8; CHANNELS]>) -> StagePicture {
    StagePicture {
        fixtures: readings(patch, library, universe)
            .into_iter()
            .filter(|reading| reading.placed)
            .map(|reading| reading.fixture)
            .collect(),
    }
}

/// One patched fixture read from the bytes ([`readings`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// As the plan draws it (at 0, 0 when it hangs nowhere).
    pub fixture: StageFixture,
    /// Whether it hangs somewhere (has a place in the room).
    pub placed: bool,
    /// Its universe and first channel (1 to 512), when it's patched to one.
    pub address: Option<(u16, u16)>,
    /// Its shutter strobe channel's level, 0 to 1, when it has one.
    pub strobe: Option<f32>,
}

/// Every fixture of `patch`, placed or not, read from `universe` as
/// [`picture`] reads them, in the patch's order: what `lights_read.frame`
/// answers.
pub fn readings<'u>(patch: &Patch, library: &FixtureLibrary, universe: impl Fn(u16) -> Option<&'u [u8; CHANNELS]>) -> Vec<Reading> {
    let mut own_dark = Vec::new();
    let mut read: Vec<Reading> = patch
        .fixtures()
        .map(|patched| {
            let placement = patched.placement.as_ref();
            let fixture_type = library.get(&patched.fixture.fixture_type);
            // A lamp's record reads its own channels, as the encoder writes
            // them (a tower's lamp its own white and RGB, not the bar's).
            let map = fixture_type.and_then(|t| t.modes.get(&patched.fixture.mode)).map(|mode| {
                let mut map = mode.channels.clone();
                if let Some(cell) = patched.cell {
                    dmx_encode::table::keep_cell(&mut map, cell);
                }
                map
            });
            let mover = fixture_type.is_some_and(|t| t.movement.is_some());
            let address = patched.addresses.first();
            let bytes = address.and_then(|a| universe(a.universe).map(|levels| (levels, usize::from(a.start_channel.max(1)) - 1)));
            let read = |attr: &Attribute| -> Option<f32> {
                let (levels, start) = bytes?;
                let offset = usize::from(map.as_ref()?.offset_of(attr)?);
                levels.get(start + offset).map(|byte| f32::from(*byte) / 255.0)
            };
            let wide = |attr: &Attribute, fine: &Attribute, range: f32| -> Option<f32> {
                let coarse = read(attr)?;
                let value = match read(fine) {
                    Some(fine) => (coarse * 255.0 * 256.0 + fine * 255.0) / 65535.0,
                    None => coarse,
                };
                Some((value - 0.5) * range)
            };
            // Its emitters' levels, as the encoder solved them.
            let emitters: Vec<(ColorChannel, f32)> = map
                .as_ref()
                .map(|map| {
                    map.channels
                        .iter()
                        .filter_map(|(_, attr)| match attr {
                            Attribute::ColorAdd { channel } => Some((*channel, read(attr).unwrap_or(0.0))),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default();
            let wheel =
                read(&Attribute::ColorWheel { slot: 0 }).and_then(|level| fixture_type.and_then(|t| wheel_colour(&t.colour.wheel, level)));
            let brightest = emitters.iter().map(|(_, level)| *level).fold(0.0_f32, f32::max);
            own_dark.push(!emitters.is_empty() && brightest <= 0.0);
            let colour = if emitters.is_empty() {
                wheel.unwrap_or([1.0, 1.0, 1.0])
            } else {
                seen(&emitters)
            };
            // What it gives out: its level, times its brightest emitter when
            // it mixes its colour (a level over dark emitters lights nothing).
            let intensity = read(&Attribute::Dimmer).map_or(brightest, |level| if emitters.is_empty() { level } else { level * brightest });
            let fixture = StageFixture {
                chan: patched.fixture.chan,
                name: if patched.fixture.name.is_empty() {
                    format!("{}", patched.fixture.chan)
                } else {
                    patched.fixture.name.clone()
                },
                x: placement.map_or(0.0, |p| p.position.x),
                y: placement.map_or(0.0, |p| p.position.y),
                kind: if mover { Kind::Mover } else { Kind::Wash },
                intensity: if bytes.is_some() { intensity } else { 0.0 },
                colour: colour.map(|c| (c * 255.0).round() as u8),
                pan: if mover {
                    wide(&Attribute::Pan, &Attribute::PanFine, 540.0)
                } else {
                    None
                },
                tilt: if mover {
                    wide(&Attribute::Tilt, &Attribute::TiltFine, 270.0)
                } else {
                    None
                },
                patched: address.is_some(),
                cell: patched.cell,
            };
            Reading {
                fixture,
                placed: placement.is_some(),
                address: address.map(|a| (a.universe, a.start_channel)),
                strobe: read(&Attribute::Strobe),
            }
        })
        .collect();
    follow_cells(&mut read, &own_dark);
    read
}

/// A fixture's master (lamp 0 of one patched lamp by lamp: a tower's level,
/// strobe and bar-wide colour) whose own colour is dark lights nothing of
/// its own: it reads as its lamps, their colour (each as bright as it's
/// lit) as bright as the brightest of them (each already at its level: they
/// share it) (#1149: Fire's four tower masters, left uncoloured as the
/// recipe has them, read #ffffff at full).
/// `own_dark`: each reading's own emitters all at 0, by index.
fn follow_cells(read: &mut [Reading], own_dark: &[bool]) {
    for at in 0..read.len() {
        let (Some(0), Some(address), true) = (read[at].fixture.cell, read[at].address, own_dark.get(at).copied().unwrap_or(false)) else {
            continue;
        };
        let lamps: Vec<(f32, [u8; 3])> = read
            .iter()
            .filter(|lamp| lamp.address == Some(address) && lamp.fixture.cell.is_some_and(|cell| cell > 0))
            .map(|lamp| (lamp.fixture.intensity.clamp(0.0, 1.0), lamp.fixture.colour))
            .collect();
        if lamps.is_empty() {
            continue;
        }
        let brightest = lamps.iter().map(|(level, _)| *level).fold(0.0_f32, f32::max);
        let weight: f32 = lamps.iter().map(|(level, _)| *level).sum();
        let master = &mut read[at].fixture;
        master.intensity = brightest;
        if weight > 0.0 {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                clippy::as_conversions,
                reason = "a colour byte"
            )]
            let mix = |c: usize| (lamps.iter().map(|(level, colour)| level * f32::from(colour[c])).sum::<f32>() / weight).round() as u8;
            master.colour = [mix(0), mix(1), mix(2)];
        }
    }
}

/// The colour `emitters` (each its channel and level) make together, at
/// full: each a typical LED of its colour (the encoder's model,
/// `dmx_encode::profile::typical_emitter`) summed as light, read back as
/// the linear RGB the show's colours are written in, its brightest channel
/// at 1. The palette a fixture was solved for reads as itself, not as its
/// emitters' bytes (Room 138's bars put red under a green: their green LED
/// is bluer than the palette's). White, dark: nothing lit.
fn seen(emitters: &[(ColorChannel, f32)]) -> [f32; 3] {
    let led: Vec<(light_colour::color::Emitter, f32)> = emitters
        .iter()
        .map(|(channel, level)| (dmx_encode::profile::typical_emitter(*channel), *level))
        .collect();
    let peak = led.iter().map(|(e, _)| e.max_lumens).fold(0.0_f32, f32::max).max(1e-6);
    let mut xyz = light_colour::color::Xyz::default();
    for (emitter, level) in &led {
        let one = light_colour::color::Xyy {
            x: emitter.x,
            y: emitter.y,
            luminance: emitter.max_lumens / peak * level,
        }
        .to_xyz();
        xyz = light_colour::color::Xyz {
            x: xyz.x + one.x,
            y: xyz.y + one.y,
            z: xyz.z + one.z,
        };
    }
    if xyz.y <= 1e-6 {
        return [1.0, 1.0, 1.0];
    }
    let rgb = xyz.to_xyy().to_rgb();
    let max = rgb.red.max(rgb.green).max(rgb.blue).max(1e-6);
    [rgb.red / max, rgb.green / max, rgb.blue / max].map(|c| c.clamp(0.0, 1.0))
}

/// The colour of the wheel slot `level` (0 to 1 of the wheel channel) is
/// in: the slot whose value is nearest at or below it, by its colour's name
/// (or its own). `None` for a wheel the type doesn't chart.
fn wheel_colour(slots: &[fixture::WheelSlot], level: f32) -> Option<[f32; 3]> {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::as_conversions,
        reason = "a DMX byte"
    )]
    let byte = (level * 255.0).round() as u8;
    let slot = slots
        .iter()
        .filter(|s| s.value <= byte.saturating_add(8))
        .max_by_key(|s| s.value)
        .or_else(|| slots.first())?;
    let name = if slot.colour.is_empty() { &slot.name } else { &slot.colour };
    Some(named(name))
}

/// A wheel's colour by its name, as fixture charts write them.
fn named(name: &str) -> [f32; 3] {
    let name = name.to_lowercase();
    let has = |word: &str| name.contains(word);
    if has("pale blue") || has("light blue") || has("sky") {
        [0.55, 0.75, 1.0]
    } else if has("magenta") || has("pink") {
        [1.0, 0.2, 0.75]
    } else if has("orange") || has("amber") {
        [1.0, 0.5, 0.0]
    } else if has("yellow") {
        [1.0, 0.9, 0.0]
    } else if has("cyan") || has("turquoise") {
        [0.0, 0.9, 0.9]
    } else if has("purple") || has("violet") || has("uv") || has("lavender") {
        [0.6, 0.2, 1.0]
    } else if has("lime") {
        [0.7, 1.0, 0.0]
    } else if has("red") {
        [1.0, 0.05, 0.03]
    } else if has("green") {
        [0.1, 0.85, 0.2]
    } else if has("blue") {
        [0.1, 0.32, 1.0]
    } else if has("warm") || has("cto") {
        [1.0, 0.8, 0.55]
    } else {
        [1.0, 1.0, 1.0]
    }
}

/// Where the plan's fixtures are: the least and most `x` and `y`, a metre
/// of room round them.
pub fn bounds(picture: &StagePicture) -> ((f64, f64), (f64, f64)) {
    let xs = picture.fixtures.iter().map(|f| f.x);
    let ys = picture.fixtures.iter().map(|f| f.y);
    let (x0, x1) = xs.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let (y0, y1) = ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
    if picture.fixtures.is_empty() {
        ((-1.0, 1.0), (-1.0, 1.0))
    } else {
        ((x0 - 1.0, x1 + 1.0), (y0 - 1.0, y1 + 1.0))
    }
}

/// `picture` drawn from above, `width` by `height` pixels, RGBA row by row:
/// a dark ground, each fixture a dot where it hangs (the plan's
/// [`bounds`] fitted to the picture, upstage at the top), in its colour at
/// its level with a faint ring so a dark one still shows; a mover's beam a
/// line the way it points (pan 0 downstage).
#[must_use]
pub fn draw(picture: &StagePicture, (width, height): (u32, u32)) -> Vec<u8> {
    let (w, h) = (width.max(1) as usize, height.max(1) as usize);
    let mut rgba = [18u8, 18, 22, 255].repeat(w * h);
    let ((x0, x1), (y0, y1)) = bounds(picture);
    let scale = (w as f64 / (x1 - x0)).min(h as f64 / (y1 - y0));
    let (left, top) = ((w as f64 - (x1 - x0) * scale) / 2.0, (h as f64 - (y1 - y0) * scale) / 2.0);
    let at = |x: f64, y: f64| (left + (x - x0) * scale, top + (y - y0) * scale);
    let radius = (w.min(h) as f64 / 60.0).max(2.5);
    let mut plot = |px: f64, py: f64, colour: [u8; 3]| {
        if px >= 0.0 && py >= 0.0 && (px as usize) < w && (py as usize) < h {
            let at = (py as usize * w + px as usize) * 4;
            rgba[at..at + 3].copy_from_slice(&colour);
        }
    };
    // A fixture's lamps after everything (a tower's six lamps hang where
    // its own record and the mover on it are, and were drawn under them),
    // each a smaller disc on a ring round its fixture's place, in order.
    let lamp = |fixture: &StageFixture| fixture.cell.filter(|cell| *cell > 0);
    let order = picture
        .fixtures
        .iter()
        .filter(|f| lamp(f).is_none())
        .chain(picture.fixtures.iter().filter(|f| lamp(f).is_some()));
    for fixture in order {
        let (cx, cy) = at(fixture.x, fixture.y);
        let (cx, cy, radius) = match lamp(fixture) {
            Some(cell) => {
                let angle = f64::from(cell - 1) * std::f64::consts::TAU / 6.0;
                (
                    cx + radius * 1.8 * angle.sin(),
                    cy - radius * 1.8 * angle.cos(),
                    (radius * 0.6).max(2.0),
                )
            }
            None => (cx, cy, radius),
        };
        let level = fixture.intensity.clamp(0.0, 1.0);
        let lit = fixture.colour.map(|c| (f32::from(c) * level).round() as u8);
        if let (Some(pan), Kind::Mover) = (fixture.pan, fixture.kind)
            && level > 0.0
        {
            let (dx, dy) = (f64::from(pan.to_radians()).sin(), f64::from(pan.to_radians()).cos());
            let reach = radius * 4.0;
            let steps = (reach * 2.0) as usize;
            for step in 0..=steps {
                let t = radius + (reach - radius) * step as f64 / steps.max(1) as f64;
                plot(cx + dx * t, cy + dy * t, lit);
            }
        }
        let span = radius.ceil() as i64 + 1;
        for oy in -span..=span {
            for ox in -span..=span {
                let d = ((ox * ox + oy * oy) as f64).sqrt();
                let (px, py) = (cx + ox as f64, cy + oy as f64);
                if d <= radius - 1.0 {
                    plot(px, py, lit);
                } else if d <= radius {
                    plot(px, py, [70, 70, 78]);
                }
            }
        }
    }
    rgba
}

/// [`draw`] as a PNG file.
#[must_use]
pub fn png(picture: &StagePicture, (width, height): (u32, u32)) -> Vec<u8> {
    let (width, height) = (width.max(1), height.max(1));
    let rgba = draw(picture, (width, height));
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    // Writing to memory can't fail; a failure is an empty file.
    if let Ok(mut writer) = encoder.write_header() {
        let _ = writer.write_image_data(&rgba);
    }
    out
}

#[cfg(test)]
mod tests;
