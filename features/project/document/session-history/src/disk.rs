//! The song's text files as they are on disk: whether somebody else wrote
//! them, and what they changed.
//!
//! What this session writes is noted in its history **before** the files
//! are ([`Written`]), so a save cut short (a crash, the power) between a
//! song's text and its light show's is known for what it is on opening:
//! older text of our own, never an edit that takes the newer steps back.
//!
//! What somebody else wrote (by hand, a script, a synced folder) is read
//! against the text it was made from ([`take_in`]), which is kept with that
//! note: what they changed comes in on top, and steps made here since that
//! save stay.

use std::{
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use loro_project::LoroProject;
use project::ProjectState;
use session_text::light_show;

use crate::{Folder, SessionError, file_error, hash_of, history_error, shown, store::Written, unread};

/// A file's length and when it was last written: whether it changed.
pub(crate) type Stamp = Option<(u64, std::time::SystemTime)>;

pub(crate) fn stamp(file: &Path) -> Stamp {
    let meta = fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// When a song's text and its light show's were last written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Stamps {
    pub song: Stamp,
    pub show: Stamp,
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
}

fn damaged(file: &Path, why: &str) -> SessionError {
    file_error(file)(std::io::Error::new(std::io::ErrorKind::InvalidData, why))
}

impl OnDisk {
    pub(super) fn check_text(&self, folder: &Path, file: &Path) -> Result<(), SessionError> {
        let joined;
        let text = if self.show.is_some() {
            joined = self.joined(folder, &ProjectState::default())?;
            &joined
        } else {
            &self.song
        };
        session_text::from_text(text)
            .map(drop)
            .map_err(|error| SessionError::Text { path: shown(file), error })
    }

    /// Keep proof of a successful read on this computer, outside the
    /// song. A newer computer's history cannot vouch for our reader.
    fn check_saved(&self, folder: &Path, file: &Path) -> Result<(), SessionError> {
        if self.show.is_some() || self.song.len() < 64 * 1024 {
            return self.check_text(folder, file);
        }
        let Some(path) = crate::read_cache::location(folder) else {
            return self.check_text(folder, file);
        };
        let Ok(binary) = std::env::current_exe() else {
            return self.check_text(folder, file);
        };
        let Some((size, built)) = stamp(&binary) else {
            return self.check_text(folder, file);
        };
        let path = path.with_extension("text");
        let key = hash_of(&format!("{binary:?} {size} {built:?} {}", self.song_hash));
        if fs::read_to_string(&path).is_ok_and(|hash| hash == key) {
            return Ok(());
        }
        self.check_text(folder, file)?;
        if let Some(parent) = path.parent()
            && fs::create_dir_all(parent).is_ok()
        {
            let _ = fs::write(path, key);
        }
        Ok(())
    }

    /// A file cut at a complete line can still parse. Treat a strict
    /// prefix of a known save as damage, never a mass deletion.
    pub(super) fn truncated(&self, saved: &[(i64, Written)]) -> bool {
        if saved.iter().any(|(_, written)| written.song == self.song_hash) {
            return false;
        }
        let body = |s: &str| s.find("version ").unwrap_or(0);
        let text = &self.song[body(&self.song)..];
        saved.iter().any(|(_, written)| {
            let whole = &written.text[body(&written.text)..];
            whole.len() > text.len() && whole.starts_with(text)
        })
    }

    /// The folder's text files and their stamps from just before they were
    /// read, or `None` only when there is no file.
    pub fn read(folder: &Path, text_file: &Path) -> Result<(Stamps, Option<OnDisk>), SessionError> {
        let song = stamp(text_file);
        let none = Stamps { song, show: None };
        let Some(raw) = read_if_there(text_file)? else {
            return Ok((none, None));
        };
        if raw.trim_matches(['\0', ' ', '\n', '\r', '\t']).is_empty() {
            return Err(damaged(text_file, "The song file is empty."));
        }
        #[cfg(test)]
        if let Some(reading) = READING_SONG.take() {
            reading();
        }
        let (name, text) = light_show::chosen(&raw);
        let (show, show_stamp) = match name {
            Some(name) if !light_show::is_name(&name) => return Err(unread(light_show::no_name(text_file))),
            Some(name) => {
                let file = light_show::file(folder, &name);
                let stamp = stamp(&file);
                (Some((name, read_if_there(&file)?)), stamp)
            }
            None => (None, None),
        };
        let read = OnDisk {
            show,
            song: text,
            song_hash: hash_of(&raw),
        };
        Ok((Stamps { song, show: show_stamp }, Some(read)))
    }

    /// The show the song's text names.
    pub fn show_name(&self) -> Option<&str> {
        self.show.as_ref().map(|(name, _)| name.as_str())
    }

    /// The show's file, hashed as it is; none when there's none to read.
    fn show_hash(&self) -> Option<String> {
        self.show.as_ref().and_then(|(_, show)| show.as_deref()).map(hash_of)
    }

    /// Whether the files are as `written` left them. A show whose file isn't
    /// here says nothing.
    fn is(&self, written: &Written) -> bool {
        written.song == self.song_hash && self.show_hash().is_none_or(|show| written.show.as_ref() == Some(&show))
    }

    /// Whether every file is as one of `writes` left it (or was leaving it):
    /// one cut short between the two leaves them of two writes.
    pub(crate) fn ours(&self, writes: &[(i64, Written)]) -> bool {
        writes.iter().any(|(_, written)| written.song == self.song_hash)
            && self
                .show_hash()
                .is_none_or(|show| writes.iter().any(|(_, written)| written.show.as_ref() == Some(&show)))
    }

    /// The files as one session text. A show whose file isn't here is
    /// `made_from`'s, never the lighting taken away by its absence.
    pub fn joined(&self, folder: &Path, made_from: &ProjectState) -> Result<String, SessionError> {
        let Some((name, show)) = &self.show else {
            return Ok(self.song.clone());
        };
        let own = || session_text::to_text(&light_show::split(made_from).1);
        let show = show.clone().unwrap_or_else(own);
        light_show::join(&self.song, &show).map_err(|error| {
            unread(light_show::Unread::Text {
                path: light_show::file(folder, name),
                error,
            })
        })
    }

    /// Whether they are, byte for byte, what the last of `saved` wrote.
    pub fn is_last_of(&self, saved: &[(i64, Written)]) -> bool {
        saved
            .iter()
            .max_by_key(|(seq, _)| *seq)
            .is_some_and(|(_, written)| written.song == self.song_hash && written.show == self.show_hash())
    }

    /// The files' hashes, noted as saying `text` between them.
    pub fn written(&self, text: &str) -> Written {
        Written {
            text: text.to_owned(),
            song: self.song_hash.clone(),
            show: self.show_hash(),
            after: None,
        }
    }
}

#[cfg(test)]
thread_local! {
    pub(super) static READING_SONG: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
    pub(super) static SAVED_TEXT_READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The writes noted that count ([`Store::writes`](crate::store::Store::writes)).
/// Files somebody else wrote are noted before what they changed goes in the
/// history: cut short between the two, they weren't taken in yet; after,
/// the project was last made from them, whatever was noted before.
pub(super) fn writes(folder: &Folder) -> Result<Vec<(i64, Written)>, SessionError> {
    let read = || {
        let store = folder.store.store();
        let last_update = store.last_update()?;
        #[cfg(test)]
        SAVED_TEXT_READS.set(SAVED_TEXT_READS.get() + 1);
        let mut writes = store.writes()?;
        // Saved since by a build that doesn't note them: the files aren't
        // made from any of these.
        if store
            .last_save()?
            .is_some_and(|save| writes.iter().all(|(_, written)| hash_of(&written.text) != save.hash))
        {
            for (seq, _) in std::mem::take(&mut writes) {
                store.drop_write(seq)?;
            }
        }
        for (seq, _) in writes.extract_if(.., |(_, written)| written.after.is_some_and(|after| last_update <= after)) {
            store.drop_write(seq)?;
        }
        if let Some(last_taken) = writes.iter().rposition(|(_, written)| written.after.is_some()) {
            writes.drain(..last_taken);
        }
        Ok(writes)
    };
    read().map_err(history_error(&folder.path.join(crate::HISTORY)))
}

fn read_if_there(file: &Path) -> Result<Option<String>, SessionError> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(file_error(file)(why)),
    }
}

