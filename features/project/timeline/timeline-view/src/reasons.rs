//! Why a best comp chose the take each phrase has: a chip at the phrase's
//! start on the group's row, and all there is to say of it once pressed.

use comping::PhraseReason;
use dioxus::prelude::*;
use timeline_view_model::comp_reasons::{called, chip, marks, why};
use track::TrackId;

use crate::arrangement_view::LiveView;
use crate::presence::Lanes;

/// The group a best comp was made of, and why each phrase has its take.
pub type Reasons = Option<(TrackId, Vec<PhraseReason>)>;

/// A phrase narrower than this has room for its take's number alone.
const NARROW: f32 = 84.0;

/// The chips, over the lanes (`left`, `top`, `width` and `height`): a leaf of
/// its own that goes with every move of the view.
#[component]
pub(crate) fn ReasonChips(
    reasons: ReadSignal<Reasons>,
    moved: ReadSignal<u64>,
    live: LiveView,
    lanes: Lanes,
    /// The tracks with take lanes under them, and how many.
    open: Vec<(TrackId, usize)>,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    /// A finger's targets, not a pointer's.
    fingers: bool,
    /// They're put away.
    shut: EventHandler<()>,
) -> Element {
    // The phrase whose chip is open, by its start: the list can lose others.
    let mut pressed = use_signal(|| None::<f64>);
    let _ = moved();
    let reasons = reasons.read();
    let Some((group, reasons)) = reasons.as_ref() else {
        return rsx! {};
    };
    let Some((row, tall)) = lanes.row(*group) else { return rsx! {} };
    let scale = (live.rows_moved() / live.rows_laid().max(f64::EPSILON)) as f32;
    let (across, down) = live.scrolled();
    let row = row * scale - down as f32;
    let x = |seconds: f64| (seconds * f64::from(lanes.pixels_per_second) - across) as f32;
    let (high, size) = if fingers { (32.0, 14) } else { (18.0, 11) };
    // Of what plays, over its take lanes: those have their stars.
    let under = open.iter().find(|(track, _)| track == group).map_or(0, |(_, count)| *count);
    let head = timeline_view_model::drag::lane_stack(f64::from(tall * scale), under).0 as f32;
    let foot = row + (head - high - 3.0).max(0.0);
    let shown = reasons
        .iter()
        .filter(|reason| x(reason.stretch.end) > 0.0 && x(reason.stretch.start) < width);
    let opened = pressed()
        .and_then(|at| reasons.iter().find(|reason| reason.stretch.start == at))
        .cloned();
    rsx! {
        div {
            "data-comp-reasons": "",
            style: "position:absolute; z-index:2; left:{left}px; top:{top}px; width:{width}px; height:{height}px; overflow:hidden; pointer-events:none;",
            for reason in shown {
                {
                    let start = reason.stretch.start;
                    let (from, to) = (x(start).max(0.0), x(reason.stretch.end));
                    let room = (to - from - 2.0).max(0.0);
                    let text = if room < NARROW { reason.take.0.clone() } else { chip(reason) };
                    rsx! {
                        button {
                            key: "{start}",
                            "data-comp-reason": "{start}",
                            title: "{why(reason)}",
                            style: "position:absolute; pointer-events:auto; left:{from}px; top:{foot}px; height:{high}px; max-width:{room}px; box-sizing:border-box; \
                                    padding:0 6px; border:0; border-radius:4px; overflow:hidden; white-space:nowrap; text-overflow:ellipsis; \
                                    font-size:{size}px; background:rgba(20,22,28,0.86); color:#e8e9ec; cursor:default;",
                            onclick: move |_| pressed.set((pressed() != Some(start)).then_some(start)),
                            "{text}"
                        }
                    }
                }
            }
            if let Some(reason) = opened {
                {
                    let card = 230.0_f32.min(width);
                    let from = x(reason.stretch.start).clamp(0.0, (width - card).max(0.0));
                    // Under the chip, or over it where there's no room under.
                    let under = foot + high + 4.0;
                    let at = if under + 96.0 < height { format!("top:{under}px") } else { format!("bottom:{}px", height - foot + 4.0) };
                    rsx! {
                        div {
                            "data-comp-reason-card": "",
                            style: "position:absolute; pointer-events:auto; left:{from}px; {at}; width:{card}px; box-sizing:border-box; padding:8px 10px; \
                                    border-radius:6px; border:1px solid #34363c; background:#1d1e22; color:#e8e9ec; font-size:12px; line-height:18px; \
                                    box-shadow:0 4px 14px rgba(0,0,0,0.45);",
                            div { style: "font-weight:600;", "{called(&reason.take)}" }
                            div { "{why(&reason)}" }
                            div { "{marks(&reason.marks)}" }
                            if let Some(next) = &reason.next {
                                div { style: "color:#a3a9b5;", "{called(&next.take)}: {marks(&next.marks)}" }
                            }
                            button {
                                "data-comp-reasons-shut": "",
                                style: "margin-top:4px; padding:4px 8px; border:0; border-radius:4px; background:#2a2d35; color:inherit; font:inherit; cursor:default;",
                                onclick: move |_| {
                                    pressed.set(None);
                                    shut.call(());
                                },
                                "Hide reasons"
                            }
                        }
                    }
                }
            }
        }
    }
}
