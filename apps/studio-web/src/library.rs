//! The songs and setlists as a browser reads them: an org's `Studio/`
//! folder on Drive in memory, read and written back by `setlist-drive`,
//! and the same setlist store desktop Studio runs over it (`setlist-files`).
//! A song's session is fetched when its set opens. The rest is
//! studio-ios's `library`, read from memory instead of a disk.

#![cfg_attr(
    not(feature = "session-pages"),
    allow(
        dead_code,
        reason = "saving to Drive is the Session views' (the only pages that edit): without them nothing is saved"
    )
)]

use std::path::{Path, PathBuf};

use drive_access::{DocPath, DriveError, OrgId, Subscription};
use launcher_model::navigation::Opened;
use launcher_model::{Launcher, RowKind, RunningOrder, SessionCard};
use project::ProjectState;
use setlist::{SetlistId, SetlistStore as _};
pub use setlist_drive::{Progress, Saved, doc_path};
#[cfg(test)]
pub use setlist_drive::{STUDIO, save};
use setlist_drive::{fetch_files, store_path};
use studio_web_assembly::{AnyDrive, Store};
use text_files::Files as _;

/// A library open: where it came from, and its store.
pub type Library = setlist_drive::Library<AnyDrive, Store>;

/// The store's folders: `Songs/` and `Setlists/` of the org's Studio folder.
pub fn folders() -> studio_web_assembly::Folders {
    let setlist_drive::Folders { songs, setlists } = setlist_drive::folders();
    studio_web_assembly::Folders { songs, setlists }
}

/// `org`'s Studio folder, listed and its documents read.
///
/// # Errors
///
/// Drive refused, or couldn't be reached.
pub async fn open(drive: AnyDrive, org: OrgId, progress: Progress) -> Result<Library, DriveError> {
    setlist_drive::open(drive, org, progress, spawn, |_, files| studio_web_assembly::store(folders(), files)).await
}

/// What `who` changes and Drive doesn't have yet kept on this device from now
/// on, and what a page closed too soon left done here again: to be saved
/// ([`save_soon`]) when the library then [`waits`](Library::waits).
#[cfg(target_arch = "wasm32")]
pub async fn keep_here(library: &Library, who: Option<&str>) {
    let key = setlist_drive::on_device::key(&library.org, who);
    setlist_drive::on_device::keep(library, studio_web_assembly::unwritten_here(), &key).await;
}

/// What's changed here on Drive soon, tried again until Drive is reached;
/// `told` each time it's settled, and once when Drive can't be reached.
pub fn save_soon(library: &Library, told: impl Fn(Result<Saved, DriveError>) + 'static) {
    setlist_drive::save_until_there(library, || Box::pin(crate::browser::sleep(AGAIN_AFTER_MS)), std::rc::Rc::new(told));
}

/// Tried again this long after Drive couldn't be reached.
const AGAIN_AFTER_MS: u32 = 5_000;

/// Told, until dropped, what another device changes ([`setlist_drive::watch`]).
/// While the demo's reset is at hand nothing is: this page reloads, and the
/// files are about to be gone.
pub fn watch(library: &Library, changed: impl Fn() + 'static) -> Vec<Subscription> {
    setlist_drive::watch(library, crate::demo::resetting, changed)
}

/// What was changed in the session `file` from `was` to `now` made in its
/// text, and in the light show's it names; saved with the next save. Whether
/// the file has something more than `now`: another device's change.
pub fn keep_session(library: &Library, file: &Path, was: &ProjectState, now: &ProjectState) -> bool {
    use session_text::{light_show, to_text, together};
    let files = library.store.files();
    let there = files.read(file).unwrap_or_else(|_| to_text(was));
    let show = light_show::chosen(&there)
        .0
        .map(|name| light_show::file(file.parent().unwrap_or(Path::new("")), &name));
    let (text, certain) = together::texts(Some(&to_text(was)), &to_text(now), &there);
    if !certain {
        library.keep_beside(file, &there);
    }
    let more = session_text::from_text(&light_show::chosen(&text).1)
        .is_ok_and(|kept| kept != if show.is_some() { light_show::split(now).0 } else { now.clone() });
    files.fill(file, text);
    if let Some(show) = show {
        let (was, now) = (light_show::split(was).1, light_show::split(now).1);
        if was != now {
            let there = files.read(&show).unwrap_or_else(|_| to_text(&was));
            let (text, certain) = together::texts(Some(&to_text(&was)), &to_text(&now), &there);
            if !certain {
                library.keep_beside(&show, &there);
            }
            files.fill(&show, text);
        }
    }
    more
}

