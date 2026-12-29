//! The songs' folder on a drive that isn't connected: said on Home while it
//! is, looked for all the while, and a new song's place asked for meanwhile.

use std::path::{Path, PathBuf};
use std::time::Duration;

use dioxus::prelude::*;

use crate::folder_pick::{For, Pick};
use crate::launcher::Places;
use crate::screen::Screen;

/// How often it's looked for.
const LOOKED: Duration = Duration::from_secs(1);

/// What's said of the folder at `songs` while its drive is away: none when
/// it's there. Looked for on a thread of its own, a disk going to sleep can
/// keep whoever asks it waiting.
pub(crate) fn use_away(songs: Option<PathBuf>) -> Signal<Option<String>> {
    let first = songs.clone();
    let mut away = use_signal(move || first.as_deref().and_then(launcher_home::drive::away));
    use_future(move || {
        let songs = songs.clone();
        async move {
            let Some(songs) = songs else { return };
            let (tell, told) = std::sync::mpsc::channel();
            let look = move || {
                while tell.send(launcher_home::drive::away(&songs)).is_ok() {
                    std::thread::sleep(LOOKED);
                }
            };
            if let Err(why) = std::thread::Builder::new().name("songs folder".into()).spawn(look) {
                tracing::warn!(%why, "whether the songs' folder comes back isn't looked at");
                return;
            }
            loop {
                if let Some(now) = told.try_iter().last()
                    && *away.peek() != now
                {
                    tracing::info!(away = ?now, "the songs' folder");
                    away.set(now);
                }
                futures_timer::Delay::new(LOOKED / 4).await;
            }
        }
    });
    away
}

/// It said on Home, over the page.
#[component]
pub(crate) fn Away(away: ReadSignal<Option<String>>) -> Element {
    let Some(says) = away() else { return rsx! {} };
    rsx! {
        div { "data-testid": "songs-away",
            style: "position:absolute; left:50%; top:14px; transform:translateX(-50%); z-index:40; max-width:70%; display:flex; align-items:center; gap:10px; \
                    height:36px; padding:0 16px; border:1px solid #2a2c31; border-radius:10px; background:#1b1c20; color:#e8e9ec; font-size:13px; white-space:nowrap;",
            span { style: "flex:none; width:8px; height:8px; border-radius:4px; background:#f59e0b;" }
            span { style: "overflow:hidden; text-overflow:ellipsis;", "{says}" }
        }
    }
}

/// Why a new song can't go in the songs' folder, in words; none: it can.
fn no_room(songs: &Path) -> Option<String> {
    launcher_home::drive::make(songs)
        .and_then(|()| {
            tempfile::tempfile_in(songs)
                .map(drop)
                .map_err(|why| format!("{}: {why}", songs.display()))
        })
        .err()
}

/// Ask where a new song goes, when it can't go in the songs' folder. Whether
/// it's asked.
pub(crate) fn asks(screen: &Screen, places: &Places) -> bool {
    let Some(why) = no_room(&places.songs) else { return false };
    let mut picking = screen.picking;
    picking.set(Some(Pick {
        what: For::NewSong {
            name: "Untitled".into(),
            why,
        },
        at: dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")),
    }));
    true
}
