//! A person's own marks over a song's chart, in a file of their name beside
//! its session (`annotations::file_name`): never in the song, so making one
//! changes nothing of what anyone else opens.

use annotations::Annotations;
use drive_access::{DocPath, DriveAccess, DriveError};

use crate::Account;

/// How often a write that lost to another device's is tried over it.
const TRIES: usize = 5;

/// Where `who`'s marks on the song at `song` are.
#[must_use]
pub fn marks_path(song: &DocPath, who: &str) -> Option<DocPath> {
    let (folder, file) = song.as_str().rsplit_once('/')?;
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    DocPath::new(&format!("{folder}/{}", annotations::file_name(stem, who)))
}

impl<D: DriveAccess> Account<D> {
    /// `mine` brought together with what's on Drive of `who`'s marks on the
    /// song at `song`, written when that is more than what was there. The
    /// marks as they are now.
    ///
    /// # Errors
    ///
    /// Drive refused or couldn't be reached; a file there that doesn't read
    /// is never written over.
    pub async fn keep_marks(&self, song: &DocPath, who: &str, mine: &Annotations) -> Result<Annotations, DriveError> {
        let path = marks_path(song, who).ok_or_else(|| DriveError::NotFound {
            path: song.as_str().to_owned(),
        })?;
        let mut lost = None;
        for _ in 0..TRIES {
            let hash = self.hash_of(&path).await?;
            let kept = match &hash {
                Some(_) => read_marks(&self.drive.read(&self.org, &path).await?)?,
                None => Annotations::default(),
            };
            let both = kept.merge(mine);
            if both == kept {
                return Ok(kept);
            }
            let bytes = serde_json::to_vec(&both).map_err(|why| DriveError::Unexpected { why: why.to_string() })?;
            match self.drive.write(&self.org, &path, bytes, hash.as_deref()).await {
                Ok(_) => return Ok(both),
                // Another device's first: read again, and both kept.
                Err(why @ DriveError::Conflict { .. }) => lost = Some(why),
                Err(why) => return Err(why),
            }
        }
        Err(lost.unwrap_or(DriveError::NotFound {
            path: path.as_str().to_owned(),
        }))
    }

    /// The version of the file at `path` as its folder lists it; none: it isn't there.
    async fn hash_of(&self, path: &DocPath) -> Result<Option<String>, DriveError> {
        let folder = path.as_str().rsplit_once('/').and_then(|(folder, _)| DocPath::new(folder));
        match self.drive.list(&self.org, folder.as_ref()).await {
            Ok(listing) => Ok(listing
                .entries
                .into_iter()
                .find(|entry| &entry.path == path)
                .and_then(|entry| entry.hash)),
            Err(DriveError::NotFound { .. }) => Ok(None),
            Err(why) => Err(why),
        }
    }
}

fn read_marks(bytes: &[u8]) -> Result<Annotations, DriveError> {
    serde_json::from_slice(bytes).map_err(|why| DriveError::Unexpected {
        why: format!("the marks there don't read: {why}"),
    })
}