/// What the page opens on kept in this browser too, ahead of its being opened
/// (each song's session, and its light show); and, while Drive can't be
/// reached or an older copy came in place of its newer one, asked for again
/// until it is, what changed meanwhile then `changed`. Never done.
pub async fn keep_up(library: Library, changed: impl Fn() + Clone + 'static) {
    let AnyDrive::Kept(drive) = &library.drive else { return };
    catch_up(&library, &changed).await;
    crate::browser::sleep(KEEP_AFTER_MS).await;
    let ahead = opened_later(&library.hashes.borrow());
    studio_web_assembly::keep_ahead(drive, &library.org, ahead).await;
    // From then on too: a file told of can come late, on a slow network.
    loop {
        catch_up(&library, &changed).await;
        crate::browser::sleep(AGAIN_AFTER_MS).await;
    }
}

/// What changed on Drive asked for until it's all here.
async fn catch_up(library: &Library, changed: &(impl Fn() + Clone + 'static)) {
    while library.is_behind() {
        crate::browser::sleep(AGAIN_AFTER_MS).await;
        // Refused, or still not there: asked again.
        let _ = setlist_drive::catch_up(library, changed.clone()).await;
    }
}

/// Before the songs are kept ahead: what's opened first is read first.
const KEEP_AFTER_MS: u32 = 8_000;

/// Of the files listed, those a page reads when a song is opened.
fn opened_later(listed: &std::collections::BTreeMap<DocPath, String>) -> Vec<(DocPath, String)> {
    let read = ["session", session_text::light_show::EXTENSION];
    listed
        .iter()
        .filter(|(path, _)| {
            Path::new(path.as_str())
                .extension()
                .is_some_and(|end| read.iter().any(|read| end == *read))
        })
        .map(|(path, hash)| (path.clone(), hash.clone()))
        .collect()
}

/// `work` run on its own. Drive's callbacks come from outside Dioxus, so
/// in the browser it goes to the page's executor, not Dioxus's `spawn`.
fn spawn(work: std::pin::Pin<Box<dyn Future<Output = ()>>>) {
    #[cfg(target_arch = "wasm32")]
    wasm_bindgen_futures::spawn_local(work);
    #[cfg(not(target_arch = "wasm32"))]
    dioxus::prelude::spawn(work);
}

/// Each song of `order` whose session isn't read yet, fetched; then the
/// light show each session names (its `light-show` line), which reading the
/// song joins in: a song with a show doesn't read until its show is here.
pub async fn fetch_sessions(library: &Library, order: &RunningOrder) {
    let sessions: Vec<PathBuf> = order
        .songs()
        .iter()
        .filter_map(|row| match &row.what {
            RowKind::Song { folder: Some(folder), .. } => session_file(&library.store, Path::new(folder)),
            _ => None,
        })
        .collect();
    fetch_files(
        library,
        sessions.iter().filter(|file| unread(&library.store, file)).cloned().collect(),
    )
    .await;
    let shows = sessions
        .iter()
        .filter_map(|session| named_show(&library.store, session))
        .filter(|file| unread(&library.store, file))
        .collect();
    fetch_files(library, shows).await;
}

/// Listed but not read yet.
fn unread(store: &Store, file: &Path) -> bool {
    store.files().read(file).is_err() && store.files().is_file(file)
}

/// The show file a session's `light-show` line names, beside it.
fn named_show(store: &Store, session: &Path) -> Option<PathBuf> {
    let text = store.files().read(session).ok()?;
    let name = session_text::light_show::chosen(&text).0?;
    Some(session_text::light_show::file(session.parent()?, &name))
}

/// A session folder's own file: `<folder>/<folder's name>.session`.
/// What Home lists; `today` as Home says it.
pub fn home(store: &Store, today: setlist::Date) -> Launcher {
    let all = store.setlists();
    let library = store.library();
    let setlists = launcher_model::setlist_cards(&all);
    let root = folders().songs.display().to_string();
    let mut sessions = if library.is_empty() {
        sessions(store)
    } else {
        launcher_model::library_sessions(&library, &all, &root, |_| 0, |_| None)
    };
    #[cfg(all(feature = "session-pages", target_arch = "wasm32"))]
    for card in &mut sessions {
        if let Some((song, revision)) = launcher_home::identity(&InMemory(store), Path::new(&card.path), |text| {
            studio_web_assembly::elsewhere::song_from_text(text).ok()
        }) {
            card.song_id = Some(song.id.0);
            card.revision = revision;
        }
    }
    let records = launcher_model::record_cards(&setlists, &all, &library, |_| None);
    let shows = launcher_model::show_cards(&all, &setlists, |_| None);
    Launcher {
        setlists,
        shows,
        sessions,
        records,
        songs_folder: root,
        setlists_folder: folders().setlists.display().to_string(),
        today: Some(today),
        ..Launcher::default()
    }
}

/// The session folders in the songs' folder.
fn sessions(store: &Store) -> Vec<SessionCard> {
    launcher_home::sessions(&InMemory(store), &folders().songs)
}

/// The project a session folder's file describes.
///
/// # Errors
///
/// The file isn't there, isn't fetched, or doesn't read (the words).
pub fn read_session(store: &Store, folder: &Path) -> Result<ProjectState, String> {
    launcher_home::read_session(&InMemory(store), folder)
}

/// The number in `now` of the song that was number `n` of `was`; none when
/// it's the same one, or gone.
pub fn renumbered(was: &[setlist::EntryId], now: &[setlist::EntryId], n: usize) -> Option<usize> {
    let entry = was.get(n)?;
    now.iter().position(|each| each == entry).filter(|to| *to != n)
}

/// Setlist `id`'s running order, its teams, each song given the key, tempo
/// and length its chart says where the set doesn't (`launcher_home`'s).
pub fn running_order(store: &Store, id: &SetlistId) -> Option<RunningOrder> {
    let mut order = launcher_home::running_order(&InMemory(store), store, id, None, true)?;
    order.lights = lights_of(store, &order);
    Some(order)
}

/// Ignition's Overview: each song's show. A song's session is read when it is
/// opened, not with the listing, so most are not here to name their show on its
/// `light-show` line: those go by their `Ignition/` folder, as listed (the show
/// there, the first when there are several), else dark.
fn lights_of(store: &Store, order: &RunningOrder) -> Vec<(setlist::EntryId, launcher_model::SongLights)> {
    use launcher_model::SongLights;
    let named = launcher_home::song_lights(&InMemory(store), order);
    order
        .songs()
        .into_iter()
        .filter_map(|row| {
            let RowKind::Song { folder: Some(folder), .. } = &row.what else {
                return None;
            };
            let lights = named
                .iter()
                .find(|(entry, _)| *entry == row.entry)
                .map(|(_, lights)| lights.clone());
            let lights =
                lights.unwrap_or_else(|| listed_show(store, Path::new(folder)).map_or(SongLights::Dark, |name| SongLights::Show { name }));
            Some((row.entry, lights))
        })
        .collect()
}

/// The name of the show in a song folder's `Ignition/` (the first, sorted), as listed.
fn listed_show(store: &Store, folder: &Path) -> Option<String> {
    let mut names: Vec<String> = store
        .files()
        .entries(&folder.join(session_text::light_show::FOLDER))
        .unwrap_or_default()
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == session_text::light_show::EXTENSION))
        .filter_map(|path| path.file_stem().map(|stem| stem.to_string_lossy().into_owned()))
        .collect();
    names.sort();
    names.into_iter().next()
}

