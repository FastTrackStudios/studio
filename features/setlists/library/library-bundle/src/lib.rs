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
    ("Steady Ground", include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/steady-ground.kf")),
    ("Paper Boats", include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf")),
    ("Harbor Lights", include_str!("../../../../music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf")),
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
        Folders { songs: root.join("Songs"), setlists: root.join("Setlists") }
    }
}

/// A session folder's own file: `<folder>/<folder's name>.session`.
pub fn session_file(folder: &Path) -> Option<PathBuf> {
    let name = folder.file_name()?.to_string_lossy();
    Some(folder.join(format!("{name}.session")))
}

/// What [`refresh_bundled`] did to the app's copy of the bundled library.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Refreshed {
    /// Files the folders hadn't: copied in (a first launch: all of them).
    pub copied: usize,
    /// Files the folders had as an older bundle gave them: the newer one.
    pub updated: usize,
    /// Files copied by an app that kept no record (before this one) and
    /// unlike the bundle's: the phone's copy set aside beside it
    /// (`<file>.before-update`), the bundle's in its place.
    pub set_aside: usize,
    /// Files changed on the phone since the bundle gave them: kept.
    pub kept: usize,
}

impl Refreshed {
    /// Whether anything was written.
    pub fn wrote(&self) -> bool {
        self.copied + self.updated + self.set_aside > 0
    }
}

/// The record of what the bundle gave: in the folders' root, hidden from
/// the Files app (a dot file).
fn bundled_record(folders: &Folders) -> PathBuf {
    folders.songs.with_file_name(".bundled")
}

/// What the bundled library gives, made current in `folders`: the library
/// the app was built with (`just bundle-ios`'s `LIBRARY`: a show's `Songs`
/// and `Setlists`, each song's reference proxies beside its session, copied
/// into the .app's `library`). Nothing happens while the bundle is the one
/// last given (the record says which).
///
/// A newer bundle (another build) is given file by file, and the record
/// keeps each file's fingerprint as given:
/// - a file the folders haven't (a proxy a later build added, a new song):
///   copied;
/// - a file as the bundle last gave it, untouched since: the new one;
/// - a file changed on the phone since it was given: kept (its proxies
///   still arrive beside it);
/// - a file copied before there was a record (builds before this one gave
///   the library once, never again) that differs: the phone's copy set
///   aside as `<file>.before-update`, the bundle's in its place.
///
/// The person's own songs and setlists (not in the bundle) are never
/// touched.
///
/// # Errors
///
/// A folder or file couldn't be read or written (the words).
pub fn refresh_bundled(folders: &Folders, bundled: &Path) -> Result<Refreshed, String> {
    if !bundled.join("Setlists").is_dir() {
        return Ok(Refreshed::default());
    }
    let files = bundled_files(bundled).map_err(|why| format!("{}: {why}", bundled.display()))?;
    let print = files.iter().fold(Fnv::new(), |mut all, (relative, _, print)| {
        all.write(relative.as_bytes());
        all.write(&print.to_le_bytes());
        all
    });
    let record_file = bundled_record(folders);
    let record = Record::read(&record_file);
    if record.bundle == Some(print.0) {
        return Ok(Refreshed::default());
    }
    let mut done = Refreshed::default();
    let mut given = Record { bundle: Some(print.0), files: Vec::new() };
    for (relative, from, print) in files {
        let to = destination(folders, &relative);
        let had = record.print_of(&relative);
        let now = fingerprint(&to).ok();
        match (now, had) {
            (None, _) => done.copied += 1,
            (Some(now), _) if now == print => {}
            (Some(now), Some(had)) if now == had => done.updated += 1,
            (Some(_), Some(had)) => {
                done.kept += 1;
                given.files.push((relative, had));
                continue;
            }
            (Some(_), None) => {
                let name = to.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                let aside = to.with_file_name(format!("{name}.before-update"));
                std::fs::rename(&to, &aside).map_err(|why| format!("{} → {}: {why}", to.display(), aside.display()))?;
                done.set_aside += 1;
            }
        }
        if now != Some(print) {
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|why| format!("{}: {why}", parent.display()))?;
            }
            std::fs::copy(&from, &to).map_err(|why| format!("{} → {}: {why}", from.display(), to.display()))?;
        }
        given.files.push((relative, print));
    }
    given.write(&record_file).map_err(|why| format!("{}: {why}", record_file.display()))?;
    Ok(done)
}

