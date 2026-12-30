//! The comments on the mix in a window: the panel beside the arrangement,
//! and whom what is written here is by.

use std::time::{SystemTime, UNIX_EPOCH};

use comment::{CommentAction, Writer};
use dioxus::prelude::*;
use review_view::{Review, ReviewPanel};
use transport::TransportAction;

use crate::screen::Screen;

/// What everyone said about the mix, in song order, and the field that writes
/// at the playhead; a press on one puts the playhead there.
#[component]
pub fn ReviewPanelHere() -> Element {
    let screen: Screen = use_context();
    let me = use_writer(&screen);
    let (at, transport) = (screen.playhead, screen.transport);
    let playhead = use_memo(move || f64::from(at()));
    let playing = use_memo(move || transport.read().playing);
    let run = use_callback({
        let screen = screen.clone();
        move |action: CommentAction| screen.run(project::ProjectAction::from(action).into())
    });
    let go = use_callback({
        let screen = screen.clone();
        move |seconds: f64| screen.run_action(TransportAction::Seek { seconds }.into())
    });
    let today = use_callback(|()| unix_ms());
    let home = try_use_context::<components::WindowKeys>();
    let peaks = use_hook(|| screen.peak_store().map(|(store, _)| store));
    let shapes = session_touch::review::use_shapes(peaks, screen.peaks.into());
    use_context_provider(|| Review {
        project: screen.project.into(),
        playhead: playhead.into(),
        playing: playing.into(),
        me: me.into(),
        run,
        go,
        shapes,
        today,
        rest: home.map(|home| home.0),
    });
    rsx! { ReviewPanel {} }
}

/// Whom a comment written here is by: the person whose account this window,
/// or else this device, is on; signed out, whoever is at this computer.
pub(crate) fn use_writer(screen: &Screen) -> Memo<Writer> {
    let (signed_in, signed_out) = use_hook(|| {
        let studio = screen.platform.studio.borrow();
        (studio.signed_in.clone(), studio.signed_out())
    });
    let known = crate::machines::use_known();
    use_memo(move || {
        let by_account = signed_in.clone().or_else(|| known.read().me.clone());
        by_account.unwrap_or_else(|| signed_out.clone())
    })
}

/// Milliseconds since 1970, by this computer's clock.
pub(crate) fn unix_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
pub(crate) mod drive;
#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
pub(crate) mod publish;

#[cfg(not(any(target_os = "ios", target_arch = "wasm32")))]
pub(crate) mod background;

#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
pub(crate) mod agent;
#[cfg(not(any(target_arch = "wasm32", target_os = "ios")))]
mod mp3;
