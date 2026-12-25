//! This window's account, wired: Drive's address, where the sign-in and what
//! is read of Drive are kept on this device, and the page the person signs
//! in on (the system's browser; on a phone, the sheet it shows over the app).
//! What is done with it is `account.rs`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use drive_access::{OrgId, SignIn};
use kept_drive_access::folder::Folder;
use keyflow_pages::chart::OpenChart;
use keyflow_pages::live::Live;
use keyflow_pages::state::{Entry, Keyflow};
use web_drive_access::{WebDrive, native, sign_in};

use crate::account::{AccountSets, Later, Place, Signs, Theirs};
use crate::recordings::{self, Wanted};
use crate::rooms::Rooms;

/// Drive's API, where the web app reaches it too.
const DRIVE: &str = "https://drive.fasttrackstudio.app";

thread_local! {
    // layout:allow(static) the window's account, for `main` once the window has closed (the window's thread)
    static THEIRS: RefCell<Option<Rc<Theirs<WebDrive, Folder>>>> = const { RefCell::new(None) };
}

fn theirs() -> Option<Rc<Theirs<WebDrive, Folder>>> {
    THEIRS.with(|theirs| theirs.borrow().clone())
}

/// What the app gives its account: where to keep it, this device's charts,
/// and its way to the page a person signs in on.
pub struct App {
    /// The account's own folder, never the charts'.
    pub folder: PathBuf,
    /// Where its songs' recordings are played from ([`crate::recordings`]):
    /// a folder of nothing else, which the system may empty.
    pub recordings: Option<PathBuf>,
    /// Where this device's charts are, for what can't be sent.
    pub charts: Option<PathBuf>,
    /// A chart of this device read; none: it doesn't read.
    pub entry: fn(&Path) -> Option<Entry>,
    /// Resolves once every write to this device's charts has ended.
    pub settled: fn(&Path) -> Later<Result<(), String>>,
    pub page: Page,
    /// The pages its setlists have ([`crate::account::use_account_sets`]).
    pub sets: AccountSets,
}

/// How the page a person signs in on is shown.
#[derive(Clone, Copy)]
pub enum Page {
    /// Opened in the person's own browser, which comes back to this device.
    Browser(fn(&str) -> Result<(), String>),
    /// Over the app: the address it ended at, one of `ends`'s.
    Sheet {
        ends: &'static str,
        show: fn(String) -> Later<Result<String, String>>,
    },
}

/// Drive's client's own copies.
fn copies(folder: &Path) -> PathBuf {
    folder.join("drive")
}

/// The device's part in signing in.
struct Here {
    folder: PathBuf,
    recordings: Option<PathBuf>,
    page: Page,
}

impl Signs for Here {
    fn signed_in(&self) -> bool {
        sign_in::has_signed_in()
    }

    fn sign_in(&self, issuer: Option<SignIn>) -> Later<Result<(), String>> {
        let page = self.page;
        Box::pin(async move {
            let issuer = issuer.ok_or("Drive doesn't say where to sign in")?;
            match page {
                Page::Browser(open) => sign_in::by_browser(&issuer, open).await,
                Page::Sheet { ends, show } => sign_in::by_sheet(&issuer, ends, show).await,
            }
        })
    }

    fn sign_out(&self) {
        sign_in::sign_out();
        forget_copies(&self.folder, self.recordings.as_deref());
    }

    fn ran_out(&self) {
        forget_copies(&self.folder, self.recordings.as_deref());
    }
}

/// Drive's client's copies and the songs' recordings taken away: they are of
/// whoever was signed in.
fn forget_copies(folder: &Path, recordings: Option<&Path>) {
    for copies in [Some(copies(folder)), recordings.map(Path::to_owned)].into_iter().flatten() {
        if let Err(why) = std::fs::remove_dir_all(&copies)
            && why.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(%why, "keyflow: Drive's copies couldn't be taken away");
        }
    }
}

/// The window is there: its account, opened if someone is signed in.
pub fn open(keyflow: Keyflow, app: App) {
    let App {
        folder,
        recordings,
        charts,
        entry,
        settled,
        page,
        sets,
    } = app;
    #[cfg(target_os = "ios")]
    let safe = native::Keychain {
        service: "app.fasttrackstudio.keyflow",
    };
    #[cfg(not(target_os = "ios"))]
    let safe = native::FileSafe(folder.join("sign-in.json"));
    // Before anything makes the account's folder.
    if let Err(why) = native::fresh_install_forgets(&safe, &folder) {
        tracing::warn!(%why, "keyflow: opened without an account");
        return;
    }
    native::start(native::Native {
        safe: Box::new(safe),
        spawn: |work| {
            dioxus::core::spawn_forever(work);
        },
        copies: Some(copies(&folder)),
    });
    // Whatever a sign-out left, or a sign-in that ran out.
    if !sign_in::has_signed_in() {
        forget_copies(&folder, recordings.as_deref());
    }
    let place = Place {
        drive: || WebDrive::new(DRIVE, None),
        rooms: |drive, org, who, account| Some(Rooms::new(drive.clone(), org.clone(), who, account.clone())),
        sharing: |drive, org, who| Some(crate::sharing::over(drive, org, who)),
        leave: |drive: &WebDrive, orgs: &[OrgId]| drive.leave(orgs),
        kept: Folder::new(folder.join("kept"), sign_in::signed_in),
        unsent: Folder::new(folder.join("unsent"), sign_in::signed_in),
        marks: Folder::new(folder.join("marks"), sign_in::signed_in),
        charts,
        entry,
        settled,
        sets,
        signs: Rc::new(Here { folder, recordings, page }),
    };
    let theirs = Theirs::new(place, keyflow);
    THEIRS.with(|kept| *kept.borrow_mut() = Some(theirs));
}

/// A song of the account opened in the window, shared with whoever else has it open.
#[must_use]
pub fn live(entry: &Entry) -> Option<Live> {
    theirs()?.live(entry)
}

/// The recordings `wanted` names brought into `into`, how it goes told as it
/// does. Nothing with no account open: its songs aren't in the window then.
pub fn bring(into: PathBuf, wanted: Wanted) {
    let Some(account) = theirs().and_then(|theirs| theirs.account()) else {
        return;
    };
    dioxus::core::spawn_forever(async move { recordings::bring(&account, &into, &wanted).await });
}

/// A song of the account changed in the window.
pub fn changed(chart: OpenChart) {
    if let Some(theirs) = theirs() {
        theirs.changed(chart);
    }
}

/// The app is behind the others (a phone's): what's typed and what isn't on
/// Drive yet, put away now.
pub fn behind() {
    if let Some(theirs) = theirs() {
        theirs.behind();
    }
}

/// The window has closed: what isn't on Drive yet is put away for the next.
pub fn leaving() {
    if let Some(theirs) = theirs() {
        theirs.put_away();
    }
}
