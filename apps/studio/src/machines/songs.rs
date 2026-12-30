//! This computer's songs, as the others are offered them, whether a Session
//! runs here or only the doorkeeper.

use std::path::{Path, PathBuf};

use actions::Request;
use home_machine::desk::{Offered, project_id};
use launcher_home::{Places, files::Disk};
use project_file::ProjectFileAction;
use session::Author;
use studio_engine::Engine;
use tempo_map::TempoAction;
use transport::{MAX_BPM, MIN_BPM};

/// A song to be opened for somebody at another device.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Song {
    pub folder: PathBuf,
    /// It isn't there yet.
    pub new: Option<New>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct New {
    /// Its tempo, if one was asked for.
    pub bpm: Option<f64>,
}

impl Song {
    /// What it's called while it opens.
    pub(super) fn name(&self) -> String {
        match self.new {
            Some(_) => self.folder.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            None => studio_engine::song_name(&self.folder),
        }
    }
}

pub(crate) fn identity(folder: &Path) -> Option<(song::Song, Option<u64>)> {
    launcher_home::identity(&Disk, folder, |text| studio_assembly::remote::song_from_text(text).ok())
}

pub(super) fn library(places: &Places, open: Option<(u64, String)>, active: Option<&Path>) -> Vec<home_machine::desk::Listing> {
    let mut rows: Vec<_> = listed(places, active)
        .into_iter()
        .map(|(folder, project, group)| {
            let mut row = home_machine::desk::Listing::from(project);
            row.folders = launcher_home::relative_folders(&places.songs, &folder);
            if let Some((song, revision)) = identity(&folder) {
                if song
                    .session
                    .as_ref()
                    .is_some_and(|path| !path.as_str().is_empty() && path.as_str() != ".")
                {
                    row.folders.pop();
                }
                row.song = Some(song.id.0);
                row.artist = song.artist;
                row.revision = revision;
            }
            if let Some(name) = group {
                row.folders = vec![name];
            }
            row
        })
        .collect();
    if let Some((id, name)) = open {
        if let Some(row) = rows.iter_mut().find(|row| row.project.id == id) {
            row.open = true;
        } else {
            let mut row = home_machine::desk::Listing::from(Offered { id, name, at_ms: 0 });
            row.open = true;
            rows.insert(0, row);
        }
    }
    rows
}

/// The songs here, the latest first, each with its folder.
pub(super) fn offered(places: &Places, active: Option<&Path>) -> Vec<(PathBuf, Offered)> {
    listed(places, active)
        .into_iter()
        .map(|(path, project, _)| (path, project))
        .collect()
}

fn listed(places: &Places, active: Option<&Path>) -> Vec<(PathBuf, Offered, Option<String>)> {
    let recent = places.recents();
    let mut cards: Vec<_> = recent
        .list()
        .iter()
        .map(|one| launcher_model::SessionCard {
            path: one.path.clone(),
            title: one.title.clone(),
            saved: one.at,
            ..Default::default()
        })
        .collect();
    for card in launcher_home::sessions(&Disk, &places.songs) {
        if !cards.iter().any(|one| Path::new(&one.path) == Path::new(&card.path)) {
            cards.push(card);
        }
    }
    let mut groups = places.group_sessions(&mut cards, recent.list(), active);
    let mut found: Vec<_> = cards
        .into_iter()
        .map(|card| {
            let offered = Offered {
                id: project_id(&card.path),
                name: card.title,
                at_ms: u64::try_from(card.saved).unwrap_or(0),
            };
            let group = groups.members.remove(&card.path).map(|(name, _)| name);
            (PathBuf::from(card.path), offered, group)
        })
        .collect();
    found.sort_by_key(|(_, offered, _)| std::cmp::Reverse(offered.at_ms));
    found
}

/// The one offered as `project`.
pub(super) fn find(places: &Places, project: u64, active: Option<&Path>) -> Result<Song, String> {
    let songs = offered(places, active).into_iter();
    let found = songs.filter(|(_, offered)| offered.id == project).map(|(folder, _)| folder);
    let song = found.map(|folder| Song { folder, new: None }).next();
    song.ok_or_else(|| "that song isn't there any more".into())
}

