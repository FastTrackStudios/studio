//! Walking an org's Drive tree for songs and setlists: a folder at a time,
//! a few listings in flight, never into a song's Media, Backups or Peaks, and
//! never past a bound. What Studio's page and Keyflow's both list a library with.

use drive_access::{DocPath, DriveError, Entry, Listing};

/// How many folder listings or file reads are asked of Drive at once. A real
/// library is tens of thousands of folders (sample libraries, a song's Media,
/// Backups and Peaks): asked all at once they are tens of thousands of requests in
/// flight, which the page, the proxy and the tailnet each queue without a word
/// (the page stuck on "Opening…").
pub const AT_ONCE: usize = 8;

/// More folders than a library of songs and setlists has. Past it the walk stops
/// and says where, rather than listing a drive.
pub const MAX_FOLDERS: usize = 1_500;

/// How far below its root the walk looks (setlist-files' `DEPTH`).
pub const DEPTH: usize = 8;

/// Whether `entries` (a folder's) make it a song, by the store's own rule
/// (setlist-files' `songs_in`): a `.song` file, session text, or a session's
/// history. A song's folder is not looked into further: its Media, Backups and
/// Peaks are its own, fetched when its set opens.
#[must_use]
pub fn is_song_folder(entries: &[Entry]) -> bool {
    entries.iter().filter(|entry| !entry.dir).any(|entry| {
        let name = entry.path.as_str().rsplit('/').next().unwrap_or_default().to_ascii_lowercase();
        name.ends_with(".song") || name.ends_with(".session") || name.starts_with(".session-history")
    })
}

/// Every file under `root`, a level of folders at a time, `AT_ONCE` listings in
/// flight, `say` told how many folders are listed. With `songs`, a song's folder
/// is listed but not descended into. A folder that isn't there is empty. Refused
/// past `MAX_FOLDERS`.
///
/// # Errors
///
/// Drive refused or couldn't be reached for a folder, or the tree is no folder of songs.
pub async fn walk<L, F>(list: &L, root: DocPath, songs: bool, say: impl Fn(usize)) -> Result<Vec<Entry>, DriveError>
where
    L: Fn(DocPath) -> F,
    F: std::future::Future<Output = Result<Listing, DriveError>>,
{
    use futures_util::StreamExt as _;
    let mut files = Vec::new();
    let mut level = vec![root.clone()];
    let (mut asked, mut done) = (0, 0);
    for _ in 0..=DEPTH {
        if level.is_empty() {
            break;
        }
        asked += level.len();
        if asked > MAX_FOLDERS {
            return Err(DriveError::Unexpected {
                why: format!(
                    "{} has more than {MAX_FOLDERS} folders: it is no folder of songs or setlists",
                    root.as_str()
                ),
            });
        }
        let mut listings = futures_util::stream::iter(std::mem::take(&mut level).into_iter().map(|folder| {
            let listing = list(folder.clone());
            async move { (folder, listing.await) }
        }))
        .buffer_unordered(AT_ONCE);
        while let Some((_, listing)) = listings.next().await {
            let entries = match listing {
                Ok(listing) => listing.entries,
                Err(DriveError::NotFound { .. }) => Vec::new(),
                Err(other) => return Err(other),
            };
            let song = songs && is_song_folder(&entries);
            for entry in entries {
                match (entry.dir, song) {
                    (true, false) => level.push(entry.path),
                    // A song's Ignition folder holds its light shows: listed, so Ignition's Overview
                    // can say a song's show is there; its files are read when the stage plays one.
                    (true, true) if entry.path.as_str().ends_with("/Ignition") => level.push(entry.path),
                    (true, true) => {}
                    (false, _) => files.push(entry),
                }
            }
            done += 1;
            say(done);
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests;
