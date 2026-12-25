//! The phone's songs and setlists: files in the app's own folder (Drive
//! isn't mounted on iOS), `Songs/` and `Setlists/` in its Documents, which
//! Home reads as it reads a desktop's. Here: what the app was built with
//! given to that folder ([`refresh_bundled`]), and the made-up library an
//! empty folder is given ([`give_made_up`]).
//!
//! A phone with nothing in its folder is given a made-up library to show:
//! keyflow's own fixture charts (never anyone's real music) laid out as
//! songs, and one setlist of them. What the person puts in the folder
//! (the Files app shows it) is read the same way.

use std::path::{Path, PathBuf};

use project::ProjectState;
use setlist::SetlistStore;

/// The songs of the made-up library, each with its chart (lyrics in two).
pub const MADE_UP: [(&str, &str); 3] = [
    (
        "Steady Ground",
        include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/steady-ground.kf"),
    ),
    (
        "Paper Boats",
        include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"),
    ),
    (
        "Harbor Lights",
        include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf"),
    ),
];

/// The made-up setlist's name.
pub const MADE_UP_SET: &str = "Sunday Morning";

/// Where the phone keeps its songs and setlists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    pub songs: PathBuf,
    pub setlists: PathBuf,
}

impl Folders {
    /// `Songs/` and `Setlists/` in `root` (the app's Documents on a phone).
    pub fn in_root(root: &Path) -> Folders {
        Folders {
            songs: root.join("Songs"),
            setlists: root.join("Setlists"),
        }
    }
}

/// A session folder's own file: `<folder>/<folder's name>.session`.
pub fn session_file(folder: &Path) -> Option<PathBuf> {
    let name = folder.file_name()?.to_string_lossy();
    Some(folder.join(format!("{name}.session")))
}

/// What [`refresh_bundled`] did to the app's copy of the factory library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Factory files the phone hadn't: copied in (a first launch: all).
    pub copied: usize,
    /// Factory files the phone had as an earlier factory gave them: the
    /// bundle's now.
    pub updated: usize,
    /// Factory files changed on the phone (or, with no record, unlike the
    /// bundle's): the phone's copy kept beside it as `<name>.user-<stamp>`,
    /// the bundle's in its place; or, the factory no longer having it, the
    /// phone's copy kept so and the file gone.
    pub kept_user: usize,
    /// Factory files the bundle no longer has, untouched on the phone:
    /// removed.
    pub removed: usize,
    /// What couldn't be done (a file not read or written): said, and the
    /// record left as it was, so the next launch tries again.
    pub failed: Vec<String>,
}

impl Refreshed {
    /// Whether anything was written or removed.
    pub fn wrote(&self) -> bool {
        self.copied + self.updated + self.kept_user + self.removed > 0
    }
}

/// The record of what the factory gave: in the folders' root, hidden from
/// the Files app (a dot file).
fn bundled_record(folders: &Folders) -> PathBuf {
    folders.songs.with_file_name(".bundled")
}

