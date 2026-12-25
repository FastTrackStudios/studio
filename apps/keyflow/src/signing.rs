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
use keyflow_pages::state::Keyflow;
use web_drive_access::{WebDrive, native, sign_in};

use crate::account::{Later, Place, Signs, Theirs};

/// Drive's API, where the web app reaches it too.
const DRIVE: &str = "https://drive.fasttrackstudio.app";

thread_local! {
    // layout:allow(static) the window's account, for `main` once the window has closed (the window's thread)
    static THEIRS: RefCell<Option<Rc<Theirs<WebDrive, Folder>>>> = const { RefCell::new(None) };
}

fn theirs() -> Option<Rc<Theirs<WebDrive, Folder>>> {
    THEIRS.with(|theirs| theirs.borrow().clone())
}

/// Where the account's things are kept: this app's own folder, never the charts'.
fn folder() -> Option<PathBuf> {
    // An iOS app's HOME is its own container; its Documents are the person's to see.
    #[cfg(target_os = "ios")]
    let data = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(target_os = "ios"))]
    let data = dirs::data_dir();
    Some(data?.join("FastTrackStudio/keyflow-account"))
}

/// Drive's client's own copies.
fn copies(folder: &Path) -> PathBuf {
    folder.join("drive")
}

/// The device's part in signing in.
struct Here {
    folder: PathBuf,
}

impl Signs for Here {
    fn signed_in(&self) -> bool {
        sign_in::has_signed_in()
    }

    fn sign_in(&self, issuer: Option<SignIn>) -> Later<Result<(), String>> {
        Box::pin(async move {
            let issuer = issuer.ok_or("Drive doesn't say where to sign in")?;
            #[cfg(target_os = "ios")]
            return sign_in::by_sheet(&issuer, crate::phone::ios::SIGNED_IN, crate::phone::ios::sign_in).await;
            #[cfg(not(target_os = "ios"))]
            sign_in::by_browser(&issuer, |page| {
                webbrowser::open(page).map_err(|why| format!("the browser couldn't be opened: {why}"))
            })
            .await
        })
    }

    fn sign_out(&self) {
        sign_in::sign_out();
        forget_copies(&self.folder);
    }
}

/// Drive's client's copies taken away: they are of whoever was signed in.
fn forget_copies(folder: &Path) {
    let copies = copies(folder);
    if let Err(why) = std::fs::remove_dir_all(&copies)
        && why.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%why, "keyflow: Drive's copies couldn't be taken away");
    }
}

/// The window is there: its account, opened if someone is signed in.
pub fn open(keyflow: Keyflow) {
    let Some(folder) = folder() else {
        tracing::warn!("keyflow: this computer names no folder to keep a sign-in in");
        return;
    };
    #[cfg(target_os = "ios")]
    let safe = native::Keychain {
        service: "app.fasttrackstudio.keyflow",
    };
    #[cfg(not(target_os = "ios"))]
    let safe = native::FileSafe(folder.join("sign-in.json"));
    native::start(native::Native {
        safe: Box::new(safe),
        spawn: |work| {
            dioxus::core::spawn_forever(work);
        },
        copies: Some(copies(&folder)),
    });
    // Whatever a sign-out left, or a sign-in that ran out.
    if !sign_in::has_signed_in() {
        forget_copies(&folder);
    }
    let place = Place {
        drive: || WebDrive::new(DRIVE, None),
        leave: |drive: &WebDrive, orgs: &[OrgId]| drive.leave(orgs),
        kept: Folder::new(folder.join("kept"), sign_in::signed_in),
        unsent: Folder::new(folder.join("unsent"), sign_in::signed_in),
        marks: Folder::new(folder.join("marks"), sign_in::signed_in),
        charts: crate::desktop::home_folder(),
        entry: crate::desktop::entry,
        settled: || {
            let (tell, told) = futures_channel::oneshot::channel();
            std::thread::spawn(move || {
                let _ = tell.send(crate::desktop::SAVER.finish(std::time::Duration::from_secs(20)));
            });
            Box::pin(async move {
                let _ = told.await;
            })
        },
        signs: Rc::new(Here { folder }),
    };
    let theirs = Theirs::new(place, keyflow);
    THEIRS.with(|kept| *kept.borrow_mut() = Some(theirs));
}

/// A song of the account changed in the window.
pub fn changed(chart: OpenChart) {
    if let Some(theirs) = theirs() {
        theirs.changed(chart);
    }
}

/// The app is behind the others (a phone's): what's typed and what isn't on
/// Drive yet, put away now.
#[cfg_attr(not(feature = "phone"), allow(dead_code))]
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