/// How many bytes of two texts are the same, from their starts and their
/// ends to where they differ.
fn alike(one: &str, other: &str) -> usize {
    let (one, other) = (one.as_bytes(), other.as_bytes());
    let head = one.iter().zip(other).take_while(|(one, other)| one == other).count();
    let tails = one[head..].iter().rev().zip(other[head..].iter().rev());
    head + tails.take_while(|(one, other)| one == other).count()
}

/// The project the text files, which say `text` now, were last made from:
/// what was changed in them is told against it. `None` when that isn't
/// known, or is the document as it is now.
fn made_from(folder: &Folder, writes: &[(i64, Written)], text: &str) -> Result<Option<ProjectState>, SessionError> {
    let history = folder.path.join(crate::HISTORY);
    let store = folder.store.store();
    // The last save that finished, the oldest, unless the one after it was
    // cut short with the files already there: then they're like that one.
    let nearest = writes.iter().rev().max_by_key(|(_, written)| alike(&written.text, text));
    if let Some((_, written)) = nearest {
        return Ok(session_text::from_text(&written.text)
            .inspect_err(|why| tracing::warn!(%why, folder = %folder.path.display(), "a text saved here doesn't read any more"))
            .ok());
    }
    // Saved by a build that kept only the text's hash: the document as it
    // was at that save, when the history goes back to it.
    let Some(save) = store.last_save().map_err(history_error(&history))? else {
        return Ok(None);
    };
    if store.last_update().map_err(history_error(&history))? == save.upto {
        return Ok(None);
    }
    let Some(stored) = store.load_upto(save.upto).map_err(history_error(&history))? else {
        return Ok(None);
    };
    let mut then = LoroProject::new(crate::fresh_peer());
    then.import_all(&stored.all()).map_err(|why| SessionError::NotAHistory {
        path: shown(&history),
        why: why.to_string(),
    })?;
    // As that save's text said it.
    let then = session_text::to_text(&then.state());
    Ok(session_text::from_text(&then)
        .inspect_err(|why| tracing::warn!(%why, folder = %folder.path.display(), "a project saved here doesn't read as text"))
        .ok())
}

