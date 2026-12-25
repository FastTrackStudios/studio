//! An account's charts on Drive, as Keyflow keeps them (docs/web.md, "Keyflow's
//! library"). A chart is a song: `Studio/Songs/<Title>/<Title>.session`, the
//! chart inside it as the typed document, so Session opens the same file and
//! `.kf` is never the stored form.
//!
//! - [`list`]: the songs, from the folder walk, none of them read.
//! - [`read()`]: one song read when it's opened, with the version it was read at ([`Held`]).
//! - [`new_song`]: a chart made as a song, named by a name nothing has.
//! - [`what_changed`]: what making a song of a chart's text changed in it (a file
//!   brought in is checked with it).
//! - [`save()`]: the page's song written over the version [`Held`], never over
//!   another. A change made elsewhere meanwhile is merged when the two don't
//!   overlap ([`Saved::Merged`]), else the page's version is kept as a second,
//!   named song ([`Saved::Copied`]).
//!
//! - [`Account::waiting`], [`Account::resume`]: a change that couldn't be written,
//!   as something to put away, and taken up again by a later page.
//!
//! - [`Account::keep_marks`]: a person's own marks over a chart, in a file
//!   beside the song, two devices' brought together.
//!
//! Generic over `DriveAccess`: no I/O of its own, so the fake runs every rule.

mod account;
mod debounce;
mod kept;
mod marks;
mod merge;
mod save;
mod songs;

pub use account::{Account, Looked, Merges, Waiting};
pub use debounce::{Debounce, Ticket};
pub use kept::{Changes, what_changed};
pub use marks::marks_path;
pub use merge::merge;
pub use save::{Saved, keep_copy, save};
pub use songs::{Created, Held, Listed, ReadError, SONGS, SongError, list, new_song, read, session_path, title_of};

#[cfg(test)]
mod tests;
