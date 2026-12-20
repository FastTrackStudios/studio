//! Where JSFX are: REAPER's `Effects` folders, and a JSFX's file found by
//! the id a project names it by (`midi/drumtrigger`, its path under one of
//! them, as REAPER writes it in a `<JS` block).

use std::path::{Path, PathBuf};

/// The setting naming more folders of JSFX, looked in first: paths joined
/// as the platform joins `PATH`.
pub const FOLDERS_SETTING: &str = "FTS_JSFX_PATH";

/// REAPER's `Effects` folders on this platform, for `home` (and, on
/// Windows, `appdata`): the one in REAPER's resource folder, where REAPER
/// looks and its own JSFX are copied, then on macOS the ones inside the
/// application (`InstallFiles`). Folders named by [`FOLDERS_SETTING`]
/// (read through `setting`) come first.
pub fn standard(setting: &dyn Fn(&str) -> Option<String>, home: Option<&Path>, appdata: Option<&Path>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = setting(FOLDERS_SETTING)
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default();
    if cfg!(target_os = "macos") {
        folders.extend(home.map(|home| home.join("Library/Application Support/REAPER/Effects")));
        folders.push(PathBuf::from("/Applications/REAPER.app/Contents/InstallFiles/Effects"));
        folders.push(PathBuf::from("/Applications/REAPER64.app/Contents/InstallFiles/Effects"));
    } else if cfg!(target_os = "windows") {
        folders.extend(appdata.map(|appdata| appdata.join("REAPER").join("Effects")));
    } else {
        folders.extend(home.map(|home| home.join(".config/REAPER/Effects")));
    }
    folders
}

/// A JSFX found: its file, and the `Effects` folder it's in (where its
/// `import` lines are looked for).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub file: PathBuf,
    pub folder: PathBuf,
}

impl Found {
    /// The folder beside its `Effects` folder that its files are read from
    /// (REAPER's `Data`).
    pub fn data(&self) -> PathBuf {
        self.folder
            .parent()
            .map_or_else(|| self.folder.join("Data"), |resources| resources.join("Data"))
    }
}

/// The file of JSFX `id` (its path under an `Effects` folder, `/` between
/// folders) in the first of `folders` that has it: the file named so, else
/// with `.jsfx` after it. `None` for an id that climbs out of its folder.
pub fn find(folders: &[PathBuf], id: &str) -> Option<Found> {
    let relative = Path::new(id);
    if relative.is_absolute() || relative.components().any(|part| matches!(part, std::path::Component::ParentDir)) {
        return None;
    }
    folders.iter().find_map(|folder| {
        [folder.join(relative), folder.join(format!("{id}.jsfx"))]
            .into_iter()
            .find(|file| file.is_file())
            .map(|file| Found {
                file,
                folder: folder.clone(),
            })
    })
}

/// Every JSFX under `folders` (at most four folders deep), by its id: a
/// file whose name has no extension or ends `.jsfx`, its first lines
/// naming it (`desc:`). The first folder's wins an id two folders have.
pub fn all(folders: &[PathBuf]) -> Vec<(String, Found)> {
    let mut found: Vec<(String, Found)> = Vec::new();
    for folder in folders {
        let mut files = Vec::new();
        walk(folder, 4, &mut files);
        for file in files {
            let Ok(relative) = file.strip_prefix(folder) else { continue };
            let id = relative.to_string_lossy().replace('\\', "/");
            let id = id.strip_suffix(".jsfx").unwrap_or(&id).to_string();
            if found.iter().all(|(known, _)| *known != id) && names_itself(&file) {
                found.push((
                    id,
                    Found {
                        file,
                        folder: folder.clone(),
                    },
                ));
            }
        }
    }
    found
}

fn walk(folder: &Path, depth: usize, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        let hidden = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            if depth > 0 {
                walk(&path, depth - 1, files);
            }
        } else if path.extension().is_none_or(|extension| extension.eq_ignore_ascii_case("jsfx")) {
            files.push(path);
        }
    }
}

/// Whether `file` starts as a JSFX does: a `desc:` line among its first.
fn names_itself(file: &Path) -> bool {
    use std::io::{BufRead, BufReader};
    let Ok(opened) = std::fs::File::open(file) else { return false };
    BufReader::new(opened)
        .lines()
        .take(64)
        .map_while(Result::ok)
        .any(|line| line.trim_start().starts_with("desc:"))
}
