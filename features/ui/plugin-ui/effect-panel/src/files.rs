//! The files a picker offers: every file with an accepted extension under a
//! set of folders (by default the Signal home, where the captures and
//! impulse responses live), named by their stem and stored the way the
//! Signal home names them.

use std::path::{Path, PathBuf};

/// One file a picker offers: its name and the path the block stores.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offered {
    pub name: String,
    pub path: String,
}

/// How deep under a folder files are looked for, and the most offered.
const DEPTH: usize = 8;
const MOST: usize = 4000;

/// Every file under `roots` whose extension is one of `accepts`, by name.
#[must_use]
pub fn under(roots: &[PathBuf], accepts: &[String], stored: impl Fn(&Path) -> String) -> Vec<Offered> {
    let mut found = Vec::new();
    for root in roots {
        walk(root, DEPTH, accepts, &mut found);
    }
    let mut offered: Vec<Offered> = found
        .into_iter()
        .take(MOST)
        .map(|path| Offered {
            name: crate::view::file_name(&path.to_string_lossy()),
            path: stored(&path),
        })
        .collect();
    offered.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.path.cmp(&b.path)));
    offered.dedup_by(|a, b| a.path == b.path);
    offered
}

fn walk(folder: &Path, depth: usize, accepts: &[String], found: &mut Vec<PathBuf>) {
    if found.len() >= MOST {
        return;
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        if hidden {
            continue;
        }
        if path.is_dir() {
            if depth > 0 {
                walk(&path, depth - 1, accepts, found);
            }
        } else if path.extension().is_some_and(|e| accepts.iter().any(|a| e.eq_ignore_ascii_case(a))) {
            found.push(path);
        }
    }
}

/// The files the Signal home holds with an accepted extension, stored as
/// the Signal home names them (`rig-library/guitar/models/…`).
#[must_use]
pub fn in_signal_home(accepts: &[String]) -> Vec<Offered> {
    let roots: Vec<PathBuf> = studio_utils::home::signal_home().into_iter().collect();
    under(&roots, accepts, |path| studio_utils::home::stored(&path.to_string_lossy()))
}
