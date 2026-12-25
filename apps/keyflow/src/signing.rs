//! What the window's account is given of this app: where the sign-in and what
//! is read of Drive are kept, this device's charts, and the page the person
//! signs in on (the system's browser; on a phone, the sheet it shows over the
//! app). The account itself is `keyflow-web-assembly`'s, over the same
//! library as the web app's.

use std::path::{Path, PathBuf};

use keyflow_pages::chart::OpenChart;
use keyflow_pages::live::Live;
use keyflow_pages::state::{Entry, Keyflow};
use keyflow_web_assembly::account::AccountSets;
use keyflow_web_assembly::signing::{App, Page};

/// Where the account's things are kept: this app's own folder, never the charts'.
fn folder() -> Option<PathBuf> {
    // An iOS app's HOME is its own container; its Documents are the person's to see.
    #[cfg(target_os = "ios")]
    let data = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"));
    #[cfg(not(target_os = "ios"))]
    let data = dirs::data_dir();
    Some(data?.join("FastTrackStudio/keyflow-account"))
}

/// Where the account's songs' recordings are played from: with what the
/// system may take back when it needs the room, being on Drive too.
pub fn recordings() -> Option<PathBuf> {
    #[cfg(target_os = "ios")]
    let caches = std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Caches"));
    #[cfg(not(target_os = "ios"))]
    let caches = dirs::cache_dir();
    Some(caches?.join("FastTrackStudio/keyflow-recordings"))
}

/// The account on Drive of whoever signs in here.
pub struct OnDrive;

impl crate::desktop::Account for OnDrive {
    fn open(&self, keyflow: Keyflow, sets: AccountSets) {
        open(keyflow, sets);
    }

    fn live(&self, entry: &Entry) -> Option<Live> {
        keyflow_web_assembly::signing::live(entry)
    }

    fn changed(&self, chart: OpenChart) {
        keyflow_web_assembly::signing::changed(chart);
    }
}

/// The window is there: its account, opened if someone is signed in.
fn open(keyflow: Keyflow, sets: AccountSets) {
    let Some(folder) = folder() else {
        tracing::warn!("keyflow: this computer names no folder to keep a sign-in in");
        return;
    };
    #[cfg(target_os = "ios")]
    let page = Page::Sheet {
        ends: crate::phone::ios::SIGNED_IN,
        show: |page| Box::pin(crate::phone::ios::sign_in(page)),
    };
    #[cfg(not(target_os = "ios"))]
    let page = Page::Browser(|page| webbrowser::open(page).map_err(|why| format!("the browser couldn't be opened: {why}")));
    let settled = |path: &Path| -> keyflow_web_assembly::account::Later<Result<(), String>> {
        let (tell, told) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tell.send(crate::desktop::SAVER.finish(std::time::Duration::from_secs(20)));
        });
        let path = path.to_owned();
        Box::pin(async move {
            match told.await {
                Ok(true) if !crate::desktop::SAVER.has_failed(&path) => Ok(()),
                Ok(true) => Err("the last change to it couldn't be saved".to_owned()),
                _ => Err("it is still being saved".to_owned()),
            }
        })
    };
    let app = App {
        folder,
        recordings: recordings(),
        charts: crate::desktop::home_folder(),
        entry: crate::desktop::entry,
        settled,
        page,
        sets,
    };
    keyflow_web_assembly::signing::open(keyflow, app);
}
