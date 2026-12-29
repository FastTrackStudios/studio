//! Which of a folder's texts is its song's: the one it was opened from and
//! is saved in. A folder names a song only as long as nothing else does: the
//! album's are `<song>/Mix/<song>.session`, and a folder can be renamed.
//!
//! An earlier version saved such a song in a new `Mix.session` beside its
//! own file, which stayed as it was. The history has all of it, so the song
//! opens as it was last saved, and says it isn't what its file says
//! (`came_back`). The next save is in its own file, and both texts from
//! before are kept beside it as copies.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use project::ProjectState;

use crate::store::StoreResult;
use crate::{
    EXTENSION, Folder, HISTORY, OnDisk, SessionError, SessionHistory, Store, Written, disk, file_error, hash_of, history_error, name_of,
    shown, stamp,
};

/// The `meta` row: the text the song is saved in.
const FILE: &str = "song_file";

/// What a text put aside, all of it in the history, is called.
const OLDER: &str = "older";

/// The `.session` files in `folder`, by name.
fn texts(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut texts: Vec<PathBuf> = entries
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|extension| extension == EXTENSION) && path.is_file())
        .collect();
    texts.sort();
    texts
}

fn stem(file: &Path) -> String {
    file.file_stem().unwrap_or_default().to_string_lossy().into_owned()
}

/// The name of the folder `folder` is in.
fn above(folder: &Path) -> Option<String> {
    let whole = std::path::absolute(folder).ok()?;
    Some(whole.parent()?.file_name()?.to_string_lossy().into_owned())
}

/// The file the song in `folder` is in, by the folder alone
/// ([`song::session_name`]): what it will be called when there's none. The
/// song open knows better, its history says ([`SessionHistory::text_file`]).
///
/// [`SessionHistory::text_file`]: crate::SessionHistory::text_file
pub fn song_file(folder: &Path) -> PathBuf {
    let texts = texts(folder);
    let stems: Vec<String> = texts.iter().map(|text| stem(text)).collect();
    // By the name it's reached by and, through a link, by its own.
    let named = [Some(folder.to_path_buf()), fs::canonicalize(folder).ok()].into_iter().flatten();
    let there = named.filter_map(|folder| {
        let name = name_of(&folder);
        let chosen = song::session_name(above(&folder).as_deref(), &name, &stems);
        stems.iter().position(|stem| stem == chosen).map(|at| texts[at].clone())
    });
    { there }
        .next()
        .unwrap_or_else(|| folder.join(format!("{}.{EXTENSION}", name_of(folder))))
}

/// Whether `file` has the name of `folder`, or of the one that's in.
fn is_named(folder: &Path, file: &Path) -> bool {
    let name = stem(file);
    let is = |folder: String| folder.trim() == name.trim();
    is(name_of(folder)) || above(folder).is_some_and(is)
}

/// Whether `folder` is a song's, worked in here or with a text of its name:
/// no place for a copy of another. A folder of copies isn't.
pub(crate) fn is_a_songs(folder: &Path) -> bool {
    let file = song_file(folder);
    folder.join(HISTORY).exists() || file.exists() && is_named(folder, &file)
}

/// Whether `one` and `other` are one file, by whatever names.
fn is_same(one: &Path, other: &Path) -> bool {
    let whole = |path: &Path| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    whole(one) == whole(other) || fs::canonicalize(one).is_ok_and(|one| fs::canonicalize(other).is_ok_and(|other| one == other))
}

/// `path` as a song: its folder and, when it's a text, that one.
pub(crate) fn of_path(path: &Path) -> (&Path, Option<&Path>) {
    let is_text = path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(EXTENSION));
    if !is_text || path.is_dir() {
        return (path, None);
    }
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
    (folder.unwrap_or(Path::new(".")), Some(path))
}

/// Refuse `path` when it's a `.session` that isn't its folder's song. What
/// opens is the folder, so another text in it (a copy saved beside the
/// song) would open the song instead, and say it had opened the copy. A
/// folder, any other file, and a text that is its folder's song pass; so
/// does any of several in a folder nobody has worked in here: it's the
/// song's from then on.
///
/// # Errors
///
/// [`SessionError::InAnotherSongsFolder`].
pub fn refuse_in_another_songs_folder(path: &Path) -> Result<(), SessionError> {
    let (folder, Some(asked)) = of_path(path) else { return Ok(()) };
    let history = folder.join(HISTORY);
    if !asked.is_file() {
        let song = song_file(folder);
        return if song.exists() { Err(another(path, &song)) } else { Ok(()) };
    }
    if !history.is_file() || texts(folder).len() < 2 {
        return Ok(());
    }
    // The history knows which. One that doesn't open says so as the song
    // is opened, which asks this again.
    Store::open(&history).map_or(Ok(()), |store| Settled::of(folder, &store, Some(asked), true).map(drop))
}

