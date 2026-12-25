//! A song written over the version read, and what a change made elsewhere is.

use drive_access::{DocPath, DriveAccess, DriveError, OrgId};
use project::{ProjectAction, ProjectState};

use crate::merge::merge;
use crate::songs::{Held, session_path, title_of};

/// How many copies of a song are tried for a name before giving up.
const COPIES: u32 = 50;

/// What a save did.
#[derive(Debug, Clone, PartialEq)]
pub enum Saved {
    /// The song is as Drive has it: nothing written.
    Unchanged,
    /// Written, over the version read.
    Written,
    /// It had been changed elsewhere, and what was changed there doesn't overlap
    /// what was changed here. `actions` are theirs, for the page's copy to do:
    /// [`Held`] is theirs now, and the next save writes both, over their version.
    Merged { actions: Vec<ProjectAction> },
    /// It had been changed elsewhere, and the changes overlap (or theirs doesn't
    /// read): the page's version is kept as the song `title` at `path`, which is
    /// what [`Held`] is now. The song changed elsewhere is as it was left there.
    Copied { path: DocPath, title: String },
}

/// `mine` written to `held`'s song over the version `held` holds.
///
/// # Errors
///
/// Drive refused ([`DriveError::Denied`]: it isn't this person's to change), or
/// couldn't be reached. Nothing is written in either case.
pub async fn save<D: DriveAccess>(drive: &D, org: &OrgId, held: &mut Held, mine: &ProjectState) -> Result<Saved, DriveError> {
    save_over(drive, org, held, mine, &|_| false).await
}

/// As [`save`], where `mine` is edited together with others who may have
/// written the song meanwhile: a version `holds` knows is all in `mine`
/// already, so it is written over with nothing to merge.
pub(crate) async fn save_over<D: DriveAccess>(
    drive: &D,
    org: &OrgId,
    held: &mut Held,
    mine: &ProjectState,
    holds: &dyn Fn(&str) -> bool,
) -> Result<Saved, DriveError> {
    let text = session_text::to_text(mine);
    if held.hash.is_some() && text == session_text::to_text(&held.state) {
        return Ok(Saved::Unchanged);
    }
    match drive.write(org, &held.path, text.clone().into_bytes(), held.hash.as_deref()).await {
        Ok(hash) => {
            held.hash = Some(hash);
            held.state = mine.clone();
            Ok(Saved::Written)
        }
        Err(DriveError::Conflict { now: None, .. }) => {
            // Deleted elsewhere: writing it again overwrites nothing.
            let hash = drive.write(org, &held.path, text.into_bytes(), None).await?;
            held.hash = Some(hash);
            held.state = mine.clone();
            Ok(Saved::Written)
        }
        Err(DriveError::Conflict { now: Some(now), .. }) => changed_elsewhere(drive, org, held, mine, &now, holds).await,
        Err(other) => Err(other),
    }
}

/// The song changed since it was read: theirs read, and the two
/// changes merged or the page's kept as a copy.
async fn changed_elsewhere<D: DriveAccess>(
    drive: &D,
    org: &OrgId,
    held: &mut Held,
    mine: &ProjectState,
    is_now: &str,
    holds: &dyn Fn(&str) -> bool,
) -> Result<Saved, DriveError> {
    // A song not on Drive when this page began is somebody else's: never merged into.
    if held.hash.is_some() {
        let theirs = drive.read_through(org, &held.path).await?;
        let now = drive.hash_of(&theirs);
        if now != is_now {
            // What this device kept, in place of Drive's newer one: asked for again later. (An older
            // one is not to be taken for a version somebody put back.)
            return Err(DriveError::Unreachable {
                why: format!("{} changed elsewhere, and that version didn't arrive", held.path.as_str()),
            });
        }
        if let Ok(theirs) = String::from_utf8(theirs)
            && let Some((song, actions)) = told(&held.state, mine, &theirs, holds)
        {
            held.state = song;
            held.hash = Some(now);
            return Ok(Saved::Merged { actions });
        }
    }
    keep_copy(drive, org, held, mine).await
}

/// `theirs`, and what of it `mine` lacks: nothing, when `holds` knows it.
pub(crate) fn told(
    base: &ProjectState,
    mine: &ProjectState,
    theirs: &str,
    holds: &dyn Fn(&str) -> bool,
) -> Option<(ProjectState, Vec<ProjectAction>)> {
    if holds(theirs) {
        return Some((session_text::from_text(theirs).ok()?, Vec::new()));
    }
    merge(base, mine, theirs)
}

/// `mine` kept as a song of its own beside `held`'s, called `<title> (your changes)`,
/// `… 2`: written only where nothing is. [`Held`] is the copy afterwards.
///
/// # Errors
///
/// Drive refused or couldn't be reached, or fifty copies are there already.
pub async fn keep_copy<D: DriveAccess>(drive: &D, org: &OrgId, held: &mut Held, mine: &ProjectState) -> Result<Saved, DriveError> {
    let original = title_of(&held.path);
    let text = session_text::to_text(mine);
    for n in 1..=COPIES {
        let title = if n == 1 {
            format!("{original} (your changes)")
        } else {
            format!("{original} (your changes {n})")
        };
        let Some(path) = session_path(&title) else { break };
        match drive.write(org, &path, text.clone().into_bytes(), None).await {
            Ok(hash) => {
                *held = Held {
                    path: path.clone(),
                    hash: Some(hash),
                    state: mine.clone(),
                };
                return Ok(Saved::Copied { path, title });
            }
            Err(DriveError::Conflict { .. }) => {}
            Err(other) => return Err(other),
        }
    }
    Err(DriveError::Unexpected {
        why: format!("{COPIES} copies of {original} are there already"),
    })
}
