//! Two pages over one Drive (the fake). The store here is only its files:
//! what [`change`](Library::change) does over Studio's own store is tested
//! where one is named (`keyflow-web-assembly`'s `sets`).

use std::cell::Cell;

use drive_access_fake::{FakeDrive, Network};

use setlist::{FileProblem, Resolved, SetlistId, Setlists};

use super::*;

struct Texts(MemoryFiles);

impl InMemory for Texts {
    fn in_memory(&self) -> &MemoryFiles {
        &self.0
    }
}

impl std::ops::Deref for Texts {
    type Target = MemoryFiles;
    fn deref(&self) -> &MemoryFiles {
        &self.0
    }
}

impl SetlistStore for Texts {
    fn execute(&self, action: SetlistAction) -> Result<(), SetlistError> {
        Setlists::default().apply(&action, &song::Library::default()).map(|_| ())
    }
    fn change_library(&self, action: song::LibraryAction) -> Result<(), SetlistError> {
        Ok(song::Library::default().apply(&action).map(|_| ())?)
    }
    fn setlists(&self) -> Setlists {
        Setlists::default()
    }
    fn library(&self) -> song::Library {
        song::Library::default()
    }
    fn resolve(&self, setlist: SetlistId) -> Result<Resolved, SetlistError> {
        Err(SetlistError::NoSuchSetlist { setlist })
    }
    fn problems(&self) -> Vec<FileProblem> {
        Vec::new()
    }
}

fn org() -> OrgId {
    OrgId("band".to_owned())
}

fn at(path: &str) -> DocPath {
    DocPath::new(path).unwrap()
}

/// A set, its song and that song's session, and a file no page of setlists reads.
fn drive() -> FakeDrive {
    let drive = FakeDrive::new();
    drive.add_org(org());
    for (path, text) in [
        ("Studio/Setlists/Evening.setlist", "evening"),
        ("Studio/Songs/Harbor/Harbor.song", "harbor"),
        ("Studio/Songs/Harbor/Harbor.session", "a session"),
        ("Studio/Songs/Harbor/Media/take.txt", "a take"),
    ] {
        drive.put(&org(), &at(path), text.as_bytes().to_vec());
    }
    drive
}

fn now(work: Pin<Box<dyn Future<Output = ()>>>) {
    pollster::block_on(work);
}

fn opened(drive: &FakeDrive) -> Library<FakeDrive, Texts> {
    pollster::block_on(open(drive.clone(), org(), Rc::new(|_| {}), now, |_, files| Texts(files))).unwrap()
}

fn evening() -> PathBuf {
    folders().setlists.join("Evening.setlist")
}

#[test]
fn the_setlists_and_songs_are_read_and_a_session_only_listed() {
    let library = opened(&drive());
    assert_eq!(library.store.read(&evening()).unwrap(), "evening");
    let harbor = folders().songs.join("Harbor");
    assert_eq!(library.store.read(&harbor.join("Harbor.song")).unwrap(), "harbor");
    let session = harbor.join("Harbor.session");
    assert!(library.store.is_file(&session) && library.store.read(&session).is_err());
    assert!(!library.store.exists(&harbor.join("Media/take.txt")), "a song's media isn't walked");
    pollster::block_on(fetch_files(&library, vec![session.clone()]));
    assert_eq!(library.store.read(&session).unwrap(), "a session");
}

#[test]
fn only_what_changed_is_written_and_over_the_version_read() {
    let drive = drive();
    let (here, there) = (opened(&drive), opened(&drive));
    assert_eq!(pollster::block_on(save(&here)), Ok(Saved::default()));
    here.store.write(&evening(), "from here").unwrap();
    assert_eq!(pollster::block_on(save(&here)).unwrap().written, 1);
    // Changed elsewhere first: refused, and read again.
    there.store.write(&evening(), "from there").unwrap();
    let saved = pollster::block_on(save(&there)).unwrap();
    assert_eq!((saved.written, saved.conflicts), (0, vec![at("Studio/Setlists/Evening.setlist")]));
    assert_eq!(there.store.read(&evening()).unwrap(), "from here");
    // Over the version it read again.
    there.store.write(&evening(), "from there").unwrap();
    assert_eq!(pollster::block_on(save(&there)).unwrap().written, 1);
    assert_eq!(opened(&drive).store.read(&evening()).unwrap(), "from there");
}

#[test]
fn what_couldnt_reach_drive_is_kept_and_written_by_the_next_save() {
    let drive = drive();
    let here = opened(&drive);
    here.store.write(&evening(), "from here").unwrap();
    drive.network(Network::Down);
    assert!(matches!(pollster::block_on(save(&here)), Err(DriveError::Unreachable { .. })));
    assert_eq!(here.store.read(&evening()).unwrap(), "from here");
    drive.network(Network::Up);
    assert_eq!(pollster::block_on(save(&here)).unwrap().written, 1);
}