fn another(path: &Path, song: &Path) -> SessionError {
    SessionError::InAnotherSongsFolder {
        path: shown(path),
        song: stem(song),
    }
}

/// A new folder for `text` as a song of its own: beside the one it's in, by
/// its name, numbered from the second (`Song/Mix/Loud.session` in
/// `Song/Loud`).
pub fn folder_for(text: &Path) -> PathBuf {
    let (folder, _) = of_path(text);
    let whole = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    let beside = whole.parent().unwrap_or(&whole);
    let name = stem(text);
    let free = (1..).map(|n| match n {
        1 => beside.join(&name),
        n => beside.join(format!("{name} {n}")),
    });
    { free }.find(|folder| !folder.exists()).expect("some number is free")
}

/// Whether nothing can be written in `folder` by who's here: it's locked, or
/// its disk is. Tried, so asked once writing there has failed.
pub fn is_locked(folder: &Path) -> bool {
    let tried = folder.join(format!(".session-tried-{}", std::process::id()));
    match fs::File::create_new(&tried) {
        Ok(_) => {
            let _ = fs::remove_file(&tried); // Its own, and empty.
            false
        }
        Err(why) => matches!(why.kind(), ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem),
    }
}

/// The song `from` is (a text, or a song's folder), its light show too, as
/// `folder`'s: its media named where it is, and what was done in its own
/// folder since the last save in it. The new text; `from` stays as it is.
///
/// # Errors
///
/// It doesn't read, `folder` has a song, or can't be written.
pub fn copy_into(from: &Path, folder: &Path) -> Result<PathBuf, SessionError> {
    if folder.join(HISTORY).exists() || song_file(folder).exists() {
        return Err(SessionError::AlreadyASession { path: shown(folder) });
    }
    let (own, asked) = of_path(from);
    let text = asked.map_or_else(|| song_file(own), Path::to_path_buf);
    fs::create_dir_all(folder).map_err(file_error(folder))?;
    let desk = folder.join(".session-copying");
    let state = as_it_opens(own, &text, &desk);
    if desk.exists() {
        fs::remove_dir_all(&desk).map_err(file_error(&desk))?;
    }
    let state = state.inspect_err(|_| {
        let _ = fs::remove_dir(folder); // Only when nothing is in it.
    })?;
    let state = crate::kept::named_whole(state, own);
    let file = folder.join(format!("{}.{EXTENSION}", name_of(folder)));
    disk::write_over(&file, &session_text::to_text(&state), None)?.ok_or_else(|| SessionError::AlreadyASession { path: shown(folder) })?;
    Ok(file)
}

/// The song `text` in `own`, as opening it would have it: with what was done
/// since its last save. Opening writes in a song's folder, which may be
/// locked, so what opens is a copy of its files at `desk`.
fn as_it_opens(own: &Path, text: &Path, desk: &Path) -> Result<ProjectState, SessionError> {
    let said = || {
        let whole = crate::read_text(text)?;
        session_text::from_text(&whole).map_err(|error| SessionError::Text { path: shown(text), error })
    };
    if !own.join(HISTORY).is_file() || refuse_in_another_songs_folder(text).is_err() {
        return said();
    }
    let shows = Path::new(session_text::light_show::FOLDER);
    fs::create_dir_all(desk.join(shows)).map_err(file_error(desk))?;
    let histories = ["", "-wal", "-shm"].map(|part| own.join(format!("{HISTORY}{part}")));
    let shown_by = fs::read_dir(own.join(shows))
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()));
    for file in histories
        .into_iter()
        .chain(texts(own))
        .chain(shown_by)
        .filter(|file| file.is_file())
    {
        let to = desk.join(file.strip_prefix(own).unwrap_or(&file));
        let copied = fs::read(&file).and_then(|bytes| fs::write(&to, bytes)); // Not its being locked, as `fs::copy` would.
        copied.map_err(file_error(&file))?;
    }
    let session = SessionHistory::new(crate::fresh_peer());
    match session.open(&desk.join(text.file_name().unwrap_or_default())) {
        Ok(_) => {
            session.flush();
            Ok(session.state())
        }
        // Its history couldn't be read where it is: another's after all.
        Err(SessionError::InAnotherSongsFolder { .. }) => said(),
        Err(why) => Err(why),
    }
}

