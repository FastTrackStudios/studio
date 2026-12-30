//! Named groups of existing sessions. Only this machine reads the paths.
//! Editing a group writes just the index alongside recent.json.

use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use launcher_model::{Recent, SessionCard};
use serde::{Deserialize, Serialize};

use super::{
    Places,
    files::{Disk, SongFiles},
};

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Index {
    folders: Vec<Folder>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Folder {
    name: String,
    sessions: Vec<Entry>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    title: String,
    path: PathBuf,
}

/// Local diagnostics and membership for the editor. Never sent over the link.
#[derive(Default)]
pub struct Report {
    pub problems: Vec<String>,
    pub unavailable: Vec<(String, PathBuf, String)>,
    /// Offered path to (display folder, original index path).
    pub members: HashMap<String, (String, PathBuf)>,
}

fn label(text: &str) -> bool {
    !matches!(text.trim(), "" | "." | "..") && !text.contains(['/', '\\']) && !text.contains(char::is_control)
}

fn saved_file(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err("Choose an absolute session directory".into());
    }
    let files = fs::read_dir(path).map_err(|e| e.to_string())?;
    let mut saved = None;
    for entry in files {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.path().extension().is_some_and(|ext| ext == "session") {
            if !entry.file_type().map_err(|e| e.to_string())?.is_file() || saved.is_some() {
                return Err("Expected exactly one regular .session file".into());
            }
            saved = Some(entry.path());
        }
    }
    saved.ok_or_else(|| "No saved session here".into())
}

impl Places {
    fn index_path(&self) -> Result<PathBuf, String> {
        self.recent_file
            .as_deref()
            .and_then(Path::parent)
            .map(|dir| dir.join("session-folders.json"))
            .ok_or_else(|| "No local data folder".into())
    }

