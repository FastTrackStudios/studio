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
    StagePicture { fixtures: readings(patch, library, universe).into_iter().filter(|reading| reading.placed).map(|reading| reading.fixture).collect() }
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
    patch
        .fixtures()
        .map(|patched| {
            let placement = patched.placement.as_ref();
            let fixture_type = library.get(&patched.fixture.fixture_type);
            let mode = fixture_type.and_then(|t| t.modes.get(&patched.fixture.mode));
            let mover = fixture_type.is_some_and(|t| t.movement.is_some());
            let address = patched.addresses.first();
            let bytes = address.and_then(|a| universe(a.universe).map(|levels| (levels, usize::from(a.start_channel.max(1)) - 1)));
            let read = |attr: &Attribute| -> Option<f32> {
                let (levels, start) = bytes?;
                let offset = usize::from(mode?.channels.offset_of(attr)?);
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
            let channel = |c: ColorChannel| read(&Attribute::ColorAdd { channel: c });
            let (r, g, b) = (channel(ColorChannel::Red), channel(ColorChannel::Green), channel(ColorChannel::Blue));
            let (white, amber) = (channel(ColorChannel::White).unwrap_or(0.0), channel(ColorChannel::Amber).unwrap_or(0.0));
            let has_colour = r.is_some() || g.is_some() || b.is_some() || white > 0.0 || amber > 0.0;
            let mix = |emitter: Option<f32>, from_amber: f32| (emitter.unwrap_or(0.0) + white + amber * from_amber).min(1.0);
            let colour = if has_colour { [mix(r, 1.0), mix(g, 0.75), mix(b, 0.0)] } else { [1.0, 1.0, 1.0] };
            let intensity = read(&Attribute::Dimmer).unwrap_or(if has_colour { 1.0 } else { 0.0 });
            let fixture = StageFixture {
                chan: patched.fixture.chan,
                name: if patched.fixture.name.is_empty() { format!("{}", patched.fixture.chan) } else { patched.fixture.name.clone() },
                x: placement.map_or(0.0, |p| p.position.x),
                y: placement.map_or(0.0, |p| p.position.y),
                kind: if mover { Kind::Mover } else { Kind::Wash },
                intensity: if bytes.is_some() { intensity } else { 0.0 },
                colour: colour.map(|c| (c * 255.0).round() as u8),
                pan: if mover { wide(&Attribute::Pan, &Attribute::PanFine, 540.0) } else { None },
                tilt: if mover { wide(&Attribute::Tilt, &Attribute::TiltFine, 270.0) } else { None },
                patched: address.is_some(),
            };
            Reading { fixture, placed: placement.is_some(), address: address.map(|a| (a.universe, a.start_channel)), strobe: read(&Attribute::Strobe) }
        })
        .collect()
}

/// Where the plan's fixtures are: the least and most `x` and `y`, a metre
/// of room round them.
pub fn bounds(picture: &StagePicture) -> ((f64, f64), (f64, f64)) {
    let xs = picture.fixtures.iter().map(|f| f.x);
    let ys = picture.fixtures.iter().map(|f| f.y);
    let (x0, x1) = xs.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
    let (y0, y1) = ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
    if picture.fixtures.is_empty() { ((-1.0, 1.0), (-1.0, 1.0)) } else { ((x0 - 1.0, x1 + 1.0), (y0 - 1.0, y1 + 1.0)) }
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
    for fixture in &picture.fixtures {
        let (cx, cy) = at(fixture.x, fixture.y);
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