/// A folder's texts, told apart.
pub(crate) struct Settled {
    /// The song's.
    file: PathBuf,
    /// The one an earlier version last saved it in, beside its own.
    beside: Option<PathBuf>,
    /// Then nothing in the song's own is news: it's from before that save.
    is_older: bool,
}

/// What the history last saved.
struct Last {
    writes: Vec<(i64, Written)>,
    save: Option<crate::store::SavePoint>,
}

impl Last {
    fn of(store: &Store) -> StoreResult<Last> {
        Ok(Last {
            writes: store.writes()?,
            save: store.last_save()?,
        })
    }

    /// Whether `file` is as that left it.
    fn is_in(&self, folder: &Path, file: &Path) -> bool {
        read(folder, file)
            .is_some_and(|(disk, text)| disk.ours(&self.writes) || self.save.as_ref().is_some_and(|save| save.hash == hash_of(&text)))
    }

    /// Whether it's `file` that was saved, whoever wrote it since.
    fn was_in(&self, folder: &Path, file: &Path) -> bool {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        self.save.as_ref().is_some_and(|save| save.file == name) || self.is_in(folder, file)
    }
}

impl Settled {
    /// The text the song of `folder` is in, `asked` when it was opened by
    /// that one's name. `had_history`: `store` is of a song from before.
    ///
    /// # Errors
    ///
    /// The history is of a song in another file than `asked`: what's in the
    /// two never becomes one song.
    fn of(folder: &Path, store: &Store, asked: Option<&Path>, had_history: bool) -> Result<Settled, SessionError> {
        let asked = asked.filter(|asked| asked.is_file());
        let only = |file| Settled {
            file,
            beside: None,
            is_older: false,
        };
        let by_name = song_file(folder);
        if !had_history {
            return Ok(only(asked.map_or(by_name, |asked| in_folder(folder, asked))));
        }
        let texts = texts(folder);
        let settled = (|| {
            // Only ever a text of this folder's, whoever the history is from.
            let noted = store.meta(FILE)?.map(|name| folder.join(name));
            let noted =
                noted.filter(|file| file.parent() == Some(folder) && file.extension().is_some_and(|extension| extension == EXTENSION));
            let noted = noted.filter(|file| file.is_file() || texts.is_empty());
            let own = folder.join(format!("{}.{EXTENSION}", name_of(folder)));
            if texts.len() < 2 && (noted.is_some() || by_name == own) {
                return Ok(only(noted.unwrap_or(own)));
            }
            let last = Last::of(store)?;
            let file = match noted {
                Some(noted) => noted,
                None if by_name == own && own.is_file() => {
                    written_beside(folder, store, &last, &own, &texts)?.unwrap_or_else(|| own.clone())
                }
                None if is_named(folder, &by_name) && by_name.is_file() => by_name,
                // The folder renamed. Any other text is no news of the song.
                None => texts.iter().find(|text| last.was_in(folder, text)).unwrap_or(&own).clone(),
            };
            let beside = (!is_same(&own, &file) && file.is_file() && last.is_in(folder, &own) && !last.is_in(folder, &file)).then_some(own);
            let is_older = beside.is_some() && (is_known(folder, store, &file)? || is_before(&file, store.last_save_at()?));
            Ok(Settled { file, beside, is_older })
        })()
        .map_err(history_error(&folder.join(HISTORY)))?;
        match asked {
            None => Ok(settled),
            Some(asked) if is_same(asked, &settled.file) || settled.beside.as_ref().is_some_and(|beside| is_same(asked, beside)) => {
                Ok(settled)
            }
            Some(asked) if settled.file.exists() => Err(another(asked, &settled.file)),
            // Several, none known: this one.
            Some(asked) => Ok(only(in_folder(folder, asked))),
        }
    }
}

/// `file` by the name `folder` is reached by.
fn in_folder(folder: &Path, file: &Path) -> PathBuf {
    folder.join(file.file_name().unwrap_or_default())
}

/// `file` and all it says as one text, when it reads.
fn read(folder: &Path, file: &Path) -> Option<(OnDisk, String)> {
    let disk = OnDisk::read(folder, file).ok()?.1?;
    let text = disk.joined(folder, &project::ProjectState::default()).ok()?;
    Some((disk, text))
}

/// Whether `file` says what the song once did, word for word.
fn is_known(folder: &Path, store: &Store, file: &Path) -> StoreResult<bool> {
    read(folder, file).map_or(Ok(false), |(_, text)| store.has_save(&hash_of(&text)))
}

