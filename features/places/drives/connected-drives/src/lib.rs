//! A folder on a drive that isn't connected, told from one nobody has made
//! yet. Nothing is made in its place: that would be on this computer's own
//! disk, and out of sight once the drive is back.

use std::{
    cmp::Ordering,
    path::{Component, Path, PathBuf},
};

/// Where systems put the drives that come and go, and how many folders down
/// from there a drive's place is (`/run/media/<user>/<drive>`).
const DRIVES: [(&str, usize); 4] = [("/Volumes", 1), ("/run/media", 2), ("/media", 2), ("/mnt", 1)];

/// How many links to a drive are followed.
const LINKS: usize = 8;

/// Whether `folder` is on a drive that isn't connected. Asks the disk.
///
/// The empty place a drive goes stays when it's gone, on this computer's own
/// disk, and so does what was written there meanwhile: a folder there with no
/// song in it is that place, not the songs'.
#[must_use]
pub fn is_away(folder: &Path) -> bool {
    let at = followed(folder);
    is_away_by(&at, &device) && !holds_a_song(&at)
}

/// Whether `folder` is there: not only the empty place its drive goes.
#[must_use]
pub fn is_here(folder: &Path) -> bool {
    folder.is_dir() && !is_away(folder)
}

/// Why `folder` isn't there, in words, when it's on a drive that isn't
/// connected.
#[must_use]
pub fn away(folder: &Path) -> Option<String> {
    is_away(folder).then(|| isnt_connected(folder))
}

fn isnt_connected(folder: &Path) -> String {
    match drive(&followed(folder)) {
        Some(drive) => format!("The drive “{drive}” isn’t connected: {}", folder.display()),
        None => format!("{} is on a drive that isn’t connected", folder.display()),
    }
}

