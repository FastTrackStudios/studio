//! Studio on the web, wired: Drive reached over HTTP from the page
//! (`web-drive-access`) or held in memory (`drive-access-fake`, the made-up
//! library), the setlist store over files in memory (`setlist-files`),
//! and Signal's rig in the page's worklet reached by messages
//! (`signal-rig-link`).

#[cfg(target_arch = "wasm32")]
pub mod elsewhere;

use std::sync::Arc;

use drive_access::{
    ByteRange, Comment, DocPath, DriveAccess, DriveError, Listing, OnChange, OrgId, ProjectInfo, Session, ShareInfo, ShareLink,
    ShareRequest, Shared, SignedUrl, Subscription,
};

use drive_access::device::Device;
pub use drive_access_fake::FakeDrive;
use kept_drive_access::Kept;
use kept_drive_access::browser::Browser;
pub use setlist_files::Folders;
pub use signal_rig_link::{Command as RigCommand, Dialled, LinkedRig, RigDial, RigState as LinkedRigState, builtin_parameters};
use text_files::MemoryFiles;
/// Live mode's link to a machine's rig: the dial the screen polls, and the
/// carrier and socket under it (`web-carrier`), kept by the page.
#[cfg(target_arch = "wasm32")]
pub struct RigLink {
    pub dial: std::cell::RefCell<RigDial>,
    carrier: web_carrier::WebCarrier,
    socket: web_carrier::Socket,
}

#[cfg(target_arch = "wasm32")]
impl RigLink {
    /// Into the relay of the machine whose gateway is at `url` (`wss://…`),
    /// with its rig link's `pass`, as peer `me`.
    ///
    /// # Errors
    ///
    /// Nothing answered there, or the pass was turned away (the gateway's words).
    pub async fn open(url: &str, pass: &str, me: u64) -> Result<RigLink, String> {
        let (carrier, socket) = web_carrier::open(url, carrier::PeerId(me), pass).await?;
        let dial = RigDial::new(std::sync::Arc::new(carrier.clone()), std::sync::Arc::new(builtin_parameters));
        Ok(RigLink {
            dial: std::cell::RefCell::new(dial),
            carrier,
            socket,
        })
    }

    /// The screen's calls sent and the machine's answers heard
    /// (`RigDial::poll`), then written to the socket. Whether what the
    /// machine plays changed.
    pub fn poll(&self) -> bool {
        let changed = self.dial.borrow_mut().poll();
        self.socket.flush();
        changed
    }

    /// Write what the dial queued (a Load, an Unload).
    pub fn flush(&self) {
        self.socket.flush();
    }

    /// Ask for the control link's round trip.
    pub fn ping(&self) {
        self.socket.ping();
    }

    /// The control link's last round trip, ms.
    pub fn round_trip_ms(&self) -> Option<f64> {
        self.carrier.round_trip_ms()
    }

    /// Why the connection ended, if it has.
    pub fn ended(&self) -> Option<String> {
        self.carrier.ended()
    }
}
pub use web_drive_access::{Crowd, Heard, WebDrive, sign_in};

/// A new, empty copy of a song on another computer, as its project and as what
/// the session's copies share. `peer` is its author's ([`undo`] takes back
/// that author's steps only).
///
/// [`undo`]: project::HistoryAction::Undo
#[must_use]
pub fn copy(peer: u64) -> (project::ProjectRef, sync::SharedDocumentRef) {
    let document = Arc::new(architect::Traced(project_document::ProjectDocument::new(peer)));
    (document.clone(), document)
}

/// Where this browser keeps the setlist changes Drive doesn't have yet.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub fn unwritten_here() -> kept_drive_access::browser::Browser {
    kept_drive_access::browser::Browser {
        name: "studio-unwritten",
        signed_in: || None,
        work: true,
    }
}

/// Where this browser keeps the files a person chose for Signal's blocks.
#[cfg(target_arch = "wasm32")]
const CHOSEN: kept_drive_access::browser::Browser = kept_drive_access::browser::Browser {
    name: "signal-files",
    signed_in: || None,
    work: true,
};

/// The file a person chose in this browser in the place of `path`, a file a
/// rig names.
#[cfg(target_arch = "wasm32")]
pub async fn chosen_file(path: &str) -> Option<Vec<u8>> {
    CHOSEN.get(path).await
}

/// `bytes` kept here in the place of `path`. Whether the browser kept them.
#[cfg(target_arch = "wasm32")]
pub async fn choose_file(path: &str, bytes: Vec<u8>) -> bool {
    CHOSEN.put(path, bytes).await
}

/// The setlist store the page runs: the org's folders, in memory.
pub type Store = setlist_files::FolderStore<MemoryFiles>;

/// The store over `files`, its folders `folders`.
pub fn store(folders: Folders, files: MemoryFiles) -> Store {
    setlist_files::FolderStore::over(folders, files)
}