#[test]
fn another_devices_change_is_read_and_told_and_ones_own_is_not() {
    let drive = drive();
    let (here, there) = (opened(&drive), opened(&drive));
    let told = Rc::new(Cell::new(0));
    let _heard = watch(&there, || false, {
        let told = told.clone();
        move || told.set(told.get() + 1)
    });
    there.store.write(&evening(), "from there").unwrap();
    pollster::block_on(save(&there)).unwrap();
    assert_eq!(told.get(), 0);
    here.store.write(&folders().setlists.join("Morning.setlist"), "morning").unwrap();
    pollster::block_on(save(&here)).unwrap();
    assert_eq!(told.get(), 1);
    assert_eq!(there.store.read(&folders().setlists.join("Morning.setlist")).unwrap(), "morning");
}

thread_local! {
    /// What a page was to do, not done yet.
    static HELD: RefCell<Vec<Pin<Box<dyn Future<Output = ()>>>>> = const { RefCell::new(Vec::new()) };
}

fn held(work: Pin<Box<dyn Future<Output = ()>>>) {
    HELD.with_borrow_mut(|held| held.push(work));
}

/// A session of `tracks`, each its number and its gain.
fn session(tracks: &[(u32, &str)]) -> String {
    let tracks: Vec<String> = tracks
        .iter()
        .map(|(id, gain)| format!("  {{id {id}, name T{id}, gain {gain}}}\n"))
        .collect();
    let text = format!("version 1\ntracks (\n{})\n", tracks.concat());
    session_text::to_text(&session_text::from_text(&text).unwrap())
}

/// Two devices on one session: both faders moved are there, whichever saves
/// last, and whether the other's change was heard of first or not.
#[test]
fn a_session_edited_here_and_elsewhere_keeps_both() {
    for heard in [true, false] {
        let drive = drive();
        let file = folders().songs.join("Harbor/Harbor.session");
        let doc = at("Studio/Songs/Harbor/Harbor.session");
        let write = |tracks: &[(u32, &str)]| drive.put(&org(), &doc, session(tracks).into_bytes());
        write(&[(1, "-1dB"), (2, "-1dB")]);
        let page = opened(&drive);
        pollster::block_on(fetch_files(&page, vec![file.clone()]));
        page.store.fill(&file, session(&[(1, "-6dB"), (2, "-1dB")]));
        assert!(page.unwritten());
        write(&[(1, "-1dB"), (2, "-12dB")]);
        if heard {
            pollster::block_on(reread(&page, &doc)).unwrap();
        }
        let saved = pollster::block_on(save(&page)).unwrap();
        assert_eq!((saved.written, saved.conflicts.len(), saved.copies.len()), (1, 0, 0));
        let both = session(&[(1, "-6dB"), (2, "-12dB")]);
        assert_eq!(page.store.read(&file).unwrap(), both);
        assert_eq!(pollster::block_on(drive.read(&org(), &doc)).unwrap(), both.into_bytes());
        assert!(!page.unwritten());

        // The same fader: this page's stands, and the other's is a file.
        page.store.fill(&file, session(&[(1, "-3dB"), (2, "-12dB")]));
        let theirs = session(&[(1, "-20dB"), (2, "-12dB")]);
        write(&[(1, "-20dB"), (2, "-12dB")]);
        let saved = pollster::block_on(save(&page)).unwrap();
        let [copy] = &saved.copies[..] else { panic!("{saved:?}") };
        assert!(copy.as_str().starts_with("Studio/Songs/Harbor/Harbor.session.changed-elsewhere-"));
        assert_eq!(page.store.read(&file).unwrap(), session(&[(1, "-3dB"), (2, "-12dB")]));
        assert_eq!(pollster::block_on(drive.read(&org(), copy)).unwrap(), theirs.into_bytes());
    }
}

#[test]
fn a_save_between_anothers_change_heard_and_read_doesnt_write_over_it() {
    let drive = drive();
    let here = opened(&drive);
    let there = pollster::block_on(open(drive.clone(), org(), Rc::new(|_| {}), held, |_, files| Texts(files))).unwrap();
    let _heard = watch(&there, || false, || {});
    here.store.write(&evening(), "from here").unwrap();
    pollster::block_on(save(&here)).unwrap();
    assert_eq!(HELD.with_borrow(Vec::len), 1, "heard, not read yet");
    there.store.write(&evening(), "from there").unwrap();
    let saved = pollster::block_on(save(&there)).unwrap();
    assert_eq!((saved.written, saved.conflicts.len()), (0, 1));
    assert_eq!(opened(&drive).store.read(&evening()).unwrap(), "from here");
    for work in HELD.take() {
        pollster::block_on(work);
    }
    assert_eq!(there.store.read(&evening()).unwrap(), "from here");
}

