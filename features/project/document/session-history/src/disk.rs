//! The song's text files as they are on disk: whether somebody else wrote
//! them, and what they changed.
//!
//! What this session writes is noted in its history **before** the files
//! are ([`Written`]), so a save cut short (a crash, the power) between a
//! song's text and its light show's is known for what it is on opening:
//! older text of our own, never an edit that takes the newer steps back.
//!
//! What somebody else wrote (by hand, a script, a synced folder) is read
//! against the text it was made from ([`take_in`]): what they changed
//! comes in on top, and steps made here since that save stay.

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use loro_project::LoroProject;
use session_text::light_show;

use crate::{Folder, SessionError, file_error, hash_of, history_error, shown, store::Written, unread};

/// A file's length and when it was last written: whether it changed.
type Stamp = Option<(u64, std::time::SystemTime)>;

fn stamp(file: &Path) -> Stamp {
    let meta = fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// When a song's text and its light show's were last written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Stamps {
    song: Stamp,
    show: Stamp,
}

impl Stamps {
    pub fn of(folder: &Folder) -> Stamps {
        Stamps {
            song: stamp(&folder.text_file()),
            show: folder.show_file().and_then(|show| stamp(&show)),
        }
    }
}

/// A song's text files, read.
pub(crate) struct OnDisk {
    /// The show the song's text names, and its file's text (none when the
    /// file isn't here: not synced yet, moved).
    pub show: Option<(String, Option<String>)>,
    /// The song's text without the line naming its show.
    song: String,
    /// The song's text file, hashed as it is.
    song_hash: String,
    /// As the files were just before they were read.
    pub stamps: Stamps,
}

impl OnDisk {
    /// The folder's text files, or `None` with no text. An empty file is
    /// none too: a write cut short by the machine going down, never a song.
    pub fn read(folder: &Path, text_file: &Path) -> Result<Option<OnDisk>, SessionError> {
        let song = stamp(text_file);
        let Some(raw) = read_if_there(text_file)? else { return Ok(None) };
        if raw.trim_matches(['\0', ' ', '\n', '\r', '\t']).is_empty() {
            tracing::warn!(file = %text_file.display(), "the song's text is empty: read as not there");
            return Ok(None);
        }
        let (name, text) = light_show::chosen(&raw);
        let (show, show_stamp) = match name {
            Some(name) => {
                let file = light_show::file(folder, &name);
                let stamp = stamp(&file);
                (Some((name, read_if_there(&file)?)), stamp)
            }
            None => (None, None),
        };
        Ok(Some(OnDisk {
            show,
            song: text,
            song_hash: hash_of(&raw),
            stamps: Stamps { song, show: show_stamp },
        }))
    }

    /// Whether every file is as one of `writes` left it (or was leaving it).
    fn ours(&self, writes: &[Written]) -> bool {
        let song = writes.iter().any(|written| written.song == self.song_hash);
        let show = match &self.show {
            Some((_, Some(show))) => {
                let hash = hash_of(show);
                writes.iter().any(|written| written.show.as_ref() == Some(&hash))
            }
            // No show, or its file isn't here: nothing it could have changed.
            Some((_, None)) | None => true,
        };
        song && show
    }

    /// The files as one session text. A show whose file isn't here is the
    /// history's own (`doc`), never the lighting taken away by its absence.
    pub fn joined(&self, folder: &Path, doc: &LoroProject) -> Result<String, SessionError> {
        let Some((name, show)) = &self.show else { return Ok(self.song.clone()) };
        let own = || session_text::to_text(&light_show::split(&doc.state()).1);
        let show = show.clone().unwrap_or_else(own);
        light_show::join(&self.song, &show).map_err(|error| {
            unread(light_show::Unread::Text {
                path: light_show::file(folder, name),
                error,
            })
        })
    }

    /// The files' hashes, noted as saying the document at `version`.
    pub fn written(&self, version: Vec<u8>) -> Written {
        Written {
            version,
            song: self.song_hash.clone(),
            show: self.show.as_ref().and_then(|(_, show)| show.as_deref()).map(hash_of),
        }
    }
}

fn read_if_there(file: &Path) -> Result<Option<String>, SessionError> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(file_error(file)(why)),
    }
}