/// What the files say that isn't this session's own writing, brought into
/// `doc` as one step, and noted. `None` when they're as this session left
/// them, else how many actions it took.
///
/// The files are read against the project they were last made from: only
/// what was changed in them comes in, and every step made here since stays
/// (nobody else ever saw those).
pub(super) fn take_in(
    doc: &mut LoroProject,
    folder: &mut Folder,
    disk: &OnDisk,
    writes: &[(i64, Written)],
) -> Result<Option<usize>, SessionError> {
    let history = folder.path.join(crate::HISTORY);
    if disk.truncated(writes) {
        return Err(damaged(&folder.text_file(), "The song file ends partway through a previous save."));
    }
    if !writes.iter().any(|(_, written)| written.song == disk.song_hash) {
        // Somebody else says which show it plays. (Else one chosen here and
        // not saved yet stands.)
        folder.show = disk.show_name().map(str::to_owned);
    }
    if let Some((seq, written)) = writes.iter().rev().find(|(_, written)| disk.is(written)) {
        // Builds with different vocabularies can have the same release
        // number. Trust only text already read by this reader, identified
        // by its content, never by the presence of an older history.
        disk.check_saved(&folder.path, &folder.text_file())?;
        // Whole as that write left them: the last that finished, whether or
        // not that was noted, and any after it never began.
        if writes.len() > 1 {
            folder.note_save(&written.text)?;
            folder.store.store().keep_write(*seq).map_err(history_error(&history))?;
        }
        return Ok(None);
    }
    if disk.ours(writes) {
        disk.check_text(&folder.path, &folder.text_file())?;
        return Ok(None);
    }
    let now = doc.state();
    let base = made_from(folder, writes, &disk.joined(&folder.path, &now)?)?;
    let text = disk.joined(&folder.path, base.as_ref().unwrap_or(&now))?;
    let last_save = folder.store.store().last_save().map_err(history_error(&history))?;
    if last_save.is_some_and(|save| save.hash == hash_of(&text)) {
        session_text::from_text(&text).map_err(|error| SessionError::Text {
            path: shown(&folder.text_file()),
            error,
        })?;
        // Saved by a build that kept only the joined text's hash: noted as
        // this one does.
        folder.note_written(&disk.written(&text))?;
        folder.note_finished(&text)?;
        return Ok(None);
    }
    let file = folder.text_file();
    let refused = |why| SessionError::Refused { path: shown(&file), why };
    let not_text = |error| SessionError::Text { path: shown(&file), error };
    let actions = match &base {
        Some(base) if *base != now => {
            // Read as the base was, so what has no id in the text has the
            // one it was given then; and with what hangs on something taken
            // out of the text still there, against the base.
            let theirs = match session_text::from_text(&text) {
                Ok(theirs) => theirs,
                Err(_) => {
                    let changed = session_text::import(&text, base).map_err(not_text)?;
                    base.apply_all(&changed).map_err(refused)?
                }
            };
            if theirs == *base {
                Vec::new()
            } else {
                let merged = loro_project::merged(base, &now, &theirs);
                session_text::import(&session_text::to_text(&merged), &now).map_err(not_text)?
            }
        }
        _ => session_text::import(&text, &now).map_err(not_text)?,
    };
    // What was done before is in the history, so what comes next is this.
    folder.keep(doc);
    folder.check()?;
    let apart = base.is_some_and(|base| base != now);
    if actions.is_empty() {
        folder.note_written(&disk.written(&text))?;
    } else {
        let after = folder.store.store().last_update().map_err(history_error(&history))?;
        let written = Written {
            after: Some(after),
            ..disk.written(&text)
        };
        folder.note_written(&written)?;
        let found = folder.found(doc, apart, &text);
        if let Err(why) = doc.execute_all(&actions) {
            let store = folder.store.store();
            for (seq, _) in store
                .writes()
                .map_err(history_error(&history))?
                .iter()
                .filter(|(_, noted)| *noted == written)
            {
                store.drop_write(*seq).map_err(history_error(&history))?;
            }
            return Err(refused(why));
        }
        folder.taken(found);
        folder.keep(doc);
        folder.check()?;
    }
    folder.note_finished(&text)?;
    Ok(Some(actions.len()))
}