/// The name of the drive the way to `folder` goes through.
fn drive(folder: &Path) -> Option<String> {
    let named = |(drives, down): (&str, usize)| folder.strip_prefix(drives).ok()?.components().nth(down - 1);
    let letter = || folder.components().next().filter(|first| matches!(first, Component::Prefix(_)));
    let drive = DRIVES.into_iter().find_map(named).or_else(letter)?;
    Some(drive.as_os_str().to_string_lossy().into_owned())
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

/// Make `folder` for files that are put in it (an export, a setlist), when
/// nobody has yet.
///
/// # Errors
///
/// It's on a drive that isn't connected, or can't be made: in words.
pub fn make_for_files(folder: &Path) -> Result<(), String> {
    match away_for_files(folder) {
        Some(why) => Err(why),
        None => std::fs::create_dir_all(folder).map_err(|why| format!("{}: {why}", folder.display())),
    }
}

/// [`away`] for a folder files are put in. There's no song to know it by:
/// it's away only when what's there on the way to it is a drive's empty place.
#[must_use]
pub fn away_for_files(folder: &Path) -> Option<String> {
    let at = followed(folder);
    let is_away = is_away_by(&at, &device) && !at.ancestors().find(|path| path.exists()).is_some_and(is_lived_in);
    is_away.then(|| isnt_connected(folder))
}

/// Whether `there`, which is on this computer's own disk, is a folder
/// somebody made or put something in, where drives go: no drive's empty place.
fn is_lived_in(there: &Path) -> bool {
    DRIVES.iter().any(|(drives, down)| {
        let Ok(below) = there.strip_prefix(drives) else { return false };
        match below.components().count().cmp(down) {
            Ordering::Less => false,
            Ordering::Equal => std::fs::read_dir(there).is_ok_and(|mut inside| inside.next().is_some()),
            Ordering::Greater => true,
        }
    })
}

/// [`is_away`], `device` saying which disk what's at a path is on (none:
/// nothing is there).
fn is_away_by(folder: &Path, device: &dyn Fn(&Path) -> Option<u64>) -> bool {
    let Some(there) = folder.ancestors().find(|path| device(path).is_some()) else {
        // Not even the disk it names (`E:\`).
        return folder.is_absolute();
    };
    let Some(drives) = DRIVES
        .iter()
        .map(|(drives, _)| Path::new(drives))
        .find(|drives| folder.starts_with(drives))
    else {
        return false;
    };
    // As far as the way to it goes, it's on this computer's own disk.
    !there.starts_with(drives) || device(there) == device(drives)
}

/// Whether `folder` is a song's, or has one in it.
#[must_use]
pub fn holds_a_song(folder: &Path) -> bool {
    let is_a_song =
        |name: &std::ffi::OsStr| name == ".session-history" || Path::new(name).extension().is_some_and(|kind| kind == "session");
    let files = |folder: &Path| std::fs::read_dir(folder).into_iter().flatten().flatten();
    let has_one = |folder: &Path| files(folder).any(|file| is_a_song(&file.file_name()));
    has_one(folder) || files(folder).any(|inside| has_one(&inside.path()))
}

/// `folder` with the links on the way to it followed, also to what isn't there.
fn followed(folder: &Path) -> PathBuf {
    if let Ok(there) = folder.canonicalize() {
        return there;
    }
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
        assert!(is_away_by(Path::new("/mnt/songs"), &linux), "nor when the songs are all of it");
        assert!(is_away_by(Path::new("/media/me/T7"), &linux), "nor has one ever been");
        assert!(!is_away_by(Path::new("/home/me/Music/Songs"), &linux), "a first start makes it");
        let own_mnt = on(&[("/", 1), ("/mnt", 2), ("/mnt/drive", 2)]);
        assert!(
            is_away_by(Path::new("/mnt/drive/Songs"), &own_mnt),
            "a `/mnt` of its own says nothing of what goes in it"
        );
        let windows = on(&[]);
        assert!(!is_away_by(Path::new("Songs"), &windows));
    }

    #[test]
    fn whats_left_where_a_drive_goes_isnt_the_songs() {
        let root = tempfile::tempdir().unwrap();
        let (songs, river) = (root.path().join("Songs"), root.path().join("Songs/River"));
        std::fs::create_dir_all(river.join("Peaks")).unwrap();
        std::fs::write(river.join("Peaks/drums.digest"), b"kept").unwrap();
        assert!(!holds_a_song(&songs) && !holds_a_song(&river), "waveforms are no song");
        assert!(is_here(&songs), "on no drive, it's a folder like any other");
        for file in [".session-history", "River.session"] {
            std::fs::write(river.join(file), b"").unwrap();
            assert!(holds_a_song(&songs) && holds_a_song(&river), "{file}");
            std::fs::remove_file(river.join(file)).unwrap();
        }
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
            "The drive “A drive that never was” isn’t connected: /Volumes/A drive that never was/Songs"
        );
        assert!(!gone.exists());
    }

    #[test]
    fn files_go_in_a_folder_that_is_there_or_can_be_made_and_never_where_a_drive_goes() {
        let root = tempfile::tempdir().unwrap();
        let exports = root.path().join("Exports/For the band");
        make_for_files(&exports).unwrap();
        make_for_files(&exports).unwrap();
        assert!(exports.is_dir());
        for gone in ["/Volumes/A drive that never was/Exports", "/mnt/A drive that never was/Exports"] {
            assert_eq!(
                make_for_files(Path::new(gone)).unwrap_err(),
                format!("The drive “A drive that never was” isn’t connected: {gone}")
            );
            assert!(!Path::new(gone).exists());
        }
        // Where drives go, a folder somebody made is one like any other.
        assert!(is_lived_in(Path::new("/mnt/data/Exports")));
        assert!(is_lived_in(Path::new("/run/media/me/T7/Exports")));
        for place in ["/", "/mnt", "/run/media/me", "/run/media/me/A drive that never was"] {
            assert!(!is_lived_in(Path::new(place)), "{place}");
        }
    }

    #[test]
    fn a_drive_goes_by_the_name_of_its_place() {
        let said = |folder: &str| drive(Path::new(folder));
        assert_eq!(said("/Volumes/T7/Songs/River").as_deref(), Some("T7"));
        assert_eq!(said("/run/media/me/Album drive/Songs").as_deref(), Some("Album drive"));
        assert_eq!(said("/mnt/songs").as_deref(), Some("songs"));
        assert_eq!(said("/run/media/me"), None, "no drive's place");
        assert_eq!(said("/home/me/Songs"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_a_drive_is_followed() {
        let root = tempfile::tempdir().unwrap();
        let songs = root.path().join("Songs");
        std::os::unix::fs::symlink("/Volumes/A drive that never was/Songs", &songs).unwrap();
        assert!(is_away(&songs) && is_away(&songs.join("River")));
        let why = away(&songs).unwrap();
        assert!(why.starts_with("The drive “A drive that never was” isn’t connected: "), "{why}");
        assert!(why.ends_with(&songs.display().to_string()), "the way somebody knows it by: {why}");
        std::fs::remove_file(&songs).unwrap();
        std::os::unix::fs::symlink("Elsewhere", &songs).unwrap();
        assert!(!is_away(&songs), "not on a drive at all");
    }
}
