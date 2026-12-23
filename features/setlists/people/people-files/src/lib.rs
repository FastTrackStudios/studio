//! People and teams as plain files in a folder: [`FolderPeople`], a
//! [`PeopleStore`] with no account and no network. The folder is the
//! setlists' (`studio-config`'s `setlists`), where these files have always
//! been: a person is `People/<key>.person`, a team `Teams/<id>.team`
//! (anywhere under the folder but the setlists' `Published` revisions is
//! read), the text `people-text`'s, so this
//! store and the setlists' (`setlist-files`) read and write the same files.
//!
//! Every answer reads the folder again, so a file another machine synced
//! in (or a person edited) is what's answered. A file that doesn't read is
//! a [`PeopleProblem`] beside what did, and is never written over.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use people::{
    Elsewhere, People, PeopleAction, PeopleError, PeopleProblem, PeopleStore, Person, PersonKey, Team, TeamId, sharing_an_account,
};
use people_text::{TextError, person_from_text, person_to_text, team_from_text, team_to_text};

/// A person's file: `People/<key>.person`.
pub const PERSON: &str = "person";
/// A team's file: `Teams/<id>.team`.
pub const TEAM: &str = "team";
/// Where new people's and teams' files go.
pub const PEOPLE_FOLDER: &str = "People";
pub const TEAMS_FOLDER: &str = "Teams";

/// The setlists' published revisions, at the top of the folder: what was
/// sent, never read as what is, nor written.
const PUBLISHED_FOLDER: &str = "Published";

/// How deep the folder is looked through.
const DEPTH: usize = 8;

/// The people and teams in a folder.
pub struct FolderPeople {
    folder: PathBuf,
    elsewhere: Elsewhere,
    /// One change at a time: each reads, decides and writes.
    writing: Mutex<()>,
}

/// What the folder holds, read.
#[derive(Default)]
struct Loaded {
    people: BTreeMap<PersonKey, (Person, PathBuf)>,
    teams: BTreeMap<TeamId, (Team, PathBuf)>,
    problems: Vec<PeopleProblem>,
}

impl FolderPeople {
    /// The people in `folder`, which is made when someone is first added;
    /// `elsewhere` is what else names a person (the setlists' lineups and
    /// crews: `setlist::Setlists::where_is`).
    pub fn new(folder: PathBuf, elsewhere: Elsewhere) -> FolderPeople {
        FolderPeople {
            folder,
            elsewhere,
            writing: Mutex::new(()),
        }
    }

    fn load(&self) -> Loaded {
        let mut loaded = Loaded::default();
        read_folder(&self.folder, 0, &mut loaded);
        let shared = sharing_an_account(loaded.people.values().map(|(person, _)| person))
            .into_iter()
            .map(|(person, first)| {
                let path = &loaded.people[&person.key].1;
                problem(path, format!("`{}` has the same account: take it off one of them", first.key))
            });
        let shared: Vec<PeopleProblem> = shared.collect();
        loaded.problems.extend(shared);
        loaded
    }
}

fn people_of(loaded: &Loaded) -> People {
    let people = loaded.people.values().map(|(person, _)| person.clone());
    People::from_parts(people, loaded.teams.values().map(|(team, _)| team.clone()))
}

fn problem(path: &Path, why: impl ToString) -> PeopleProblem {
    PeopleProblem {
        path: path.display().to_string(),
        line: 0,
        column: 0,
        why: why.to_string(),
    }
}

/// `folder`'s entries in order, hidden ones left out. One that isn't there
/// holds nothing.
fn listing(folder: &Path) -> std::io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(why) if why.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(why) => return Err(why),
    };
    let mut paths = entries
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.retain(|path| !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')));
    paths.sort();
    Ok(paths)
}

fn read_folder(folder: &Path, depth: usize, loaded: &mut Loaded) {
    if depth > DEPTH {
        return;
    }
    let entries = match listing(folder) {
        Ok(entries) => entries,
        Err(why) => return loaded.problems.push(problem(folder, why)),
    };
    for path in entries {
        if path.is_dir() {
            let published = depth == 0 && path.file_name().is_some_and(|name| name == PUBLISHED_FOLDER);
            if !published {
                read_folder(&path, depth + 1, loaded);
            }
            continue;
        }
        let is = |extension: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension));
        let read = if is(PERSON) {
            read_one(&path, person_from_text, |person| person.key.clone(), &mut loaded.people)
        } else if is(TEAM) {
            read_one(&path, team_from_text, |team| team.id.clone(), &mut loaded.teams)
        } else {
            Ok(())
        };
        loaded.problems.extend(read.err());
    }
}

