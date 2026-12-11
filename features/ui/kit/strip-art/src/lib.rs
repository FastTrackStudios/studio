//! The strip's art: REAPER's mixer and track-panel chrome drawn as Dioxus
//! components emitting SVG ([`art`]), and the canonical FastTrackStudio
//! palette it is coloured from ([`theme`]). Props in, SVG out: no track, no
//! engine, no pointer state, so the mixer, the track panel and a test all
//! draw the same strip. Moved as it was from old daw-ui's `art` and `theme`
//! (studio `6985ad98f`, `kit/daw-ui/src/{art,theme}`).

pub mod art;
pub mod theme;
