//! An org's songs as one page holds them: which version of each it read or
//! wrote (what the next write is made over), and the writes themselves.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use drive_access::{ByteRange, Change, DocPath, DriveAccess, DriveError, Entry, OrgId, Subscription};
use project::{ProjectAction, ProjectState};

use crate::save::{Saved, keep_copy, save_over, told};
use crate::songs::{Created, Held, Listed, ReadError, SongError, list, new_song, read, read_through};

/// How many times a save follows a change made elsewhere (merging it in, then
/// writing again) before the page's version is kept as a copy instead.
const ROUNDS: usize = 3;

/// A song's change that isn't written, whole: the version it was made over
/// and what it is now. Put away by a page that may be closed, it is written by
/// a later one as this one would have ([`Account::resume`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Waiting {
    pub path: DocPath,
    pub title: String,
    /// The version on Drive it was made over; none: it was never there.
    pub base: Option<String>,
    /// The session at that version, and with the change.
    pub was: String,
    pub now: String,
}

/// Does what someone else changed (the actions, and their whole song) on the
/// page's copy, and answers with the copy after it; none: it can't be done.
pub type Merges<'a> = dyn FnMut(Vec<ProjectAction>, &ProjectState) -> Option<ProjectState> + 'a;

fn not_found(path: &DocPath) -> DriveError {
    DriveError::NotFound {
        path: path.as_str().to_owned(),
    }
}

/// What reading a song again came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Looked {
    /// Nothing new in it.
    Nothing,
    /// What was new is merged in.
    News,
    /// What was new can't be: the page's copy changed the same thing.
    Overlaps,
}

/// One signed-in account's songs on one Drive. Clones share what they hold.
#[derive(Clone)]
pub struct Account<D> {
    pub(crate) drive: D,
    pub(crate) org: OrgId,
    held: Rc<RefCell<BTreeMap<DocPath, Held>>>,
}

impl<D: DriveAccess> Account<D> {
    #[must_use]
    pub fn new(drive: D, org: OrgId) -> Account<D> {
        Account {
            drive,
            org,
            held: Rc::default(),
        }
    }

    /// Every song, by name, none read ([`list`]).
    ///
    /// # Errors
    ///
    /// Drive refused or couldn't be reached.
    pub async fn songs(&self, say: impl Fn(usize)) -> Result<Vec<Listed>, DriveError> {
        list(&self.drive, &self.org, say).await
    }

    /// The song at `path` read, and held at the version read.
    ///
    /// # Errors
    ///
    /// [`ReadError`]: it can't be read. Nothing is held then, so nothing is
    /// ever written over it.
    pub async fn open(&self, path: &DocPath) -> Result<ProjectState, ReadError> {
        let held = read(&self.drive, &self.org, path).await?;
        let state = held.state.clone();
        self.held.borrow_mut().insert(path.clone(), held);
        Ok(state)
    }

    /// The song at `path` at the version last read or written here; none: it
    /// wasn't opened or made through this account.
    #[must_use]
    pub fn base(&self, path: &DocPath) -> Option<ProjectState> {
        self.held.borrow().get(path).map(|held| held.state.clone())
    }

    /// Whether `hash` is the version of `path` last read or written here.
    #[must_use]
    pub fn is_at(&self, path: &DocPath, hash: &str) -> bool {
        self.held.borrow().get(path).is_some_and(|held| held.hash.as_deref() == Some(hash))
    }

    /// `told` each new version of the song at `path` that Drive has, whoever
    /// wrote it, until dropped.
    pub fn watch(&self, path: &DocPath, mut told: impl FnMut(String) + 'static) -> Option<Subscription> {
        let at = path.clone();
        let changed = move |change: Change| {
            if let Some(hash) = change.hash.filter(|_| change.path == at && !change.gone) {
                told(hash);
            }
        };
        let folder = DocPath::new(path.as_str().rsplit_once('/')?.0)?;
        Some(self.drive.subscribe(&self.org, &folder, Box::new(changed)))
    }

    /// Whether the song at `path`, opened or made here, is on Drive.
    #[must_use]
    pub fn is_kept(&self, path: &DocPath) -> bool {
        self.held.borrow().get(path).is_some_and(|held| held.hash.is_some())
    }

