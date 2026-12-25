//! light-safety-engine's tests, modules of the library.

mod movement;
mod no_alloc;
mod ootb;
mod rules;
mod wire;

use fixture::{Attribute, ChanId};
use light_arena::{Alloc, Map};

/// A frame's values: each fixture's dimmer, and a shutter strobe on some.
pub fn values(dimmers: &[(ChanId, f32)], strobes: &[(ChanId, f32)]) -> Map<'static, (ChanId, Attribute), f32> {
    let mut map = Alloc::Global.map_with_capacity(dimmers.len() + strobes.len());
    for (chan, level) in dimmers {
        map.insert((*chan, Attribute::Dimmer), *level);
    }
    for (chan, level) in strobes {
        map.insert((*chan, Attribute::Strobe), *level);
    }
    map
}

/// Flashes in the busiest second of `levels` (one fixture's intensity, a
/// frame each, `hz` frames a second): rises from below a quarter to half
/// or more, as `light_frames::flashing` counts them.
pub fn peak_hz(levels: &[f32], hz: usize) -> usize {
    let mut lit = false;
    let mut rises = Vec::with_capacity(levels.len());
    for level in levels {
        let rise = !lit && *level >= 0.5;
        if rise {
            lit = true;
        } else if lit && *level < 0.25 {
            lit = false;
        }
        rises.push(usize::from(rise));
    }
    rises.windows(hz.min(rises.len()).max(1)).map(|w| w.iter().sum()).max().unwrap_or(0)
}
