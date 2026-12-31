//! REAPER projects read and written, other programs' projects read, and old Studio's songs found and
//! imported: the [`project_import::Importing`] Studio's assembly gives the
//! engine (`studio_assembly::import`). Moved out of `studio-engine` as it
//! was (`rpp_to_project::open`, `project_to_rpp::write`, `old_session`), so
//! an app without it (Ignition) links none of them. `studio-engine`'s tests
//! include this file (`tests/studio_parts`).

use std::path::Path;

use project::ProjectState;
use project_import::{ImportSource, Imported, Importing, NotCarried, OldImported, OldSong, Written};

/// REAPER projects and old Studio's songs.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReaperImport;

/// A REAPER project's text; its file is in `folder`.
fn reaper(text: &str, folder: &Path) -> Result<Imported, String> {
    let mut file = rpp::parse_project_text(text).map_err(|why| why.to_string())?;
    let moved = rpp_to_project::find_moved_media(&mut file, folder, &|path| path.exists());
    let opened = if std::env::var_os("FTS_IMPORT_STUDIO_EQ").as_deref() == Some(std::ffi::OsStr::new("1")) {
        rpp_to_project::open_with_studio_eq(&file)
    } else {
        rpp_to_project::open(&file)
    };
    Ok(Imported {
        actions: opened.actions,
        moved,
        not_carried: opened
            .not_carried
            .iter()
            .map(|entry| NotCarried::of(&entry.place, &entry.what, entry))
            .collect(),
    })
}

/// A project whose converter gives REAPER's text (`daw-convert`): opened as
/// REAPER's own, with what the converter says it only follows.
fn converted(path: &Path) -> Result<Imported, String> {
    let named = path.to_string_lossy();
    let text = daw_convert::convert_to_rpp(&named).map_err(|why| why.to_string())?;
    let mut imported = reaper(&text, path.parent().unwrap_or(Path::new("")))?;
    let notes = daw_convert::conversion_notes(&named).unwrap_or_default();
    imported
        .not_carried
        .extend(notes.iter().map(|note| NotCarried::of(&"project", note, note)));
    Ok(imported)
}

impl Importing for ReaperImport {
    fn open(&self, source: ImportSource, path: &Path) -> Result<Imported, String> {
        match source {
            ImportSource::Reaper => {
                let text = std::fs::read_to_string(path).map_err(|why| why.to_string())?;
                reaper(&text, path.parent().unwrap_or(Path::new("")))
            }
            ImportSource::Ableton | ImportSource::ProTools | ImportSource::Logic | ImportSource::Aaf => converted(path),
            ImportSource::Dawproject => {
                let opened = dawproject_to_project::open_file(path).map_err(|why| why.to_string())?;
                Ok(Imported {
                    actions: opened.actions,
                    not_carried: opened
                        .not_carried
                        .iter()
                        .map(|entry| NotCarried::of(&entry.place, &entry.what, entry))
                        .collect(),
                    moved: Default::default(),
                })
            }
        }
    }

    fn find_old(&self, path: &Path) -> Option<OldSong> {
        let found = old_session::find(path)?;
        Some(OldSong {
            format: found.format.name().to_owned(),
            files: [found.store, found.session, found.styx].into_iter().flatten().collect(),
        })
    }

    fn import_old(&self, from: &Path, to: &Path) -> Result<OldImported, String> {
        let opened = old_session::open(from, to).map_err(|why| why.to_string())?;
        Ok(OldImported {
            format: opened.format.name().to_owned(),
            title: opened.title,
            actions: opened.actions,
            // Said as the import report says it: where, and what in words.
            not_carried: opened
                .not_carried
                .iter()
                .map(|entry| NotCarried::of(&entry.place.to_string(), &entry.what, &entry.what))
                .collect(),
        })
    }

    fn write_reaper(&self, state: &ProjectState) -> Written {
        let written = project_to_rpp::write(state);
        Written {
            bytes: written.text.into_bytes(),
            not_written: written.not_written.iter().map(ToString::to_string).collect(),
        }
    }

    fn write_dawproject(&self, state: &ProjectState, folder: &Path) -> Result<Written, String> {
        // One that isn't a WAV file, or isn't there, is written by name only.
        let media = |path: &str| {
            let info = audio_files::probe::probe(&folder.join(path)).ok()?;
            Some(project_to_dawproject::Media {
                seconds: info.duration_secs(),
                sample_rate: info.sample_rate,
                channels: u32::from(info.channels),
            })
        };
        let written = project_to_dawproject::write(state, &media);
        Ok(Written {
            bytes: written.bytes().map_err(|why| why.to_string())?,
            not_written: written.not_written.iter().map(ToString::to_string).collect(),
        })
    }
}
