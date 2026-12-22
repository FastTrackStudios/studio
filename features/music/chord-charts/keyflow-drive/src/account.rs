//! An org's songs as one page holds them: which version of each it read or
//! wrote (what the next write is made over), and the writes themselves.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess, DriveError, OrgId};
use project::{ProjectAction, ProjectState};

use crate::save::{Saved, keep_copy, save};
use crate::songs::{Created, Held, Listed, ReadError, SongError, list, new_song, read};

/// How many times a save follows a change made elsewhere (merging it in, then
/// writing again) before the page's version is kept as a copy instead.
const ROUNDS: usize = 3;

/// One signed-in account's songs on one Drive. Clones share what they hold.
#[derive(Clone)]
pub struct Account<D> {
    drive: D,
    org: OrgId,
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

    /// A URL the page streams the file at `path` from (a song's recording,
    /// beside its session): Drive signs the hash its folder lists for it.
    ///
    /// # Errors
    ///
    /// [`DriveError::NotFound`]: its folder lists no such file. Drive
    /// refused or couldn't be reached.
    pub async fn media_url(&self, path: &DocPath) -> Result<String, DriveError> {
        let (folder, _) = path.as_str().rsplit_once('/').ok_or_else(|| DriveError::NotFound { path: path.as_str().to_owned() })?;
        let folder = DocPath::new(folder);
        let listing = self.drive.list(&self.org, folder.as_ref()).await?;
        let hash = listing
            .entries
            .iter()
            .find(|entry| !entry.dir && entry.path == *path)
            .and_then(|entry| entry.hash.clone())
            .ok_or_else(|| DriveError::NotFound { path: path.as_str().to_owned() })?;
        Ok(self.drive.media_url(&self.org, &hash).await?.url)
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
    pub async fn write(
        &self,
        path: &DocPath,
        mine: ProjectState,
        merged: &mut dyn FnMut(Vec<ProjectAction>) -> Option<ProjectState>,
    ) -> Result<Saved, DriveError> {
        let Some(mut held) = self.held.borrow().get(path).cloned() else {
            return Err(DriveError::Unexpected {
                why: format!("{} wasn't opened here", path.as_str()),
            });
        };
        let mut mine = mine;
        let mut merges = 0;
        let outcome = loop {
            let step = save(&self.drive, &self.org, &mut held, &mine).await;
            match step {
                Ok(Saved::Merged { .. }) if merges == ROUNDS => break keep_copy(&self.drive, &self.org, &mut held, &mine).await,
                Ok(Saved::Merged { actions }) => {
                    merges += 1;
                    match merged(actions) {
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
            Saved::Written if merges > 0 => Saved::Merged { actions: Vec::new() },
            other => other,
        })
    }
}