/// Drive's API at `base`, through share link `share` if given.
pub fn web_drive(base: &str, share: Option<ShareLink>) -> WebDrive {
    WebDrive::new(base, share)
}

/// Drive's API at `base` as a guest, whoever is signed in here (the public demo).
pub fn guest_drive(base: &str) -> WebDrive {
    WebDrive::anonymous(base)
}

/// Drive's API at `base` for whoever is signed in here, what's read of it kept
/// in this browser: with no network the page opens on what it last had. Gone
/// when they sign out, or someone else signs in.
pub fn kept_drive(base: &str) -> OnDevice {
    let device = Browser {
        name: "kept-drive",
        signed_in: sign_in::signed_in,
        work: false,
    };
    Kept::new(web_drive(base, None), device)
}

/// Drive, kept in this browser.
pub type OnDevice = Kept<WebDrive, Browser>;

/// Files in a row that couldn't be read, after which [`keep_ahead`] stops.
const MISSES: usize = 3;

/// Each of `files` (and its version on Drive) kept on the device, one at a
/// time: a song never opened here opens too when there's no network.
pub async fn keep_ahead<D: DriveAccess, S: Device>(drive: &Kept<D, S>, org: &OrgId, files: Vec<(DocPath, String)>) {
    let mut misses = 0;
    for (path, hash) in files {
        misses = if drive.keep(org, &path, &hash).await { 0 } else { misses + 1 };
        if misses == MISSES {
            return;
        }
    }
}

/// The Drive the page reads: the server's, the server's kept in this browser
/// (one's own account), or the one in memory.
#[derive(Clone)]
pub enum AnyDrive {
    Web(WebDrive),
    Kept(OnDevice),
    Fake(FakeDrive),
}

impl AnyDrive {
    /// Whether it is a server's, not the made-up library.
    #[must_use]
    pub fn is_served(&self) -> bool {
        !matches!(self, AnyDrive::Fake(_))
    }

    /// Whether the last answer was what this browser kept, Drive not having been reached.
    #[must_use]
    pub fn away(&self) -> bool {
        matches!(self, AnyDrive::Kept(drive) if drive.away())
    }

    /// Everyone else in `org`'s tree, live (the demo's shared transport): none
    /// on one's own account, nor on the made-up library.
    pub fn crowd(&self, org: &OrgId, heard: impl FnMut(Heard) + 'static) -> Option<Crowd> {
        match self {
            AnyDrive::Web(drive) => Some(drive.crowd(org, heard)),
            AnyDrive::Kept(_) | AnyDrive::Fake(_) => None,
        }
    }
}

/// One call on whichever drive this is.
macro_rules! either {
    ($self:ident, $drive:ident => $call:expr) => {
        match $self {
            AnyDrive::Web($drive) => $call,
            AnyDrive::Kept($drive) => $call,
            AnyDrive::Fake($drive) => $call,
        }
    };
}

impl DriveAccess for AnyDrive {
    async fn session(&self) -> Result<Session, DriveError> {
        either!(self, drive => drive.session().await)
    }

    async fn list(&self, org: &OrgId, folder: Option<&DocPath>) -> Result<Listing, DriveError> {
        either!(self, drive => drive.list(org, folder).await)
    }

    async fn read(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        either!(self, drive => drive.read(org, path).await)
    }

    async fn read_through(&self, org: &OrgId, path: &DocPath) -> Result<Vec<u8>, DriveError> {
        either!(self, drive => drive.read_through(org, path).await)
    }

    fn stood_in(&self) -> usize {
        either!(self, drive => drive.stood_in())
    }

    fn hash_of(&self, bytes: &[u8]) -> String {
        either!(self, drive => drive.hash_of(bytes))
    }

    async fn range(&self, org: &OrgId, path: &DocPath, range: ByteRange) -> Result<Vec<u8>, DriveError> {
        either!(self, drive => drive.range(org, path, range).await)
    }

    async fn media_url(&self, org: &OrgId, hash: &str) -> Result<SignedUrl, DriveError> {
        either!(self, drive => drive.media_url(org, hash).await)
    }

    fn subscribe(&self, org: &OrgId, folder: &DocPath, changed: OnChange) -> Subscription {
        either!(self, drive => drive.subscribe(org, folder, changed))
    }

    async fn open_share(&self, link: &ShareLink) -> Result<Shared, DriveError> {
        either!(self, drive => drive.open_share(link).await)
    }

    async fn write(&self, org: &OrgId, path: &DocPath, bytes: Vec<u8>, base: Option<&str>) -> Result<String, DriveError> {
        either!(self, drive => drive.write(org, path, bytes, base).await)
    }

