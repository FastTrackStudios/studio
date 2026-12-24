//! A look held by hand on the whole rig: what a free Lights session
//! (nothing synced: no set, no recording, no wire) starts from, and what
//! its controls will change. Written as bytes through each fixture's own
//! channel map, so it lights the rig as a desk's output would.

use fixture::{Attribute, ColorChannel};

use crate::venue::PatchTable;

/// Every fixture's level and colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub dimmer: u8,
    /// Red, green, blue.
    pub color: [u8; 3],
    pub white: u8,
}

impl Look {
    /// What a free session opens on: the rig up, a warm wash.
    pub const HOUSE: Look = Look {
        dimmer: 255,
        color: [255, 170, 110],
        white: 60,
    };

    /// The bytes it puts on the wire for `patch`: (universe, channel from
    /// 0, level), each fixture's at every address it's patched at.
    #[must_use]
    pub fn bytes(&self, patch: &PatchTable) -> Vec<(u16, u16, u8)> {
        let levels = [
            (Attribute::Dimmer, self.dimmer),
            (
                Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
                self.color[0],
            ),
            (
                Attribute::ColorAdd {
                    channel: ColorChannel::Green,
                },
                self.color[1],
            ),
            (
                Attribute::ColorAdd {
                    channel: ColorChannel::Blue,
                },
                self.color[2],
            ),
            (
                Attribute::ColorAdd {
                    channel: ColorChannel::White,
                },
                self.white,
            ),
        ];
        let mut out = Vec::new();
        for (_, fixture) in patch.iter() {
            for (attribute, level) in &levels {
                let Some(offset) = fixture.map.offset_of(attribute) else { continue };
                for address in fixture.addresses() {
                    let channel = address.start_channel.saturating_sub(1).saturating_add(offset);
                    out.push((address.universe, channel, *level));
                }
            }
        }
        out
    }
}
