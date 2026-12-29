//! An instrument in a file: JSON, one instrument a file.

use std::{fs, io, path::Path};

use sound_layers::{Instrument, LayersError, Saved};

/// Why a file wasn't written or opened.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    #[error("the file can't be reached")]
    Io(#[from] io::Error),
    #[error("the file is not a saved instrument")]
    NotOne(#[from] serde_json::Error),
    #[error(transparent)]
    Refused(#[from] LayersError),
}

/// Write `instrument` to `path`: whole, or not at all, so a file that was
/// there stays until the new one is on disk.
///
/// # Errors
///
/// When the disk says no, or it isn't an instrument that could be opened
/// again.
pub fn save(path: &Path, instrument: &Instrument) -> Result<(), FileError> {
    instrument.check()?;
    let text = serde_json::to_vec_pretty(&Saved::new(instrument.clone()))?;
    let mut beside = path.as_os_str().to_owned();
    beside.push(".writing");
    let beside = Path::new(&beside);
    let written = fs::File::create(beside).and_then(|mut file| {
        io::Write::write_all(&mut file, &text)?;
        file.sync_all()?;
        fs::rename(beside, path)
    });
    if written.is_err() {
        // What's left of a file that couldn't be written is of no use; if
        // it can't be removed either, the first error is the one to tell.
        let _ = fs::remove_file(beside);
    }
    Ok(written?)
}

/// The instrument in the file at `path`.
///
/// # Errors
///
/// When there is no such file, it isn't a saved instrument, or a newer
/// version wrote it.
pub fn open(path: &Path) -> Result<Instrument, FileError> {
    read(&fs::read(path)?)
}

pub(crate) fn read(text: &[u8]) -> Result<Instrument, FileError> {
    let saved: Saved = serde_json::from_slice(text)?;
    Ok(saved.open()?)
}