/// Files this session doesn't read, moved beside themselves
/// (`<name>.changed-outside`) so writing over them loses nothing.
pub(crate) fn keep_aside(files: impl IntoIterator<Item = PathBuf>) -> Result<(), SessionError> {
    for file in files {
        match put_aside(&file, "changed-outside") {
            Ok(aside) => tracing::warn!(file = %aside.display(), "a text changed outside doesn't read: kept beside the song"),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
            Err(why) => return Err(file_error(&file)(why)),
        }
    }
    Ok(())
}

/// `file` moved beside itself, `what` added to its name (`<name>.<what>`,
/// numbered from the second). What it's called then.
pub(crate) fn put_aside(file: &Path, what: &str) -> std::io::Result<PathBuf> {
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let aside = (1..)
        .map(|n| match n {
            1 => file.with_file_name(format!("{name}.{what}")),
            n => file.with_file_name(format!("{name}.{what}-{n}")),
        })
        .find(|aside| !aside.exists())
        .expect("some number is free");
    fs::rename(file, &aside)?;
    Ok(aside)
}

/// `text` in a file of its own beside `file`, named after it with `what`
/// added (`<name>.<what>`, numbered from the second).
pub(crate) fn write_beside(file: &Path, what: &str, text: &str) -> std::io::Result<PathBuf> {
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    for n in 1.. {
        let beside = match n {
            1 => file.with_file_name(format!("{name}.{what}")),
            n => file.with_file_name(format!("{name}.{what}-{n}")),
        };
        match fs::File::create_new(&beside) {
            Ok(mut to) => {
                to.write_all(text.as_bytes())?;
                to.sync_all()?;
                return Ok(beside);
            }
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(why) => return Err(why),
        }
    }
    unreachable!("some number is free")
}

/// `text` written over `file`, last seen as `seen` (none: not there):
/// beside it, on the disk, then moved over it, so neither a crash nor the
/// power going leaves half a file or an empty one. How it's stamped then, or
/// `None`, and nothing written, when somebody else wrote it since it was
/// seen. A link's own file is the one written.
pub(crate) fn write_over(file: &Path, text: &str, seen: Stamp) -> Result<Option<Stamp>, SessionError> {
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let partial = file.with_file_name(format!(".{name}.partial"));
    fs::File::create(&partial)
        .and_then(|mut to| to.write_all(text.as_bytes()).and_then(|()| to.sync_all()))
        .map_err(file_error(&partial))?;
    // Moved, it keeps its stamp: one read after the move could be somebody
    // else's write already.
    let written = stamp(&partial);
    if stamp(&file) != seen {
        // Left behind, the next write goes over it.
        let _ = fs::remove_file(&partial);
        return Ok(None);
    }
    fs::rename(&partial, &file).map_err(file_error(&file))?;
    // Confirm the rename too. A failed directory sync means the new
    // name may be visible without surviving a power loss.
    #[cfg(unix)]
    if let Some(folder) = file.parent() {
        let folder = if folder.as_os_str().is_empty() { Path::new(".") } else { folder };
        fs::File::open(folder).and_then(|dir| dir.sync_all()).map_err(file_error(folder))?;
    }
    Ok(Some(written))
}

