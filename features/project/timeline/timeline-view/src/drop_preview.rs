//! What's dragged in from outside the lanes, drawn where it would land: its
//! name and start on its track or under the last one, as long as it plays,
//! or why the song won't take it.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use theme::current::use_look;
use timeline_view_model::dropping::{Dropping, Held, Landing, preview};
use track::TrackId;

use crate::arrangement_view::{Locate, ProjectProp};

/// Where in the lanes a window point is, by which closure says so.
#[derive(Clone)]
pub(crate) struct Locates(pub Locate);

impl PartialEq for Locates {
    fn eq(&self, other: &Locates) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// The lanes as they're laid out: what a landing is placed by.
#[derive(Clone, PartialEq)]
pub(crate) struct Place {
    pub project: ProjectProp,
    pub locate: Locates,
    /// Each row's track (none for an envelope lane), top and height.
    pub rows: Vec<(Option<TrackId>, f32, f32)>,
    /// How far the lanes are scrolled now, across and down.
    pub scrolled: Rc<Cell<(f64, f64)>>,
    pub pixels_per_second: f64,
    /// The lanes' left edge and top in the view.
    pub left: f64,
    pub top: f64,
    /// How tall a track made by the drop would be.
    pub new_row: f64,
}

/// One landing in the view, px.
#[derive(Debug, Clone, PartialEq)]
struct Ghost {
    words: String,
    new_track: bool,
    /// Left, top, width (none: not known, the rest of the lane) and height.
    at: (f64, f64),
    width: Option<f64>,
    height: f64,
}

impl Place {
    fn ghosts(&self, landings: &[Landing], everywhere: bool) -> Vec<Ghost> {
        let (across, down) = self.scrolled.get();
        let foot = self.rows.iter().map(|(_, top, height)| f64::from(top + height)).fold(0.0, f64::max);
        let mut made = 0.0;
        landings
            .iter()
            .filter_map(|landing| {
                let row = |track| self.rows.iter().find(|(on, _, _)| *on == Some(track));
                let (top, height) = match landing.track {
                    Some(track) => row(track).map(|(_, top, height)| (f64::from(*top), f64::from(*height)))?,
                    None => {
                        made += 1.0;
                        (foot + (made - 1.0) * (self.new_row + 1.0), self.new_row)
                    }
                };
                let bar = self.project.0.tempo.bar_at(time::Seconds(landing.start));
                Some(Ghost {
                    words: if everywhere {
                        landing.name.clone()
                    } else {
                        format!("{} · {}.{}", landing.name, bar.bar, bar.beat)
                    },
                    new_track: landing.track.is_none(),
                    at: (
                        if everywhere {
                            0.0
                        } else {
                            landing.start * self.pixels_per_second - across
                        },
                        top - down,
                    ),
                    width: landing.length.map(|length| (length * self.pixels_per_second).max(2.0)),
                    height,
                })
            })
            .collect()
    }
}

/// What the pointer drags in, from here (`dropping`) or another panel
/// (`outside`): a leaf of its own, as the pointer moves.
#[component]
pub(crate) fn DropPreview(
    dropping: ReadSignal<Option<Dropping>>,
    outside: Option<ReadSignal<Option<Dropping>>>,
    moved: ReadSignal<u64>,
    place: Place,
) -> Element {
    let look = use_look();
    let _ = moved();
    let Some(Dropping { held, at }) = dropping().or_else(|| outside.and_then(|outside| outside())) else {
        return rsx! {};
    };
    let everywhere = matches!(held, Held::Template { .. });
    let located = (place.locate.0)(at.0, at.1).map(|(at, _)| at);
    // A template goes in below the last track, wherever it's let go.
    let Some(over) = located.or_else(|| {
        everywhere.then_some(timeline_view_model::gesture::PointerAt {
            seconds: 0.0,
            track: None,
            across: 0.0,
        })
    }) else {
        return rsx! {};
    };
    let shown = preview(&place.project.0, &held, over);
    let refused = shown.refused.as_ref().map(ToString::to_string);
    let colour = if refused.is_some() {
        "#ff5a52".to_owned()
    } else {
        look.chrome.accent.css()
    };
    let ghosts = place.ghosts(&shown.landings, everywhere);
    rsx! {
        div {
            "data-drop-preview": if refused.is_some() { "refused" } else { "lands" },
            style: "position:absolute; left:{place.left}px; top:{place.top}px; right:0; bottom:0; overflow:hidden; pointer-events:none; font-size:12px; line-height:16px;",
            for (index, ghost) in ghosts.into_iter().enumerate() {
                div {
                    key: "{index}",
                    "data-drop-landing": if ghost.new_track { "new" } else { "track" },
                    style: "position:absolute; left:{ghost.at.0}px; top:{ghost.at.1}px; height:{ghost.height}px; box-sizing:border-box; border-left:2px solid {colour}; white-space:nowrap;",
                    div {
                        style: match ghost.width {
                            Some(width) => format!("position:absolute; left:0; top:0; width:{width}px; height:100%; background:{colour}; opacity:0.28;"),
                            None => format!("position:absolute; left:0; top:0; width:100%; height:100%; background:{colour}; opacity:0.28;"),
                        },
                    }
                    span {
                        style: "position:relative; display:block; margin:4px; padding:2px 6px; border-radius:4px; background:#1d1e22; color:#f2f3f5;",
                        if index == 0 && let Some(why) = &refused {
                            span { "data-drop-refused": "", style: "color:{colour};", "{why}" }
                        } else {
                            if ghost.new_track { b { style: "color:{colour}; font-weight:600; margin-right:6px;", "New track" } }
                            "{ghost.words}"
                        }
                    }
                }
            }
        }
    }
}
