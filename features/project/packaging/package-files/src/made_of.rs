//! What a song is made of, small enough to say to another computer.

use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// How much of a recording's beginning and of its end is read: enough to
/// tell two apart, and a set's hundreds are read in a moment.
const ENDS: u64 = 64 << 10;

/// The song whose session file is `session`, in one word: that file, and
/// every recording it names in its folder. The same word on two computers,
/// the same is played.
///
/// # Errors
/// The session, or a recording it names, can't be read.
pub fn made_of(session: &Path) -> io::Result<String> {
    let text = fs::read_to_string(session)?;
    let folder = session.parent().unwrap_or(Path::new(""));
    let mut files = Vec::new();
    named_in(&text, folder, &mut files)?;
    files.retain(|file| file != session);
    files.sort();
    let mut hash = blake3::Hasher::new();
    hash.update(text.as_bytes());
    let mut ends = Vec::new();
    for file in files {
        let mut read = File::open(&file)?;
        let bytes = read.metadata()?.len();
        ends.clear();
        (&mut read).take(ENDS).read_to_end(&mut ends)?;
        read.seek(SeekFrom::Start(bytes.saturating_sub(ENDS)))?;
        (&mut read).take(ENDS).read_to_end(&mut ends)?;
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        hash.update(name.as_bytes()).update(&bytes.to_le_bytes()).update(&ends);
    }
    Ok(hash.finalize().to_hex()[..16].to_owned())
}

/// The files under `folder` that `text` names; nothing hidden (a song's
/// history is each computer's own).
fn named_in(text: &str, folder: &Path, files: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            named_in(text, &path, files)?;
        } else if text.contains(&*name) {
            files.push(path);
        }
    }
    Ok(())
}
