//! Emptied: its types moved up into contracts, where the rest of Studio can
//! depend on them without depending on lighting.
//!
//! - `Attribute`, `ColorChannel`, `Curve`, `ChannelMap`, `ChanId` are the
//!   `fixture` contract's;
//! - `Vec3`, `Quat`, `Placement`, `PatchEntry`, `DmxAddress` the `patch`
//!   contract's;
//! - `OutputSummary` the `dmx-out` contract's.
//!
//! Nothing depends on this crate now. It stays only because removing it
//! touches the root manifest, which is the integrator's to edit.
