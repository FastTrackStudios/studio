//! Songs and setlists as plain files in two folders, read and written
//! through the file system and nothing else: [`FolderStore`], the
//! [`setlist::SetlistStore`] Studio runs. Where the folders are is
//! configuration (a value handed down, [`Folders`]); the same folders work
//! on any disk, a USB stick, or inside a folder another program syncs.
//!
//! **The files** are readable, scriptable [Styx](https://styx.bearcove.eu)
//! text, like a session's `.session` ([`text`]): a `version` line, one
//! field a line in a fixed order, defaults left out, ids in the text,
//! refusals with a line and column.
//!
//! - **A song** is `<its folder>/<name>.song`, beside its session: the
//!   song's facts travel with its recording, so copying a song's folder to
//!   another library copies the song. Paths in it (its session, its
//!   arrangements, its chart) are relative to its folder. A session folder
//!   with no song file is a song too, named for the folder: old Studio's
//!   songs were just session folders.
//! - **A setlist** is `<name>.setlist` anywhere under the setlists' folder.
//!   It names its songs by id, never by place, so it loads wherever the
//!   songs' folder is. Old Studio's setlist files (one song a line) still
//!   load ([`old`]); one is rewritten in this form only when it's changed,
//!   its old text kept beside it once as `<name>.setlist.v0`.
//! - **An event** is `<name>.event` anywhere under the setlists' folder;
//!   an old **series** (`<id>.series`) is read as a recurring event and
//!   written back as `<id>.event`, its text kept as `<id>.series.v0`.
//! - **A person** is `People/<key>.person`, **a team** `Teams/<id>.team`,
//!   in the setlists' folder (anywhere under it is read).
//!
//! A song whose folder isn't on this disk is a typed "not here" on its
//! entry ([`setlist::NotHere`]); a file that doesn't read is a
//! [`setlist::FileProblem`]. Neither stops a setlist loading.

mod files;
pub mod old;
mod store;
pub mod text;

pub use files::Disk;
pub use text_files::{Files, InMemory, MemoryFiles};
pub use store::{
    EVENT, FolderStore, Folders, Loaded, OLD_KEPT, ORG, PEOPLE_FOLDER, PERSON, SERIES, SERIES_KEPT, SETLIST, SONG, SetlistFile, TEAM,
    TEAMS_FOLDER,
};

#[cfg(test)]
mod tests;