/// A copy of `song`, in the songs' folder.
pub(super) fn copied(places: &Places, song: &Song) -> Result<Song, String> {
    let from = &song.folder;
    let name = format!("{} copy", studio_engine::song_name(from));
    launcher_home::drive::make(&places.songs)?;
    let to = launcher_home::new_project_folder(&places.songs, Some(&name));
    copy_song(from, &to).map_err(|why| format!("the song couldn't be copied: {why}"))?;
    Ok(Song { folder: to, new: None })
}

/// The longest name a new song is given.
const LONGEST: usize = 80;
/// And on the disk, whose names end at 255 with all that's added to them.
const MOST_BYTES: usize = 200;

/// A new song called `name`, as somebody typed it at another device: its
/// folder is one in the songs' folder, whatever they typed.
pub(super) fn new_one(places: &Places, name: &str, bpm: Option<f64>) -> Result<Song, String> {
    if let Some(bpm) = bpm.filter(|bpm| !(MIN_BPM..=MAX_BPM).contains(bpm)) {
        return Err(format!("a song's tempo is from {MIN_BPM} to {MAX_BPM}, not {bpm}"));
    }
    let mut name: String = name.trim().trim_start_matches('.').chars().take(LONGEST).collect();
    name.truncate(name.floor_char_boundary(MOST_BYTES));
    let mut name = if name.trim().is_empty() {
        String::new()
    } else {
        render::safe_name(&name)
    };
    if crate::launch::is_project_file(Path::new(&name)) {
        // A folder called as a file is would be read as that file.
        name = name.replace('.', " ");
    }
    launcher_home::drive::make(&places.songs)?;
    Ok(Song {
        folder: launcher_home::new_project_folder(&places.songs, Some(&name)),
        new: Some(New { bpm }),
    })
}

/// The new song just opened begins at `bpm`, and its file says so.
pub(crate) fn begin_at(engine: &Engine, bpm: f64) -> Result<(), String> {
    for action in [
        TempoAction::SetTempoAt { at: 0.0, bpm }.into(),
        ProjectFileAction::SaveSession { to: None }.into(),
    ] {
        let by = Author::LOCAL;
        engine.run(Request { by, action }).map_err(|why| why.to_string())?;
    }
    Ok(())
}

/// A copy of the song in `from`, called as its new folder `to` is; nothing of
/// it when it can't be made.
pub(super) fn copy_song(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir(to)?;
    let copied = fill(from, to);
    if copied.is_err()
        && let Err(why) = std::fs::remove_dir_all(to)
    {
        tracing::warn!(%why, "half a copy of a song is left");
    }
    copied
}

fn fill(from: &Path, to: &Path) -> std::io::Result<()> {
    copy_into(from, to)?;
    let files = std::fs::read_dir(to)?.filter_map(|entry| Some(entry.ok()?.path()));
    let texts: Vec<PathBuf> = files
        .filter(|file| file.extension().is_some_and(|ending| ending == "session") && file.is_file())
        .collect();
    // Which of several is the song's, its history knows by its name.
    if let ([text], Some(name)) = (&texts[..], to.file_name()) {
        std::fs::rename(text, to.join(format!("{}.session", name.to_string_lossy())))?;
    }
    Ok(())
}

