//! The stars of each take lane shown, at the lanes' right edge: pressed, the
//! lane's takes are rated, over the time selection when there is one.

use comping::LaneId;
use dioxus::prelude::*;
use item::Rating;
use track::TrackId;

use crate::arrangement_view::LiveView;

/// A take lane, where it's laid out down the rows.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct StarredLane {
    pub track: TrackId,
    pub lane: LaneId,
    pub top: f32,
    pub height: f32,
    pub rating: Option<Rating>,
}

/// What a press on star `n` of a lane rated `now` rates it: that many, or
/// none where it has just that many (so a double click clears it).
pub(crate) fn pressed(now: Option<Rating>, n: u8) -> u8 {
    if now == Some(Rating::Up(n)) { 0 } else { n }
}

/// Drawn, not a letter: the look's font has no star.
const STAR: &str = "M8 1.8 L9.9 6 L14.4 6.5 L11 9.5 L12 14 L8 11.7 L4 14 L5 9.5 L1.6 6.5 L6.1 6 Z";

/// A lane drawn lower than this has no room for its stars.
const LOW: f32 = 12.0;

/// The stars, over the lanes: a leaf of its own that goes with every move of
/// the view.
#[component]
pub(crate) fn TakeStars(
    lanes: Vec<StarredLane>,
    moved: ReadSignal<u64>,
    live: LiveView,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    /// Too small to press with a finger: a press opens the lane's menu, under
    /// it at this place in the lanes.
    fingers: bool,
    onrate: EventHandler<(TrackId, LaneId, u8)>,
    onopen: EventHandler<(TrackId, LaneId, f64, f64)>,
) -> Element {
    let _ = moved();
    let scale = (live.rows_moved() / live.rows_laid().max(f64::EPSILON)) as f32;
    let (across, down) = live.scrolled();
    let down = down as f32;
    let shown = lanes.into_iter().filter_map(|lane| {
        let (at, tall) = (lane.top * scale - down, lane.height * scale);
        (tall >= LOW && at + tall > 0.0 && at < height).then_some((lane, at, tall))
    });
    let (star, high) = if fingers { (15.0_f32, 30.0_f32) } else { (13.0, 16.0) };
    rsx! {
        div {
            "data-take-stars": "",
            style: "position:absolute; z-index:2; left:{left}px; top:{top}px; width:{width}px; height:{height}px; overflow:hidden; pointer-events:none;",
            for (lane, at, tall) in shown {
                {
                    let high = high.min(tall);
                    let y = at + (tall - high) / 2.0;
                    let (track, id, rating) = (lane.track, lane.lane, lane.rating);
                    let many = match rating { Some(Rating::Up(stars)) => stars, _ => 0 };
                    let title = if rating == Some(Rating::Down) { "Turned down" } else { "Rate this take" };
                    rsx! {
                        div {
                            key: "{track.0}-{id.0}",
                            "data-lane-stars": "{id.0}",
                            "data-stars": "{many}",
                            title,
                            style: "position:absolute; pointer-events:auto; right:4px; top:{y}px; height:{high}px; display:flex; align-items:center; \
                                    padding:0 3px; border-radius:4px; background:rgba(20,22,28,0.72); cursor:default;",
                            onclick: move |_| {
                                if fingers {
                                    onopen.call((track, id, across + f64::from(width), f64::from(y + high + down)));
                                }
                            },
                            for n in 1..=5_u8 {
                                button {
                                    key: "{n}",
                                    "data-star": "{n}",
                                    style: "display:flex; align-items:center; width:{star}px; height:100%; padding:0; border:0; background:transparent; cursor:default;",
                                    onclick: move |evt: MouseEvent| {
                                        if !fingers {
                                            evt.stop_propagation();
                                            onrate.call((track, id, pressed(rating, n)));
                                        }
                                    },
                                    svg { width: "{star}", height: "{star}", view_box: "0 0 16 16", style: "display:block; width:{star}px; height:{star}px;",
                                        path {
                                            d: STAR,
                                            fill: if n <= many { "#ffc94a" } else { "none" },
                                            stroke: if n <= many { "#ffc94a" } else { "#8c9099" },
                                            stroke_width: "1.2",
                                            stroke_linejoin: "round",
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_rates_and_the_one_it_has_clears_it() {
        assert_eq!(pressed(None, 3), 3);
        assert_eq!(pressed(Some(Rating::Up(2)), 4), 4);
        assert_eq!(pressed(Some(Rating::Up(4)), 4), 0);
        assert_eq!(pressed(Some(Rating::Down), 1), 1);
    }
}