/// Whether `file` was last written before `at` (seconds).
fn is_before(file: &Path, at: Option<i64>) -> bool {
    let written = stamp(file).and_then(|(_, at)| at.duration_since(std::time::UNIX_EPOCH).ok());
    written
        .zip(at)
        .is_some_and(|(written, at)| i64::try_from(written.as_secs()).is_ok_and(|written| written < at))
}

/// The song's own file, when an earlier version last saved it in `by_name`
/// beside it: the one named for the folder above; else the text the history
/// began with, there before it was, of a name that has nothing of the
/// folder's (`Song backup` is a copy of `Song`).
fn written_beside(folder: &Path, store: &Store, last: &Last, by_name: &Path, texts: &[PathBuf]) -> StoreResult<Option<PathBuf>> {
    if !last.is_in(folder, by_name) {
        return Ok(None);
    }
    let others = || texts.iter().filter(|text| !is_same(text, by_name));
    let above = above(folder);
    if let Some(song) = others().find(|text| above.as_ref().is_some_and(|above| stem(text).trim() == above.trim())) {
        return Ok(Some(song.clone()));
    }
    let own = stem(by_name).to_lowercase();
    let is_apart = |text: &Path| {
        let name = stem(text).to_lowercase();
        !name.contains(&own) && !own.contains(&name)
    };
    let (first, begun) = (store.first_save()?, store.begun_at()?);
    let mut began_with = others().filter(|text| {
        is_apart(text) && is_before(text, begun) && read(folder, text).is_some_and(|(_, text)| first == Some(hash_of(&text)))
    });
    Ok(began_with.next().filter(|_| began_with.next().is_none()).cloned())
}

/// The texts of a song an earlier version saved beside its own file.
#[derive(Default)]
pub(crate) struct Before {
    /// Where that was, as it was found.
    beside: Option<(disk::Stamp, PathBuf)>,
    /// The song's own is from before that save, and still as it was.
    is_older: bool,
}

impl Folder {
    /// Which text is the song's, settled as the folder is opened.
    pub(crate) fn settle_file(&mut self, asked: Option<&Path>, had_history: bool) -> Result<(), SessionError> {
        let store = self.store.store();
        let history = self.path.join(HISTORY);
        let settled = Settled::of(&self.path, store, asked, had_history)?;
        let own = self.text_file();
        self.text = settled.file.file_name().unwrap_or_default().to_os_string();
        self.name = stem(&settled.file);
        let name = self.file_name();
        let noted = store.meta(FILE).map_err(history_error(&history))?;
        if noted.as_deref() != Some(&*name) && (noted.is_some() || settled.file != own) {
            store.set_meta(FILE, &name).map_err(history_error(&history))?;
        }
        self.before = Before {
            beside: settled.beside.map(|beside| (stamp(&beside), beside)),
            is_older: settled.is_older,
        };
        Ok(())
    }

    /// The song's text file's name, as the history notes it.
    pub(crate) fn file_name(&self) -> String {
        self.text.to_string_lossy().into_owned()
    }

    /// The text beside the song's own that has all of it, when the song's
    /// own is from before that was saved.
    pub(crate) fn saved_beside(&self) -> Option<&Path> {
        self.before
            .beside
            .as_ref()
            .filter(|_| self.before.is_older)
            .map(|(_, beside)| beside.as_path())
    }

    /// Before the song's own file is written: as it was, from before it was
    /// last saved elsewhere, it's kept beside it.
    ///
    /// # Errors
    ///
    /// It couldn't be, so it isn't to be written over.
    pub(crate) fn keep_older(&mut self) -> Result<(), SessionError> {
        if !self.before.is_older {
            return Ok(());
        }
        let file = self.text_file();
        let failed = file_error(&file);
        match fs::read_to_string(&file) {
            Ok(text) => {
                let aside = disk::write_beside(&file, OLDER, &text).map_err(failed)?;
                tracing::info!(file = ?aside, "the song's file from before it was saved beside it, kept");
            }
            Err(why) if why.kind() == std::io::ErrorKind::NotFound => {}
            Err(why) => return Err(failed(why)),
        }
        self.before.is_older = false;
        Ok(())
    }

    /// The song's file has everything now: the text an earlier version saved
    /// beside it is put aside, unless somebody else has written it since.
    pub(crate) fn put_beside_away(&mut self) {
        let Some((was, beside)) = self.before.beside.take() else { return };
        if stamp(&beside) != was {
            return;
        }
        match disk::put_aside(&beside, OLDER) {
            Ok(aside) => tracing::info!(file = ?aside, "the text an earlier version saved beside the song's own, put aside"),
            Err(why) => tracing::warn!(%why, "the text an earlier version saved beside the song's own stays there"),
        }
    }
}
