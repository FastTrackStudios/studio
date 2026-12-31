//! What's called to the band, across the top of this window whatever it
//! shows.

use dioxus::prelude::*;

use crate::screen::Screen;

/// A leaf: the bars left are asked for as often as the levels are, and only
/// the band is drawn again.
#[component]
pub(crate) fn CallBandHere() -> Element {
    let screen: Screen = use_context();
    let watched = screen.clone();
    let call = use_memo(move || {
        let _ = watched.live_beat.read();
        let hub = watched.platform.hub.as_ref()?.borrow();
        call_view::shown(&hub.engine().call_now())
    });
    rsx! {
        call_view::CallBand { call, on_clear: move |()| screen.run_action(call::CallAction::Clear.into()) }
    }
}