/// All that's in a song's folder, into another; without the lock of whoever
/// has it open. Files share their disk space where the disk can.
fn copy_into(from: &Path, to: &Path) -> std::io::Result<()> {
    let entries: std::io::Result<Vec<_>> = std::fs::read_dir(from)?.collect();
    let mut entries = entries?;
    // What makes a folder a song comes last: a copy that's cut off isn't one.
    entries.sort_by_key(|entry| {
        let name = entry.file_name();
        Path::new(&name).extension().is_some_and(|ending| ending == "session") || name == ".session-history"
    });
    for entry in entries {
        let (path, name) = (entry.path(), entry.file_name());
        if name == ".lock" {
            continue;
        }
        let to = to.join(name);
        if path.is_dir() {
            std::fs::create_dir(&to)?;
            copy_into(&path, &to)?;
        } else {
            std::fs::copy(&path, to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(crate) fn places_in(root: &Path) -> Places {
        Places {
            songs: root.join("Songs"),
            setlists: root.join("Setlists"),
            recent_file: Some(root.join("recent.json")),
            presets: root.join("Presets"),
            person: None,
        }
    }

    #[test]
    fn a_copy_has_everything_but_the_lock() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("Song");
        std::fs::create_dir_all(from.join("Media")).unwrap();
        for file in ["Song.session", ".lock", "Media/bass.wav"] {
            std::fs::write(from.join(file), file).unwrap();
        }
        let to = root.path().join("Song copy");
        copy_song(&from, &to).unwrap();
        let there = |file: &str| to.join(file).exists();
        assert!(there("Song copy.session") && there("Media/bass.wav") && !there(".lock"));
        assert!(copy_song(&from, &to).is_err(), "never over one that's there");
        assert!(there("Media/bass.wav"), "which stays as it is");
    }

    #[test]
    fn nothing_is_left_of_a_copy_that_cant_be_made() {
        let root = tempfile::tempdir().unwrap();
        let from = root.path().join("Song");
        std::fs::create_dir(&from).unwrap();
        std::fs::write(from.join("Song.session"), "a song").unwrap();
        // Nothing can be read from it.
        std::os::unix::fs::symlink(from.join("nowhere"), from.join("Media")).unwrap();
        let to = root.path().join("Song copy");
        assert!(copy_song(&from, &to).is_err());
        assert!(!to.exists());
    }

    #[test]
    fn nothing_is_made_where_the_songs_drive_goes() {
        let root = tempfile::tempdir().unwrap();
        let river = root.path().join("River");
        std::fs::create_dir(&river).unwrap();
        std::fs::write(river.join("River.session"), "a song").unwrap();
        let river = Song { folder: river, new: None };
        let mut places = places_in(root.path());
        let copy = copied(&places, &river).unwrap().folder;
        assert_eq!(copy, places.songs.join("River copy"), "a first song makes the folder");
        assert!(copy.join("River copy.session").is_file());
        places.songs = "/mnt/A drive that never was/Songs".into();
        let why = "The drive “A drive that never was” isn’t connected: /mnt/A drive that never was/Songs";
        assert_eq!(copied(&places, &river).unwrap_err(), why);
        assert_eq!(new_one(&places, "Lake", None).unwrap_err(), why);
        assert!(!places.songs.exists());
    }

    #[test]
    fn a_new_songs_folder_is_in_the_songs_folder_whatever_was_typed() {
        let root = tempfile::tempdir().unwrap();
        let places = places_in(root.path());
        let named = |typed: &str| {
            let song = new_one(&places, typed, None).unwrap();
            assert_eq!(song.folder.parent(), Some(&*places.songs), "{typed}");
            song.name()
        };
        assert_eq!(named("  Blue sky "), "Blue sky");
        for (typed, folder) in [
            ("", "Untitled"),
            ("  ", "Untitled"),
            ("..", "Untitled"),
            ("../../away", "-..-away"),
            ("/etc/passwd", "-etc-passwd"),
            ("Verse 2.0", "Verse 2.0"),
            ("One.rpp", "One rpp"),
            ("Two.session", "Two session"),
        ] {
            assert_eq!(named(typed), folder, "{typed}");
        }
        assert_eq!(named(&"a".repeat(500)).len(), LONGEST);
        assert_eq!(named(&"歌".repeat(80)), "歌".repeat(66), "as much as the disk takes");
        std::fs::create_dir(places.songs.join("Blue sky")).unwrap();
        assert_eq!(named("Blue sky"), "Blue sky 2", "never one that's there");
        for bpm in [0.0, -90.0, 1e9, f64::NAN] {
            assert!(new_one(&places, "Too fast", Some(bpm)).is_err(), "{bpm}");
        }
    }

    #[test]
    fn a_new_song_begins_at_the_tempo_asked_for_and_its_file_says_so() {
        let root = tempfile::tempdir().unwrap();
        let song = new_one(&places_in(root.path()), "Blue sky", Some(92.0)).unwrap();
        let engine = crate::tests::common::engine();
        engine.new_session(&song.folder).unwrap();
        begin_at(&engine, 92.0).unwrap();
        engine.finish();
        let again = crate::tests::common::engine();
        again.open(&song.folder).unwrap();
        let tempo = project::Project::state(&*again.project).tempo.tempo_at(time::Seconds(0.0));
        assert_eq!(tempo, 92.0);
        assert!(begin_at(&again, -3.0).is_err());
        again.finish();
    }
}
