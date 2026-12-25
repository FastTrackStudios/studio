//! What the window's account is given of this app: where the sign-in and what
//! is read of Drive are kept, this device's charts, and the page the person
//! signs in on (the system's browser; on a phone, the sheet it shows over the
//! app). The account itself is `keyflow-web-assembly`'s, over the same
//! library as the web app's.

use std::path::PathBuf;

use keyflow_pages::state::Keyflow;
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

/// The window is there: its account, opened if someone is signed in.
pub fn open(keyflow: Keyflow, sets: AccountSets) {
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
    let settled = || -> keyflow_web_assembly::account::Later<()> {
        let (tell, told) = futures_channel::oneshot::channel();
        std::thread::spawn(move || {
            let _ = tell.send(crate::desktop::SAVER.finish(std::time::Duration::from_secs(20)));
        });
        Box::pin(async move {
            let _ = told.await;
        })
    };
    let app = App {
        folder,
        charts: crate::desktop::home_folder(),
        entry: crate::desktop::entry,
        settled,
        page,
        sets,
    };
    keyflow_web_assembly::signing::open(keyflow, app);
}
