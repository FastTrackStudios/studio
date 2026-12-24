//! Moving heads on the wire, after everything: what's sent can jump from one
//! frame to another that isn't the next (back from [blind](crate::Target::blind),
//! a freeze or a fixture test let go), and the safety stage before the outlet
//! never sees it. So, as each frame goes out ([`Turning::keep`]):
//!
//! - **An aim is never mixed.** On the way back from blind a head is sent to
//!   the live aim at once: a byte between two aims is neither, and a coarse
//!   and a fine byte mixed apart are a jitter.
//! - **A head kept out of a zone is dark till it's there.** Sent further than
//!   its speed takes it in a moment ([`BEHIND_SECONDS`]), it's dark for as
//!   long as it needs at that speed.
//!
//! A head under test is above this, as it's above the show's rules, until the
//! test lets go of it.

use crate::Lights;

/// How far behind its aim a head may be and still be lit, seconds of its
/// turning: the frames a show's own move is ahead of the wire.
pub const BEHIND_SECONDS: f32 = 0.1;

/// Pan or tilt of a head: its channels (from 0), and its whole turn, degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    pub coarse: u16,
    pub fine: Option<u16>,
    pub turns_deg: f32,
}

/// A moving head at one of its addresses.
#[derive(Debug, Clone, PartialEq)]
pub struct Head {
    pub universe: u16,
    /// Its pan and tilt, those it has.
    pub axes: [Option<Axis>; 2],
    /// The channels that are its light: at 0, it's dark.
    pub light: Vec<u16>,
    /// Kept out of a zone while lit: how fast it turns, degrees a second.
    pub kept_out: Option<f32>,
}

/// Where a head is, as far as the wire can tell.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Place {
    /// Pan and tilt, degrees from the end of their travel.
    at: [f32; 2],
    /// Sent further than it can have come yet.
    coming: bool,
}

/// Every head's place, by the head's own in the list it was last kept with.
#[derive(Debug, Default)]
pub(crate) struct Turning {
    heads: Vec<(Head, Option<Place>)>,
    last: f64,
}

impl Head {
    /// Where `levels` (its universe) sends it.
    fn sent(&self, levels: &[u8]) -> [f32; 2] {
        let byte = |channel: u16| levels.get(usize::from(channel)).copied().unwrap_or(0);
        self.axes.map(|axis| {
            axis.map_or(0.0, |axis| {
                let coarse = byte(axis.coarse);
                let share = match axis.fine {
                    Some(fine) => f32::from(u16::from_be_bytes([coarse, byte(fine)])) / f32::from(u16::MAX),
                    None => f32::from(coarse) / 255.0,
                };
                share * axis.turns_deg
            })
        })
    }

    fn aim_channels(&self) -> impl Iterator<Item = u16> {
        self.axes.iter().flatten().flat_map(|axis| [Some(axis.coarse), axis.fine]).flatten()
    }
}

impl Turning {
    /// `lights` as they go out at `at` seconds. `live` is what plays, when
    /// `lights` isn't parked; `tested` (universe, channel) is under test.
    pub(crate) fn keep(&mut self, heads: &[Head], lights: &mut Lights, live: Option<&Lights>, tested: &[(u16, u16, u8)], at: f64) {
        if !self.heads.iter().map(|(head, _)| head).eq(heads) {
            // The rig or its rules changed: each head goes on from its place.
            let was = std::mem::take(&mut self.heads);
            let place = |head: &Head| {
                was.iter()
                    .find(|(w, _)| (w.universe, w.axes) == (head.universe, head.axes))
                    .and_then(|(_, p)| *p)
            };
            self.heads = heads.iter().map(|head| (head.clone(), place(head))).collect();
        }
        #[expect(clippy::cast_possible_truncation, reason = "seconds between two frames")]
        let seconds = (at - self.last).clamp(0.0, 1.0) as f32;
        self.last = at;
        for (head, place) in &mut self.heads {
            let Some(slot) = lights.numbers.iter().position(|n| *n == head.universe) else {
                continue;
            };
            let levels = &mut lights.levels[slot];
            if let Some(live) = live.and_then(|live| live.universe(head.universe)) {
                for channel in head.aim_channels().map(usize::from).filter(|channel| *channel < live.len()) {
                    levels[channel] = live[channel];
                }
            }
            let Some(speed) = head.kept_out else { continue };
            let sent = head.sent(&levels[..]);
            let Some(now) = place else {
                // Nobody knows: the safety stage keeps it dark as it starts.
                *place = Some(Place { at: sent, coming: false });
                continue;
            };
            for (at, to) in now.at.iter_mut().zip(sent) {
                *at += (to - *at).clamp(-speed * seconds, speed * seconds);
            }
            let behind = now.at.iter().zip(sent).map(|(at, to)| (to - at).abs()).fold(0.0, f32::max);
            now.coming = if now.coming {
                behind > 0.5
            } else {
                behind > speed * BEHIND_SECONDS
            };
            let under_test = tested
                .iter()
                .any(|(universe, channel, _)| *universe == head.universe && head.aim_channels().any(|aim| aim == *channel));
            if now.coming && !under_test {
                for channel in &head.light {
                    if let Some(level) = levels.get_mut(usize::from(*channel)) {
                        *level = 0;
                    }
                }
            }
        }
    }
}
