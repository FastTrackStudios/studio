//! Block regions nobody uses any more. Their files go with the sound they
//! were made for, or when a child finds its engine gone ([`crate::child::run`]).
//! Killed together, neither removes them, and they stay in the regions'
//! folder: on Linux that is memory. The next engine removes them.

use std::{
    fs::{self, File},
    path::Path,
};

use crate::region;

/// What every region's file is called first: who made it comes after.
const PREFIX: &str = "fts-sandbox-";

/// The name of a region's file: the process that makes it, its host (two may
/// share a process), the instance and the sound. Never a name taken.
pub(crate) fn name(process: u32, host: usize, instance: u64, sound: u64) -> String {
    format!("{PREFIX}{process}-{host:x}-{instance}-{sound}")
}

/// The process a region's file is named after; none for any other name.
fn maker(name: &str) -> Option<u32> {
    let parts: Vec<&str> = name.strip_prefix(PREFIX)?.split('-').collect();
    let [process, host, instance, sound] = parts[..] else { return None };
    usize::from_str_radix(host, 16).ok()?;
    instance.parse::<u64>().ok()?;
    sound.parse::<u64>().ok()?;
    process.parse().ok()
}

/// Remove the regions in `folder` whose makers have ended: how many. A file
/// is one only if it's named as one, is this user's, and holds one. What
/// can't be told stays: a process may have its maker's number by now.
pub fn remove_leftovers(folder: &Path) -> usize {
    remove_of(folder, has_ended)
}

fn remove_of(folder: &Path, has_ended: impl Fn(u32) -> bool) -> usize {
    // No folder to read is no leftovers.
    let Ok(entries) = fs::read_dir(folder) else { return 0 };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_str().and_then(maker).is_some_and(&has_ended))
        .filter(|entry| is_ours(&entry.path()))
        // One that can't be removed is another start's to try.
        .filter(|entry| fs::remove_file(entry.path()).is_ok())
        .count()
}

/// Whether `path` is a file (not a link to one) of this user's that holds a
/// region.
fn is_ours(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|about| about.is_file() && is_this_users(&about))
        && File::open(path).is_ok_and(|mut file| region::is_one(&mut file))
}

#[cfg(unix)]
fn is_this_users(about: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    about.uid() == rustix::process::getuid().as_raw()
}

#[cfg(unix)]
fn has_ended(process: u32) -> bool {
    use rustix::{
        io::Errno,
        process::{Pid, test_kill_process},
    };
    i32::try_from(process)
        .ok()
        .and_then(Pid::from_raw)
        .is_some_and(|process| test_kill_process(process) == Err(Errno::SRCH))
}

/// Elsewhere nothing here can tell: every file stays.
#[cfg(not(unix))]
fn is_this_users(_: &fs::Metadata) -> bool {
    false
}

#[cfg(not(unix))]
fn has_ended(_: u32) -> bool {
    false
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::region::{Region, Shape};

    const GONE: u32 = 41;
    const RUNNING: u32 = 42;

    /// A folder of this test's own, empty.
    fn folder(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("plugin-sandbox-leftovers-{}-{name}", std::process::id()));
        // Left by a run that was stopped; none is as good.
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir(&folder).unwrap();
        folder
    }

    /// A region's bytes at `path`, as a killed engine leaves them.
    fn leave(path: &Path) {
        let shape = Shape {
            channels: 2,
            max_frames: 64,
        };
        let made = Region::create(path, shape).unwrap();
        let bytes = fs::read(path).unwrap();
        drop(made);
        fs::write(path, bytes).unwrap();
    }

    #[test]
    fn only_a_region_whose_maker_has_ended_is_removed() {
        let folder = folder("only");
        let at = |name: &str| folder.join(name);
        let left = at(&name(GONE, 0xc1fd_d029, 56, 55));
        leave(&left);
        let older = at(&name(GONE, 0xc1fd_d029, 57, 56));
        leave(&older);
        let mut bytes = fs::read(&older).unwrap();
        bytes[0] -= 1; // the layout before this one
        fs::write(&older, bytes).unwrap();

        let in_use = at(&name(RUNNING, 0xc1fd_d029, 1, 0));
        leave(&in_use);
        let not_a_region = at(&name(GONE, 0xc1fd_d029, 2, 1));
        fs::write(&not_a_region, b"a person's own file").unwrap();
        let empty = at(&name(GONE, 0xc1fd_d029, 3, 2));
        fs::write(&empty, b"").unwrap();
        let other_name = at("fts-sandbox-41-notes");
        leave(&other_name);
        let elsewhere = at("a song");
        leave(&elsewhere);
        let link = at(&name(GONE, 0xc1fd_d029, 4, 3));
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        let named_folder = at(&name(GONE, 0xc1fd_d029, 5, 4));
        fs::create_dir(&named_folder).unwrap();

        assert_eq!(remove_of(&folder, |process| process == GONE), 2);
        assert!(!left.exists() && !older.exists());
        for kept in [&in_use, &not_a_region, &empty, &other_name, &elsewhere, &named_folder] {
            assert!(kept.exists(), "{} stays", kept.display());
        }
        assert!(link.is_symlink(), "a link stays, and so does what it leads to");
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_region_s_name_says_who_made_it() {
        assert_eq!(name(15153, 0xc1fd_d029, 56, 55), "fts-sandbox-15153-c1fdd029-56-55");
        assert_eq!(maker(&name(15153, 0xc1fd_d029, 56, 55)), Some(15153));
        for other in [
            "fts-sandbox-",
            "fts-sandbox-1-2-3",
            "fts-sandbox-1-2-3-4-5",
            "fts-sandbox-x-2-3-4",
            "sandbox-1-2-3-4",
        ] {
            assert_eq!(maker(other), None, "{other}");
        }
    }

    #[test]
    fn a_running_process_hasn_t_ended_and_no_folder_has_nothing_left() {
        assert!(!has_ended(std::process::id()));
        assert!(!has_ended(0), "no process has this number");
        assert_eq!(remove_leftovers(Path::new("/no/such/folder")), 0);
    }
}