#[test]
fn paths_go_between_the_store_and_drive() {
    let file = folders().songs.join("Paper Boats/Paper Boats.session");
    let path = doc_path(&file).unwrap();
    assert_eq!(path.as_str(), "Studio/Songs/Paper Boats/Paper Boats.session");
    assert_eq!(store_path(&path), Some(file));
    assert_eq!(store_path(&DocPath::new("Elsewhere/a").unwrap()), None);
    assert!(read_first(&DocPath::new("Studio/Setlists/People/jt.person").unwrap()));
    assert!(!read_first(&path), "a session is read when its set opens");
}

#[test]
fn a_set_taken_away_elsewhere_goes_here_and_one_changed_here_stays() {
    let drive = drive();
    let (here, there) = (opened(&drive), opened(&drive));
    let _heard = [watch(&here, || false, || {}), watch(&there, || false, || {})];
    there.store.write(&evening(), "changed there").unwrap();
    drive.remove(&org(), &at("Studio/Setlists/Evening.setlist"));
    assert!(!here.store.exists(&evening()));
    assert_eq!(pollster::block_on(save(&there)).unwrap().written, 1);
    assert_eq!(here.store.read(&evening()).unwrap(), "changed there");
    // Not told of it: Drive says so when it's written.
    let last = opened(&drive);
    drive.remove(&org(), &at("Studio/Setlists/Evening.setlist"));
    last.store.write(&evening(), "changed last").unwrap();
    assert_eq!(pollster::block_on(save(&last)).unwrap().written, 1);
    assert_eq!(opened(&drive).store.read(&evening()).unwrap(), "changed last");
}

thread_local! {
    static BACK_AFTER: RefCell<Option<(FakeDrive, usize)>> = const { RefCell::new(None) };
}

/// A wait in which the network may come back.
fn a_while() -> Pin<Box<dyn Future<Output = ()>>> {
    BACK_AFTER.with_borrow_mut(|back| {
        if let Some((drive, waits)) = back {
            *waits -= 1;
            if *waits == 0 {
                drive.network(Network::Up);
            }
        }
    });
    Box::pin(async {})
}

#[test]
fn a_save_with_no_network_is_tried_until_it_is_back_and_said_once() {
    let drive = drive();
    let here = opened(&drive);
    here.store.fill(&evening(), "evening, later".to_owned());
    drive.network(Network::Down);
    BACK_AFTER.set(Some((drive.clone(), 3)));
    let told = Rc::new(RefCell::new(Vec::new()));
    let hears = told.clone();
    save_until_there(&here, a_while, Rc::new(move |saved| hears.borrow_mut().push(saved.is_ok())));
    assert_eq!(
        *told.borrow(),
        [false, true],
        "said once that it can't be reached, then that it's there"
    );
    let there = pollster::block_on(drive.read(&org(), &at("Studio/Setlists/Evening.setlist"))).unwrap();
    assert_eq!(there, b"evening, later");
}

thread_local! {
    /// What a page has going, each polled in turn as a browser does.
    static GOING: RefCell<Vec<Pin<Box<dyn Future<Output = ()>>>>> = RefCell::default();
}

fn in_turn(work: Pin<Box<dyn Future<Output = ()>>>) {
    GOING.with_borrow_mut(|going| going.push(work));
}

fn all_done() {
    for _ in 0..100 {
        let mut going = GOING.take();
        going.retain_mut(|work| work.as_mut().poll(&mut Context::from_waker(Waker::noop())).is_pending());
        GOING.with_borrow_mut(|added| added.append(&mut going));
    }
    assert!(GOING.take().is_empty(), "something never ends");
}

/// A browser's store answers after a while; what a closed page left is put
/// away again as the next opens, and it's that answer that is told.
#[test]
fn whether_its_kept_is_told_once_the_device_has_answered() {
    for room in [true, false] {
        let library = Rc::new(empty(FakeDrive::new(), org(), in_turn, Texts(MemoryFiles::new([]))));
        library.stays.set(true);
        let mut left = Waiting::default();
        left.charts.push(waiting::OwnChart {
            key: "Untitled".to_owned(),
            title: "Untitled".to_owned(),
            song: SongId("Untitled".to_owned()),
        });
        let slow: PutAway = Rc::new(move |_| {
            let mut turns = 0;
            Box::pin(std::future::poll_fn(move |_| {
                turns += 1;
                if turns > 5 { Poll::Ready(room) } else { Poll::Pending }
            }))
        });
        library.resume([left], slow);
        assert!(library.waits());
        let told = Rc::new(Cell::new(None));
        save_soon(&library, {
            let (library, told) = (library.clone(), told.clone());
            move |_| told.set(Some(library.is_kept()))
        });
        all_done();
        assert_eq!(told.get(), Some(room));
    }
}
