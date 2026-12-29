//! The strip over a wide page's views of a song, for the page has no
//! window's title strip: the transport, the song's bar, and at its end what
//! the page puts there (the line to the song's computer, or this one's mode).

use dioxus::prelude::*;

/// How high [`Strip`] is.
pub const STRIP_PX: u32 = 56;

/// The transport, the song's `title`, `progress` (its bar) and `children`. The
/// space bar plays and stops.
#[component]
pub fn Strip(
    title: String,
    project: ReadSignal<project::ProjectState>,
    playhead: ReadSignal<f32>,
    playing: bool,
    progress: Element,
    on_play: Callback<()>,
    on_seek: EventHandler<f64>,
    children: Element,
) -> Element {
    crate::browser::use_space(on_play);
    let song = use_memo(move || progress_view_model::song(&project.read()));
    let at = move || f64::from(*playhead.peek());
    let presses = app_frame::transport::Presses {
        back: EventHandler::new(move |()| on_seek.call(progress_view_model::back(&song.peek(), at()))),
        play: EventHandler::new(move |()| on_play.call(())),
        stop: EventHandler::new(move |()| {
            if playing {
                on_play.call(());
            }
        }),
        record: None,
        forward: EventHandler::new(move |()| {
            if let Some(next) = progress_view_model::forward(&song.peek(), at()) {
                on_seek.call(next);
            }
        }),
    };
    let shown = app_frame::transport::Shown {
        playing,
        ..Default::default()
    };
    // Over the views' own bars: the mode's settings hang down past them.
    rsx! {
        div { "data-strip": "", style: "position:absolute; inset:0 0 auto 0; z-index:30; height:{STRIP_PX}px; box-sizing:border-box; display:flex; align-items:center; gap:16px; padding:0 16px; background:#0b0c0f; border-bottom:1px solid #1c1c21;",
            app_frame::transport::TransportPill { shown, presses }
            if !title.is_empty() {
                div { "data-strip-title": "", style: "flex:0 1 auto; min-width:72px; max-width:220px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:var(--ink); font:700 16px var(--font);", "{title}" }
            }
            div { style: "flex:1; min-width:0;", {progress} }
            div { style: "flex:none;", {children} }
        }
    }
}
