//! What a song comes back with that its file doesn't say: changes made here
//! and never saved, and what something else has written in the file since.
//! All of it is kept as the song opens (`disk`, `recovery`); this knows
//! that it is so, for whoever opened it to be told and to choose.
//!
//! The document says what the file does at one version of it, the `clean`
//! one: at another, the song has changes that aren't saved. What an app
//! does by itself as it opens a song ([`SessionHistory::settling`]) or
//! finds its media ([`SessionHistory::mend`]) leaves a clean song clean, or
//! the next opening would call it somebody's change.

use project::ProjectState;
use project_file::{CameBack, Version as SongVersion, When};

use crate::{Checkpoint, Folder, Inner, OnDisk, SessionHistory, Stamps, kept, store::StoreResult};

/// The `meta` rows: the clean version when it isn't the last save's
/// ([`NONE`]: there's none, whatever the save points say), and a question
/// nobody has answered yet.
const CLEAN: &str = "clean";
const NONE: &str = "-";
const QUESTION: &str = "came_back";

/// How long a file something else writes must stay as it is to be read.
const STILL: std::time::Duration = std::time::Duration::from_millis(200);

/// What's known of it, with the folder open.
#[derive(Default)]
pub(crate) struct Back {
    /// The document's version that says what the text files do.
    clean: Option<Vec<u8>>,
    /// The song as it is at that version, once it's been changed from there:
    /// undoing makes new versions, and one that says the same is saved too.
    as_saved: Option<ProjectState>,
    /// The version last found to say something else.
    differs_at: Option<Vec<u8>>,
    /// Noted in the history file that there's no clean version.
    noted_none: bool,
    /// Opened with steps past its last save, the last made then: whether
    /// they come to anything is still to be looked at.
    look: Option<When>,
    said: Option<CameBack>,
    /// Taken in from the files just now, still to be kept in the history.
    found: Option<Found>,
    /// The files as something else left them while the song was open, looked
    /// at already.
    looked: Option<Stamps>,
    /// Exact text of the version the person was shown.
    offered: Option<crate::store::Written>,
}

/// What something else wrote in the song's files, taken in.
pub(crate) struct Found {
    /// The document's version before.
    before: Vec<u8>,
    /// With changes in it that were never saved: when the last was made.
    unsaved: Option<When>,
    outside: When,
    /// The files as they were found, as one text.
    text: String,
    /// And as the disk has them, before a save writes them again.
    stamps: Stamps,
}

impl Back {
    /// The files say what the document does at `version`, or at none.
    fn clean_is(&mut self, version: Option<Vec<u8>>) {
        self.clean = version;
        self.as_saved = None;
        self.differs_at = None;
    }
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

fn seconds(at: std::time::SystemTime) -> When {
    let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    When(i64::try_from(since.as_secs()).unwrap_or(i64::MAX))
}

impl Folder {
    /// Whether `doc` says what the files do.
    pub(crate) fn is_clean(&self, doc: &crate::LoroProject) -> bool {
        self.back.clean.as_ref().is_some_and(|clean| doc.is_at(clean))
    }

    /// Before the files are read, whether the history has anything past
    /// their last save.
    pub(crate) fn recall(&mut self, doc: &crate::LoroProject) -> StoreResult<()> {
        let store = self.store.store();
        let version = doc.version();
        let noted = store.meta(CLEAN)?;
        let noted_none = noted.as_deref() == Some(NONE);
        let last = store.last_update()?;
        let is_last_save = || Ok::<_, crate::StoreError>(store.last_save()?.is_some_and(|save| save.upto >= last));
        let clean = !noted_none && (noted.as_deref() == Some(hex(&version).as_str()) || is_last_save()?);
        self.back = Back {
            clean: clean.then_some(version),
            noted_none,
            ..Back::default()
        };
        Ok(())
    }

    /// The song isn't what its file says, whatever the last save was.
    pub(crate) fn is_not_the_file(&mut self) {
        self.back.clean_is(None);
    }

    /// `doc` was changed by the app itself, clean before.
    pub(crate) fn still_clean(&mut self, doc: &crate::LoroProject) {
        if self.is_clean(doc) {
            return;
        }
        let version = doc.version();
        let at = hex(&version);
        self.back.clean_is(Some(version));
        self.store
            .write_until_done("what the song's file says", move |store| store.set_meta(CLEAN, &at));
    }