/// What the files say that isn't this session's own writing, brought into
/// `doc` as one step, and noted. `None` when they're as this session left
/// them, else how many actions it took.
///
/// The files are read against the document as it was when they were last
/// written from it: only what was changed in them comes in, and every step
/// made here since stays (nobody else ever saw those).
pub(crate) fn take_in(doc: &mut LoroProject, folder: &mut Folder, disk: &OnDisk) -> Result<Option<usize>, SessionError> {
    let history = folder.path.join(crate::HISTORY);
    let writes = folder.store.store().writes().map_err(history_error(&history))?;
    if disk.ours(&writes) {
        return Ok(None);
    }
    let text = disk.joined(&folder.path, doc)?;
    let last_save = folder.store.store().last_save().map_err(history_error(&history))?;
    if let Some(save) = last_save.filter(|save| save.hash == hash_of(&text)) {
        // Saved by a build that kept only the joined text's hash: noted as
        // this one does, when the document hasn't moved on since.
        if writes.is_empty() && folder.store.store().last_update().map_err(history_error(&history))? == save.upto {
            folder.note_written(&disk.written(doc.version()), true)?;
        }
        return Ok(None);
    }
    let file = folder.text_file();
    let refused = |why| SessionError::Refused { path: shown(&file), why };
    let not_text = |error| SessionError::Text { path: shown(&file), error };
    let now = doc.state();
    let version = doc.version();
    // The oldest is the last save that finished: what the text was made from.
    let base = writes.first().filter(|written| written.version != version);
    let merged = match base.and_then(|base| Some((base, doc.state_at(&base.version)?))) {
        Some((base, then)) => {
            let changed = session_text::import(&text, &then).map_err(not_text)?;
            match doc.state_with(&base.version, &changed) {
                Some(merged) => Some((base.version.clone(), merged.map_err(refused)?)),
                None => None,
            }
        }
        None => None,
    };
    let target = match &merged {
        Some((_, merged)) => session_text::to_text(merged),
        None => text.clone(),
    };
    let actions = session_text::import(&target, &now).map_err(not_text)?;
    if !actions.is_empty() {
        doc.execute_all(&actions).map_err(refused)?;
    }
    folder.keep(doc);
    folder.check()?;
    // The document is what the text says, or more: then the text is still
    // from the save before.
    let (at, alone) = match merged {
        Some((base, _)) => (base, false),
        None => (doc.version(), true),
    };
    folder.note_written(&disk.written(at), alone)?;
    folder.note_save(&text)?;
    Ok(Some(actions.len()))
}

/// Files this session doesn't read, moved beside themselves
/// (`<name>.changed-outside`) so writing over them loses nothing.
pub(crate) fn keep_aside(files: impl IntoIterator<Item = PathBuf>) -> Result<(), SessionError> {
    for file in files {
        let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let aside = (1..)
            .map(|n| match n {
                1 => file.with_file_name(format!("{name}.changed-outside")),
                n => file.with_file_name(format!("{name}.changed-outside-{n}")),
            })
            .find(|aside| !aside.exists())
            .expect("some number is free");
        match fs::rename(&file, &aside) {
            Ok(()) => tracing::warn!(file = %aside.display(), "a text changed outside doesn't read: kept beside the song"),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
            Err(why) => return Err(file_error(&file)(why)),
        }
    }
    Ok(())
}

/// `text` written to `file`: beside it, on the disk, then moved over it, so
/// neither a crash nor the power going leaves half a file or an empty one.
/// A link's own file is the one written.
pub(crate) fn write_whole(file: &Path, text: &str) -> Result<(), SessionError> {
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let partial = file.with_file_name(format!(".{name}.partial"));
    fs::File::create(&partial)
        .and_then(|mut to| to.write_all(text.as_bytes()).and_then(|()| to.sync_all()))
        .map_err(file_error(&partial))?;
    fs::rename(&partial, &file).map_err(file_error(&file))?;
    // The move itself on the disk. A system that can't open a folder (or a
    // drive that won't) has the file whole all the same.
    #[cfg(unix)]
    if let Some(Ok(folder)) = file.parent().map(fs::File::open) {
        let _ = folder.sync_all();
    }
    Ok(())
}
