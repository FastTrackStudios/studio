//! The page in the phone's frame, over the song that frame's pages share.

use comment::{CommentAction, Writer};
use dioxus::prelude::*;
use project::ProjectAction;
use session_touch::{Frame, Touch};

use crate::{Review, ReviewPage, Shapes};

/// Review as the frame's own page (its slot), `width` logical px wide: over
/// [`Touch`] and [`Frame`] (in context), written by `me` at `today`,
/// milliseconds since 1970.
#[component]
pub fn ReviewThumb(width: f64, me: ReadSignal<Writer>, today: Callback<(), u64>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    // A finger along the song's sections moves the wave too.
    let playhead = use_memo(move || frame.scrub().unwrap_or_else(|| (touch.playhead)()));
    let run = use_callback(move |action: CommentAction| touch.run.call(ProjectAction::from(action).into()));
    let go = use_callback(move |seconds: f64| frame.seek(seconds));
    use_context_provider(|| Review {
        project: touch.project,
        playhead: playhead.into(),
        playing: touch.playing,
        me,
        run,
        go,
        shapes: touch.shapes.map(|shapes| Shapes {
            of: shapes.of,
            version: shapes.version,
        }),
        today,
        rest: None,
    });
    rsx! {
        ReviewPage { width }
    }
}
