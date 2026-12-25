//! The rig screen's Chart: old Signal's gig `ChartView` and `GigFoot`
//! (`apps/signal/desktop/src/gig/shell.rs` in the legacy tree), their frame
//! and CSS as they were, around the chart Session draws
//! (`notation_view::EngravedPage` on `chart_editing::page`, the song's
//! session's chart): read only, the bar playing lit, a press on a bar
//! playing the section there.
//!
//! Its controls, in the foot bar while it holds the middle: PDF / Keyflow,
//! zoom, ▲ ▼ and Fit. PDF stays off: the new library keeps no band PDFs
//! for a song and nothing in the rewrite draws one, so the chart is the
//! Keyflow one.

use dioxus::prelude::*;
use project::ProjectState;
use signal_live_view::tokens::{FONT, INK, INK_2, INK_3, MAIN};

/// How far the chart zooms (old Signal's): out to about three grand-staff
/// systems on a page's width, in to a snippet filling it.
pub const ZOOM_MIN: f64 = 0.4;
pub const ZOOM_MAX: f64 = 3.0;
pub const ZOOM_STEP: f64 = 0.1;
/// A nudge of the bottom bar's ▲ / ▼, px.
pub const NUDGE: f64 = 80.0;

/// A chart's place: its zoom (1 = the page's width) and how far it is moved
/// up, px.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChartPlace {
    pub zoom: f64,
    pub y: f64,
}

impl Default for ChartPlace {
    fn default() -> Self {
        ChartPlace { zoom: 1.0, y: 0.0 }
    }
}

impl ChartPlace {
    /// Zoomed by `by`, kept in [`ZOOM_MIN`]..[`ZOOM_MAX`] (to a tenth).
    #[must_use]
    pub fn zoomed(self, by: f64) -> ChartPlace {
        ChartPlace {
            zoom: (((self.zoom + by) * 10.0).round() / 10.0).clamp(ZOOM_MIN, ZOOM_MAX),
            ..self
        }
    }

    /// Moved up by `by` px (never above its top).
    #[must_use]
    pub fn nudged(self, by: f64) -> ChartPlace {
        ChartPlace {
            y: (self.y + by).max(0.0),
            ..self
        }
    }
}

/// Why a song shows no chart: Session isn't followed (charts come from its
/// project), or the song's session has none.
fn chart_missing_why(followed: bool) -> &'static str {
    if followed {
        "Its session has no Keyflow chart. Write one in Session and it shows here as the song plays."
    } else {
        "Charts come from Session. Follow a Session that has this song open, and its chart shows here."
    }
}

