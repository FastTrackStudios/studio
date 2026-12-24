//! A [`Target`] as a [`parameters::Address`], and back: the bridge until
//! an envelope points at an `Address` itself (`features/signal/chain/WIRING.md`).
//!
//! A strip's, a send's, an item's or the master's parameter is its holder
//! and its name in `parameters::strip`; an effect's is the slot and its
//! number; a REAPER envelope named nothing else is the track and
//! `other/<its chunk's name>`, so no name it has can be taken for a
//! strip's.

use alloc::format;

use effect_chains::BlockId;
use item::ItemId;
use parameters::{Address, Holder, ParameterId, strip};
use routing::SendId;
use track::TrackId;

use crate::Target;

/// What a [`Target::Other`]'s name starts with as a parameter's name.
pub const OTHER: &str = parameters::names::OTHER;

impl Target {
    /// The parameter it moves, as `parameters` addresses one.
    pub fn address(&self) -> Address {
        let named = |holder, name: &str| Address::new(holder, name);
        match self {
            Target::Volume(track) => named(Holder::Track(track.0), strip::VOLUME),
            Target::VolumePreFx(track) => named(Holder::Track(track.0), strip::VOLUME_PRE_FX),
            Target::Pan(track) => named(Holder::Track(track.0), strip::PAN),
            Target::PanPreFx(track) => named(Holder::Track(track.0), strip::PAN_PRE_FX),
            Target::Width(track) => named(Holder::Track(track.0), strip::WIDTH),
            Target::WidthPreFx(track) => named(Holder::Track(track.0), strip::WIDTH_PRE_FX),
            Target::Mute(track) => named(Holder::Track(track.0), strip::MUTE),
            Target::SendVolume(send) => named(Holder::Send(send.0), strip::VOLUME),
            Target::SendPan(send) => named(Holder::Send(send.0), strip::PAN),
            Target::SendMute(send) => named(Holder::Send(send.0), strip::MUTE),
            Target::ItemVolume(item) => named(Holder::Item(item.0), strip::VOLUME),
            Target::ItemPan(item) => named(Holder::Item(item.0), strip::PAN),
            Target::ItemMute(item) => named(Holder::Item(item.0), strip::MUTE),
            Target::ItemPitch(item) => named(Holder::Item(item.0), strip::PITCH),
            Target::TakeVolume { item, lane } => named(
                Holder::Take {
                    item: item.0,
                    lane: lane.0,
                },
                strip::VOLUME,
            ),
            Target::MasterVolume => named(Holder::Master, strip::VOLUME),
            Target::MasterPan => named(Holder::Master, strip::PAN),
            Target::Parameter { slot, index } => Address::new(Holder::Slot(slot.0), *index),
            Target::Other { track, name } => Address::new(Holder::Track(track.0), ParameterId::Name(format!("{OTHER}{name}"))),
        }
    }

    /// The target `address` is, if an envelope can move it.
    pub fn from_address(address: &Address) -> Option<Target> {
        let name = match &address.parameter {
            ParameterId::Number(index) => {
                return match address.holder {
                    Holder::Slot(slot) => Some(Target::Parameter {
                        slot: BlockId(slot),
                        index: *index,
                    }),
                    Holder::Track(_)
                    | Holder::Send(_)
                    | Holder::Item(_)
                    | Holder::Master
                    | Holder::Take { .. }
                    | Holder::Project
                    | Holder::Lighting
                    | Holder::Video => None,
                };
            }
            ParameterId::Name(name) => name.as_str(),
        };
        Some(match (address.holder, name) {
            (Holder::Track(track), strip::VOLUME) => Target::Volume(TrackId(track)),
            (Holder::Track(track), strip::VOLUME_PRE_FX) => Target::VolumePreFx(TrackId(track)),
            (Holder::Track(track), strip::PAN) => Target::Pan(TrackId(track)),
            (Holder::Track(track), strip::PAN_PRE_FX) => Target::PanPreFx(TrackId(track)),
            (Holder::Track(track), strip::WIDTH) => Target::Width(TrackId(track)),
            (Holder::Track(track), strip::WIDTH_PRE_FX) => Target::WidthPreFx(TrackId(track)),
            (Holder::Track(track), strip::MUTE) => Target::Mute(TrackId(track)),
            (Holder::Track(track), other) => Target::Other {
                track: TrackId(track),
                name: other.strip_prefix(OTHER)?.into(),
            },
            (Holder::Send(send), strip::VOLUME) => Target::SendVolume(SendId(send)),
            (Holder::Send(send), strip::PAN) => Target::SendPan(SendId(send)),
            (Holder::Send(send), strip::MUTE) => Target::SendMute(SendId(send)),
            (Holder::Item(item), strip::VOLUME) => Target::ItemVolume(ItemId(item)),
            (Holder::Item(item), strip::PAN) => Target::ItemPan(ItemId(item)),
            (Holder::Item(item), strip::MUTE) => Target::ItemMute(ItemId(item)),
            (Holder::Item(item), strip::PITCH) => Target::ItemPitch(ItemId(item)),
            (Holder::Take { item, lane }, strip::VOLUME) => Target::TakeVolume {
                item: ItemId(item),
                lane: comping::LaneId(lane),
            },
            (Holder::Master, strip::VOLUME) => Target::MasterVolume,
            (Holder::Master, strip::PAN) => Target::MasterPan,
            (
                Holder::Send(_)
                | Holder::Item(_)
                | Holder::Master
                | Holder::Slot(_)
                | Holder::Take { .. }
                | Holder::Project
                | Holder::Lighting
                | Holder::Video,
                _,
            ) => return None,
        })
    }
}
