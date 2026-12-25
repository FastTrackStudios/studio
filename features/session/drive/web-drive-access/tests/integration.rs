//! An app with no page against a real Drive server, on this computer alone:
//! `DRIVE_TEST_NODE=http://127.0.0.1:<port> cargo test -p web-drive-access
//! --test integration -- --ignored`, with a `drive-node` of the test's own
//! (never the one a person's files are on: it writes).
#![cfg(not(target_arch = "wasm32"))]

use std::cell::RefCell;
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess as _, DriveError, OrgId};
use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use futures_util::stream::FuturesUnordered;
use web_drive_access::native::{FileSafe, Native, Work, start};
use web_drive_access::{Met, WebDrive};

thread_local!(static WORK: RefCell<Vec<Work>> = const { RefCell::new(Vec::new()) });

/// `main` done, with what it spawned run beside it as a window's thread would.
async fn beside<T>(main: impl Future<Output = T>) -> T {
    let mut main = std::pin::pin!(main);
    let mut running: FuturesUnordered<Work> = FuturesUnordered::new();
    loop {
        running.extend(WORK.with(|work| work.borrow_mut().drain(..).collect::<Vec<_>>()));
        let tick = std::pin::pin!(async {
            select(running.next(), std::pin::pin!(drive_client::sleep(20))).await;
        });
        if let Either::Left((done, _)) = select(main.as_mut(), tick).await {
            return done;
        }
    }
}

#[test]
#[ignore = "needs a drive-node of its own: DRIVE_TEST_NODE"]
fn a_song_is_written_heard_of_and_never_written_over() {
    let node = std::env::var("DRIVE_TEST_NODE").expect("DRIVE_TEST_NODE names the test's own server");
    assert!(!node.contains("fasttrackstudio"), "never a server people's files are on");
    let folder = tempfile::tempdir().expect("a folder");
    start(Native {
        safe: Box::new(FileSafe(folder.path().join("sign-in.json"))),
        spawn: |work| WORK.with(|all| all.borrow_mut().push(work)),
        copies: Some(folder.path().join("copies")),
    });
    // Two connections of their own, as two devices have.
    let (one, other) = (WebDrive::new(&node, None), WebDrive::new(&node, None));
    let song = DocPath::new("Studio/Songs/Paper Boats/Paper Boats.session").expect("a path");
    let folder_of_it = DocPath::new("Studio/Songs/Paper Boats").expect("a path");
    pollster::block_on(beside(async {
        let session = one.session().await.expect("the server answers");
        let org = session
            .default
            .or_else(|| session.orgs.first().cloned())
            .unwrap_or(OrgId("test".into()));
        let heard: Rc<RefCell<Vec<Option<String>>>> = Rc::default();
        let hearing = heard.clone();
        let _told = other.subscribe(
            &org,
            &folder_of_it,
            Box::new(move |change| {
                assert_eq!(change.path.as_str(), "Studio/Songs/Paper Boats/Paper Boats.session");
                hearing.borrow_mut().push(change.hash);
            }),
        );
        drive_client::sleep(1000).await;
        let first = one.write(&org, &song, b"first".to_vec(), None).await.expect("written");
        assert_eq!(first, one.hash_of(b"first"));
        assert_eq!(other.read(&org, &song).await.expect("read there"), b"first");
        for _ in 0..100 {
            if !heard.borrow().is_empty() {
                break;
            }
            drive_client::sleep(50).await;
        }
        assert_eq!(heard.borrow().first(), Some(&Some(first.clone())), "the other device is told");
        // The other device writes over what it read; the first, which hasn't read that, can't.
        let second = other
            .write(&org, &song, b"second".to_vec(), Some(&first))
            .await
            .expect("written over");
        for _ in 0..100 {
            if one.read(&org, &song).await.as_deref() == Ok(b"second") {
                break;
            }
            drive_client::sleep(50).await;
        }
        drive_client::sleep(500).await;
        let refused = one.write(&org, &song, b"third".to_vec(), Some(&first)).await;
        assert!(
            matches!(&refused, Err(DriveError::Conflict { now: Some(now), .. }) if *now == second),
            "{refused:?}"
        );
        assert_eq!(other.read(&org, &song).await.expect("as it was"), b"second");
        let listing = one
            .list(&org, DocPath::new("Studio/Songs/Paper Boats").as_ref())
            .await
            .expect("listed");
        assert_eq!(listing.entries.len(), 1);
        assert!(matches!(
            one.read(&org, &DocPath::new("Studio/Songs/none").expect("a path")).await,
            Err(DriveError::NotFound { .. })
        ));
        // Both in one document that holds nothing: what each says of itself is heard, and its leaving.
        let room = format!("{}/studio:room:{}", org.0, song.as_str());
        let heard: [Rc<RefCell<Vec<Option<String>>>>; 2] = Default::default();
        let hears = |by: usize| {
            let heard = heard[by].clone();
            move |met| {
                if let Met::Heard(said) = met {
                    heard.borrow_mut().push(said.json);
                }
            }
        };
        let (here, there) = (one.meet(&room, hears(0)), other.meet(&room, hears(1)));
        let until = async |by: usize, what: Option<&str>| {
            let what = what.map(str::to_owned);
            for _ in 0..100 {
                if heard[by].borrow().contains(&what) {
                    return;
                }
                drive_client::sleep(50).await;
            }
            panic!("{by} never heard {what:?}: {:?}", heard[by].borrow());
        };
        drive_client::sleep(500).await;
        here.say("\"one\"".to_owned());
        until(1, Some("\"one\"")).await;
        there.say("\"other\"".to_owned());
        until(0, Some("\"other\"")).await;
        drop(there);
        until(0, None).await;
        // Left: its documents are let go of, and what the device kept can go.
        one.leave(std::slice::from_ref(&org));
    }));
}