/// The song's chart in `project` (its session's), `title` its song, at
/// `place` across `width` px; `playhead` seconds (negative: none);
/// `on_seek` a bar pressed.
#[component]
pub fn ChartView(
    project: ReadSignal<Option<ProjectState>>,
    title: Option<String>,
    width: f32,
    place: ChartPlace,
    playhead: f64,
    on_seek: EventHandler<f64>,
) -> Element {
    // The title as a signal, so the chart is read again only when the song
    // changes (not each frame the playhead moves).
    let mut title_now = use_signal(|| title.clone());
    if *title_now.peek() != title {
        title_now.set(title.clone());
    }
    let read = use_memo(move || {
        let project = project.read();
        let title = title_now().unwrap_or_default();
        project.as_ref().map(|project| {
            let named = if title.is_empty() {
                chart_editing::UNTITLED
            } else {
                title.as_str()
            };
            (chart_editing::page(project, named), chart_editing::chart_source(project, named))
        })
    });
    let Some(song) = title.clone() else {
        return rsx! {
            div { "data-signal-chart": "none", style: "flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 8px; \
                          background: {MAIN}; color: {INK_2}; font-family: {FONT};",
                span { style: "font-size: 14px;", "Pick a song in Setlist (top left) — its chart opens here." }
            }
        };
    };
    let execute = use_callback(|_: chart::ChartAction| Err::<(), String>("the chart is read here, not edited".to_owned()));
    let chart = read();
    rsx! {
        div {
            "data-signal-chart": "song",
            style: "flex: 1; min-height: 0; position: relative; overflow: hidden; background: {MAIN}; color: {INK}; font-family: {FONT}; touch-action: none;",
            div { style: "position: relative; top: {-place.y:.0}px; padding: 8px 10px;",
                match chart {
                    Some((page, Some(text))) => rsx! {
                        signal_live_view::KeysBack {}
                        notation_view::EngravedPage {
                            reading: true,
                            quiet: true,
                            song: song.clone(),
                            text,
                            page,
                            execute,
                            width: Some(width * place.zoom as f32),
                            playhead,
                            onseek: move |seconds: f64| on_seek.call(seconds),
                        }
                    },
                    _ => rsx! {
                        div { "data-signal-chart": "missing", style: "padding: 96px 24px 0; display: flex; flex-direction: column; align-items: center; gap: 8px; text-align: center;",
                            span { style: "font-size: 17px; font-weight: 650; color: {INK_2};", "{song} has no chart here" }
                            span { style: "max-width: 360px; font-size: 14px; line-height: 1.45; color: {INK_3};", "{chart_missing_why(project.read().is_some())}" }
                        }
                    },
                }
            }
        }
    }
}

/// The chart's controls, in the rig's foot bar: zoom, nudge up and down,
/// and fit (the page's width, at the top). `narrow` (a tablet upright):
/// zoom and fit only, the chart scrolled by hand.
#[component]
pub fn ChartFoot(place: Signal<ChartPlace>, #[props(default)] narrow: bool) -> Element {
    let mut place = place;
    let pct = (place().zoom * 100.0).round();
    let small = "height: 34px; min-width: 34px; padding: 0 8px; flex-shrink: 0; display: flex; align-items: center; justify-content: center; \
                 border: none; border-radius: 6px; background: rgba(255,255,255,0.06); color: #e4e4e7; font-size: 15px; font-weight: 650; cursor: pointer;";
    rsx! {
        div { "data-signal-chart-foot": "", style: "display: flex; align-items: center; gap: 6px; font-family: {FONT};",
            button { style: small, "aria-label": "Zoom out", "data-signal-chart-zoom": "out", onclick: move |_| place.set(place().zoomed(-ZOOM_STEP)), "−" }
            span { "data-signal-chart-zoomed": "{pct}", style: "font-size: 12px; color: {INK_2}; min-width: 40px; text-align: center; font-variant-numeric: tabular-nums;", "{pct}%" }
            button { style: small, "aria-label": "Zoom in", "data-signal-chart-zoom": "in", onclick: move |_| place.set(place().zoomed(ZOOM_STEP)), "+" }
            if !narrow {
                button { style: small, "aria-label": "Chart up", onclick: move |_| place.set(place().nudged(NUDGE)), "▲" }
                button { style: small, "aria-label": "Chart down", onclick: move |_| place.set(place().nudged(-NUDGE)), "▼" }
            }
            button { style: small, "aria-label": "Fit the width", "data-signal-chart-fit": "", onclick: move |_| place.set(ChartPlace::default()), "Fit" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_steps_by_a_tenth_within_its_range_and_fit_goes_home() {
        let place = ChartPlace::default();
        assert_eq!(place.zoomed(ZOOM_STEP).zoom, 1.1);
        assert_eq!(ChartPlace { zoom: 2.95, y: 0.0 }.zoomed(ZOOM_STEP).zoom, ZOOM_MAX);
        assert_eq!(ChartPlace { zoom: 0.4, y: 0.0 }.zoomed(-ZOOM_STEP).zoom, ZOOM_MIN);
        assert_eq!(place.nudged(NUDGE).y, NUDGE);
        assert_eq!(place.nudged(-NUDGE).y, 0.0, "never above its top");
    }
}
