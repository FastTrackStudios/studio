//! What every [`DriveAccess`] promises, as one async check an
//! implementation's test runs over itself, seeded with [`fixture`].
//!
//! ```ignore
//! let fixture = drive_access_conformance::fixture();
//! let drive = seed_mine(&fixture);
//! block_on(drive_access_conformance::every_promise(&drive, &fixture, |org, path| touch_mine(&drive, org, path)));
//! ```

use std::cell::RefCell;
use std::rc::Rc;

use drive_access::{ByteRange, Change, DocPath, DriveAccess, DriveError, Level, OrgId, Project, ShareLink, Shared, SharedFile};

/// What an implementation is seeded with before [`every_promise`]: an
/// org signed in to, its files, and a share link.
#[derive(Debug, Clone)]
pub struct Fixture {
    pub org: OrgId,
    pub files: Vec<(DocPath, Vec<u8>)>,
    pub share: (ShareLink, Shared),
}

fn path(text: &str) -> DocPath {
    DocPath::new(text).expect("the fixture's paths are inside the tree")
}

/// A setlist, a song and its media in `Studio/`, and a link to the setlist.
pub fn fixture() -> Fixture {
    let org = OrgId("band".into());
    let media: Vec<u8> = (0..4096_u32).map(|n| (n % 251) as u8).collect();
    let setlist = b"version 1\nname Sunday\n".to_vec();
    Fixture {
        share: (
            ShareLink { org: org.clone(), token: "view-sunday".into() },
            Shared {
                org: org.clone(),
                project: Project { id: "sunday".into(), name: "Sunday".into() },
                level: Level::View,
                person: None,
                expires: None,
                files: vec![SharedFile { part: "set".into(), label: "Set".into(), path: path("Studio/Setlists/Sunday.setlist"), size: setlist.len() as u64 }],
            },
        ),
        files: vec![
            (path("Studio/Setlists/Sunday.setlist"), setlist),
            (path("Studio/Songs/Paper Boats/Paper Boats.song"), b"version 1\ntitle \"Paper Boats\"\n".to_vec()),
            (path("Studio/Songs/Paper Boats/Media/mix.ogg"), media),
        ],
        org,
    }
}

/// Every promise, over `drive` seeded with `fixture`; `touch` rewrites a
/// file (so subscribers are told).
///
/// # Panics
///
/// At the first promise broken, saying which.
pub async fn every_promise<D: DriveAccess>(drive: &D, fixture: &Fixture, touch: impl Fn(&OrgId, &DocPath)) {
    let org = &fixture.org;
    let session = drive.session().await.expect("the session");
    assert!(session.signed_in && session.orgs.contains(org), "the seeded org is signed in to: {session:?}");

    let top = drive.list(org, None).await.expect("the top lists");
    assert!(top.entries.iter().any(|entry| entry.dir && entry.path.as_str() == "Studio"), "the top has Studio/: {top:?}");
    for (path, bytes) in &fixture.files {
        let (folder, _) = path.as_str().rsplit_once('/').expect("the fixture's files are in folders");
        let listing = drive.list(org, DocPath::new(folder).as_ref()).await.expect("a folder lists");
        let entry = listing.entries.iter().find(|entry| &entry.path == path).unwrap_or_else(|| panic!("{path:?} is listed in {folder}"));
        assert!(!entry.dir && entry.size == bytes.len() as u64, "{path:?}: a file, its size");
        assert_eq!(&drive.read(org, path).await.expect("a listed file reads"), bytes, "{path:?} reads back as written");
    }
    let songs = drive.list(org, Some(&path("Studio/Songs"))).await.expect("a folder of folders lists");
    assert!(songs.entries.iter().any(|entry| entry.dir && entry.path.as_str() == "Studio/Songs/Paper Boats"), "folders are listed as folders: {songs:?}");

    let (media, bytes) = fixture.files.iter().max_by_key(|(_, bytes)| bytes.len()).expect("the fixture has files");
    let len = bytes.len() as u64;
    let range = |start, end| drive.range(org, media, ByteRange { start, end });
    assert_eq!(range(10, 20).await.expect("a range"), bytes[10..20], "a range is exactly those bytes");
    assert_eq!(range(len - 5, len + 100).await.expect("a range past the end"), bytes[(len - 5) as usize..], "clipped at the end");
    assert!(range(len + 1, len + 10).await.expect("a range after the end").is_empty(), "empty past the end");

    let missing = path("Studio/Songs/Nobody/Nobody.song");
    assert!(matches!(drive.read(org, &missing).await, Err(DriveError::NotFound { .. })), "a file not there is refused");
    assert!(drive.list(&OrgId("nobody-s-org".into()), None).await.is_err(), "an org not there is refused");

    let told = Rc::new(RefCell::new(Vec::<Change>::new()));
    let telling = told.clone();
    let touched = &fixture.files[0].0;
    let folder = path(touched.as_str().rsplit_once('/').expect("in a folder").0);
    let subscription = drive.subscribe(org, &folder, Box::new(move |change| telling.borrow_mut().push(change)));
    touch(org, touched);
    assert!(told.borrow().iter().any(|change| &change.path == touched && !change.gone), "a change is told: {:?}", told.borrow());
    drop(subscription);
    let before = told.borrow().len();
    touch(org, touched);
    assert_eq!(told.borrow().len(), before, "nothing is told once the subscription is dropped");

    let (link, shared) = &fixture.share;
    assert_eq!(&drive.open_share(link).await.expect("the share link opens"), shared, "a link opens its own files");
    for file in &shared.files {
        assert!(drive.read(&link.org, &file.path).await.is_ok(), "a link's file reads: {file:?}");
    }
    let unknown = ShareLink { org: org.clone(), token: "not-a-link".into() };
    assert!(drive.open_share(&unknown).await.is_err(), "an unknown link is refused");
}
