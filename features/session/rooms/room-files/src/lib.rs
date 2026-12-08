//! Rooms as plain files in a folder the configuration names: the
//! [`RoomStore`] Studio runs. One file a room, `<id>.room`, read again on
//! every call and written whole, so the folder can be on any disk, a USB
//! stick, or inside a folder something else syncs: Studio only reads and
//! writes files there (no Drive, no server).
//!
//! **A room's file** is Styx text like a `.session`: a `version` line, then
//! one field a line in a fixed order, a field left out when it holds
//! nothing:
//!
//! ```text
//! version 1
//! id sunday-band-x7k2
//! name "Sunday band"
//! org "grace"
//! live {addrs ("127.0.0.1:4100"), endpoint "cody", leader "Cody", relays ()}
//! setlist {kind "setlist", path "Setlists/Sunday.setlist", title "Sunday"}
//! guests ({first_ms 10, id "a1b2c3", last_ms 40, name "Guest a1b2c3", visits 2})
//! ```
//!
//! A file that doesn't read is left as it is and said in
//! [`RoomStore::problems`]; it doesn't stop the others loading. A room's
//! file is written beside itself (`.part`) and moved over it, so a reader
//! never sees half of one.

use std::{
    fs,
    path::{Path, PathBuf},
};

use room::{Guest, Live, Loaded, Room, RoomAction, RoomError, RoomId, RoomStore, Rooms};
use styx_tree::Payload;

/// The version of the file's format this build writes and reads.
pub const VERSION: u64 = 1;

/// A room's file's extension.
pub const EXTENSION: &str = "room";

/// The rooms in `folder`.
pub struct RoomFiles {
    folder: PathBuf,
}

impl RoomFiles {
    /// The rooms in `folder` (made when the first room is).
    pub fn new(folder: impl Into<PathBuf>) -> RoomFiles {
        RoomFiles { folder: folder.into() }
    }

    fn path_of(&self, id: &RoomId) -> PathBuf {
        self.folder.join(format!("{}.{EXTENSION}", id.as_str()))
    }

    /// Every room file there, read: the rooms, and what didn't read.
    fn read_all(&self) -> (Vec<Room>, Vec<String>) {
        let mut rooms = Vec::new();
        let mut problems = Vec::new();
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return (rooms, problems);
        };
        let mut paths: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == EXTENSION))
            .collect();
        paths.sort();
        for path in paths {
            match fs::read_to_string(&path)
                .map_err(|why| why.to_string())
                .and_then(|text| room_of(&text))
            {
                Ok(room) => rooms.push(room),
                Err(why) => problems.push(format!("{}: {why}", path.display())),
            }
        }
        (rooms, problems)
    }

    fn keep(&self, room: &Room) -> Result<(), RoomError> {
        let not_kept = |path: &Path, why: std::io::Error| RoomError::NotKept {
            why: format!("{}: {why}", path.display()),
        };
        fs::create_dir_all(&self.folder).map_err(|why| not_kept(&self.folder, why))?;
        let path = self.path_of(&room.id);
        let part = path.with_extension(format!("{EXTENSION}.part"));
        fs::write(&part, text(room)).map_err(|why| not_kept(&part, why))?;
        fs::rename(&part, &path).map_err(|why| not_kept(&path, why))
    }
}

impl RoomStore for RoomFiles {
    fn rooms(&self) -> Rooms {
        Rooms::from_rooms(self.read_all().0)
    }

    fn execute(&self, action: RoomAction) -> Result<(), RoomError> {
        let before = self.rooms();
        let after = before.apply(&action)?;
        // Only the room the action names changed: write it.
        for room in after.rooms() {
            if before.room(&room.id) != Some(room) {
                self.keep(room)?;
            }
        }
        Ok(())
    }

    fn problems(&self) -> Vec<String> {
        self.read_all().1
    }
}

/// A room as its file holds it.
pub fn text(room: &Room) -> String {
    let mut out = format!(
        "version {VERSION}\nid {}\nname {}\norg {}\n",
        room.id.as_str(),
        session_text::value_text(&room.name),
        session_text::value_text(&room.org)
    );
    if let Some(live) = &room.live {
        out.push_str(&format!("live {}\n", session_text::value_text(live)));
    }
    if let Some(setlist) = &room.setlist {
        out.push_str(&format!("setlist {}\n", session_text::value_text(setlist)));
    }
    if !room.guests.is_empty() {
        out.push_str(&format!("guests {}\n", session_text::value_text(&room.guests)));
    }
    out
}

/// A field that's text, bare (`grace`) or quoted (`"Sunday band"`).
fn text_of(value: &styx_tree::Value) -> Result<String, String> {
    match &value.payload {
        Some(Payload::Scalar(scalar)) => Ok(scalar.text.clone()),
        _ => Err("it isn't text".into()),
    }
}

/// The room a file's text holds.
///
/// # Errors
///
/// What doesn't read, and in which field.
pub fn room_of(text: &str) -> Result<Room, String> {
    let root = styx_tree::parse(text).map_err(|why| format!("it isn't Styx: {why}"))?;
    let Some(Payload::Object(object)) = &root.payload else {
        return Err("expected fields".into());
    };
    let (mut version, mut id, mut name, mut org) = (None, None, None, None);
    let (mut live, mut setlist, mut guests): (Option<Live>, Option<Loaded>, Vec<Guest>) = (None, None, Vec::new());
    for entry in &object.entries {
        let Some(Payload::Scalar(key)) = &entry.key.payload else {
            return Err("a field without a name".into());
        };
        let value = &entry.value;
        let read = |what: &str, why: String| format!("`{what}`: {why}");
        match key.text.as_str() {
            "version" => version = Some(session_text::value_of::<u64>(value).map_err(|why| read("version", why))?),
            "id" => id = Some(RoomId::parse(&text_of(value).map_err(|why| read("id", why))?).map_err(|why| read("id", why.to_string()))?),
            "name" => name = Some(text_of(value).map_err(|why| read("name", why))?),
            "org" => org = Some(text_of(value).map_err(|why| read("org", why))?),
            "live" => live = Some(session_text::value_of(value).map_err(|why| read("live", why))?),
            "setlist" => setlist = Some(session_text::value_of(value).map_err(|why| read("setlist", why))?),
            "guests" => guests = session_text::value_of(value).map_err(|why| read("guests", why))?,
            other => return Err(format!("no field is called `{other}`")),
        }
    }
    match version {
        Some(VERSION) => {}
        Some(other) => return Err(format!("this build reads version {VERSION}, not {other}")),
        None => return Err("`version` is missing".into()),
    }
    Ok(Room {
        id: id.ok_or("`id` is missing")?,
        name: name.ok_or("`name` is missing")?,
        org: org.ok_or("`org` is missing")?,
        live,
        setlist,
        guests,
    })
}

#[cfg(test)]
mod tests;
