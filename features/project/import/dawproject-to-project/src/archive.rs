//! A `.dawproject` on the disk, opened with the files inside it: a
//! plug-in's state read, and its media put in a folder beside it
//! (`Song Media` for `Song.dawproject`), as the project plays files. The
//! `.dawproject` itself is only read.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    fs::File,
    io,
    path::{Component, Path, PathBuf},
};

use interchange::dawproject::{DawProjectResult, FileReference, read_embedded_file, read_project};

use crate::{Files, NotCarried, Opened, Place, What, open};

/// The song in the `.dawproject` at `path`.
///
/// # Errors
/// It isn't one, or can't be read. Media that can't be put beside it is
/// among what isn't carried.
pub fn open_file(path: &Path) -> DawProjectResult<Opened> {
    let file = read_project(path)?;
    let taken = RefCell::new(Taken::default());
    let state = |inside: &str| {
        let mut bytes = Vec::new();
        read_embedded_file(path, inside, &mut bytes).ok()?;
        Some(bytes)
    };
    let mut opened = open(
        &file,
        Files {
            media: &|named| taken.borrow_mut().path_of(path, named),
            state: &state,
        },
    );
    opened
        .not_carried
        .extend(taken.into_inner().left.into_iter().map(|what| NotCarried {
            place: Place::Project,
            what,
        }));
    Ok(opened)
}

/// The media taken out so far: each by its path inside, one file however
/// many clips play it.
#[derive(Default)]
struct Taken {
    paths: BTreeMap<String, String>,
    left: Vec<What>,
}

impl Taken {
    fn path_of(&mut self, project: &Path, named: &FileReference) -> String {
        if named.external {
            return named.path.clone();
        }
        if let Some(path) = self.paths.get(&named.path) {
            return path.clone();
        }
        let path = take_out(project, &named.path).unwrap_or_else(|why| {
            self.left.push(What::Media {
                name: named.path.clone(),
                why: why.to_string(),
            });
            named.path.clone()
        });
        self.paths.insert(named.path.clone(), path.clone());
        path
    }
}

/// The file at `inside` in `project`, put beside it: its path from
/// `project`'s folder. One there from the last time it was opened is used
/// again; another of its name is left alone, and this goes by a free one.
pub(crate) fn take_out(project: &Path, inside: &str) -> DawProjectResult<String> {
    let beside = project.parent().unwrap_or(Path::new(""));
    let song = project.file_stem().unwrap_or_default().to_string_lossy();
    // Never out of that folder, whatever the file says.
    let within: PathBuf = Path::new(inside)
        .components()
        .filter(|part| matches!(part, Component::Normal(_)))
        .collect();
    let relative = Path::new(&format!("{song} Media")).join(within);
    let first = beside.join(&relative);
    std::fs::create_dir_all(first.parent().unwrap_or(beside))?;
    let name = first.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let partial = first.with_file_name(format!(".{name}.part"));
    let placed = File::create(&partial)
        .map_err(Into::into)
        .and_then(|mut to| read_embedded_file(project, inside, &mut to))
        .and_then(|_| Ok(place(&partial, &relative, beside)?));
    if placed.is_err() {
        // What's left of a copy that failed: nothing plays it.
        let _ = std::fs::remove_file(&partial);
    }
    Ok(placed?.to_string_lossy().into_owned())
}

/// `partial` under `relative`'s name in `beside`, or the next free one.
fn place(partial: &Path, relative: &Path, beside: &Path) -> io::Result<PathBuf> {
    let stem = relative.file_stem().unwrap_or_default().to_string_lossy();
    let ending = relative
        .extension()
        .map_or_else(String::new, |ending| format!(".{}", ending.to_string_lossy()));
    let mut to = relative.to_path_buf();
    let mut next = 2;
    loop {
        let path = beside.join(&to);
        if !path.exists() {
            std::fs::rename(partial, path)?;
            return Ok(to);
        }
        if same(partial, &path)? {
            std::fs::remove_file(partial)?;
            return Ok(to);
        }
        to = relative.with_file_name(format!("{stem} {next}{ending}"));
        next += 1;
    }
}

fn same(a: &Path, b: &Path) -> io::Result<bool> {
    use io::Read as _;
    if !b.is_file() || std::fs::metadata(a)?.len() != std::fs::metadata(b)?.len() {
        return Ok(false);
    }
    let (mut a, mut b) = (io::BufReader::new(File::open(a)?), io::BufReader::new(File::open(b)?));
    let (mut one, mut other) = (vec![0; 1 << 16], vec![0; 1 << 16]);
    loop {
        let read = a.read(&mut one)?;
        if read == 0 {
            return Ok(true);
        }
        b.read_exact(&mut other[..read])?;
        if one[..read] != other[..read] {
            return Ok(false);
        }
    }
}
