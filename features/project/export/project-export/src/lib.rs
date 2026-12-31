//! Exporting the song as another program's project file (old `MIX_EXPORT`:
//! a REAPER `.RPP` beside the file the song was opened from, so its media
//! paths still find the audio).
//!
//! Exporting reads the project and writes a file: it changes neither the
//! song nor playback, so it is a request with an answer, not a document
//! action. This contract is the request ([`ExportRequest`]), the one rule
//! (the file name: [`file_name`]), the answer ([`Exported`]) and the
//! refusals ([`ExportError`]). Writing the file is a library's of its own:
//! `project-to-rpp` for REAPER, `project-to-dawproject` for everyone else.
//!
//! From `engine-mix/src/mix_export.rs` at `6985ad98f` (`default_name`,
//! `write_rpp`'s checks).
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The program the file is for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    /// A REAPER project, `.RPP`.
    #[default]
    Reaper,
    /// A DAWproject, `.dawproject`: the exchange format other DAWs open.
    Dawproject,
}

impl ExportFormat {
    /// The file's extension, as the program writes it.
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Reaper => "RPP",
            ExportFormat::Dawproject => "dawproject",
        }
    }
}

/// What to export.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExportRequest {
    #[serde(default)]
    pub format: ExportFormat,
    /// The file's name without its extension; none: the song's, with
    /// ` (Studio)`, over the last export while nobody has changed it, else
    /// numbered (`Song (Studio) 2`). The answer says which.
    #[serde(default)]
    pub name: Option<String>,
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Exported {
    /// The file written.
    pub file: String,
    /// How many tracks it holds.
    pub tracks: u32,
    /// The tracks given a template chain.
    pub chained: Vec<String>,
    /// What the song holds that the file doesn't, each in words.
    #[serde(default)]
    pub not_written: Vec<String>,
}

/// Why an export was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum ExportError {
    #[error("{name:?} isn't a file name")]
    NotAFileName { name: String },
    #[error("{file} is the file the song was opened from: give another name")]
    WouldOverwriteSong { file: String },
    #[error("there is a {file} beside the song already: give another name")]
    FileExists { file: String },
    #[error("the song has no file, so there's nowhere beside it to write")]
    NoFile,
    #[error("the file couldn't be written: {why}")]
    Unwritable { why: String },
}

/// The name an export gives a song's project when it is given none: the
/// song's own, marked as Studio's.
pub fn default_name(song: &str) -> String {
    format!("{} (Studio)", song.trim())
}

/// The file `request` writes for song `song`, opened from the file named
/// `opened_from` (its name, in the same folder), or why it's refused: a
/// name that's a path (it would write out of the song's folder), or the
/// song's own file. Names are compared without regard to case, since the
/// folder may be on a disk that ignores it.
pub fn file_name(request: &ExportRequest, song: &str, opened_from: Option<&str>) -> Result<String, ExportError> {
    let opened_from = opened_from.ok_or(ExportError::NoFile)?;
    let name = match request.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
        Some(name) => String::from(name),
        None => default_name(song),
    };
    if name.contains(['/', '\\']) || name == "." || name == ".." {
        return Err(ExportError::NotAFileName { name });
    }
    let file = format!("{name}.{}", request.format.extension());
    if file.eq_ignore_ascii_case(opened_from.trim()) {
        return Err(ExportError::WouldOverwriteSong { file });
    }
    Ok(file)
}

/// Write the song as another program's project: a REAPER one, or a
/// DAWproject, which other DAWs open. As JSON
/// `{"action": "export_project", "format": "dawproject", "name": "Song (Studio)"}`.
/// Old `MIX_EXPORT`. Touches neither the song nor playback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ExportAction {
    ExportProject {
        #[serde(flatten)]
        request: ExportRequest,
    },
}

/// The JSON Schema of [`ExportRequest`].
pub fn request_schema() -> schemars::Schema {
    schemars::schema_for!(ExportRequest)
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString;

    #[test]
    fn an_export_is_asked_by_name() {
        let asked: super::ExportAction = serde_json::from_str(r#"{"action": "export_project", "name": "Mix"}"#).unwrap();
        let super::ExportAction::ExportProject { request } = asked;
        assert_eq!(request.name.as_deref(), Some("Mix"));
        assert_eq!(request.format, super::ExportFormat::default());
    }

    use super::*;

    fn named(name: &str) -> ExportRequest {
        ExportRequest {
            name: Some(name.to_string()),
            ..ExportRequest::default()
        }
    }

    #[test]
    fn with_no_name_it_is_the_songs_marked_as_studios() {
        assert_eq!(
            file_name(&ExportRequest::default(), "Song ", Some("Song.RPP")).unwrap(),
            "Song (Studio).RPP"
        );
        assert_eq!(file_name(&named("  "), "Song", Some("Song.RPP")).unwrap(), "Song (Studio).RPP");
    }

    #[test]
    fn a_name_is_used_as_given() {
        assert_eq!(file_name(&named("For Mixing"), "Song", Some("Song.RPP")).unwrap(), "For Mixing.RPP");
    }

    #[test]
    fn it_never_writes_over_the_song() {
        assert_eq!(
            file_name(&named("song"), "Song", Some("Song.RPP")),
            Err(ExportError::WouldOverwriteSong {
                file: "song.RPP".to_string()
            })
        );
    }

    #[test]
    fn it_never_writes_out_of_the_songs_folder() {
        for name in ["../elsewhere", "a\\b", ".", ".."] {
            assert!(
                matches!(
                    file_name(&named(name), "Song", Some("Song.RPP")),
                    Err(ExportError::NotAFileName { .. })
                ),
                "{name}"
            );
        }
    }

    #[test]
    fn a_song_with_no_file_is_refused() {
        assert_eq!(file_name(&ExportRequest::default(), "Song", None), Err(ExportError::NoFile));
    }

    #[test]
    fn a_dawproject_is_asked_by_its_name() {
        let asked: ExportRequest = serde_json::from_str(r#"{"format": "dawproject"}"#).unwrap();
        assert_eq!(asked.format, ExportFormat::Dawproject);
        assert_eq!(file_name(&asked, "Song", Some("Song.RPP")).unwrap(), "Song (Studio).dawproject");
    }

    #[test]
    fn the_request_reads_as_json() {
        let request: ExportRequest = serde_json::from_str(r#"{"name": "Mix"}"#).unwrap();
        assert_eq!(request, named("Mix"));
        assert!(request_schema().as_object().is_some());
    }
}
