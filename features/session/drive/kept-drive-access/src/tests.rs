use drive_access::{DocPath, DriveAccess as _, DriveError, OrgId};
use drive_access_conformance::Fixture;
use drive_access_fake::{FakeDrive, Network, hash_of};
use pollster::block_on;

use crate::Kept;
use crate::memory::Memory;

fn band() -> OrgId {
    OrgId("band".to_owned())
}

fn path(text: &str) -> DocPath {
    DocPath::new(text).expect("a path of the tree")
}

fn song() -> DocPath {
    path("Studio/Songs/Paper Boats/Paper Boats.session")
}

/// A Drive with one song, and a page's view of it that keeps.
fn kept() -> (FakeDrive, Memory, Kept<FakeDrive, Memory>) {
    let (drive, device) = (FakeDrive::new(), Memory::default());
    drive.add_org(band());
    drive.put(&band(), &song(), "first");
    (drive.clone(), device.clone(), Kept::new(drive, device))
}

/// The version `page` is told the song is at, as a page opening it asks.
fn version(page: &Kept<FakeDrive, Memory>) -> Option<String> {
    let folder = path("Studio/Songs/Paper Boats");
    let listing = block_on(page.list(&band(), Some(&folder))).expect("the song's folder lists");
    listing.entries.into_iter().find(|entry| entry.path == song())?.hash
}

/// The song opened: its version, then what's in it.
fn open(page: &Kept<FakeDrive, Memory>) -> (Option<String>, Result<Vec<u8>, DriveError>) {
    (version(page), block_on(page.read(&band(), &song())))
}

drive_access_conformance::suite!(|fixture: &Fixture| {
    let drive = FakeDrive::new();
    drive.add_org(fixture.org.clone());
    for (path, bytes) in &fixture.files {
        drive.put(&fixture.org, path, bytes.clone());
    }
    drive.share(fixture.share.0.clone(), fixture.share.1.clone());
    let touched = drive.clone();
    (Kept::new(drive, Memory::default()), move |org: &OrgId, path: &DocPath| {
        touched.put(org, path, "touched")
    })
});

#[test]
fn with_no_network_what_was_read_is_still_there() {
    let (drive, _, page) = kept();
    let session = block_on(page.session()).expect("signed in");
    let first = open(&page);
    assert!(!page.away());
    drive.network(Network::Down);
    assert_eq!(block_on(page.session()).as_ref(), Ok(&session));
    assert_eq!(open(&page), first);
    assert!(page.away(), "and the page can say so");
    drive.network(Network::Up);
    drive.put(&band(), &song(), "second");
    assert_eq!(open(&page).1.as_deref(), Ok(b"second".as_slice()), "Drive's own once it is back");
    assert!(!page.away());
}

#[test]
fn what_was_never_read_is_not_there() {
    let (drive, _, page) = kept();
    drive.network(Network::Down);
    assert!(matches!(block_on(page.session()), Err(DriveError::Unreachable { .. })));
    assert!(matches!(block_on(page.read(&band(), &song())), Err(DriveError::Unreachable { .. })));
}

#[test]
fn a_network_that_carries_nothing_is_waited_for_only_so_long() {
    let (drive, device, page) = kept();
    let first = open(&page);
    drive.network(Network::Silent);
    device.impatient.set(true);
    assert_eq!(open(&page), first);
    assert!(page.away());
}

#[test]
fn a_song_kept_says_the_version_it_was_read_at_not_the_newest_listed() {
    let (drive, _, page) = kept();
    let first = open(&page);
    // Changed elsewhere; this page lists it (Home) and doesn't read it.
    drive.put(&band(), &song(), "theirs");
    assert_eq!(version(&page), Some(hash_of(b"theirs")));
    drive.network(Network::Down);
    let away = open(&page);
    assert_eq!(away, first, "the version and what's in it go together");
    // An edit of it, written once the network is back: theirs isn't written over.
    drive.network(Network::Up);
    let written = block_on(page.write(&band(), &song(), b"mine".to_vec(), away.0.as_deref()));
    assert!(matches!(written, Err(DriveError::Conflict { .. })), "{written:?}");
}

#[test]
fn what_is_written_is_what_is_kept() {
    let (drive, _, page) = kept();
    let base = open(&page).0;
    let hash = block_on(page.write(&band(), &song(), b"mine".to_vec(), base.as_deref())).expect("written");
    drive.network(Network::Down);
    assert_eq!(open(&page), (Some(hash.clone()), Ok(b"mine".to_vec())));
    assert!(
        matches!(
            block_on(page.write(&band(), &song(), b"more".to_vec(), Some(&hash))),
            Err(DriveError::Unreachable { .. })
        ),
        "a write is Drive's to take"
    );
}

#[test]
fn a_song_is_kept_ahead_of_being_opened_and_read_again_only_when_it_changed() {
    let (drive, device, page) = kept();
    let hash = version(&page).expect("listed");
    assert!(block_on(page.keep(&band(), &song(), &hash)));
    drive.network(Network::Down);
    assert!(
        block_on(page.keep(&band(), &song(), &hash)),
        "kept at that version: nothing is read"
    );
    assert!(!block_on(page.keep(&band(), &song(), "another")), "another version isn't");
    assert_eq!(open(&page), (Some(hash), Ok(b"first".to_vec())));
    assert!(device.things.borrow().keys().all(|key| !key.contains("another")));
}

