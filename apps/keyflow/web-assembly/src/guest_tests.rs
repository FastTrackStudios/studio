//! Whoever comes by a link: what opens, what they may do, and (against a real
//! Drive server of the test's own) that they meet the chart's own people.

use std::cell::RefCell;
use std::rc::Rc;

use drive_access::{DocPath, DriveAccess, Level, OrgId, ShareLink};
use drive_access_fake::{FakeDrive, Network};
use keyflow_drive::Account;
use keyflow_live_assembly::Together;
use keyflow_pages::sharing::Links as _;
use keyflow_pages::state::Entry;
use project::Project as _;

use crate::guest::{NOT_LIVE, Opened, open};
use crate::rooms::{Place, Rooms, Say};
use crate::sharing::{ByLink, opened_by};
use crate::site::Ready;

const HOME: &str = "https://keyflow.example/editor";
const CHART: &str = "Harbor Lights\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n";

/// A song of `org`'s, as text, and where it goes.
fn song<D: DriveAccess + Clone + 'static>(drive: &D, org: &OrgId) -> (DocPath, String) {
    let account = Account::new(drive.clone(), org.clone());
    let made = account.create("Harbor Lights", |_| CHART.to_owned(), |_| false).expect("a song");
    (made.held.path, session_text::to_text(&made.held.state))
}

fn by_link<D: DriveAccess + Clone + 'static>(drive: &D, org: &OrgId) -> ByLink<D> {
    ByLink {
        drive: drive.clone(),
        org: org.clone(),
        who: "someone@example.com".to_owned(),
        home: HOME.to_owned(),
        meets: Rc::new(|| Box::pin(async { Some(true) })),
    }
}

/// The link its address opens.
fn link_of(address: &str) -> ShareLink {
    let fragment = address.strip_prefix(HOME).expect("the app's own address");
    opened_by(fragment).expect("a link's").expect("that reads")
}

fn chord(together: &Together, bar: u32, chord: &str) {
    let song = together.room().song();
    let edit = chart::ChartAction::SetChord {
        bar,
        beat: 1,
        chord: chord.to_owned(),
    };
    song.execute_all(session_chart::edit(&song.state(), &edit).expect("the chart takes it"))
        .expect("the song takes it");
}

fn text_of(together: &Together) -> String {
    let song = together.room().song().state();
    session_chart::text_of(&song, &session_chart::open(&song).expect("a chart"))
}

async fn opened_by_guest<D: DriveAccess + Clone + 'static>(drive: &D, link: &ShareLink, meets: bool) -> Opened {
    let org = link.org.clone();
    let rooms = move |account, guest| {
        let nobody = |_: &str, _: Box<dyn FnMut(crate::rooms::Met)>| -> Say { Box::new(|_| ()) };
        Rooms::met(Rc::new(nobody), org, "Guest", account).for_guest(guest)
    };
    open(drive.clone(), link, async move { meets }, rooms).await
}

/// The link's chart, read as the window reads it, and its rooms.
async fn read(ready: &Ready) -> (Entry, Rooms) {
    let reader = ready.supply.read.clone().expect("a reader");
    let entry = (reader.0)(&ready.library[0]).await.expect("it reads");
    (entry, ready.rooms.clone().expect("a guest's rooms"))
}

#[test]
fn a_link_opens_its_chart_alone_and_a_guest_with_nobody_there_changes_nothing() {
    let (drive, org) = (FakeDrive::new(), OrgId("band".to_owned()));
    drive.add_org(org.clone());
    let (path, text) = song(&drive, &org);
    drive.put(&org, &path, text);
    pollster::block_on(async {
        let links = by_link(&drive, &org);
        for (edits, meets, why) in [
            (true, true, "Nobody who keeps"),
            (false, true, "to look at"),
            (true, false, NOT_LIVE),
        ] {
            let made = links.make(path.as_str(), "Harbor Lights", edits).await.expect("a link");
            let Opened::Chart(ready) = opened_by_guest(&drive, &link_of(&made.address), meets).await else {
                panic!("it opens")
            };
            assert_eq!(ready.library.len(), 1);
            assert!(ready.supply.open_first && ready.supply.take.is_none() && ready.supply.sharing.is_none());
            let place = ready.supply.place.clone().expect("it answers");
            assert!((place.0)(&[], "New").is_err(), "nothing of a guest's own would be kept");
            let (entry, rooms) = read(&ready).await;
            let (together, _) = rooms.opened(&entry, 1_000.0).expect("it has its document");
            let said = (rooms.bars(&together))().expect("it can't be changed");
            assert!(said.contains(why), "{said}");
            links.take_back(path.as_str(), &made.id).await.expect("taken back");
            assert!(matches!(
                opened_by_guest(&drive, &link_of(&made.address), meets).await,
                Opened::Not { again: false, .. }
            ));
        }
    });
    drive.network(Network::Down);
    let link = ShareLink {
        org,
        token: "none".to_owned(),
    };
    let opened = pollster::block_on(opened_by_guest(&drive, &link, true));
    assert!(matches!(opened, Opened::Not { again: true, .. }));
}