    /// The title the chart of the song at `path` has; none: it has none, or
    /// can't be read now. Only asked: nothing is held of it.
    pub async fn title(&self, path: &DocPath) -> Option<String> {
        let held = read(&self.drive, &self.org, path).await.ok()?;
        let title = session_chart::open(&held.state)?.header.title.trim().to_owned();
        (!title.is_empty()).then_some(title)
    }

    /// A URL the page streams the file at `path` from (a song's recording,
    /// beside its session): Drive signs the hash its folder lists for it.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`]: its folder lists no such file. Drive
    /// refused or couldn't be reached.
    pub async fn media_url(&self, path: &DocPath) -> Result<String, DriveError> {
        let hash = self.listed(path).await?.hash.ok_or_else(|| not_found(path))?;
        Ok(self.drive.media_url(&self.org, &hash).await?.url)
    }

    /// The file at `path` as its folder lists it now: its size, and the hash
    /// that says which version it is.
    ///
    /// # Errors
    ///
    /// As [`media_url`](Self::media_url)'s.
    pub async fn listed(&self, path: &DocPath) -> Result<Entry, DriveError> {
        let (folder, _) = path.as_str().rsplit_once('/').ok_or_else(|| not_found(path))?;
        let folder = DocPath::new(folder);
        let listing = self.drive.list(&self.org, folder.as_ref()).await?;
        let mut files = listing.entries.into_iter().filter(|entry| !entry.dir);
        files.find(|entry| entry.path == *path).ok_or_else(|| not_found(path))
    }

    /// How many answers so far weren't Drive's own ([`DriveAccess::stood_in`]).
    #[must_use]
    pub fn stood_in(&self) -> usize {
        self.drive.stood_in()
    }

    /// Bytes of the file at `path`, as [`DriveAccess::range`] gives them.
    ///
    /// # Errors
    ///
    /// Drive refused or couldn't be reached.
    pub async fn range(&self, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        self.drive.range(&self.org, path, range).await
    }

    /// A new chart as a song ([`new_song`]), held as not on Drive yet.
    ///
    /// # Errors
    ///
    /// [`SongError`]: no name, or a chart that doesn't make a song.
    pub fn create(&self, base: &str, chart_text: impl Fn(&str) -> String, taken: impl Fn(&DocPath) -> bool) -> Result<Created, SongError> {
        let created = new_song(base, chart_text, taken)?;
        self.held.borrow_mut().insert(created.held.path.clone(), created.held.clone());
        Ok(created)
    }

    /// `mine`, the page's copy of the song at `path`, as something to put away.
    /// None: it wasn't opened or made through this account.
    #[must_use]
    pub fn waiting(&self, path: &DocPath, title: &str, mine: &ProjectState) -> Option<Waiting> {
        let all = self.held.borrow();
        let held = all.get(path)?;
        Some(Waiting {
            path: path.clone(),
            title: title.to_owned(),
            base: held.hash.clone(),
            was: session_text::to_text(&held.state),
            now: session_text::to_text(mine),
        })
    }

    /// `waiting` taken up again: its song held at the version the change was
    /// made over, so that writing it merges what has changed on Drive since.
    /// The song with the change.
    ///
    /// # Errors
    ///
    /// [`ReadError::Unreadable`]: it doesn't read back. Nothing is held of it then.
    pub fn resume(&self, waiting: &Waiting) -> Result<ProjectState, ReadError> {
        let read = |text: &str| session_text::from_text(text).map_err(|why| ReadError::Unreadable(why.to_string()));
        let (state, mine) = (read(&waiting.was)?, read(&waiting.now)?);
        let held = Held {
            path: waiting.path.clone(),
            hash: waiting.base.clone(),
            state,
        };
        self.held.borrow_mut().insert(waiting.path.clone(), held);
        Ok(mine)
    }

    /// `mine`, the page's copy of the song at `path`, written over the version
    /// held. A change made elsewhere meanwhile is never overwritten: when it
    /// doesn't overlap, `merged` is given its actions to do to the page's copy
    /// and returns the copy as it is then (none: it couldn't), and that is
    /// written over their version; else the page's version is kept as a second
    /// song ([`Saved::Copied`]), which the page holds from then on.
    ///
    /// # Errors
    ///
    /// Drive refused ([`DriveError::Denied`]: the song isn't this person's to
    /// change; the page keeps its edit and nothing is written) or couldn't be
    /// reached, or the song wasn't opened or made through this account.
    pub async fn write(&self, path: &DocPath, mine: ProjectState, merged: &mut Merges<'_>) -> Result<Saved, DriveError> {
        self.write_together(path, mine, &|_| false, merged).await
    }