/// The phone's copy of the factory library made exactly the bundle's: the
/// library the app was built with (`just bundle-ios`'s `LIBRARY`: a show's
/// `Songs` and `Setlists`, each song's light shows and reference proxies,
/// and `Lighting` when it has one, copied into the .app's `library`).
/// `stamp` (`YYYYMMDD-HHMMSS`) names the copies of the phone's own edits.
///
/// The factory's version is its files' fingerprints together; the record
/// (`.bundled`) keeps the version given and each file's fingerprint. Nothing
/// happens while the record says this version. Otherwise (another build, a
/// new install, a phone an older build filled, an update cut short), every
/// factory file is made the bundle's:
/// - one the phone hasn't: copied;
/// - one as the bundle has it: left (so only what changed is copied);
/// - one as the factory last gave it: the bundle's;
/// - one changed on the phone, the bundle's still as it was given: left;
/// - one changed in both, or with no record of what was given: the phone's
///   copy kept as `<name>.user-<stamp>`, the bundle's in its place;
/// - one the record has and the bundle hasn't: removed (kept as
///   `.user-<stamp>` if the phone changed it), and its folder if empty.
///
/// Each file is written beside its place and renamed over it, and the
/// record is written last and only when all went: a launch cut short
/// finishes on the next one. Whatever isn't the factory's (the person's
/// songs, setlists, effects, crash files) is never touched. Never panics.
///
/// # Errors
///
/// The bundle couldn't be read (the words); then nothing was changed.
pub fn refresh_bundled(folders: &Folders, bundled: &Path, stamp: &str) -> Result<Refreshed, String> {
    if !bundled.join("Setlists").is_dir() {
        return Ok(Refreshed::default());
    }
    let files = bundled_files(bundled).map_err(|why| format!("{}: {why}", bundled.display()))?;
    let version = files.iter().fold(Fnv::new(), |mut all, (relative, _, print)| {
        all.write(relative.as_bytes());
        all.write(&print.to_le_bytes());
        all
    });
    let record_file = bundled_record(folders);
    let record = Record::read(&record_file);
    if record.bundle == Some(version.0) {
        return Ok(Refreshed::default());
    }
    let mut done = Refreshed::default();
    let given = Record {
        bundle: Some(version.0),
        files: files.iter().map(|(relative, _, print)| (relative.clone(), *print)).collect(),
    };
    for (relative, from, print) in &files {
        let to = destination(folders, relative);
        let now = match there(&to) {
            Ok(now) => now,
            Err(why) => {
                done.failed.push(why);
                continue;
            }
        };
        // As the last build printed a large text.
        let had = match record.print_of(relative) {
            Some(had) if had != *print && sampled(from).is_ok_and(|print| print == had) => Some(*print),
            had => had,
        };
        let result = match (now, had) {
            (Some(now), _) if now == *print => Ok(()),
            (None, _) => place(from, &to).map(|()| done.copied += 1),
            (Some(now), Some(had)) if now == had => place(from, &to).map(|()| done.updated += 1),
            // Changed on the phone, and by no factory since: the phone's stays.
            (Some(_), Some(had)) if had == *print => Ok(()),
            (Some(_), _) => keep_users(&to, stamp).and_then(|()| place(from, &to)).map(|()| done.kept_user += 1),
        };
        if let Err(why) = result {
            done.failed.push(why);
        }
    }
    for (relative, had) in &record.files {
        if given.print_of(relative).is_some() {
            continue;
        }
        let at = destination(folders, relative);
        let result = match there(&at) {
            Err(why) => Err(why),
            Ok(None) => Ok(()),
            Ok(Some(now)) if now == *had => std::fs::remove_file(&at)
                .map_err(|why| format!("{}: {why}", at.display()))
                .map(|()| done.removed += 1),
            Ok(Some(_)) => keep_users(&at, stamp).map(|()| done.kept_user += 1),
        };
        match result {
            Ok(()) => remove_empty_folders(&at, folders),
            Err(why) => done.failed.push(why),
        }
    }
    if done.failed.is_empty() {
        let written = given.write(&record_file).map_err(|why| format!("{}: {why}", record_file.display()));
        if let Err(why) = written {
            done.failed.push(why);
        }
    }
    Ok(done)
}

/// `from` copied to `to`: written beside it, then renamed over it, so `to`
/// is never half a file.
fn place(from: &Path, to: &Path) -> Result<(), String> {
    let parent = to.parent().ok_or_else(|| format!("{} has no folder", to.display()))?;
    std::fs::create_dir_all(parent).map_err(|why| format!("{}: {why}", parent.display()))?;
    let part = beside(to, ".factory-part");
    std::fs::copy(from, &part).map_err(|why| format!("{} → {}: {why}", from.display(), part.display()))?;
    std::fs::rename(&part, to).map_err(|why| format!("{} → {}: {why}", part.display(), to.display()))
}

