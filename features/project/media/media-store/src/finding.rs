//! Where on the disk the files of some names are: the search behind
//! finding a song's missing media again (`media_finding`).

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::{Duration, Instant},
};

use media_finding::{Near, Place};

/// How many folders deep a song's own folder is looked through.
const DEEP: usize = 6;
/// How deep a folder beside it is: a song's `Media`, and a folder in that.
const DEEP_BESIDE: usize = 3;
/// A search stops after this many files, or this long: a song saved in a
/// home folder or at the top of a disk isn't a reason to read all of it.
const MOST_FILES: usize = 300_000;
const LONGEST: Duration = Duration::from_secs(8);

/// A search going on.
struct Search<'a> {
    names: &'a HashSet<String>,
    found: HashMap<String, Vec<Place>>,
    files: usize,
    until: Instant,
}

impl Search<'_> {
    fn over(&self) -> bool {
        self.files >= MOST_FILES || Instant::now() >= self.until
    }

    /// Every file of the wanted names under `folder`, but not in `skip`.
    fn look(&mut self, folder: &Path, deep: usize, near: Near, skip: Option<&Path>) {
        let Ok(entries) = std::fs::read_dir(folder) else { return };
        for entry in entries.flatten() {
            if self.over() {
                return;
            }
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            // `metadata` follows a link: a song's `Media` can be one.
            let Ok(kind) = entry.file_type().and_then(|kind| {
                if kind.is_symlink() {
                    std::fs::metadata(&path).map(|found| found.file_type())
                } else {
                    Ok(kind)
                }
            }) else {
                continue;
            };
            if kind.is_dir() {
                if deep > 0 && !name.starts_with('.') && skip != Some(path.as_path()) {
                    self.look(&path, deep - 1, near, skip);
                }
                continue;
            }
            self.files += 1;
            let name = name.to_lowercase();
            if self.names.contains(&name)
                && let Ok(found) = std::fs::metadata(&path)
            {
                let place = Place {
                    path: path.to_string_lossy().into_owned(),
                    bytes: found.len(),
                    near,
                };
                self.found.entry(name).or_default().push(place);
            }
        }
    }
}

/// The files called one of `names` (lowercase, `media_finding::name_of`)
/// under `folder`; with `beside`, under the folders next to it too.
#[must_use]
pub fn places(folder: &Path, beside: bool, names: &HashSet<String>) -> HashMap<String, Vec<Place>> {
    let mut search = Search {
        names,
        found: HashMap::new(),
        files: 0,
        until: Instant::now() + LONGEST,
    };
    if names.is_empty() {
        return search.found;
    }
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    search.look(&folder, DEEP, Near::Here, None);
    if beside && let Some(parent) = folder.parent() {
        search.look(parent, DEEP_BESIDE, Near::Beside, Some(&folder));
    }
    search.found
}