    async fn comments(&self, link: &ShareLink, path: &DocPath) -> Result<Vec<Comment>, DriveError> {
        either!(self, drive => drive.comments(link, path).await)
    }

    async fn comment(&self, link: &ShareLink, path: &DocPath, name: &str, body: &str, at_ms: Option<i64>) -> Result<String, DriveError> {
        either!(self, drive => drive.comment(link, path, name, body, at_ms).await)
    }

    async fn projects(&self, org: &OrgId) -> Result<Vec<ProjectInfo>, DriveError> {
        either!(self, drive => drive.projects(org).await)
    }

    async fn create_project(&self, org: &OrgId, name: &str, kind: &str, parts: &[DocPath]) -> Result<ProjectInfo, DriveError> {
        either!(self, drive => drive.create_project(org, name, kind, parts).await)
    }

    async fn set_parts(&self, org: &OrgId, project: &str, parts: &[DocPath]) -> Result<(), DriveError> {
        either!(self, drive => drive.set_parts(org, project, parts).await)
    }

    async fn link_doc(&self, org: &OrgId, project: &str, doc: &str, on: bool) -> Result<(), DriveError> {
        either!(self, drive => drive.link_doc(org, project, doc, on).await)
    }

    async fn create_share(&self, org: &OrgId, request: &ShareRequest) -> Result<ShareLink, DriveError> {
        either!(self, drive => drive.create_share(org, request).await)
    }

    async fn shares(&self, org: &OrgId, project: &str) -> Result<Vec<ShareInfo>, DriveError> {
        either!(self, drive => drive.shares(org, project).await)
    }

    async fn remove_share(&self, org: &OrgId, token: &str) -> Result<(), DriveError> {
        either!(self, drive => drive.remove_share(org, token).await)
    }
}

#[cfg(test)]
mod tests {
    mod conformance;

    use std::pin::Pin;
    use std::rc::Rc;

    use drive_access_fake::Network;
    use kept_drive_access::memory::Memory;
    use setlist::SetlistStore as _;
    use setlist_conformance::everywhere;
    use text_files::Files as _;

    use super::*;

    fn now(work: Pin<Box<dyn Future<Output = ()>>>) {
        pollster::block_on(work);
    }

    /// Studio's page over `drive`, what it changes kept on `device`.
    fn page(drive: &FakeDrive, device: &Memory) -> setlist_drive::Library<AnyDrive, Store> {
        pollster::block_on(async {
            let (drive, org) = (AnyDrive::Fake(drive.clone()), OrgId("band".into()));
            let key = setlist_drive::on_device::key(&org, Some("ana"));
            let library = setlist_drive::open(drive, org, Rc::new(|_| {}), now, |folders, files| {
                let setlist_drive::Folders { songs, setlists } = folders;
                store(Folders { songs, setlists }, files)
            })
            .await
            .unwrap();
            setlist_drive::on_device::keep(&library, device.clone(), &key).await;
            library
        })
    }

    #[test]
    fn a_set_changed_with_no_network_and_the_page_closed_is_written_by_the_next() {
        let (drive, device) = (FakeDrive::new(), Memory::default());
        let org = OrgId("band".into());
        drive.add_org(org.clone());
        let file = DocPath::new(&format!("Studio/Setlists/{}", everywhere::FILE)).unwrap();
        drive.put(&org, &file, everywhere::TEXT.as_bytes().to_vec());
        let songs = |library: &setlist_drive::Library<AnyDrive, Store>| {
            let id = setlist::SetlistId(everywhere::ID.into());
            library.store.setlists().get(&id).unwrap().entries.len()
        };
        let here = page(&drive, &device);
        assert_eq!((songs(&here), here.waits()), (2, false));
        drive.network(Network::Down);
        here.change(setlist::SetlistAction::RemoveEntry {
            setlist: setlist::SetlistId(everywhere::ID.into()),
            entry: setlist::EntryId(1),
        })
        .unwrap();
        assert!(pollster::block_on(setlist_drive::save(&here)).is_err());
        assert!(here.is_kept(), "the page may be closed");
        drop(here);
        drive.network(Network::Up);
        let next = page(&drive, &device);
        assert_eq!((songs(&next), next.waits()), (1, true), "done here again");
        pollster::block_on(setlist_drive::save(&next)).unwrap();
        assert_eq!(songs(&page(&drive, &Memory::default())), 1, "and on Drive");
    }

    /// A page opened on `drive`, what's read of it kept.
    fn kept_page(drive: &Kept<FakeDrive, Memory>) -> setlist_drive::Library<Kept<FakeDrive, Memory>, Store> {
        let org = OrgId("band".into());
        pollster::block_on(setlist_drive::open(drive.clone(), org, Rc::new(|_| {}), now, |folders, files| {
            let setlist_drive::Folders { songs, setlists } = folders;
            store(Folders { songs, setlists }, files)
        }))
        .unwrap()
    }