/// The phone's own copy of a factory file, kept beside it as
/// `<name>.user-<stamp>` (a second one that launch, `<name>.user-<stamp>-2`).
fn keep_users(file: &Path, stamp: &str) -> Result<(), String> {
    let mut kept = beside(file, &format!(".user-{stamp}"));
    let mut n = 1;
    while kept.exists() {
        n += 1;
        kept = beside(file, &format!(".user-{stamp}-{n}"));
    }
    std::fs::rename(file, &kept).map_err(|why| format!("{} → {}: {why}", file.display(), kept.display()))
}

/// `file`'s name with `suffix` after it, in its folder.
fn beside(file: &Path, suffix: &str) -> PathBuf {
    let name = file.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    file.with_file_name(format!("{name}{suffix}"))
}

/// The folders above a removed factory file, up to the library's own,
/// removed while empty (a song the factory dropped: its `Proxies/`,
/// `Ignition/` and folder).
fn remove_empty_folders(removed: &Path, folders: &Folders) {
    let stops = [
        folders.songs.as_path(),
        folders.setlists.as_path(),
        folders.songs.parent().unwrap_or(&folders.songs),
    ];
    let mut at = removed.parent();
    while let Some(folder) = at {
        if stops.contains(&folder) || std::fs::remove_dir(folder).is_err() {
            return;
        }
        at = folder.parent();
    }
}

/// Where a factory file (`Songs/…`, `Setlists/…` or `Lighting/…`) goes in
/// `folders`.
fn destination(folders: &Folders, relative: &str) -> PathBuf {
    match relative.split_once('/') {
        Some(("Setlists", rest)) => folders.setlists.join(rest),
        Some(("Lighting", rest)) => folders.songs.parent().unwrap_or(&folders.songs).join("Lighting").join(rest),
        Some((_, rest)) => folders.songs.join(rest),
        None => folders.songs.join(relative),
    }
}