/// Against a `drive-node` of the test's own (never one a person's files are
/// on: it writes): `DRIVE_TEST_NODE=http://127.0.0.1:<port>`, signed in to by nobody.
#[test]
#[ignore = "needs a drive-node of its own: DRIVE_TEST_NODE"]
fn guests_by_link_meet_the_charts_own_people_over_a_real_drive() {
    use web_drive_access::WebDrive;
    use web_drive_access::native::{FileSafe, Native, Work, start};
    thread_local!(static WORK: RefCell<Vec<Work>> = const { RefCell::new(Vec::new()) });

    let node = std::env::var("DRIVE_TEST_NODE").expect("DRIVE_TEST_NODE names the test's own server");
    assert!(node.starts_with("http://127.0.0.1:"), "never a server people's files are on");
    let folder = tempfile::tempdir().expect("a folder");
    // A server with no issuer takes anyone's word; the app makes links only signed in.
    let sign_in = r#"{"issuer":"http://127.0.0.1:1","client_id":"test","access_token":"test","refresh_token":null,"expires_at":1e15,"sign_in":"test"}"#;
    std::fs::write(folder.path().join("sign-in.json"), sign_in).expect("written");
    start(Native {
        safe: Box::new(FileSafe(folder.path().join("sign-in.json"))),
        spawn: |work| WORK.with(|all| all.borrow_mut().push(work)),
        copies: Some(folder.path().join("copies")),
    });

    struct Page {
        rooms: Rooms,
        together: Together,
        place: Place,
        at: String,
    }
    async fn page(entry: &Entry, rooms: Rooms) -> Page {
        let (together, _) = rooms.opened(entry, 0.0).expect("it's shared");
        Page {
            rooms,
            together,
            place: Place::default(),
            at: entry.from.clone(),
        }
    }
    /// Every page's pump, until `done`, for so long; whether it came to be.
    async fn until(pages: &mut [Page], now: &mut f64, ms: f64, mut done: impl FnMut(&[Page]) -> bool) -> bool {
        let end = *now + ms;
        while *now < end {
            for page in pages.iter_mut() {
                page.rooms.turn(&page.together, &page.at, &mut page.place, *now);
            }
            if done(pages) {
                return true;
            }
            let began = web_time::Instant::now();
            drive_client::sleep(40).await;
            *now += began.elapsed().as_secs_f64() * 1000.0;
        }
        false
    }

    let main = async {
        let own = WebDrive::new(&node, None);
        let session = own.session().await.expect("the server answers");
        let org = session.default.or_else(|| session.orgs.first().cloned()).expect("its org");
        assert!(own.meets_guests().await == Some(true), "this drive-node knows share links' holders");
        let (path, text) = song(&own, &org);
        own.write(&org, &path, text.into_bytes(), None).await.expect("written");
        let links = by_link(&own, &org);
        let mut pages = Vec::new();
        // The chart's own person, then a guest who may edit and one who may look.
        let account = Account::new(own.clone(), org.clone());
        let listed = account.songs(|_| {}).await.expect("listed");
        let supply = crate::library::supply(
            &account,
            &crate::library::Unsaved::default(),
            keyflow_pages::supply::Banner {
                text: String::new(),
                offer: None,
            },
        );
        let entry = (supply.read.expect("a reader").0)(&crate::library::entries(&listed)[0])
            .await
            .expect("it reads");
        pages.push(page(&entry, Rooms::new(own.clone(), org.clone(), "someone@example.com", account)).await);
        let mut ids = Vec::new();
        for edits in [true, false] {
            let made = links.make(path.as_str(), "Harbor Lights", edits).await.expect("a link");
            let link = link_of(&made.address);
            ids.push(made.id);
            let web = WebDrive::by_link(&node, link.clone());
            let (asked, over, of) = (web.clone(), web.clone(), org.clone());
            let meets = async move { asked.meets_guests().await == Some(true) };
            let rooms = move |account, guest| Rooms::new(over, of, "Guest", account).for_guest(guest);
            let Opened::Chart(ready) = open(web, &link, meets, rooms).await else {
                panic!("the link opens")
            };
            let (entry, rooms) = read(&ready).await;
            pages.push(page(&entry, rooms).await);
        }
        let mut now = 0.0;
        let all_here = |pages: &[Page]| pages[1..].iter().all(|page| page.together.room().keeper().is_some());
        assert!(
            until(&mut pages, &mut now, 20_000.0, all_here).await,
            "the guests met whoever keeps it"
        );
        assert!((pages[1].rooms.bars(&pages[1].together))().is_none(), "who may edit isn't barred");
        assert!((pages[2].rooms.bars(&pages[2].together))().is_some(), "who may look is");

        chord(&pages[0].together, 1, "Am");
        chord(&pages[1].together, 2, "Em7");
        let both = |page: &Page| {
            let text = text_of(&page.together);
            text.contains("Am") && text.contains("Em7")
        };
        assert!(
            until(&mut pages, &mut now, 10_000.0, |pages| pages.iter().all(both)).await,
            "everyone has both edits"
        );
        // Heard isn't kept: that takes the owner's write.
        assert!(!pages[1].together.room().is_handed_over());
        let room = pages[0].together.room().clone();
        let song = room.song().state();
        room.writes(&song);
        room.wrote(&song);
        assert!(
            until(&mut pages, &mut now, 10_000.0, |pages| pages[1].together.room().is_handed_over()).await,
            "whoever keeps it has the guest's edit"
        );
        // Changed all the same on a page that may only look: it goes no further.
        chord(&pages[2].together, 3, "F#m7");
        let got = until(&mut pages, &mut now, 2_000.0, |pages| {
            pages[..2].iter().any(|page| text_of(&page.together).contains("F#m7"))
        });
        assert!(!got.await, "a view link changes nothing");

        // Taken back: whoever came by it hears nothing more, and says nothing more.
        links.take_back(path.as_str(), &ids[0]).await.expect("taken back");
        let gone = |pages: &[Page]| pages[1].together.room().keeper().is_none();
        assert!(until(&mut pages, &mut now, 20_000.0, gone).await, "the guest is out");
        chord(&pages[0].together, 1, "Bm");
        chord(&pages[1].together, 2, "Gm7");
        until(&mut pages, &mut now, 3_000.0, |_| false).await;
        assert!(!text_of(&pages[1].together).contains("Bm"));
        assert!(!text_of(&pages[0].together).contains("Gm7"));
        assert!(!pages[1].together.room().is_handed_over());
        let level = own
            .open_share(&ShareLink {
                org: org.clone(),
                token: ids[1].clone(),
            })
            .await;
        assert_eq!(level.expect("the other link stands").level, Level::View);
        assert!(
            own.open_share(&ShareLink {
                org: org.clone(),
                token: ids[0].clone()
            })
            .await
            .is_err()
        );
    };
    // What it spawns runs beside it, as a window's thread would run it.
    pollster::block_on(async {
        use futures_util::StreamExt as _;
        use futures_util::future::{Either, select};
        let mut main = std::pin::pin!(main);
        let mut running = futures_util::stream::FuturesUnordered::<Work>::new();
        loop {
            running.extend(WORK.with(|work| work.borrow_mut().drain(..).collect::<Vec<_>>()));
            let tick = std::pin::pin!(async {
                select(running.next(), std::pin::pin!(drive_client::sleep(20))).await;
            });
            if let Either::Left(..) = select(main.as_mut(), tick).await {
                break;
            }
        }
    });
}
