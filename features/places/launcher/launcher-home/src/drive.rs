//! A folder on a drive that isn't connected, told from one nobody has made
//! yet. Nothing is made in its place: that would be on this computer's own
//! disk, and out of sight once the drive is back.

use std::path::{Path, PathBuf};

/// Where systems put the drives that come and go.
const DRIVES: [&str; 4] = ["/Volumes", "/run/media", "/media", "/mnt"];

/// How many links to a drive are followed.
const LINKS: usize = 8;

/// Whether `folder` is on a drive that isn't connected. Asks the disk.
#[must_use]
pub fn is_away(folder: &Path) -> bool {
    !folder.is_dir() && is_away_by(&followed(folder), &device)
}

/// Why `folder` isn't there, in words, when it's on a drive that isn't
/// connected.
#[must_use]
pub fn away(folder: &Path) -> Option<String> {
    is_away(folder).then(|| format!("{} is on a drive that isn’t connected", folder.display()))
}

/// Make `folder` when nobody has yet.
///
/// # Errors
///
/// It's on a drive that isn't connected, or can't be made: in words.
pub fn make(folder: &Path) -> Result<(), String> {
    match away(folder) {
        Some(why) => Err(why),
        None => std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display())),
    }
}

/// [`is_away`], `device` saying which disk what's at a path is on (none:
/// nothing is there).
fn is_away_by(folder: &Path, device: &dyn Fn(&Path) -> Option<u64>) -> bool {
    let Some(there) = folder.ancestors().find(|path| device(path).is_some()) else {
        // Not even the disk it names (`E:\`).
        return folder.is_absolute();
    };
    let Some(drives) = DRIVES.iter().map(Path::new).find(|drives| folder.starts_with(drives)) else {
        return false;
    };
    // As far as the way to it goes, it's on this computer's own disk.
    !there.starts_with(drives) || device(there) == device(drives)
}

/// `folder` with the links on the way to it followed, also to what isn't there.
fn followed(folder: &Path) -> PathBuf {
    let mut at = folder.to_path_buf();
    for _ in 0..LINKS {
        let link = at
            .ancestors()
            .find_map(|path| Some((path.to_path_buf(), std::fs::read_link(path).ok().filter(|_| !path.exists())?)));
        let Some((link, to)) = link else { break };
        let rest = at.strip_prefix(&link).unwrap_or(Path::new("")).to_path_buf();
        at = link.parent().unwrap_or(Path::new("/")).join(to).join(rest);
    }
    at
}

#[cfg(unix)]
fn device(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt as _;
    Some(std::fs::metadata(path).ok()?.dev())
}

#[cfg(not(unix))]
fn device(path: &Path) -> Option<u64> {
    path.exists().then_some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What's there, each on its disk.
    fn on(there: &'static [(&'static str, u64)]) -> impl Fn(&Path) -> Option<u64> {
        move |path| there.iter().find(|(at, _)| Path::new(at) == path).map(|(_, disk)| *disk)
    }

    #[test]
    fn a_drive_that_isnt_connected_is_told_from_a_folder_not_made_yet() {
        let mac = on(&[("/", 1), ("/Volumes", 1), ("/Volumes/Work", 2)]);
        assert!(is_away_by(Path::new("/Volumes/Projects/Songs"), &mac));
        assert!(
            !is_away_by(Path::new("/Volumes/Work/Songs"), &mac),
            "its drive is there: only not made"
        );
        let linux = on(&[
            ("/", 1),
            ("/run", 3),
            ("/run/media", 3),
            ("/run/media/me", 3),
            ("/mnt", 1),
            ("/mnt/songs", 1),
            ("/home/me", 1),
        ]);
        assert!(is_away_by(Path::new("/run/media/me/T7/Songs"), &linux));
        assert!(is_away_by(Path::new("/run/media/other/T7/Songs"), &linux));
        assert!(is_away_by(Path::new("/mnt/songs/Album"), &linux), "its empty place is no drive");
        assert!(is_away_by(Path::new("/media/me/T7"), &linux), "nor has one ever been");
        assert!(!is_away_by(Path::new("/home/me/Music/Songs"), &linux), "a first start makes it");
        let windows = on(&[]);
        assert!(!is_away_by(Path::new("Songs"), &windows));
    }

    #[test]
    fn nothing_is_made_where_a_drive_would_be() {
        let root = tempfile::tempdir().unwrap();
        let songs = root.path().join("Music/Songs");
        assert_eq!(away(&songs), None);
        make(&songs).unwrap();
        assert!(songs.is_dir());
        let gone = Path::new("/Volumes/A drive that never was/Songs");
        assert_eq!(
            make(gone).unwrap_err(),
            "/Volumes/A drive that never was/Songs is on a drive that isn’t connected"
        );
        assert!(!gone.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_drive_is_followed() {
        let root = tempfile::tempdir().unwrap();
        let songs = root.path().join("Songs");
        std::os::unix::fs::symlink("/Volumes/A drive that never was/Songs", &songs).unwrap();
        assert!(is_away(&songs) && is_away(&songs.join("Plague")));
        std::fs::remove_file(&songs).unwrap();
        std::os::unix::fs::symlink("Elsewhere", &songs).unwrap();
        assert!(!is_away(&songs), "not on a drive at all");
    }
}
