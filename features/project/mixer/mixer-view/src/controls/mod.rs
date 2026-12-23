//! What the strips share that isn't drawn by the pack: the plug-in GUIs an
//! insert opens in place (the FX row over the strips; its Frame page is
//! #856's), and the mixer's state on screen (`mixer-store`), named here
//! under the paths the strip uses.

#[allow(dead_code)] // the plug-in GUIs' registry: nothing registers one yet
mod fx_slots;

pub use fx_slots::{EMBED_H, EmbeddedFx, EmbeddedFxGuis, EmbeddedFxRenderer, FxSlotStack, use_embedded_fx_guis};
// The mixer's state, shared with the arrangement's track panel: its own
// crate (`mixer-store`), named here under the paths the controls use.
pub(crate) use mixer_store::{
    Execute, Held, MeterFeed, commit, commit_group, run, use_execute, use_live_track, use_strips, use_track_store, written,
};