    /// The files are read: a question left unanswered is asked again, and
    /// steps past the last save are to be looked at.
    pub(crate) fn recalled(&mut self, doc: &crate::LoroProject) -> StoreResult<()> {
        if self.back.found.is_some() || self.is_clean(doc) || self.seen.song.is_none() {
            return Ok(());
        }
        let store = self.store.store();
        self.back.said = store.meta(QUESTION)?.and_then(|said| serde_json::from_str(&said).ok());
        if self.back.said.is_none() {
            self.back.look = Some(self.last_change());
        }
        Ok(())
    }

    /// When the song was last changed here.
    fn last_change(&self) -> When {
        When(self.store.store().last_change().ok().flatten().unwrap_or_else(kept::now))
    }

    /// Gone on to from another song, open here all along: whether it's
    /// saved is looked at as if it had been opened.
    pub(crate) fn look_again(&mut self, doc: &crate::LoroProject) {
        if self.back.said.is_none() && self.seen.song.is_some() && !self.is_clean(doc) {
            self.back.look = Some(self.last_change());
        }
    }

    /// `text`, written by something else, is about to come in on top of
    /// `doc`; `apart` when `doc` has steps the files were never made from.
    #[must_use]
    pub(crate) fn found(&self, doc: &crate::LoroProject, apart: bool, text: &str) -> Found {
        let unsaved = (apart && !self.is_clean(doc)).then(|| self.last_change());
        let stamps = Stamps::of(self);
        let written = stamps.song.or(self.seen.song);
        Found {
            before: doc.version(),
            unsaved,
            outside: written.map_or(When(kept::now()), |(_, at)| seconds(at)),
            text: text.to_owned(),
            stamps,
        }
    }

    /// It came in.
    pub(crate) fn taken(&mut self, found: Found) {
        self.back.found = Some(found);
    }

    /// The files and `version` of the document say the same from now on.
    pub(crate) fn now_clean(&mut self, version: Vec<u8>) {
        self.answered();
        self.still_clean_at(version);
    }

    /// The files are about to be written: until that's done they may say
    /// neither what they did nor what the song does.
    pub(crate) fn being_written(&mut self) {
        self.back.as_saved = None;
    }

    /// The files were written from `version`, the song as `state`, while
    /// more was done to it perhaps; no state when they said so already.
    pub(crate) fn now_saved(&mut self, version: Vec<u8>, state: Option<ProjectState>) {
        let as_saved = state.or_else(|| self.back.as_saved.take());
        self.now_clean(version);
        self.back.as_saved = as_saved;
    }

    /// As [`now_clean`](Self::now_clean), with what's said still to say.
    pub(crate) fn still_clean_at(&mut self, version: Vec<u8>) {
        self.back.clean_is(Some(version));
        if std::mem::take(&mut self.back.noted_none) {
            self.store
                .write_until_done("what the song's file says", |store| store.set_meta(CLEAN, ""));
        }
    }

    /// The files say something else than any version of the document, noted
    /// for the next opening too.
    fn note_unlike_its_file(&mut self) {
        self.back.clean = None;
        self.back.noted_none = true;
        self.store
            .write_until_done("the song isn't as its file has it", |store| store.set_meta(CLEAN, NONE));
    }

    /// Nobody has to say any more which they want.
    fn answered(&mut self) {
        self.back.offered = None;
        self.back.look = None;
        if self.back.said.take().is_some_and(|said| said.is_a_question()) {
            self.store.write_until_done("the song chosen", |store| store.set_meta(QUESTION, ""));
        }
    }
}

impl Inner {
    pub(crate) fn came_back(&self) -> Option<&CameBack> {
        self.folder.as_ref()?.back.said.as_ref()
    }

    pub(crate) fn is_clean(&self) -> bool {
        self.folder.as_ref().is_some_and(|folder| folder.is_clean(&self.doc))
    }

    /// The document is about to change: what a saved song says now is kept,
    /// to know it by when all that comes is undone.
    pub(crate) fn about_to_change(&mut self) {
        let Inner { doc, folder, .. } = self;
        if let Some(folder) = folder.as_mut().filter(|folder| folder.is_clean(doc)) {
            folder.back.as_saved = Some(doc.state());
        }
    }