    fn index(&self) -> Result<Index, String> {
        let path = self.index_path()?;
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Index::default()),
            Err(e) => return Err(e.to_string()),
            Ok(meta) if !meta.is_file() => return Err("Expected a regular session-folders.json file".into()),
            Ok(_) => {}
        }
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        serde_json::from_slice(&bytes).map_err(|e| format!("Cannot read session-folders.json: {e}"))
    }

    fn save_index(&self, index: &Index) -> Result<(), String> {
        let path = self.index_path()?;
        let data = serde_json::to_vec_pretty(index).map_err(|e| e.to_string())?;
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let temp = path.with_extension(format!("{}.tmp", std::process::id()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temp).map_err(|e| e.to_string())?;
        let result = file
            .write_all(&data)
            .and_then(|()| file.sync_all())
            .and_then(|()| fs::rename(&temp, path));
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result.map_err(|e| e.to_string())
    }

    /// Validate the whole selection before writing. A session has one home.
    pub fn add_sessions(&self, name: &str, paths: &[PathBuf]) -> Result<(), String> {
        let name = name.trim();
        if !label(name) || paths.is_empty() {
            return Err("Enter one folder name and select at least one session".into());
        }
        let mut index = self.index()?;
        let mut known: HashMap<_, _> = index
            .folders
            .iter()
            .flat_map(|folder| {
                folder
                    .sessions
                    .iter()
                    .filter_map(|entry| Some((entry.path.canonicalize().ok()?, folder.name.clone())))
            })
            .collect();
        let mut added = Vec::new();
        for path in paths {
            let dir = if path.is_file() && path.extension().is_some_and(|ext| ext == "session") {
                path.parent().ok_or("Missing parent")?
            } else {
                path
            };
            let file = saved_file(dir).map_err(|why| format!("{}: {why}", path.display()))?;
            if dir != path && file != *path {
                return Err("Select the saved .session file".into());
            }
            let key = dir.canonicalize().map_err(|e| e.to_string())?;
            if let Some(other) = known.insert(key, name.to_owned()) {
                if other == name {
                    continue;
                }
                return Err(format!("{} is already in {other}", dir.display()));
            }
            let title = super::session_title(&Disk, dir);
            if !label(&title) {
                return Err("Choose a session with a valid title".into());
            }
            added.push(Entry {
                title,
                path: dir.to_owned(),
            });
        }
        if let Some(folder) = index.folders.iter_mut().find(|folder| folder.name == name) {
            folder.sessions.extend(added);
        } else {
            index.folders.push(Folder {
                name: name.to_owned(),
                sessions: added,
            });
        }
        self.save_index(&index)
    }

    pub fn remove_session(&self, name: &str, path: &Path) -> Result<(), String> {
        let mut index = self.index()?;
        for folder in &mut index.folders {
            if folder.name == name {
                folder.sessions.retain(|entry| entry.path != path);
            }
        }
        index.folders.retain(|folder| !folder.sessions.is_empty());
        self.save_index(&index)
    }

    /// Resolve once per refresh. Canonical paths are comparison keys only.
    /// Keep the spelling that identifies an open or recently offered project.
    pub fn group_sessions(&self, cards: &mut Vec<SessionCard>, recent: &[Recent], active: Option<&Path>) -> Report {
        let mut report = Report::default();
        if self.recent_file.is_none() {
            return report;
        }
        let index = match self.index() {
            Ok(index) if index.folders.is_empty() => return report,
            Ok(index) => index,
            Err(why) => {
                report.problems.push(why);
                return report;
            }
        };
        let mut preferred = HashMap::new();
        for path in active
            .into_iter()
            .chain(recent.iter().map(|row| Path::new(&row.path)))
            .chain(cards.iter().map(|card| Path::new(&card.path)))
        {
            if let Ok(key) = path.canonicalize() {
                preferred.entry(key).or_insert_with(|| path.display().to_string());
            }
        }
        // An unavailable member must not fall back to its recent or scanned row.
        // A consumed member also suppresses any second spelling of that path.
        let mut grouped = HashMap::new();
        for folder in index.folders {
            for (position, entry) in folder.sessions.into_iter().enumerate() {
                let key = entry.path.canonicalize().unwrap_or_else(|_| entry.path.clone());
                if grouped.contains_key(&key) {
                    report.problems.push(format!("{} is listed twice", entry.path.display()));
                    continue;
                }
                let checked = if label(&folder.name) && label(&entry.title) {
                    saved_file(&entry.path)
                } else {
                    Err("Invalid folder or title".to_owned())
                };
                let card = match checked {
                    Ok(file) => {
                        let path = preferred.remove(&key).unwrap_or_else(|| entry.path.display().to_string());
                        report.members.insert(path.clone(), (folder.name.clone(), entry.path));
                        Some(SessionCard {
                            path,
                            title: entry.title,
                            folders: vec![folder.name.clone()],
                            album_position: Some(position),
                            saved: Disk.version(&file).map_or(0, |v| v.0),
                            ..Default::default()
                        })
                    }
                    Err(why) => {
                        report
                            .unavailable
                            .push((folder.name.clone(), entry.path, format!("{}: {why}", entry.title)));
                        None
                    }
                };
                grouped.insert(key, card);
            }
        }
        cards.retain_mut(|card| {
            let key = Path::new(&card.path).canonicalize().unwrap_or_else(|_| PathBuf::from(&card.path));
            let Some(member) = grouped.get_mut(&key) else { return true };
            let Some(member) = member.take() else { return false };
            card.path = member.path;
            card.title = member.title;
            card.folders = member.folders;
            card.album_position = member.album_position;
            true
        });
        cards.extend(grouped.into_values().flatten());
        cards.sort_by_key(|card| (std::cmp::Reverse(card.saved), card.title.to_lowercase()));
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(root: &Path) -> Places {
        Places {
            recent_file: Some(root.join("recent.json")),
            songs: root.join("Songs"),
            presets: root.join("Presets"),
            setlists: root.join("Setlists"),
            person: None,
        }
    }

    #[test]
    fn collection_edits_only_the_index_and_keeps_the_active_spelling() {
        let root = tempfile::tempdir().unwrap();
        let places = places(root.path());
        let dir = places.songs.join("One");
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("One.session");
        fs::write(&file, b"untouched").unwrap();
        let active = places.songs.join("../Songs/One");
        places.add_sessions("Set", &[file.clone(), active.clone()]).unwrap();
        let mut cards = super::super::sessions(&Disk, &places.songs);
        cards.push(SessionCard {
            path: active.display().to_string(),
            ..Default::default()
        });
        let report = places.group_sessions(&mut cards, &[], Some(&active));
        assert!(report.problems.is_empty());
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].path, active.display().to_string());
        assert_eq!(cards[0].folders, ["Set"]);
        assert!(places.add_sessions("Other", std::slice::from_ref(&dir)).is_err());
        let (_, original) = &report.members[&cards[0].path];
        places.remove_session("Set", original).unwrap();
        assert_eq!(fs::read(file).unwrap(), b"untouched");
        assert!(places.index().unwrap().folders.is_empty());
        assert_eq!(super::super::sessions(&Disk, &places.songs).len(), 1);
    }

    #[test]
    fn collection_rejects_ambiguous_or_missing_members_without_fallback() {
        let root = tempfile::tempdir().unwrap();
        let places = places(root.path());
        let dir = root.path().join("External");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("A.session"), "").unwrap();
        let missing = root.path().join("Missing");
        assert!(places.add_sessions("Set", &[dir.clone(), missing.clone()]).is_err());
        assert!(!places.index_path().unwrap().exists());
        assert!(!missing.exists());
        places.add_sessions("Set", std::slice::from_ref(&dir)).unwrap();
        fs::write(dir.join("B.session"), "").unwrap();
        let mut cards = vec![SessionCard {
            path: dir.display().to_string(),
            ..Default::default()
        }];
        assert_eq!(places.group_sessions(&mut cards, &[], None).unavailable.len(), 1);
        assert!(cards.is_empty());
        let index = places.index_path().unwrap();
        fs::write(&index, "bad json").unwrap();
        assert!(places.remove_session("Set", &dir).is_err());
        assert_eq!(fs::read_to_string(index).unwrap(), "bad json");
    }

    #[test]
    fn collection_uses_the_configured_titles_and_order() {
        let root = tempfile::tempdir().unwrap();
        let places = places(root.path());
        let dir = root.path().join("First");
        let other = root.path().join("Second");
        for member in [&dir, &other] {
            fs::create_dir(member).unwrap();
            fs::write(member.join("Same.session"), "").unwrap();
        }
        let data = serde_json::json!({"folders":[{"name":"Set","sessions":[
            {"path":dir,"title":"Z"},{"path":other,"title":"A"}
        ]}]});
        fs::write(places.index_path().unwrap(), data.to_string()).unwrap();
        let mut cards = Vec::new();
        places.group_sessions(&mut cards, &[], None);
        cards.sort_by_key(|card| card.album_position);
        assert_eq!(cards.iter().map(|card| card.title.as_str()).collect::<Vec<_>>(), ["Z", "A"]);
    }
}