/// Media belonging to a song travels with its folder. Rewrite only a
/// known local root, never another library's file with the same basename.
pub(crate) fn local_media(doc: &mut LoroProject, folder: &mut Folder) -> Result<(), SessionError> {
    let history = folder.path.join(crate::HISTORY);
    let prior = folder
        .store
        .store()
        .meta("song_folder")
        .map_err(history_error(&history))?
        .map(PathBuf::from);
    let here = &folder.path;
    let relative = |source: &str| {
        let path = Path::new(source);
        if !path.is_absolute() {
            return None;
        }
        let tail = prior
            .iter()
            .chain([here])
            .filter(|root| root.is_absolute())
            .find_map(|root| path.strip_prefix(root).ok())?;
        if tail.as_os_str().is_empty() || tail.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return None;
        }
        Some(tail.to_string_lossy().into_owned())
    };
    // History synchronises what everybody is hearing, including temporary
    // auditions. Like the song text, reopen on the chosen take instead.
    let state = doc.state();
    let edits: Vec<_> = audio_item::sources_changed(state.items.all(), relative)
        .into_iter()
        .map(project::ProjectAction::from)
        .chain(state.end_lane_auditions().map(Into::into))
        .collect();
    if !edits.is_empty() && doc.newer().is_none() {
        doc.mend(&edits).map_err(|why| SessionError::Refused {
            path: shown(&history),
            why,
        })?;
        folder.keep(doc);
        folder.check()?;
    }
    if prior.as_deref() != Some(folder.path.as_path()) {
        folder
            .store
            .store()
            .set_meta("song_folder", &shown(&folder.path))
            .map_err(history_error(&history))?;
    }
    Ok(())
}

/// Keep the old inode until the history commit has finished too. If the
/// volume fills after rename, the new text must stay consistent with the
/// pending history entry, and the old text must still be available.
pub(crate) fn publish(
    file: &Path,
    text: &str,
    seen: Stamp,
    finish: impl FnOnce() -> Result<(), SessionError>,
) -> Result<Option<Stamp>, SessionError> {
    let previous = if seen.is_some() {
        match previous(file) {
            Ok(path) => Some(path),
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(why) => return Err(file_error(file)(why)),
        }
    } else {
        None
    };
    let written = write_over(file, text, seen);
    if matches!(written, Ok(Some(_)))
        && let Err(why) = finish()
    {
        let Some(path) = previous else { return Err(why) };
        return Err(file_error(file)(std::io::Error::other(format!(
            "Song written, but history did not finish: {why}. Previous song kept at {}",
            path.display()
        ))));
    }
    if let Some(path) = previous
        && let Err(why) = fs::remove_file(&path)
    {
        tracing::warn!(file=%path.display(),%why,"the previous song text remains beside the save");
    }
    written
}

fn previous(file: &Path) -> std::io::Result<PathBuf> {
    let source = fs::canonicalize(file)?;
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    for number in 1u64.. {
        let suffix = if number == 1 { String::new() } else { format!("-{number}") };
        let path = file.with_file_name(format!("{name}.previous{suffix}"));
        match fs::hard_link(&source, &path) {
            Ok(()) => return Ok(path),
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => return Err(why),
            // A removable volume (exFAT) may not support hard links.
            Err(_) => {}
        }
        let mut from = fs::File::open(&source)?;
        let mut to = match fs::File::create_new(&path) {
            Ok(to) => to,
            Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(why) => return Err(why),
        };
        if let Err(why) = std::io::copy(&mut from, &mut to).and_then(|_| to.sync_all()) {
            let _ = fs::remove_file(&path);
            return Err(why);
        }
        return Ok(path);
    }
    unreachable!("all previous song names taken")
}