    /// Whether the song's files say what it does, changes made and undone
    /// again included. None with no song file. Each version is compared
    /// once, and one that differs mostly does so near the beginning.
    pub(crate) fn is_saved(&mut self) -> Option<bool> {
        let Inner { doc, folder, .. } = self;
        let folder = folder.as_mut()?;
        if folder.is_clean(doc) {
            return Some(true);
        }
        let Some(as_saved) = &folder.back.as_saved else {
            return Some(false);
        };
        if folder.back.differs_at.as_ref().is_some_and(|version| doc.is_at(version)) {
            return Some(false);
        }
        let is_back = *as_saved == doc.state();
        if is_back {
            folder.still_clean(doc);
        } else {
            folder.back.differs_at = Some(doc.version());
        }
        Some(is_back)
    }

    /// After what the app does by itself: a song that `was` clean before
    /// stays one.
    pub(crate) fn still_clean(&mut self, was: bool) {
        if let Some(folder) = self.folder.as_mut().filter(|_| was) {
            folder.still_clean(&self.doc);
        }
    }

    /// What was just taken in from the files, kept so either side can be
    /// gone back to: the song as it was here as a step, and the file as it
    /// was found as a version of the song, when it's not the song now.
    pub(crate) fn keep_found(&mut self) {
        let Some(found) = self.folder.as_mut().and_then(|folder| folder.back.found.take()) else {
            return;
        };
        let version = self.doc.version();
        if found.before.len() <= 1 {
            // Built from its text: nothing was here before.
            if let Some(folder) = &mut self.folder {
                folder.now_clean(version);
            }
            return;
        }
        let was = if found.unsaved.is_some() {
            "Changes not saved"
        } else {
            "As it was here"
        };
        let before = self.keep_two_steps(found.before, was, "Its file, changed outside, came in");
        let file_kept_as = found
            .unsaved
            .and_then(|_| self.keep_file_found(found.text, found.outside, found.stamps));
        let said = CameBack {
            unsaved: found.unsaved,
            outside: Some(found.outside),
            before: Some(before),
            file_kept_as,
            ..CameBack::default()
        };
        let Some(folder) = &mut self.folder else { return };
        folder.back.look = None;
        if said.is_a_question() {
            // The save point noted for the files is of what they say, which
            // isn't what the song does.
            folder.back.clean_is(None);
            folder.back.noted_none = true;
            let asked = serde_json::to_string(&said).expect("a question serializes");
            folder.store.write_until_done("what the song came back with", move |store| {
                store.set_meta(CLEAN, NONE)?;
                store.set_meta(QUESTION, &asked)
            });
        } else {
            folder.still_clean_at(version);
        }
        folder.back.said = Some(said);
    }

    /// The file as it was found, a version of the song's. Its name.
    fn keep_file_found(&mut self, text: String, when: When, stamps: Stamps) -> Option<String> {
        let folder = self.folder.as_ref()?;
        // Kept as it was noticed, before it came in.
        if let Some(waiting) = folder.back.said.as_ref().filter(|said| said.waiting)
            && waiting.file_kept_as.is_some()
            && folder.back.looked == Some(stamps)
        {
            return waiting.file_kept_as.clone();
        }
        let song = self.kept.files.song.as_mut()?;
        let taken: Vec<&str> = song.versions.iter().map(|version| version.name.as_str()).collect();
        let name = history::unique_mark_name(&format!("File changed outside {}", kept::stamp(when.0)), &taken);
        let kept = folder.store.store().put_checkpoint(&Checkpoint {
            name: name.clone(),
            at: self.kept.history.revision().0 as i64,
            parent: None,
            text,
            when: when.0,
        });
        if let Err(why) = kept {
            tracing::warn!(%why, "the song's file, changed outside, couldn't be kept as a version of it");
            return None;
        }
        song.versions.push(SongVersion {
            path: format!("{}/{name}", folder.text_file().display()),
            name: name.clone(),
            when,
            parent: None,
        });
        Some(name)
    }