/// What a song's session names to play on the stage: the show on its
/// `light-show` line, its session's place in Drive and its show file's, when
/// the show's file was listed.
pub fn song_show(library: &Library, folder: &Path) -> Option<SongShow> {
    let session = session_file(&library.store, folder)?;
    // The session's own word when it is here, else the show listed in the song's `Ignition/`.
    let named = library
        .store
        .files()
        .read(&session)
        .ok()
        .and_then(|text| session_text::light_show::chosen(&text.lines().take(16).collect::<Vec<_>>().join("\n")).0);
    let name = named.or_else(|| listed_show(&library.store, folder))?;
    let file = session_text::light_show::file(folder, &name);
    library.store.files().is_file(&file).then_some(())?;
    Some(SongShow {
        name,
        session: doc_path(&session)?,
        file: doc_path(&file)?,
    })
}

/// A song's show: its name, and where its session and its show file are in Drive.
#[derive(Debug, Clone, PartialEq)]
pub struct SongShow {
    pub name: String,
    pub session: DocPath,
    pub file: DocPath,
}

/// A song folder's session file, as the library holds it.
pub fn session_file(store: &Store, folder: &Path) -> Option<PathBuf> {
    launcher_home::session_file(&InMemory(store), folder)
}

/// The library's files as Home reads them: those fetched from Drive.
pub struct InMemory<'a>(pub &'a Store);

