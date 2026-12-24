//! Old Studio's light shows brought into the arrangement: a song's cue list
//! and hits (`data/songs/<set>/<song>.json`) become scenes on lighting
//! tracks in an Ignition folder, the song's clock becomes the project's
//! tempo map, its sections go on the ruler, and the venue and the libraries
//! become the project's patch and show library. Repeatable: the same files
//! give the same project, and `examples/import_old_song.rs` writes it as a
//! `.session`.
//!
//! - [`clock`]: the song's beats against its audio (the warp markers) as a
//!   tempo map, the count-in at the song's first tempo so the clock runs
//!   from beat 0 as old Studio's did.
//! - [`translate`]: the lighting item. A lane per role; on each, one
//!   set of palettes per cue that lights the role (a preset of kind set:
//!   its colour, position, level and the effects riding on them),
//!   crossfading from the clip before over the cue's fade and tracking it
//!   when the cue doesn't block; a looks lane under them; lanes of hits
//!   (each an effect clip whose effect, an FX palette, fires once). What isn't
//!   carried is listed with the reason.
//! - [`scenes`]: that item cut into scenes, a lighting track per lane, as
//!   the project holds it.
//! - [`project`]: the project around it.

pub mod clock;
pub mod drum_markers;
pub mod pairing;
pub mod project;
pub mod scenes;
pub mod translate;
pub mod venue;

pub use clock::{AudioPlan, audio_start, bar_starts, beat_of, song_clock};
pub use project::{ImportError, Imported, Sources, import};
pub use scenes::{Layer, Scene, cut};
pub use translate::{Counts, NotCarried, OldSong, Translation, translate};

#[cfg(test)]
mod tests;
