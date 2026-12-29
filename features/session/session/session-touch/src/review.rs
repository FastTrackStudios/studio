//! The host supplies the writer. The frame owns the song and transport.
use comment::{CommentAction, Writer};
use dioxus::prelude::*;
use review_view::{Review, ReviewPage, Shapes};
use transport::TransportAction;

use crate::Touch;

#[component]
pub fn ReviewHere(width: f64, me: ReadSignal<Writer>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<crate::Frame>();
    let playhead = use_memo(move || (frame.scrub)().unwrap_or_else(|| (touch.playhead)()));
    let run = use_callback(move |action: CommentAction| touch.run.call(project::ProjectAction::from(action).into()));
    let go = use_callback(move |seconds| touch.run.call(TransportAction::Seek { seconds }.into()));
    let today = use_callback(|()| {
        let since = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH);
        since.map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
    });
    use_context_provider(|| Review {
        project: touch.project,
        playhead: playhead.into(),
        playing: touch.playing,
        me,
        run,
        go,
        shapes: touch.shapes.map(|s| Shapes {
            of: s.of,
            version: s.version,
        }),
        today,
        rest: None,
    });
    rsx! { ReviewPage { width } }
}
