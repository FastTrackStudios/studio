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

use drive_access::{ByteRange, Change, DocPath, DriveAccess, DriveError, Level, Org, OrgId, ShareToken, Shared};

/// What an implementation is seeded with before [`every_promise`].
#[derive(Debug, Clone)]
pub struct Fixture {
    pub org: Org,
    /// Each file and its bytes.
    pub files: Vec<(DocPath, Vec<u8>)>,
    /// A share link and what it opens.
    pub share: (ShareToken, Shared),
}

fn path(text: &str) -> DocPath {
    DocPath::new(text).expect("the fixture's paths are inside the folder")
}

/// A small org: a setlist, a song, and media to read by range.
pub fn fixture() -> Fixture {
    let org = Org { id: OrgId("band".into()), name: "The Band".into() };
    let media: Vec<u8> = (0..4096_u32).map(|n| (n % 251) as u8).collect();
    Fixture {
        files: vec![
            (path("Setlists/Sunday.setlist"), b"version 1\nname Sunday\n".to_vec()),
            (path("Songs/Paper Boats/Paper Boats.song"), b"version 1\ntitle \"Paper Boats\"\n".to_vec()),
            (path("Songs/Paper Boats/Media/mix.ogg"), media),
        ],
        share: (
            ShareToken("view-sunday".into()),
            Shared { org: org.clone(), setlist: path("Setlists/Sunday.setlist"), level: Level::View, expires: None },
        ),
        org,
    }
}

/// Every promise, over `drive` seeded with `fixture`. `touch` writes one of
/// the fixture's files anew (the same bytes do), so a change is told.
///
/// # Panics
///
/// A promise isn't kept: the message says which.
pub async fn every_promise<D: DriveAccess>(drive: &D, fixture: &Fixture, touch: impl Fn(&OrgId, &DocPath)) {
    let org = &fixture.org.id;
    let orgs = drive.orgs().await.expect("the orgs list");
    assert!(orgs.contains(&fixture.org), "the seeded org is listed: {orgs:?}");

    let listing = drive.list(org).await.expect("the org lists");
    for (path, bytes) in &fixture.files {
        let entry = listing.entries.iter().find(|entry| &entry.path == path).unwrap_or_else(|| panic!("{path:?} is listed"));
        assert_eq!(entry.size, bytes.len() as u64, "{path:?}: its size");
        assert_eq!(&drive.read(org, path).await.expect("a listed file reads"), bytes, "{path:?} reads back as written");
    }

    let (media, bytes) = fixture.files.iter().max_by_key(|(_, bytes)| bytes.len()).expect("the fixture has files");
    let len = bytes.len() as u64;
    let range = |start, end| drive.range(org, media, ByteRange { start, end });
    assert_eq!(range(10, 20).await.expect("a range"), bytes[10..20], "a range is exactly those bytes");
    assert_eq!(range(len - 5, len + 100).await.expect("a range past the end"), bytes[(len - 5) as usize..], "clipped at the end");
    assert!(range(len + 1, len + 10).await.expect("a range after the end").is_empty(), "empty past the end");

    let missing = DocPath::new("Songs/Nobody/Nobody.song").expect("a path");
    assert!(matches!(drive.read(org, &missing).await, Err(DriveError::NotFound { .. })), "a file not there is refused");
    assert!(drive.list(&OrgId("nobody-s-org".into())).await.is_err(), "an org not there is refused");

    let told = Rc::new(RefCell::new(Vec::<Change>::new()));
    let telling = told.clone();
    let subscription = drive.subscribe(org, Box::new(move |change| telling.borrow_mut().push(change)));
    let touched = &fixture.files[0].0;
    touch(org, touched);
    assert!(told.borrow().iter().any(|change| &change.path == touched && !change.gone), "a change is told: {:?}", told.borrow());
    drop(subscription);
    let before = told.borrow().len();
    touch(org, touched);
    assert_eq!(told.borrow().len(), before, "nothing is told once the subscription is dropped");

    let (token, shared) = &fixture.share;
    assert_eq!(&drive.open_share(token).await.expect("the share link opens"), shared, "a link opens its own setlist");
    assert!(drive.open_share(&ShareToken("not-a-link".into())).await.is_err(), "an unknown link is refused");
}