impl launcher_home::files::SongFiles for InMemory<'_> {
    fn entries(&self, folder: &Path) -> Vec<PathBuf> {
        self.0.files().entries(folder).unwrap_or_default()
    }

    fn is_file(&self, path: &Path) -> bool {
        self.0.files().is_file(path)
    }

    fn is_dir(&self, path: &Path) -> bool {
        self.0.files().is_dir(path)
    }

    fn read(&self, path: &Path) -> Result<String, String> {
        self.0.files().read(path).map_err(|why| why.to_string())
    }
}

/// The setlist called `name`, if there is one.
pub fn setlist_named(store: &Store, name: &str) -> Option<SetlistId> {
    let sets = store.setlists();
    // By name first (`?setlist=Sunday Morning`), then by id (`/setlists/<id>`).
    sets.setlists()
        .find(|set| set.name == name)
        .or_else(|| sets.setlists().find(|set| set.id.0 == name))
        .map(|set| set.id.clone())
}

/// The setlist whose file is `path` (what a share link opens).
pub fn setlist_at(store: &Store, path: &DocPath) -> Option<SetlistId> {
    let loaded = store.load();
    let wanted = store_path(path)?;
    loaded
        .setlist_files
        .iter()
        .find(|(_, file)| file.path == wanted)
        .map(|(id, _)| id.clone())
}

/// The setlist a share link opens: the first `.setlist` among its files.
pub fn shared_setlist(store: &Store, shared: &drive_access::Shared) -> Option<SetlistId> {
    shared
        .files
        .iter()
        .filter(|file| file.path.as_str().ends_with(".setlist"))
        .find_map(|file| setlist_at(store, &file.path))
}

/// A song of a set as Chart and Lyrics show it (`launcher_home`'s).
pub type SongRead = launcher_home::SongRead;

/// Song `n` of `order`'s songs, read from its session's file.
pub fn read_song(store: &Store, order: &RunningOrder, n: usize) -> Option<SongRead> {
    launcher_home::read_song(&InMemory(store), order, n)
}

/// The song's own key, as the library has it, and the key `order` plays it
/// in. `None`: the set has none of its own for it.
fn sets_key(store: &Store, order: &RunningOrder, read: &SongRead) -> Option<(Option<song_key::Key>, song_key::Key)> {
    let sets = store.setlists();
    let entry = sets
        .get(&order.id)?
        .entries
        .iter()
        .find(|entry| Some(&entry.id) == read.entry.as_ref())?;
    let setlist::Piece::Song {
        song,
        title,
        key: Some(key),
        ..
    } = &entry.piece
    else {
        return None;
    };
    let own = store.library().get_or_titled(song, title).and_then(|placed| placed.song.key);
    Some((own, *key))
}

/// `read`'s project in the key `order` plays it in, as it is heard. `None`:
/// as its file has it.
pub fn in_its_sets_key(store: &Store, order: &RunningOrder, read: &SongRead) -> Option<ProjectState> {
    let (own, key) = sets_key(store, order, read)?;
    Some(reference_playback::in_key(&read.project, own, key))
}

