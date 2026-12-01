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
    let fixtures = patch
        .fixtures()
        .filter_map(|patched| {
            let placement = patched.placement.as_ref()?;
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
            Some(StageFixture {
                chan: patched.fixture.chan,
                name: if patched.fixture.name.is_empty() { format!("{}", patched.fixture.chan) } else { patched.fixture.name.clone() },
                x: placement.position.x,
                y: placement.position.y,
                kind: if mover { Kind::Mover } else { Kind::Wash },
                intensity: if bytes.is_some() { intensity } else { 0.0 },
                colour: colour.map(|c| (c * 255.0).round() as u8),
                pan: if mover { wide(&Attribute::Pan, &Attribute::PanFine, 540.0) } else { None },
                tilt: if mover { wide(&Attribute::Tilt, &Attribute::TiltFine, 270.0) } else { None },
                patched: address.is_some(),
            })
        })
        .collect();
    StagePicture { fixtures }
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