    /// `file`, written by something else while the song is open, waits to be
    /// chosen or not.
    fn wait_with(&mut self, file: FileNow, written: Stamps, differences: Vec<String>) {
        let unsaved = !self.is_clean();
        let Some(folder) = &mut self.folder else { return };
        folder.back.looked = Some(written);
        // Its own last save put back: nothing in it that isn't known here.
        if unsaved && crate::disk::writes(folder).is_ok_and(|saved| file.disk.is_last_of(&saved)) {
            folder.seen = written;
            folder.answered();
            return;
        }
        let outside = file.stamps.song.map_or(When(kept::now()), |(_, at)| seconds(at));
        let unsaved = unsaved.then(|| folder.last_change());
        folder.back.said = None;
        folder.back.look = None;
        folder.back.offered = Some(file.disk.written(&file.text));
        let file_kept_as = self.keep_file_found(file.text, outside, written);
        let Some(folder) = &mut self.folder else { return };
        folder.back.said = Some(CameBack {
            unsaved,
            outside: Some(outside),
            before: None,
            file_kept_as,
            waiting: true,
            differences,
        });
    }

    /// The song's file as it is on disk, as one text.
    pub(crate) fn file_now(&self) -> Result<FileNow, String> {
        let folder = self.folder.as_ref().ok_or("the song has never been saved")?;
        FileNow::read(&folder.path, &folder.text_file(), &self.doc.state())
    }

    /// The document was brought to `file`: it's what the song was last
    /// made from, and nothing is unsaved.
    pub(crate) fn is_the_file(&mut self, file: &FileNow) {
        let Inner { doc, folder, .. } = self;
        let Some(folder) = folder else { return };
        folder.keep(doc);
        folder.show = file.disk.show_name().map(str::to_owned);
        let noted = folder
            .check()
            .and_then(|()| folder.note_written(&file.disk.written(&file.text)))
            .and_then(|()| folder.note_finished(&file.text));
        match noted {
            Ok(()) => {
                folder.seen = file.stamps;
                folder.now_clean(doc.version());
            }
            Err(why) => tracing::warn!(%why, "the song is as its file has it, which couldn't be noted"),
        }
    }

    /// The song was brought to `to`: what it came back with was asked about
    /// and this is the answer, when it's one.
    pub(crate) fn went_back(&mut self, to: &history::RestoreTo, file: Option<&FileNow>) {
        use history::RestoreTo;
        let Some(folder) = &mut self.folder else { return };
        let said = folder.back.said.clone().unwrap_or_default();
        match to {
            RestoreTo::Step { revision } if said.before == Some(revision.0) => folder.answered(),
            RestoreTo::Version { name } if said.file_kept_as.as_ref() == Some(name) => {
                folder.answered();
                // Not saved over yet, it's what the file says.
                if let Ok(file) = self.file_now()
                    && !differs(&file.text, &self.doc.state())
                {
                    self.is_the_file(&file);
                }
            }
            _ => {}
        }
        if let Some(file) = file {
            self.is_the_file(file);
        }
    }
}

/// The song's files as they are on disk ([`Inner::file_now`]).
pub(crate) struct FileNow {
    stamps: Stamps,
    disk: OnDisk,
    pub(crate) text: String,
}

impl FileNow {
    pub(crate) fn read(folder: &std::path::Path, path: &std::path::Path, current: &ProjectState) -> Result<Self, String> {
        let (stamps, disk) = OnDisk::read(folder, path).map_err(|why| why.to_string())?;
        let disk = disk.ok_or("the song has never been saved")?;
        let text = disk.joined(folder, current).map_err(|why| why.to_string())?;
        Ok(Self { stamps, disk, text })
    }

    pub(crate) fn unchanged(&self, folder: &std::path::Path, path: &std::path::Path) -> bool {
        let show = self
            .disk
            .show_name()
            .and_then(|name| crate::disk::stamp(&session_text::light_show::file(folder, name)));
        self.stamps
            == Stamps {
                song: crate::disk::stamp(path),
                show,
            }
    }
}

/// Whether `text` says anything `state` doesn't.
fn differs(text: &str, state: &ProjectState) -> bool {
    session_text::to_text(state) != text && session_text::import(text, state).is_ok_and(|actions| !actions.is_empty())
}

impl SessionHistory {
    /// [`is_saved`](Self::is_saved) and [`came_back`](Self::came_back) at
    /// one moment. None while the session is being changed: ask again, it
    /// says nothing of the song. Never waits.
    pub fn stands(&self) -> Option<(Option<bool>, Option<CameBack>)> {
        let mut inner = self.shared.inner.try_lock().ok()?;
        Some((inner.is_saved(), inner.came_back().cloned()))
    }