    /// As [`Account::write`], where others who edit the song with this page may
    /// have written it: a version whose text `holds` knows is all in the page's
    /// copy already.
    ///
    /// # Errors
    ///
    /// As [`Account::write`].
    pub async fn write_together(
        &self,
        path: &DocPath,
        mine: ProjectState,
        holds: &dyn Fn(&str) -> bool,
        merged: &mut Merges<'_>,
    ) -> Result<Saved, DriveError> {
        let Some(mut held) = self.held.borrow().get(path).cloned() else {
            return Err(DriveError::Unexpected {
                why: format!("{} wasn't opened here", path.as_str()),
            });
        };
        let mut mine = mine;
        let (mut merges, mut news) = (0, false);
        let outcome = loop {
            let step = save_over(&self.drive, &self.org, &mut held, &mine, holds).await;
            match step {
                Ok(Saved::Merged { .. }) if merges == ROUNDS => break keep_copy(&self.drive, &self.org, &mut held, &mine).await,
                Ok(Saved::Merged { actions }) => {
                    merges += 1;
                    news |= !actions.is_empty();
                    match merged(actions, &held.state) {
                        Some(next) => mine = next,
                        // Theirs can't be done to the page's copy: its version is kept whole.
                        None => break keep_copy(&self.drive, &self.org, &mut held, &mine).await,
                    }
                }
                other => break other,
            }
        };
        // What's held is what was written (or the copy), even when this write was refused.
        let mut all = self.held.borrow_mut();
        if let Ok(Saved::Copied { path: copy, .. }) = &outcome {
            all.remove(path);
            all.insert(copy.clone(), held);
        } else {
            all.insert(path.clone(), held);
        }
        outcome.map(|saved| match saved {
            // Merged in, and written: it was one save, and the page should say so.
            Saved::Written if news => Saved::Merged { actions: Vec::new() },
            other => other,
        })
    }

    /// The song at `path` read again: what someone outside changed in it, that
    /// the page's copy (`mine`) lacks and that can be done on it, is `merged`
    /// in. Changes that overlap aren't ([`Looked::Overlaps`]): both are kept by
    /// [`Account::keep_apart`].
    ///
    /// # Errors
    ///
    /// [`ReadError`]: it can't be read now.
    pub async fn look(
        &self,
        path: &DocPath,
        mine: &ProjectState,
        holds: &dyn Fn(&str) -> bool,
        merged: &mut Merges<'_>,
    ) -> Result<Looked, ReadError> {
        let before = self.held.borrow().get(path).map(|held| held.hash.clone());
        let fresh = read_through(&self.drive, &self.org, path).await?;
        let text = session_text::to_text(&fresh.state);
        let mut all = self.held.borrow_mut();
        // Written from here meanwhile, what was read may be from before that.
        let Some(held) = all.get_mut(path).filter(|held| before.as_ref() == Some(&held.hash)) else {
            return Ok(Looked::Nothing);
        };
        // (The one held, which others wrote over since, may have been put back.)
        if held.hash == fresh.hash && holds(&text) {
            return Ok(Looked::Nothing);
        }
        let Some((_, actions)) = told(&held.state, mine, &text, holds) else {
            return Ok(Looked::Overlaps);
        };
        let news = !actions.is_empty();
        if merged(actions, &fresh.state).is_none() {
            return Ok(Looked::Overlaps);
        }
        *held = fresh;
        Ok(if news { Looked::News } else { Looked::Nothing })
    }

    /// `mine`, the page's copy of the song at `path`, kept as a song of its own
    /// ([`Saved::Copied`]): it can't be joined with what the others have.
    ///
    /// # Errors
    ///
    /// As [`Account::write`].
    pub async fn keep_apart(&self, path: &DocPath, mine: &ProjectState) -> Result<Saved, DriveError> {
        let Some(mut held) = self.held.borrow().get(path).cloned() else {
            return Err(DriveError::Unexpected {
                why: format!("{} wasn't opened here", path.as_str()),
            });
        };
        let kept = keep_copy(&self.drive, &self.org, &mut held, mine).await?;
        let mut all = self.held.borrow_mut();
        all.remove(path);
        all.insert(held.path.clone(), held);
        Ok(kept)
    }
}