    /// The band's Drive, with one set and a song's session no page has opened.
    fn band() -> (FakeDrive, OrgId, DocPath, DocPath) {
        let (drive, org) = (FakeDrive::new(), OrgId("band".into()));
        drive.add_org(org.clone());
        let set = DocPath::new(&format!("Studio/Setlists/{}", everywhere::FILE)).unwrap();
        drive.put(&org, &set, everywhere::TEXT.as_bytes().to_vec());
        let session = DocPath::new("Studio/Songs/Paper Boats/Paper Boats.session").unwrap();
        drive.put(&org, &session, "a session");
        (drive, org, set, session)
    }

    #[test]
    fn opened_with_no_network_a_page_has_its_sets_and_catches_up_when_there_is_one() {
        let (drive, org, set, _) = band();
        let kept = Kept::new(drive.clone(), Memory::default());
        drop(kept_page(&kept));
        drive.network(Network::Down);
        let here = kept_page(&kept);
        let songs = || {
            let id = setlist::SetlistId(everywhere::ID.into());
            here.store.setlists().get(&id).map(|set| set.entries.len())
        };
        assert_eq!((songs(), kept.away()), (Some(2), true));
        // Taken off by someone else meanwhile, and another set made.
        drive.remove(&org, &set);
        let other = DocPath::new("Studio/Setlists/Other.setlist").unwrap();
        drive.put(&org, &other, everywhere::TEXT.replace(everywhere::ID, "other").into_bytes());
        let told = Rc::new(std::cell::Cell::new(0));
        let catch_up = || {
            let told = told.clone();
            pollster::block_on(setlist_drive::catch_up(&here, move || told.set(told.get() + 1))).unwrap();
        };
        catch_up();
        assert_eq!((songs(), told.get()), (Some(2), 0), "still away: nothing is lost");
        drive.network(Network::Up);
        catch_up();
        assert!(!kept.away());
        assert_eq!((songs(), told.get()), (None, 2));
        let other = setlist::SetlistId("other".into());
        assert_eq!(here.store.setlists().get(&other).map(|set| set.entries.len()), Some(2));
        catch_up();
        assert_eq!(told.get(), 2, "nothing more");
    }

    /// Told of a change, a page on a slow network reads its own older copy in
    /// its place: it knows, and asks until it has the new one.
    #[test]
    fn an_older_copy_read_for_a_change_is_asked_for_again() {
        let (drive, org, set, session) = band();
        let kept = Kept::new(drive.clone(), Memory::default());
        let here = kept_page(&kept);
        let _watching = setlist_drive::watch(&here, || false, || {});
        let file = setlist_drive::store_path(&set).unwrap();
        let text = || here.store.files().read(&file).unwrap();
        let newer = format!("{}\n", everywhere::TEXT);
        drive.network(Network::Down);
        drive.put(&org, &set, newer.clone().into_bytes());
        assert_eq!((text().as_str(), here.is_behind()), (everywhere::TEXT, true));
        // Another file read since says the network is back, not that this one came.
        drive.network(Network::Up);
        pollster::block_on(kept.read(&org, &session)).unwrap();
        assert!(!kept.away() && here.is_behind());
        let catch_up = || pollster::block_on(setlist_drive::catch_up(&here, || {})).unwrap();
        catch_up();
        assert_eq!((text(), here.is_behind()), (newer, false));
    }

    #[test]
    fn a_song_never_opened_here_is_kept_ahead_and_read_with_no_network() {
        let (drive, org, _, session) = band();
        let kept = Kept::new(drive.clone(), Memory::default());
        let page = kept_page(&kept);
        let hash = page.hashes.borrow()[&session].clone();
        let gone = DocPath::new("Studio/Songs/Gone/Gone.session").unwrap();
        let ahead = vec![(gone, "x".to_owned()), (session.clone(), hash)];
        pollster::block_on(keep_ahead(&kept, &org, ahead));
        drive.network(Network::Down);
        assert_eq!(pollster::block_on(kept.read(&org, &session)).unwrap(), b"a session");
    }

    #[test]
    fn either_drive_is_reached_through_the_one_type() {
        let fake = FakeDrive::new();
        fake.add_org(OrgId("o".into()));
        assert_eq!(pollster::block_on(AnyDrive::Fake(fake).session()).unwrap().orgs.len(), 1);
        assert!(
            pollster::block_on(AnyDrive::Web(web_drive("/api", None)).session()).is_err(),
            "natively there's no fetch"
        );
        let store = store(
            Folders {
                songs: "/d/Songs".into(),
                setlists: "/d/Setlists".into(),
            },
            MemoryFiles::default(),
        );
        assert!(setlist::SetlistStore::setlists(&store).setlists().next().is_none());
    }
}
