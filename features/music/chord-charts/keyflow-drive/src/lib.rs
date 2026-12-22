//! An account's charts on Drive, as Keyflow keeps them (docs/web.md, "Keyflow's
//! library"). A chart is a song: `Studio/Songs/<Title>/<Title>.session`, the
//! chart inside it as the typed document, so Session opens the same file and
//! `.kf` is never the stored form.
//!
//! - [`list`]: the songs, from the folder walk, none of them read.
//! - [`read()`]: one song read when it's opened, with the version it was read at ([`Held`]).
//! - [`new_song`]: a chart made as a song, named by a name nothing has.
//! - [`save()`]: the page's song written over the version [`Held`], never over
//!   another. A change made elsewhere meanwhile is merged when the two don't
//!   overlap ([`Saved::Merged`]), else the page's version is kept as a second,
//!   named song ([`Saved::Copied`]).
//!
//! Generic over `DriveAccess`: no I/O of its own, so the fake runs every rule.

mod account;
mod debounce;
mod merge;
mod save;
mod songs;

pub use account::Account;
pub use debounce::{Debounce, Ticket};
pub use merge::merge;
pub use save::{Saved, keep_copy, save};
pub use songs::{Created, Held, Listed, ReadError, SONGS, SongError, list, new_song, read, session_path, title_of};

#[cfg(test)]
mod tests;
