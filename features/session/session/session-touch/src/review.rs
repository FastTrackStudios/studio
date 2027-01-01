//! The host supplies the writer. The frame owns the song and transport.
use comment::{CommentAction, Writer};
use dioxus::prelude::*;
use mix_wave::Shapes;
use review_view::{Review, ReviewPage};

use crate::Touch;

#[component]
pub fn ReviewHere(width: f64, me: ReadSignal<Writer>, send_mix: Option<Element>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<crate::Frame>();
    let playhead = use_memo(move || frame.at(touch));
    let run = use_callback(move |action: CommentAction| touch.run.call(project::ProjectAction::from(action).into()));
    let go = use_callback(move |seconds| frame.seek(seconds));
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
        shapes: touch.shapes,
        today,
        rest: None,
    });
    rsx! {
        ReviewPage {
            width,
            heading: rsx! { crate::play::Listening {} {send_mix} },
            after: rsx! { crate::play::After {} },
        }
    }
}

/// The same peak store as the arrangement, updated as recordings arrive.
pub fn use_shapes(store: Option<media::PeakStoreRef>, version: ReadSignal<u64>) -> Option<Shapes> {
    let available = store.is_some();
    let of = use_callback(move |id: media::MediaId| store.as_ref().and_then(|store| media::PeakStore::peaks(&**store, id)));
    available.then_some(Shapes { of, version })
}