/// The file at `path` read into `into`, unless something there has its id.
fn read_one<K: Ord + std::fmt::Display, V>(
    path: &Path,
    from_text: impl Fn(&str) -> Result<V, TextError>,
    id: impl Fn(&V) -> K,
    into: &mut BTreeMap<K, (V, PathBuf)>,
) -> Result<(), PeopleProblem> {
    let text = std::fs::read_to_string(path).map_err(|why| problem(path, why))?;
    let one = from_text(&text).map_err(|why| PeopleProblem {
        line: why.line,
        column: why.column,
        ..problem(path, why.problem)
    })?;
    let id = id(&one);
    if let Some((_, first)) = into.get(&id) {
        return Err(problem(path, format!("`{id}` is already {}: this one isn't read", first.display())));
    }
    into.insert(id, (one, path.to_path_buf()));
    Ok(())
}

/// Write what differs between what was read (`before`) and `after`: what's
/// gone removed, what changed written where it was, what's new at
/// `<folder>/<id>.<extension>`.
fn write_changed<'v, K: Ord + std::fmt::Display + 'v, V: PartialEq + 'v>(
    before: &BTreeMap<K, (V, PathBuf)>,
    after: impl Iterator<Item = (&'v K, &'v V)>,
    (folder, extension): (&Path, &str),
    to_text: impl Fn(&V) -> String,
) -> Result<(), PeopleError> {
    let after: BTreeMap<&K, &V> = after.collect();
    for (_, (_, path)) in before.iter().filter(|(id, _)| !after.contains_key(id)) {
        match std::fs::remove_file(path) {
            Err(why) if why.kind() != ErrorKind::NotFound => return Err(files_error(path, &why)),
            Ok(()) | Err(_) => {}
        }
    }
    for (id, value) in after {
        let path = match before.get(id) {
            Some((was, _)) if was == value => continue,
            Some((_, path)) => path.clone(),
            None => new_file(folder, &id.to_string(), extension),
        };
        write_whole(&path, &to_text(value)).map_err(|why| files_error(&path, &why))?;
    }
    Ok(())
}

/// `<name>.<extension>`, numbered when something's there: a file that
/// didn't read (or, where letter case doesn't count, another's) is kept.
fn new_file(folder: &Path, name: &str, extension: &str) -> PathBuf {
    let mut path = folder.join(format!("{name}.{extension}"));
    let mut n = 2;
    while path.exists() {
        path = folder.join(format!("{name} ({n}).{extension}"));
        n += 1;
    }
    path
}

/// A file beside it, then renamed over it: whole, or not at all. The file
/// beside it is this write's alone, made new, so another store (the
/// setlists' writes here too) or another Studio never shares it.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let (writing, mut file) = staging(path)?;
    let written = file.write_all(text.as_bytes()).and_then(|()| {
        drop(file);
        std::fs::rename(&writing, path)
    });
    if written.is_err() {
        // What failed is what's said, not that this couldn't be tidied.
        let _ = std::fs::remove_file(&writing);
    }
    written
}

/// A new file beside `path`: `<file>.writing`, numbered past any there.
fn staging(path: &Path) -> std::io::Result<(PathBuf, File)> {
    let mut n = 1;
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(if n == 1 { ".writing".into() } else { format!(".{n}.writing") });
        match File::create_new(&name) {
            Err(why) if why.kind() == ErrorKind::AlreadyExists => n += 1,
            made => return Ok((name.into(), made?)),
        }
    }
}

fn files_error(path: &Path, why: &std::io::Error) -> PeopleError {
    PeopleError::Files {
        path: path.display().to_string(),
        why: why.to_string(),
    }
}

impl PeopleStore for FolderPeople {
    fn execute(&self, action: PeopleAction) -> Result<(), PeopleError> {
        // Nothing is held across a panic but the turn to write.
        let _turn = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.load();
        let after = people_of(&before).apply(&action, &self.elsewhere)?;
        let people = after.people().map(|person| (&person.key, person));
        write_changed(&before.people, people, (&self.folder.join(PEOPLE_FOLDER), PERSON), person_to_text)?;
        let teams = after.teams().map(|team| (&team.id, team));
        write_changed(&before.teams, teams, (&self.folder.join(TEAMS_FOLDER), TEAM), team_to_text)
    }

    fn people(&self) -> People {
        people_of(&self.load())
    }

    fn problems(&self) -> Vec<PeopleProblem> {
        self.load().problems
    }
}

#[cfg(test)]
mod tests;