/// Every file of the bundle's `Songs`, `Setlists` and `Lighting`: its path
/// from the bundle (`/`-separated), where it is, its fingerprint; in path
/// order.
fn bundled_files(bundled: &Path) -> std::io::Result<Vec<(String, PathBuf, u64)>> {
    fn walk(folder: &Path, relative: &str, into: &mut Vec<(String, PathBuf, u64)>) -> std::io::Result<()> {
        if !folder.is_dir() {
            return Ok(());
        }
        for entry in std::fs::read_dir(folder)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let (path, relative) = (entry.path(), format!("{relative}/{name}"));
            if path.is_dir() {
                walk(&path, &relative, into)?;
            } else {
                into.push((relative, path.clone(), fingerprint(&path)?));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    for part in ["Songs", "Setlists", "Lighting"] {
        walk(&bundled.join(part), part, &mut files)?;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// A file's fingerprint, the same from build to build (FNV-1a): its length
/// and its bytes; of a large recording (a proxy), what [`sampled`] takes, so
/// a launch doesn't read every proxy whole. A text is read whole: a value
/// changed in the middle of a song is a change.
fn fingerprint(file: &Path) -> std::io::Result<u64> {
    use std::io::Read as _;
    let mut head = Vec::new();
    std::fs::File::open(file)?.take(64 * 1024).read_to_end(&mut head)?;
    if head.contains(&0) {
        return sampled(file);
    }
    let bytes = std::fs::read(file)?;
    let mut print = Fnv::new();
    print.write(&(bytes.len() as u64).to_le_bytes());
    print.write(&bytes);
    Ok(print.0)
}

/// The fingerprint of a file's length, its first 256 KiB and its last 64 KiB.
fn sampled(file: &Path) -> std::io::Result<u64> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    const HEAD: u64 = 256 * 1024;
    const TAIL: u64 = 64 * 1024;
    let mut opened = std::fs::File::open(file)?;
    let length = opened.metadata()?.len();
    let mut print = Fnv::new();
    print.write(&length.to_le_bytes());
    let mut bytes = Vec::new();
    if length <= HEAD + TAIL {
        opened.read_to_end(&mut bytes)?;
        print.write(&bytes);
    } else {
        (&mut opened).take(HEAD).read_to_end(&mut bytes)?;
        opened.seek(SeekFrom::End(-i64::try_from(TAIL).unwrap_or(0)))?;
        opened.read_to_end(&mut bytes)?;
        print.write(&bytes);
    }
    Ok(print.0)
}

/// The fingerprint of the phone's `file`; none: it hasn't one. One that is
/// there and can't be read (the phone is locked) is never taken for missing.
fn there(file: &Path) -> Result<Option<u64>, String> {
    match fingerprint(file) {
        Ok(print) => Ok(Some(print)),
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(why) => Err(format!("{}: {why}", file.display())),
    }
}

/// FNV-1a, 64 bits: a hash that stays the same across Rust versions.
struct Fnv(u64);

impl Fnv {
    fn new() -> Fnv {
        Fnv(0xcbf2_9ce4_8422_2325)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(0x0100_0000_01b3);
        }
    }
}

/// What the factory last gave: its version, and each file's fingerprint as
/// given. A text file: `bundle <hex>`, then `<hex>\t<path>` a line.
#[derive(Debug, Default)]
struct Record {
    bundle: Option<u64>,
    files: Vec<(String, u64)>,
}

impl Record {
    /// The record in `file`; an empty one when there's none (a new install,
    /// or an app before records copied the library).
    fn read(file: &Path) -> Record {
        let Ok(text) = std::fs::read_to_string(file) else {
            return Record::default();
        };
        let mut record = Record::default();
        for line in text.lines() {
            if let Some(hex) = line.strip_prefix("bundle ") {
                record.bundle = u64::from_str_radix(hex.trim(), 16).ok();
            } else if let Some((hex, path)) = line.split_once('\t')
                && let Ok(print) = u64::from_str_radix(hex, 16)
            {
                record.files.push((path.to_owned(), print));
            }
        }
        record
    }

    fn print_of(&self, relative: &str) -> Option<u64> {
        self.files.iter().find(|(path, _)| path == relative).map(|(_, print)| *print)
    }

    /// Written beside `file` and renamed over it: a record is whole or the
    /// last one.
    fn write(&self, file: &Path) -> std::io::Result<()> {
        let mut text = format!("bundle {:016x}\n", self.bundle.unwrap_or_default());
        for (path, print) in &self.files {
            text.push_str(&format!("{print:016x}\t{path}\n"));
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let part = beside(file, ".part");
        std::fs::write(&part, text)?;
        std::fs::rename(&part, file)
    }
}

/// The made-up library written into `folders` when there are no setlists
/// there yet; `today` (days since 1970) dates its setlist five days on,
/// through `store` (the setlist store over `folders`, which reads what was
/// written). Whether it wrote it.
///
/// # Errors
///
/// A folder or file couldn't be written, or a chart didn't lay out (the
/// words).
pub fn give_made_up(folders: &Folders, today: i64, store: &dyn SetlistStore) -> Result<bool, String> {
    let has_any = std::fs::read_dir(&folders.setlists).is_ok_and(|mut entries| entries.next().is_some());
    if has_any {
        return Ok(false);
    }
    std::fs::create_dir_all(&folders.setlists).map_err(|why| format!("{}: {why}", folders.setlists.display()))?;
    for (song, chart) in MADE_UP {
        let folder = folders.songs.join(song);
        std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
        let file = session_file(&folder).ok_or("a song folder has a name")?;
        std::fs::write(&file, session_text::to_text(&charted(chart, song)?)).map_err(|why| format!("{}: {why}", file.display()))?;
    }
    let set: String = std::iter::once(format!("# {MADE_UP_SET}\n\n# Opener\n"))
        .chain(MADE_UP[..2].iter().map(|(song, _)| format!("../Songs/{song}\n")))
        .chain(std::iter::once(format!("\n# Response\n../Songs/{}\n", MADE_UP[2].0)))
        .collect();
    let file = folders.setlists.join(format!("{MADE_UP_SET}.setlist"));
    std::fs::write(&file, set).map_err(|why| format!("{}: {why}", file.display()))?;
    let id = store
        .setlists()
        .setlists()
        .find(|set| set.name == MADE_UP_SET)
        .map(|set| set.id.clone())
        .ok_or("the made-up setlist didn't read")?;
    let details = setlist::Details {
        kind: setlist::Kind::Service,
        date: Some(launcher_model::date_of(today + 5)),
        starts: Some(setlist::TimeOfDay { hour: 9, minute: 30 }),
        call: Some(setlist::TimeOfDay { hour: 8, minute: 15 }),
        venue: "Chapel".into(),
        notes: "Bring the capo for Paper Boats.".into(),
        ..setlist::Details::default()
    };
    store
        .execute(setlist::SetlistAction::SetDetails { setlist: id, details })
        .map_err(|why| why.to_string())?;
    Ok(true)
}

/// A song whose chart is `text`, laid out as a project: its tempo, key,
/// sections and the chart's item.
///
/// # Errors
///
/// The chart doesn't lay out (the words).
pub fn charted(text: &str, title: &str) -> Result<ProjectState, String> {
    let mut next = 0_u64;
    let mut fresh = || {
        next += 1;
        next
    };
    let applied = chart_apply::apply(text, title, &ProjectState::default(), &mut fresh).map_err(|why| format!("{title}: {why:?}"))?;
    ProjectState::default()
        .apply_all(&applied.actions)
        .map_err(|why| format!("{title}: {why:?}"))
}

/// The setlist called `name`, if `store` has one.
pub fn setlist_named(store: &dyn SetlistStore, name: &str) -> Option<setlist::SetlistId> {
    store.setlists().setlists().find(|set| set.name == name).map(|set| set.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_folder_is_given_the_made_up_library_once() {
        let root = tempfile::tempdir().unwrap();
        let folders = Folders::in_root(root.path());
        // The store over the folders, as it reads the setlist just written.
        let store = setlist_fake::MemoryStore::new();
        let id = setlist::SetlistId("sunday".into());
        store
            .execute(setlist::SetlistAction::CreateSetlist {
                id: id.clone(),
                name: MADE_UP_SET.into(),
                details: setlist::Details::default(),
            })
            .unwrap();
        assert!(give_made_up(&folders, 20_000, &store).unwrap(), "an empty folder is given it");
        assert!(
            !give_made_up(&folders, 20_000, &store).unwrap(),
            "a folder with setlists keeps its own"
        );
        for (song, _) in MADE_UP {
            assert!(session_file(&folders.songs.join(song)).unwrap().is_file(), "{song}");
        }
        assert!(folders.setlists.join(format!("{MADE_UP_SET}.setlist")).is_file());
        assert_eq!(setlist_named(&store, MADE_UP_SET), Some(id.clone()));
        let dated = store
            .setlists()
            .setlists()
            .find(|set| set.id == id)
            .map(|set| set.details.venue.clone());
        assert_eq!(dated.as_deref(), Some("Chapel"), "its details set through the store");
    }
}

#[cfg(test)]
mod bundled_tests {
    use super::*;

    const STAMP: &str = "20261210-120000";

    /// A factory bundle: each song's session (and its show), the recital's
    /// setlist of them, and Fire's proxy when `proxy`.
    fn bundle(at: &Path, songs: &[(&str, &str)], proxy: Option<&[u8]>) {
        let _ = std::fs::remove_dir_all(at.join("Songs"));
        std::fs::create_dir_all(at.join("Setlists")).expect("made");
        let mut set = String::new();
        for (song, session) in songs {
            std::fs::create_dir_all(at.join(format!("Songs/{song}/Ignition"))).expect("made");
            std::fs::write(at.join(format!("Songs/{song}/{song}.session")), session).expect("written");
            std::fs::write(
                at.join(format!("Songs/{song}/Ignition/Recital 2026.ignition")),
                format!("show of {song}"),
            )
            .expect("written");
            set.push_str(&format!("../Songs/{song}\n"));
        }
        std::fs::write(at.join("Setlists/Recital.setlist"), set).expect("written");
        if let Some(proxy) = proxy {
            std::fs::create_dir_all(at.join("Songs/Fire/Proxies")).expect("made");
            std::fs::write(at.join("Songs/Fire/Proxies/1.m4a"), proxy).expect("written");
        }
    }

    fn read(file: PathBuf) -> String {
        std::fs::read_to_string(&file).unwrap_or_else(|why| panic!("{}: {why}", file.display()))
    }

    fn counts(done: &Refreshed) -> (usize, usize, usize, usize) {
        assert!(done.failed.is_empty(), "{done:?}");
        (done.copied, done.updated, done.kept_user, done.removed)
    }

    fn phone() -> (tempfile::TempDir, tempfile::TempDir, Folders) {
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        let folders = Folders::in_root(root.path());
        (built, root, folders)
    }

    #[test]
    fn a_new_install_is_given_the_factory_and_the_same_factory_again_changes_nothing() {
        let (built, _root, folders) = phone();
        bundle(built.path(), &[("Fire", "source \"Proxies/1.m4a\"")], Some(b"aac"));
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (4, 0, 0, 0));
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.songs.join("Fire/Ignition/Recital 2026.ignition")), "show of Fire");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "../Songs/Fire\n");
        assert_eq!(
            refresh_bundled(&folders, built.path(), STAMP),
            Ok(Refreshed::default()),
            "this factory given already: nothing"
        );
        let none = Folders::in_root(&built.path().join("none"));
        assert_eq!(
            refresh_bundled(&none, &built.path().join("no bundle"), STAMP),
            Ok(Refreshed::default())
        );
    }

    #[test]
    fn an_upgrade_from_the_old_library_makes_every_factory_file_the_new_one() {
        // The owner's phone: an earlier build's factory, with its record.
        let (built, _root, folders) = phone();
        bundle(built.path(), &[("Fire", "lighting embedded"), ("Hey!", "lighting embedded")], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        bundle(
            built.path(),
            &[
                ("Fire", "light-show \"Recital 2026\" v2"),
                ("Hey!", "light-show \"Recital 2026\" v2"),
            ],
            Some(b"aac"),
        );
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(
            counts(&done),
            (1, 2, 0, 0),
            "the proxy new, both sessions updated; the shows and setlist the same"
        );
        assert_eq!(read(folders.songs.join("Hey!/Hey!.session")), "light-show \"Recital 2026\" v2");
        assert_eq!(read(folders.songs.join("Hey!/Ignition/Recital 2026.ignition")), "show of Hey!");
    }

    #[cfg(unix)]
    #[test]
    fn a_song_that_cant_be_read_just_now_is_never_taken_for_missing() {
        use std::os::unix::fs::PermissionsExt as _;
        let (built, _root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1")], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        let song = folders.songs.join("Fire/Fire.session");
        std::fs::write(&song, "mine").expect("edited");
        let may = |mode| std::fs::set_permissions(&song, std::fs::Permissions::from_mode(mode)).expect("set");
        may(0o000);
        // (Root reads it all the same.)
        let locked = std::fs::read(&song).is_err();
        bundle(built.path(), &[("Fire", "v2")], None);
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("the rest is given");
        if locked {
            assert_eq!(done.failed.len(), 1, "{done:?}");
            may(0o600);
            assert_eq!(read(song.clone()), "mine");
            // The next launch, the phone unlocked.
            assert_eq!(refresh_bundled(&folders, built.path(), STAMP).expect("given").kept_user, 1);
        }
        assert_eq!(read(beside(&song, &format!(".user-{STAMP}"))), "mine");
        assert_eq!(read(song), "v2");
    }

    /// A value changed deep in a long song, its length the same.
    #[test]
    fn an_edit_in_the_middle_of_a_long_song_is_an_edit() {
        let (built, _root, folders) = phone();
        let long = |level: &str| format!("{}{level}{}", "a".repeat(400_000), "b".repeat(400_000));
        bundle(built.path(), &[("Fire", &long("0.50"))], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        let song = folders.songs.join("Fire/Fire.session");
        std::fs::write(&song, long("0.75")).expect("edited");
        bundle(built.path(), &[("Fire", "v2")], None);
        assert_eq!(refresh_bundled(&folders, built.path(), STAMP).expect("given").kept_user, 1);
        assert_eq!(read(beside(&song, &format!(".user-{STAMP}"))), long("0.75"));
    }

    #[test]
    fn a_song_the_factory_dropped_is_removed_and_its_folder_with_it() {
        let (built, _root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1"), ("Hey!", "v1")], Some(b"aac"));
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        bundle(built.path(), &[("Hey!", "v1")], None);
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(
            counts(&done),
            (0, 1, 0, 3),
            "Fire's session, show and proxy removed; the setlist updated"
        );
        assert!(!folders.songs.join("Fire").exists(), "Fire's folder gone");
        assert_eq!(read(folders.songs.join("Hey!/Hey!.session")), "v1");
    }

    #[test]
    fn a_factory_session_edited_on_the_phone_is_replaced_and_the_edit_kept_beside_it() {
        let (built, _root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1")], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        std::fs::write(folders.songs.join("Fire/Fire.session"), "my edit").expect("written");
        bundle(built.path(), &[("Fire", "v2")], None);
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (0, 0, 1, 0));
        assert_eq!(read(folders.songs.join("Fire/Fire.session")), "v2", "the factory's");
        assert_eq!(
            read(folders.songs.join(format!("Fire/Fire.session.user-{STAMP}"))),
            "my edit",
            "the phone's kept"
        );
        // An edit to a factory file with no record (an older build's copy):
        // the same.
        let (built, _root, folders) = phone();
        std::fs::create_dir_all(folders.songs.join("Fire")).expect("made");
        std::fs::write(folders.songs.join("Fire/Fire.session"), "an older build's").expect("written");
        bundle(built.path(), &[("Fire", "v2")], None);
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (2, 0, 1, 0), "the show and the setlist copied");
        assert_eq!(
            read(folders.songs.join(format!("Fire/Fire.session.user-{STAMP}"))),
            "an older build's"
        );
    }

    /// Another file is new in the update: an edit to this one stays, until
    /// the factory's own changes.
    #[test]
    fn an_edit_stays_when_the_update_didnt_change_its_file() {
        let (built, _root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1")], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        let fire = folders.songs.join("Fire/Fire.session");
        std::fs::write(&fire, "my edit").expect("written");
        bundle(built.path(), &[("Fire", "v1")], Some(b"a proxy"));
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (1, 0, 0, 0), "the proxy copied");
        assert_eq!(read(fire.clone()), "my edit");
        bundle(built.path(), &[("Fire", "v2")], Some(b"a proxy"));
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (0, 0, 1, 0));
        assert_eq!(read(fire), "v2");
    }

    #[test]
    fn what_the_person_made_is_never_touched() {
        let (built, root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1")], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        std::fs::create_dir_all(folders.songs.join("Mine")).expect("made");
        std::fs::write(folders.songs.join("Mine/Mine.session"), "my own").expect("written");
        std::fs::write(folders.setlists.join("Mine.setlist"), "../Songs/Mine\n").expect("written");
        std::fs::create_dir_all(root.path().join("Lighting/Effects")).expect("made");
        std::fs::write(root.path().join("Lighting/Effects/mine.fx"), "my effect").expect("written");
        std::fs::write(root.path().join("crash-20261210-000000.txt"), "a crash").expect("written");
        bundle(built.path(), &[("Hey!", "v1")], None);
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (2, 1, 0, 2), "{done:?}");
        assert_eq!(read(folders.songs.join("Mine/Mine.session")), "my own");
        assert_eq!(read(folders.setlists.join("Mine.setlist")), "../Songs/Mine\n");
        assert_eq!(read(root.path().join("Lighting/Effects/mine.fx")), "my effect");
        assert_eq!(read(root.path().join("crash-20261210-000000.txt")), "a crash");
    }

    #[test]
    fn an_update_cut_short_is_finished_by_the_next_launch() {
        let (built, root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1"), ("Hey!", "v1")], None);
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        bundle(built.path(), &[("Fire", "v2"), ("Hey!", "v2")], None);
        // The launch stopped after Fire's session: the old record still there.
        std::fs::write(folders.songs.join("Fire/Fire.session"), "v2").expect("written");
        let record = std::fs::read_to_string(root.path().join(".bundled")).expect("the old record");
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(
            counts(&done),
            (0, 1, 0, 0),
            "Hey!'s session; Fire's already done, the rest unchanged"
        );
        assert_eq!(read(folders.songs.join("Hey!/Hey!.session")), "v2");
        assert_ne!(read(root.path().join(".bundled")), record, "the record written once done");
        assert!(
            !folders.songs.join(format!("Fire/Fire.session.user-{STAMP}")).exists(),
            "Fire's new copy isn't taken for the phone's edit"
        );
    }

    #[test]
    fn a_file_that_will_not_write_is_said_and_the_next_launch_tries_again() {
        let (built, root, folders) = phone();
        bundle(built.path(), &[("Fire", "v1")], None);
        // A folder where the factory's setlist goes: it can't be written.
        std::fs::create_dir_all(folders.setlists.join("Recital.setlist/inside")).expect("made");
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(done.failed.len(), 1, "{done:?}");
        assert!(!root.path().join(".bundled").exists(), "no record: the next launch tries again");
        std::fs::remove_dir_all(folders.setlists.join("Recital.setlist")).expect("removed");
        let done = refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(counts(&done), (1, 0, 0, 0));
    }

    #[test]
    fn a_large_file_s_fingerprint_reads_its_ends_and_tells_a_change_there() {
        let root = tempfile::tempdir().expect("a folder");
        let file = root.path().join("big.m4a");
        let mut bytes = vec![7_u8; 1024 * 1024];
        std::fs::write(&file, &bytes).expect("written");
        let was = fingerprint(&file).expect("read");
        bytes[1024 * 1024 - 10] = 8;
        std::fs::write(&file, &bytes).expect("written");
        assert_ne!(fingerprint(&file).expect("read"), was);
        bytes.push(0);
        std::fs::write(&file, &bytes).expect("written");
        assert_ne!(fingerprint(&file).expect("read"), was, "its length too");
    }

    /// A song that plays a light show from its own file (the recital's
    /// `Ignition/Recital 2026.ignition`, named on its session's `light-show`
    /// line): the bundle carries its show folder to the phone's.
    #[test]
    fn a_song_s_light_show_folder_comes_with_the_bundle() {
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        bundle(built.path(), &[("Fire", "light-show \"Recital 2026\"")], None);
        let folders = Folders::in_root(root.path());
        refresh_bundled(&folders, built.path(), STAMP).expect("given");
        assert_eq!(
            read(folders.songs.join("Fire/Ignition/Recital 2026.ignition")),
            "show of Fire",
            "the show's file, given to the phone's folder"
        );
    }
}