/// `read` with its chart in the key `order` plays it in, as it is heard; as
/// written when it can't be moved. Shown only: its project stays as its file
/// has it.
pub fn charted_in_its_sets_key(store: &Store, order: &RunningOrder, mut read: SongRead) -> SongRead {
    let moved = sets_key(store, order, &read).and_then(|(_, key)| {
        let key = format!("{}{}", key.root_name(), if key.minor { "m" } else { "" });
        chart_editing::in_key(&read.text, &key).ok()
    });
    if let Some(moved) = moved
        && moved != read.text
        && let Ok(page) = chart_editing::page_of(&moved, &read.project.tempo, &read.sheet.title)
    {
        (read.text, read.page) = (moved, page);
    }
    read
}

/// A chart's words, lit as sung (Studio's `screen::lyrics_of`).
#[cfg(feature = "chart-pages")]
pub fn lyrics_of(page: &chart::ChartPage) -> lyrics_view::view::Words {
    let mut stamps: Vec<(f64, String)> = page
        .sections
        .iter()
        .flat_map(|section| section.bars.iter())
        .filter_map(|bar| bar.lyric.as_ref().map(|words| (bar, words)))
        .flat_map(|(bar, words)| bar.plays.iter().map(move |(start, _)| (*start, words.clone())))
        .collect();
    stamps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lines = stamps.into_iter().fold(Vec::<(f64, String)>::new(), |mut lines, (at, words)| {
        match lines.last_mut() {
            Some((_, broken)) if broken.ends_with('-') => broken.push_str(&words),
            _ => lines.push((at, words)),
        }
        lines
    });
    let sections = page
        .sections
        .iter()
        .filter_map(|section| {
            let plays = section.bars.iter().flat_map(|bar| bar.plays.iter());
            let (start, end) = plays.fold((f64::INFINITY, f64::NEG_INFINITY), |(start, end), (s, e)| {
                (start.min(*s), end.max(*e))
            });
            (start < end).then(|| (section.name.clone(), start, end, None))
        })
        .collect();
    lyrics_view::view::Words::from_page(lines, sections, page.title.clone(), None)
}

/// Where each section of `page` starts, seconds, in order.
pub fn section_starts(page: &chart::ChartPage) -> Vec<f64> {
    let mut starts: Vec<f64> = page
        .sections
        .iter()
        .filter_map(|section| {
            section
                .bars
                .iter()
                .flat_map(|bar| bar.plays.iter().map(|(start, _)| *start))
                .reduce(f64::min)
        })
        .collect();
    starts.sort_by(f64::total_cmp);
    starts
}

/// The section start `by` sections from `at` (-1 the one before: this
/// section's start, or the one before when `at` is within a second of it).
pub fn section_step(starts: &[f64], at: f64, by: isize) -> Option<f64> {
    let current = starts.iter().rposition(|start| *start <= at + 1e-6)?;
    let current = if by < 0 && at - starts[current] < 1.0 {
        current
    } else if by < 0 {
        current + 1
    } else {
        current
    };
    let to = current.checked_add_signed(by)?;
    starts.get(to).copied()
}