    /// Whether the song's file says what the song does: nothing was done
    /// since, or all of it was undone. None with no song file, and while the
    /// session is being changed (ask again): this never waits.
    pub fn is_saved(&self) -> Option<bool> {
        self.shared.inner.try_lock().ok()?.is_saved()
    }

    /// What the song came back with that its file doesn't say, once
    /// [`look_back`](Self::look_back) has looked, until it's saved, gone
    /// back from or [`kept`](Self::keep_came_back). Never waits.
    pub fn came_back(&self) -> Option<CameBack> {
        self.shared.inner.try_lock().ok()?.folder.as_ref()?.back.said.clone()
    }

    /// Everything the song came back with is wanted: nothing more to say.
    pub fn keep_came_back(&self) {
        if let Some(folder) = &mut self.inner().folder {
            folder.answered();
        }
    }

    /// Look whether something else has written the song's files while it's
    /// open, and say so ([`came_back`](Self::came_back)): nothing of it goes
    /// in the song, which is as it was, and the file as it was found is kept
    /// as a version. `differences` puts what the second has otherwise than
    /// the first in words. Asks the disk, and reads the song's whole text
    /// when it was written: on a thread that can wait.
    pub fn look_outside(&self, differences: impl FnOnce(&ProjectState, &ProjectState) -> Vec<String>) {
        // A save under way writes it itself, and takes in what's there.
        let Ok(_saving) = self.shared.saving.try_lock() else { return };
        let (id, folder, file, show, seen, looked) = {
            let inner = self.inner();
            let Some(folder) = &inner.folder else { return };
            (
                inner.id,
                folder.path.clone(),
                folder.text_file(),
                folder.show_file(),
                folder.seen,
                folder.back.looked,
            )
        };
        let now = || Stamps {
            song: crate::disk::stamp(&file),
            show: show.as_ref().and_then(|show| crate::disk::stamp(show)),
        };
        let written = now();
        // Not there (its disk is away, or it's being replaced) is no other version.
        if written == seen || Some(written) == looked || written.song.is_none() || seen.song.is_none() {
            return;
        }
        drop(_saving);
        // Whoever writes it may be at it still.
        std::thread::sleep(STILL);
        if now() != written {
            return;
        }
        let (version, state) = {
            let inner = self.inner();
            if inner.id != id {
                return;
            }
            (inner.doc.version(), inner.doc.state())
        };
        let read = || -> Result<Option<(FileNow, Vec<project::ProjectAction>)>, String> {
            let (stamps, disk) = OnDisk::read(&folder, &file).map_err(|why| why.to_string())?;
            let Some(disk) = disk else { return Ok(None) };
            let text = disk.joined(&folder, &state).map_err(|why| why.to_string())?;
            let actions = session_text::import(&text, &state).map_err(|why| why.to_string())?;
            Ok(Some((FileNow { stamps, disk, text }, actions)))
        };
        let read = read();
        let differences = match &read {
            Ok(Some((_, actions))) if !actions.is_empty() => state
                .apply_all(actions)
                .map(|theirs| differences(&state, &theirs))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let Ok(_saving) = self.shared.saving.try_lock() else { return };
        if now() != written {
            return;
        }
        let mut inner = self.inner();
        if inner.id != id
            || inner
                .folder
                .as_ref()
                .is_none_or(|folder| folder.seen != seen || folder.back.looked != looked)
        {
            return;
        }
        let (file, actions) = match read {
            Ok(Some(read)) => read,
            // Not whole (yet): looked at again once it's written again.
            other => {
                if let Err(why) = other {
                    tracing::warn!(%why, "the song's file was written by something else, and can't be read");
                }
                if let Some(folder) = &mut inner.folder {
                    folder.back.looked = Some(written);
                }
                return;
            }
        };
        if actions.is_empty() {
            if inner.doc.is_at(&version) {
                inner.is_the_file(&file);
            }
            return;
        }
        inner.wait_with(file, written, differences);
    }

    /// The song stays as it is here, whatever its file was changed to: the
    /// next save writes it over. The file as it was found is a version of it.
    pub fn keep_mine(&self) -> Result<(), String> {
        let _saving = self.shared.saving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut inner = self.inner();
        let file = inner.file_now()?;
        let folder = inner.folder.as_mut().ok_or("No song is open")?;
        Folder::check_drive(&folder.path.join(crate::HISTORY), folder.file).map_err(|why| why.to_string())?;
        if !folder
            .back
            .said
            .as_ref()
            .is_some_and(|said| said.waiting && said.file_kept_as.is_some())
        {
            return Err("The other version couldn't be kept. Check the song folder before saving.".into());
        }
        let written = file.disk.written(&file.text);
        if folder.back.offered.as_ref() != Some(&written) || folder.back.looked != Some(Stamps::of(folder)) {
            return Err("The file changed again. Compare it again before choosing.".into());
        }
        // Record exactly the text we declined. Until the next save the
        // document differs from that text, even after a restart.
        folder.note_unlike_its_file();
        folder
            .check()
            .and_then(|()| folder.note_written(&written))
            .and_then(|()| folder.note_finished(&file.text))
            .map_err(|why| why.to_string())?;
        folder.seen = folder.back.looked.expect("the stamps matched");
        folder.saved_text = None;
        folder.answered();
        Ok(())
    }

    /// Combine the two only if the file is still the version offered.
    pub fn take_both(&self) -> Result<(), String> {
        let _saving = self.shared.saving.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut inner = self.inner();
        let file = inner.file_now()?;
        let Inner { doc, folder, .. } = &mut *inner;
        let folder = folder.as_mut().ok_or("No song is open")?;
        Folder::check_drive(&folder.path.join(crate::HISTORY), folder.file).map_err(|why| why.to_string())?;
        if folder.back.offered.as_ref() != Some(&file.disk.written(&file.text)) {
            return Err("The file changed again. Compare it again before choosing.".into());
        }
        let saved = crate::disk::writes(folder).map_err(|why| why.to_string())?;
        crate::disk::take_in(doc, folder, &file.disk, &saved).map_err(|why| why.to_string())?;
        folder.seen = file.stamps;
        inner.keep_found();
        if let Some(folder) = &mut inner.folder {
            folder.answered();
        }
        drop(inner);
        drop(_saving);
        self.changed();
        Ok(())
    }

    /// The song's file as a song, for a copy of it.
    ///
    /// # Errors
    /// It doesn't read, in words.
    pub fn file_as_song(&self) -> Result<ProjectState, String> {
        let file = self.inner().file_now()?;
        session_text::from_text(&file.text).map_err(|why| why.to_string())
    }

    /// Whether [`look_back`](Self::look_back) has anything to look at.
    pub fn is_to_look_back(&self) -> bool {
        self.inner().folder.as_ref().is_some_and(|folder| folder.back.look.is_some())
    }

    /// Whether the steps the song came back with past its last save come to
    /// anything its file doesn't say. A song's whole text is read and
    /// compared, so on a thread that can wait; the song isn't held meanwhile.
    pub fn look_back(&self) {
        let (id, version, state, folder, file) = {
            let inner = self.inner();
            let Some(folder) = inner.folder.as_ref().filter(|folder| folder.back.look.is_some()) else {
                return;
            };
            (
                inner.id,
                inner.doc.version(),
                inner.doc.state(),
                folder.path.clone(),
                folder.text_file(),
            )
        };
        let text = OnDisk::read(&folder, &file).and_then(|(_, disk)| disk.map(|disk| disk.joined(&folder, &state)).transpose());
        let changed = match text {
            Ok(text) => text.is_some_and(|text| differs(&text, &state)),
            // What's the matter with it is said by what reads it next.
            Err(why) => {
                tracing::warn!(%why, "the song's file couldn't be compared with the song");
                false
            }
        };
        let mut inner = self.inner();
        if inner.id != id {
            return;
        }
        let Inner { doc, folder, .. } = &mut *inner;
        let Some(folder) = folder else { return };
        let Some(unsaved) = folder.back.look.take() else { return };
        if changed {
            folder.back.said = Some(CameBack {
                unsaved: Some(unsaved),
                ..CameBack::default()
            });
        } else if doc.is_at(&version) {
            folder.back.clean_is(Some(version));
        }
    }

    /// Run `steps`, what the app does by itself as a song opens: a song
    /// that was as its file has it still counts as saved.
    pub fn settling<T>(&self, steps: impl FnOnce() -> T) -> T {
        let (id, was) = {
            let inner = self.inner();
            (inner.id, inner.is_clean())
        };
        let done = steps();
        let mut inner = self.inner();
        if inner.id == id {
            inner.still_clean(was);
        }
        done
    }
}
