//! REAPER projects read and written, and old Studio's songs found and
//! imported: the [`project_import::Importing`] Studio's assembly gives the
//! engine (`studio_assembly::import`). Moved out of `studio-engine` as it
//! was (`rpp_to_project::open`, `project_to_rpp::write`, `old_session`), so
//! an app without it (Ignition) links none of them. `studio-engine`'s tests
//! include this file (`tests/studio_parts`).

use std::path::Path;

use project::ProjectState;
use project_import::{Imported, Importing, NotCarried, OldImported, OldSong, Written};

/// REAPER projects and old Studio's songs.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReaperImport;

impl Importing for ReaperImport {
    fn reaper(&self, text: &str, folder: &Path) -> Result<Imported, String> {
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