/// The setlist a `where` shows, if it shows one.
pub fn setlist_of(stack: &[Opened]) -> Option<SetlistId> {
    stack.iter().rev().find_map(|opened| match opened {
        Opened::Setlist(id) | Opened::Notes(id) => Some(id.clone()),
        Opened::Session(_) | Opened::Show(_) | Opened::Realtime => None,
    })
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;

    #[test]
    fn a_section_step_goes_to_the_start_before_or_after() {
        let starts = [0.0, 10.0, 30.0];
        assert_eq!(section_step(&starts, 15.0, 1), Some(30.0));
        assert_eq!(section_step(&starts, 15.0, -1), Some(10.0), "back to this section's start");
        assert_eq!(section_step(&starts, 10.4, -1), Some(0.0), "just past it: the one before");
        assert_eq!(section_step(&starts, 31.0, 1), None, "none after the last");
        assert_eq!(section_step(&starts, 0.2, -1), None, "none before the first");
    }

    #[test]
    fn a_song_keeps_its_place_as_the_set_is_changed_around_it() {
        let ids = |ids: &[u64]| ids.iter().map(|id| setlist::EntryId(*id)).collect::<Vec<_>>();
        let was = ids(&[1, 2, 3, 4]);
        assert_eq!(renumbered(&was, &ids(&[1, 9, 2, 3, 4]), 2), Some(3), "one put in before it");
        assert_eq!(renumbered(&was, &ids(&[1, 2, 3, 9, 4]), 2), None, "one after it");
        assert_eq!(renumbered(&was, &ids(&[3, 1, 2, 4]), 2), Some(0));
        assert_eq!(renumbered(&was, &ids(&[1, 2, 4]), 2), None, "gone");
    }

    #[test]
    fn a_muted_track_is_so_in_the_songs_file_and_when_the_page_is_loaded_again() {
        let drive = crate::fixture::drive(20_000).unwrap();
        let loaded = || pollster::block_on(open(AnyDrive::Fake(drive.clone()), crate::fixture::org(), Rc::new(|_| {}))).unwrap();
        let read = |library: &Library| {
            let set = setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
            let order = running_order(&library.store, &set).unwrap();
            pollster::block_on(fetch_sessions(library, &order));
            let RowKind::Song { folder: Some(folder), .. } = &order.songs()[1].what else {
                panic!("a song")
            };
            let file = session_file(&library.store, Path::new(folder)).expect("its session");
            (file, read_song(&library.store, &order, 1).unwrap().project.clone())
        };
        let page = loaded();
        let (file, was) = read(&page);
        let track = was.tracks.all().iter().find(|track| track.name == "Drums").unwrap().id;
        let is_muted = |project: &ProjectState| project.mixer.strip(track).muted;
        assert!(!is_muted(&was));
        let id = mixer::StripId::Track(track);
        let muted = was.apply(&mixer::MixerAction::SetMute { id, muted: true }.into()).unwrap();
        keep_session(&page, &file, &was, &muted);
        assert!(is_muted(&read(&page).1), "in its file");
        pollster::block_on(save(&page)).unwrap();
        assert!(is_muted(&read(&loaded()).1), "and on Drive");
    }

    #[test]
    fn an_edit_is_saved_over_the_version_read_and_one_changed_elsewhere_is_read_again() {
        let drive = crate::fixture::drive(20_000).unwrap();
        let org = crate::fixture::org();
        let library = pollster::block_on(open(AnyDrive::Fake(drive.clone()), org.clone(), Rc::new(|_| {}))).unwrap();
        let id = setlist_named(&library.store, crate::fixture::MADE_UP_SET).unwrap();
        assert_eq!(
            pollster::block_on(save(&library)).unwrap(),
            Saved::default(),
            "nothing changed, nothing written"
        );
        let mut details = library.store.resolve(id.clone()).unwrap().setlist.details.clone();
        details.venue = "Main hall".into();
        library
            .store
            .execute(setlist::SetlistAction::SetDetails {
                setlist: id.clone(),
                details: details.clone(),
            })
            .unwrap();
        let saved = pollster::block_on(save(&library)).unwrap();
        assert!(saved.written >= 1 && saved.conflicts.is_empty(), "{saved:?}");
        // Drive has it: a fresh page reads the new venue.
        let fresh = pollster::block_on(open(AnyDrive::Fake(drive.clone()), org.clone(), Rc::new(|_| {}))).unwrap();
        assert_eq!(fresh.store.resolve(id.clone()).unwrap().setlist.details.venue, "Main hall");
        // Another device changes it; this page, not yet told, edits its old copy.
        details.venue = "Chapel".into();
        fresh
            .store
            .execute(setlist::SetlistAction::SetDetails {
                setlist: id.clone(),
                details: details.clone(),
            })
            .unwrap();
        pollster::block_on(save(&fresh)).unwrap();
        details.venue = "Garden".into();
        library
            .store
            .execute(setlist::SetlistAction::SetDetails {
                setlist: id.clone(),
                details,
            })
            .unwrap();
        let refused = pollster::block_on(save(&library)).unwrap();
        assert_eq!(
            (refused.written, refused.conflicts.len()),
            (0, 1),
            "not written over a version it didn't see"
        );
        assert_eq!(
            library.store.resolve(id).unwrap().setlist.details.venue,
            "Chapel",
            "read again: Drive's version"
        );
    }
}
