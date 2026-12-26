//! Where on the disk the files of some names are: the search behind
//! finding a song's missing media again (`media_finding`).

use std::{
    collections::{HashMap, HashSet},
    fs::File,
    io::{self, BufRead as _, BufReader},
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

/// How much of two files is read at a time to compare them.
const PIECE: usize = 256 * 1024;

/// A search going on.
struct Search<'a> {
    names: &'a HashSet<String>,
    found: HashMap<String, Vec<Place>>,
    files: usize,
    most: usize,
    until: Instant,
}

impl Search<'_> {
    fn over(&self) -> bool {
        self.files >= self.most || Instant::now() >= self.until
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

/// The search ended before it had seen every folder: what it hadn't come to
/// could be the better file, or a second as good, so it found nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutShort;

/// The files called one of `names` (lowercase, `media_finding::name_of`)
/// under `folder`; with `beside`, under the folders next to it too.
///
/// # Errors
///
/// [`CutShort`] past [`MOST_FILES`] or [`LONGEST`].
pub fn places(folder: &Path, beside: bool, names: &HashSet<String>) -> Result<HashMap<String, Vec<Place>>, CutShort> {
    within(folder, beside, names, MOST_FILES)
}

pub(crate) fn within(folder: &Path, beside: bool, names: &HashSet<String>, most: usize) -> Result<HashMap<String, Vec<Place>>, CutShort> {
    let mut search = Search {
        names,
        found: HashMap::new(),
        files: 0,
        most,
        until: Instant::now() + LONGEST,
    };
    if names.is_empty() {
        return Ok(search.found);
    }
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    search.look(&folder, DEEP, Near::Here, None);
    if beside && let Some(parent) = folder.parent() {
        search.look(parent, DEEP_BESIDE, Near::Beside, Some(&folder));
    }
    if search.over() { Err(CutShort) } else { Ok(search.found) }
}

/// Whether two files hold the same, for `media_finding::find`: read side by
/// side, a piece at a time, and only to where they differ. Not when one of
/// them doesn't read, nor once [`LONGEST`] is over for all it's asked: what
/// isn't known to be the file is left missing. It reads the disk: never on
/// the window's thread nor the audio's.
pub fn same_contents() -> impl Fn(&Place, &Place) -> bool {
    let until = Instant::now() + LONGEST;
    move |one, other| hold_the_same(Path::new(&one.path), Path::new(&other.path), until).unwrap_or(false)
}

fn hold_the_same(one: &Path, other: &Path, until: Instant) -> io::Result<bool> {
    let mut one = BufReader::with_capacity(PIECE, File::open(one)?);
    let mut other = BufReader::with_capacity(PIECE, File::open(other)?);
    loop {
        if Instant::now() >= until {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let (a, b) = (one.fill_buf()?, other.fill_buf()?);
        let both = a.len().min(b.len());
        if a[..both] != b[..both] {
            return Ok(false);
        }
        if both == 0 {
            // One has ended: the same if both have.
            return Ok(a.len() == b.len());
        }
        one.consume(both);
        other.consume(both);
    }
}
