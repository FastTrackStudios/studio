//! The player's own captures: each file chosen on this computer is copied
//! into the captures folder [`OWN`], so the rig that names it is whole
//! wherever Signal's home goes.

use std::io;
use std::path::{Path, PathBuf};

/// Where they are, beside the folder of each amp and pedal.
pub(crate) const OWN: &str = "My captures";

/// The file at `from` in the captures folder `captures`: where it is there.
/// One that's in it already stays where it is; another of its name isn't
/// written over.
pub(crate) fn keep(captures: &Path, from: &Path) -> io::Result<PathBuf> {
    if from.starts_with(captures) {
        return Ok(from.to_owned());
    }
    let bytes = std::fs::read(from)?;
    let folder = captures.join(OWN);
    std::fs::create_dir_all(&folder)?;
    let part = |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, end) = (part(from.file_stem()), part(from.extension()));
    for n in 1.. {
        let name = if n == 1 {
            format!("{stem}.{end}")
        } else {
            format!("{stem} {n}.{end}")
        };
        let to = folder.join(name);
        match std::fs::read(&to) {
            Ok(there) if there == bytes => return Ok(to),
            Ok(_) => {}
            Err(why) if why.kind() == io::ErrorKind::NotFound => {
                put(&to, &bytes)?;
                return Ok(to);
            }
            Err(why) => return Err(why),
        }
    }
    unreachable!("a number is always free")
}

/// `bytes` at `to`, all of them or none.
fn put(to: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut part = to.as_os_str().to_owned();
    part.push(".tmp");
    let part = PathBuf::from(part);
    crate::write_through(&part, bytes)
        .and_then(|()| std::fs::rename(&part, to))
        .map_err(|why| {
            // Left there, it only takes room.
            let _ = std::fs::remove_file(&part);
            io::Error::new(why.kind(), format!("it can't be copied to {}: {why}", to.display()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_chosen_is_copied_once_and_writes_over_nothing() {
        let home = tempfile::tempdir().expect("a folder");
        let (captures, desk) = (home.path().join("captures"), home.path().join("desk"));
        std::fs::create_dir_all(&desk).expect("a folder");
        let amp = desk.join("amp.nam");
        std::fs::write(&amp, "one").expect("written");
        let kept = keep(&captures, &amp).expect("kept");
        assert_eq!(kept, captures.join(OWN).join("amp.nam"));
        assert_eq!(keep(&captures, &amp).expect("kept"), kept, "the same file, once");
        assert_eq!(keep(&captures, &kept).expect("there"), kept, "one of them stays where it is");
        std::fs::write(&amp, "two").expect("written");
        assert_eq!(keep(&captures, &amp).expect("kept"), captures.join(OWN).join("amp 2.nam"));
        assert_eq!(std::fs::read_to_string(&kept).expect("read"), "one");
        assert!(keep(&captures, &desk.join("gone.nam")).is_err());
    }

    #[test]
    fn a_copy_that_fails_leaves_nothing_that_looks_like_a_capture() {
        let home = tempfile::tempdir().expect("a folder");
        let amp = home.path().join("amp.nam");
        std::fs::write(&amp, "one").expect("written");
        let captures = home.path().join("captures");
        // Where the copy is written to first can't be written.
        std::fs::create_dir_all(captures.join(OWN).join("amp.nam.tmp")).expect("a folder");
        let why = keep(&captures, &amp).expect_err("not copied").to_string();
        assert!(why.contains("My captures"), "{why}");
        assert!(!captures.join(OWN).join("amp.nam").exists());
    }
}