#[test]
fn a_song_taken_out_of_the_library_is_not_kept() {
    let (drive, device, page) = kept();
    drive.put(&band(), &path("Studio/Songs/Paper Boats/notes.txt"), "notes");
    open(&page).1.expect("read");
    drive.remove(&band(), &song());
    assert_eq!(version(&page), None);
    assert!(
        device.things.borrow().keys().all(|key| !key.ends_with(".session")),
        "{:?}",
        device.things.borrow().keys()
    );
}

#[test]
fn another_person_signing_in_finds_nothing_of_the_last_ones() {
    let (_, device, page) = kept();
    block_on(page.session()).expect("signed in");
    open(&page).1.expect("read");
    let theirs = String::from_utf8(device.things.borrow()["session"].clone())
        .expect("text")
        .replace("someone", "another");
    device.things.borrow_mut().insert("session".to_owned(), theirs.into_bytes());
    block_on(page.session()).expect("signed in");
    assert_eq!(device.things.borrow().keys().collect::<Vec<_>>(), ["session", "sign-in"]);
}

#[test]
fn what_is_written_new_is_listed_with_no_network_and_so_are_the_folders_made_for_it() {
    let (drive, _, page) = kept();
    let songs = path("Studio/Songs");
    block_on(page.list(&band(), Some(&songs))).expect("listed");
    // A folder that isn't there yet, looked at: nothing in it.
    let sets = path("Studio/Setlists");
    assert!(block_on(page.list(&band(), Some(&sets))).is_err());
    let new = [path("Studio/Songs/New/New.session"), path("Studio/Setlists/Evening.setlist")];
    for file in &new {
        block_on(page.write(&band(), file, b"made here".to_vec(), None)).expect("written");
    }
    drive.network(Network::Down);
    let names = |folder: &DocPath| -> Vec<String> {
        let listing = block_on(page.list(&band(), Some(folder))).expect("kept");
        listing.entries.iter().map(|entry| entry.path.as_str().to_owned()).collect()
    };
    assert!(names(&songs).contains(&"Studio/Songs/New".to_owned()));
    assert_eq!(names(&path("Studio/Songs/New")), [new[0].as_str()]);
    assert_eq!(names(&sets), [new[1].as_str()]);
    for file in &new {
        assert_eq!(block_on(page.read(&band(), file)), Ok(b"made here".to_vec()));
    }
}

#[test]
fn while_the_sign_in_cant_be_renewed_what_was_read_is_still_there() {
    let (drive, _, page) = kept();
    block_on(page.session()).expect("signed in");
    let first = open(&page);
    drive.network(Network::SignedOut);
    assert_eq!(open(&page), first);
}

#[test]
fn once_signed_out_nothing_opens_here_with_no_network_either() {
    let (drive, device, page) = kept();
    block_on(page.session()).expect("signed in");
    open(&page).1.expect("read, so kept");
    drive.network(Network::Down);
    device.left.set(true);
    let next = Kept::new(drive, device.clone());
    assert!(block_on(next.session()).is_err(), "nobody's songs to list");
    assert!(device.things.borrow().is_empty(), "and none of them are left on the device");
}

/// Ann signed out in another app, Bob signed in, and there's no network: what
/// was kept for Ann isn't shown to Bob, and what's Bob's isn't shown on the
/// page Ann has open.
#[test]
fn what_is_kept_is_shown_to_whom_it_was_kept_for_alone() {
    let (drive, device, anns) = kept();
    *device.sign_in.borrow_mut() = "ann".into();
    block_on(anns.session()).expect("signed in");
    open(&anns).1.expect("read, so kept");
    drive.network(Network::Down);
    open(&anns).1.expect("hers, with no network");
    *device.sign_in.borrow_mut() = "bob".into();
    for page in [anns, Kept::new(drive.clone(), device.clone())] {
        assert!(block_on(page.session()).is_err());
        assert!(block_on(page.list(&band(), Some(&path("Studio/Songs/Paper Boats")))).is_err());
        assert!(block_on(page.read(&band(), &song())).is_err());
    }
    // And hers are hers again when it's she who is signed in.
    *device.sign_in.borrow_mut() = "ann".into();
    let hers = Kept::new(drive, device);
    assert!(block_on(hers.session()).expect("kept").signed_in);
    open(&hers).1.expect("kept");
}

/// Ann presses Sign out while her song is still being read: it comes, and
/// nothing of it is put back on the device that was just cleared.
#[test]
fn a_song_that_comes_after_signing_out_is_not_kept() {
    let (drive, device, page) = kept();
    block_on(page.session()).expect("signed in");
    let leaving = device.clone();
    drive.after_next_read(move || {
        leaving.left.set(true);
        leaving.things.borrow_mut().clear();
    });
    block_on(page.read(&band(), &song())).expect("it was hers when she asked");
    assert!(device.things.borrow().is_empty(), "and none of it is left on the device");
}