/// Where a bundled file (`Songs/…` or `Setlists/…`) goes in `folders`.
fn destination(folders: &Folders, relative: &str) -> PathBuf {
    match relative.split_once('/') {
        Some(("Setlists", rest)) => folders.setlists.join(rest),
        Some((_, rest)) => folders.songs.join(rest),
        None => folders.songs.join(relative),
    }
}

/// Every file of the bundle's `Songs` and `Setlists`: its path from the
/// bundle (`/`-separated), where it is, its fingerprint; in path order.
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
    for part in ["Songs", "Setlists"] {
        walk(&bundled.join(part), part, &mut files)?;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// A file's fingerprint, the same from build to build (FNV-1a): its length
/// and its bytes; of a large file (a proxy), its first 256 KiB and last
/// 64 KiB, so a launch doesn't read every proxy whole.
fn fingerprint(file: &Path) -> std::io::Result<u64> {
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

/// What the bundle last gave: its fingerprint, and each file's as given.
/// A text file: `bundle <hex>`, then `<hex>\t<path>` a line.
#[derive(Debug, Default)]
struct Record {
    bundle: Option<u64>,
    files: Vec<(String, u64)>,
}

impl Record {
    /// The record in `file`; an empty one when there's none (an app before
    /// this one copied the library, or none did).
    fn read(file: &Path) -> Record {
        let Ok(text) = std::fs::read_to_string(file) else { return Record::default() };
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

    fn write(&self, file: &Path) -> std::io::Result<()> {
        let mut text = format!("bundle {:016x}\n", self.bundle.unwrap_or_default());
        for (path, print) in &self.files {
            text.push_str(&format!("{print:016x}\t{path}\n"));
        }
        if let Some(parent) = file.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(file, text)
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
    let id = store.setlists().setlists().find(|set| set.name == MADE_UP_SET).map(|set| set.id.clone()).ok_or("the made-up setlist didn't read")?;
    let details = setlist::Details {
        kind: setlist::Kind::Service,
        date: Some(launcher_model::date_of(today + 5)),
        starts: Some(setlist::TimeOfDay { hour: 9, minute: 30 }),
        call: Some(setlist::TimeOfDay { hour: 8, minute: 15 }),
        venue: "Chapel".into(),
        notes: "Bring the capo for Paper Boats.".into(),
        ..setlist::Details::default()
    };
    store.execute(setlist::SetlistAction::SetDetails { setlist: id, details }).map_err(|why| why.to_string())?;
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
    ProjectState::default().apply_all(&applied.actions).map_err(|why| format!("{title}: {why:?}"))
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
        store.execute(setlist::SetlistAction::CreateSetlist { id: id.clone(), name: MADE_UP_SET.into(), details: setlist::Details::default() }).unwrap();
        assert!(give_made_up(&folders, 20_000, &store).unwrap(), "an empty folder is given it");
        assert!(!give_made_up(&folders, 20_000, &store).unwrap(), "a folder with setlists keeps its own");
        for (song, _) in MADE_UP {
            assert!(session_file(&folders.songs.join(song)).unwrap().is_file(), "{song}");
        }
        assert!(folders.setlists.join(format!("{MADE_UP_SET}.setlist")).is_file());
        assert_eq!(setlist_named(&store, MADE_UP_SET), Some(id.clone()));
        let dated = store.setlists().setlists().find(|set| set.id == id).map(|set| set.details.venue.clone());
        assert_eq!(dated.as_deref(), Some("Chapel"), "its details set through the store");
    }
}

#[cfg(test)]
mod bundled_tests {
    use super::*;

    /// A bundle: Fire's session (as `session`), its proxy when `proxy`, and
    /// the recital's setlist.
    fn bundle(at: &Path, session: &str, proxy: Option<&[u8]>) {
        std::fs::create_dir_all(at.join("Songs/Fire")).expect("made");
        std::fs::create_dir_all(at.join("Setlists")).expect("made");
        std::fs::write(at.join("Songs/Fire/Fire.session"), session).expect("written");
        std::fs::write(at.join("Setlists/Recital.setlist"), "../Songs/Fire\n").expect("written");
        if let Some(proxy) = proxy {
            std::fs::create_dir_all(at.join("Songs/Fire/Proxies")).expect("made");
            std::fs::write(at.join("Songs/Fire/Proxies/1.m4a"), proxy).expect("written");
        }
    }

    fn read(file: PathBuf) -> String {
        std::fs::read_to_string(&file).unwrap_or_else(|why| panic!("{}: {why}", file.display()))
    }

    #[test]
    fn a_first_launch_is_given_the_bundle_and_the_same_bundle_again_changes_nothing() {
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        bundle(built.path(), "source \"Proxies/1.m4a\"", Some(b"aac"));
        let folders = Folders::in_root(root.path());
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!((done.copied, done.updated, done.set_aside, done.kept), (3, 0, 0, 0));
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "../Songs/Fire\n");
        std::fs::write(folders.setlists.join("Recital.setlist"), "edited on the phone").expect("written");
        assert_eq!(refresh_bundled(&folders, built.path()), Ok(Refreshed::default()), "the bundle given already: nothing");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "edited on the phone");
        let none = Folders::in_root(&root.path().join("none"));
        assert_eq!(refresh_bundled(&none, &root.path().join("no bundle")), Ok(Refreshed::default()));
    }

    #[test]
    fn a_library_an_older_app_copied_without_proxies_is_brought_up_to_the_bundle_its_copy_set_aside() {
        // What the owner's phone has: the library a build with no proxies
        // copied once, with no record of it.
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        let folders = Folders::in_root(root.path());
        std::fs::create_dir_all(folders.songs.join("Fire")).expect("made");
        std::fs::create_dir_all(&folders.setlists).expect("made");
        std::fs::write(folders.songs.join("Fire/Fire.session"), "source \"/Volumes/dev-drive/Mix.wav\"").expect("written");
        std::fs::write(folders.setlists.join("Recital.setlist"), "../Songs/Fire\n").expect("written");
        std::fs::create_dir_all(folders.songs.join("Mine")).expect("made");
        std::fs::write(folders.songs.join("Mine/Mine.session"), "my own").expect("written");
        bundle(built.path(), "source \"Proxies/1.m4a\"", Some(b"aac"));
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!((done.copied, done.updated, done.set_aside, done.kept), (1, 0, 1, 0), "{done:?}");
        assert_eq!(read(folders.songs.join("Fire/Fire.session")), "source \"Proxies/1.m4a\"", "the session plays the proxy now");
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.songs.join("Fire/Fire.session.before-update")), "source \"/Volumes/dev-drive/Mix.wav\"", "the phone's copy kept");
        assert_eq!(read(folders.songs.join("Mine/Mine.session")), "my own", "a song not in the bundle: untouched");
        assert!(!folders.setlists.join("Recital.setlist.before-update").exists(), "the same setlist: nothing set aside");
    }

    #[test]
    fn a_newer_bundle_updates_what_it_gave_keeps_what_the_phone_changed_and_still_brings_its_proxies() {
        let (built, root) = (tempfile::tempdir().expect("a folder"), tempfile::tempdir().expect("a folder"));
        let folders = Folders::in_root(root.path());
        bundle(built.path(), "v1", None);
        refresh_bundled(&folders, built.path()).expect("given");
        // A newer build: the session and the setlist changed, a proxy added.
        bundle(built.path(), "v2 source \"Proxies/1.m4a\"", Some(b"aac"));
        std::fs::write(built.path().join("Setlists/Recital.setlist"), "../Songs/Fire\n../Songs/Fire\n").expect("written");
        // The phone changed the setlist meanwhile.
        std::fs::write(folders.setlists.join("Recital.setlist"), "mine").expect("written");
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!((done.copied, done.updated, done.set_aside, done.kept), (1, 1, 0, 1), "{done:?}");
        assert_eq!(read(folders.songs.join("Fire/Fire.session")), "v2 source \"Proxies/1.m4a\"");
        assert_eq!(read(folders.songs.join("Fire/Proxies/1.m4a")), "aac");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "mine", "the phone's edit kept");
        // And kept by the next build too, though the record moved on.
        std::fs::write(built.path().join("Setlists/Recital.setlist"), "v3").expect("written");
        let done = refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!(done.kept, 1, "{done:?}");
        assert_eq!(read(folders.setlists.join("Recital.setlist")), "mine");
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
        bundle(built.path(), "light-show \"Recital 2026\"", None);
        std::fs::create_dir_all(built.path().join("Songs/Fire/Ignition")).expect("made");
        std::fs::write(built.path().join("Songs/Fire/Ignition/Recital 2026.ignition"), "version 1\n").expect("written");
        let folders = Folders::in_root(root.path());
        refresh_bundled(&folders, built.path()).expect("given");
        assert_eq!(read(folders.songs.join("Fire/Ignition/Recital 2026.ignition")), "version 1\n", "the show's file, given to the phone's folder");
    }
}
