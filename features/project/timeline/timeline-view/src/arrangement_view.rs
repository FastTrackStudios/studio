//! The arrangement view — ruler, lanes, items — drawn native.
//!
//! The third panel of the main window, beside `components::tcp` and above
//! `components::mixer`, built the same way: explicit inline layout on the
//! theme's tokens, no stylesheet assumed, no WALTER, no bitmaps. The lanes
//! share the TCP's row pitch — [`geometry::tcp::ROW_H`] plus its divider —
//! so a row in one panel is the same row in the other, which is the whole
//! contract between them.
//!
//! # What Blitz allows here
//!
//! Checked against blitz.is/status/css before this was built: flexbox and
//! absolute positioning are solid, `overflow:scroll` works but `auto` does
//! not, and there is no `position:sticky` — so the ruler is a sibling of
//! the lane area rather than a sticky header, and scrolling is deferred
//! until the panel needs it (the preview draws a window, not a viewport).

use std::{cell::Cell, collections::HashMap, rc::Rc};

use crate::art::geometry::tcp::ROW_W;
use crate::tcp::{EnvcpRow, TrackRow};
use crate::toolbars::{ModeDropdown, ModeOption, RightToolbar, ToolbarAction, TopToolbar};
use crate::prelude::*;
use ::theme::{current::use_look, look::Look};
use mixer_view::controls::{use_strips, use_track_store};
use mixer_view_model::Strip as Track;
use project::ProjectState;
use timeline::Timeline;
use timeline_view_model::{song_lanes, 
    AutomationItemView, Edit, EnvelopeLaneView, EnvelopePreview, ItemPreview, ItemRow as Item, NotePreview,
    Refusal, gesture,
};

// What an item shows of its content (`ItemPreview`, `NotePreview`), an
// envelope's points (`EnvelopePreview`), an envelope in its own lane
// (`EnvelopeLaneView`) and an automation item (`AutomationItemView`) are
// the view model's (`timeline_view_model`), built there from the
// contracts. An audio item's waveform is drawn from its media's peaks
// (`Waves`, the host's peak store), through the view model's `waveform`.

/// Where waveforms come from: the media's peaks, and a count that moves
/// when new ones are held (the host sets it from `PeakStore::version`).
/// Provided as context by the host; without it, items draw plain blocks.
#[derive(Clone)]
pub struct Waves {
    pub store: media::PeakStoreRef,
    pub version: ReadSignal<u64>,
    /// Whether each item's media is here: an offline item is drawn so.
    pub media: Option<media::MediaStoreRef>,
}

/// How often the arrangement's parts rendered, counted by the parts
/// (provided as context by a host that watches). Not reactive state:
/// counting a render must not cause one.
#[derive(Debug, Default)]
pub struct Renders {
    /// Waveform paths built: one per item whose peaks or zoom bucket changed.
    pub waveforms: Cell<u32>,
}

impl Renders {
    /// Every count, by name.
    pub fn all(&self) -> Vec<(&'static str, u32)> {
        vec![("waveform", self.waveforms.get())]
    }
}

/// An envelope's colour, from the look's lane tokens: `lane.volume`,
/// `lane.pan` (pan and width), `lane.other`. (Old `EnvelopePreview::colour`.)
fn envelope_colour(envelope: &EnvelopePreview, look: &Look) -> crate::theme::Color {
    let name = envelope.name.to_ascii_lowercase();
    art(if name.contains("volume") {
        look.lanes.volume
    } else if name.contains("pan") || name.contains("width") {
        look.lanes.pan
    } else {
        look.lanes.other
    })
}

/// Text on `ground`: the look's brightest ink or its deepest surface,
/// whichever reads better on it.
fn ink_on(look: &Look, ground: ::theme::Color) -> String {
    let (light, dark) = (look.chrome.text_bright, look.chrome.surface_deep);
    if light.contrast(ground) >= dark.contrast(ground) { light.css() } else { dark.css() }
}

/// A project colour (`0xRRGGBB`) as a look colour.
fn rgb(c: u32) -> ::theme::Color {
    ::theme::Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

/// A look colour as the art's colour type.
fn art(c: ::theme::Color) -> crate::theme::Color {
    crate::theme::Color::rgba(c.r, c.g, c.b, c.a)
}

/// A row in the arrange's vertical layout — a track's lane or one of its
/// envelope lanes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ArrangeRowKind {
    Track(usize),
    /// `lane` indexes into the track's `EnvelopeLaneView` list.
    EnvelopeLane {
        track: usize,
        lane: usize,
    },
}

/// The arrange's vertical plan: every row with its top and height, tracks
/// interleaved with their envelope lanes.
///
/// **This is the alignment contract between the arrange and the TCP
/// column**, extended from "same pitch" to "same plan": both sides walk
/// this list, so an envelope lane's envcp row is exactly as tall as the
/// lane it controls, the way REAPER ties `envcp` height to the lane.
pub fn plan_rows(
    tracks: &[Track],
    lanes: &HashMap<String, Vec<EnvelopeLaneView>>,
    row_h: f32,
) -> Vec<(ArrangeRowKind, f32, f32)> {
    let mut out = Vec::new();
    let mut top = 0.0f32;
    for (i, track) in tracks.iter().enumerate() {
        out.push((ArrangeRowKind::Track(i), top, row_h));
        top += row_h + 1.0;
        if let Some(track_lanes) = lanes.get(&track.guid) {
            for (l, lane) in track_lanes.iter().enumerate() {
                let h = lane.height.max(ENVELOPE_LANE_MIN_H);
                out.push((ArrangeRowKind::EnvelopeLane { track: i, lane: l }, top, h));
                top += h + 1.0;
            }
        }
    }
    out
}

/// Each track's REAPER-style folder indent — one entry per `tracks[i]`.
///
/// `Track::folder_depth` is REAPER's raw delta encoding: positive N on a
/// track means "this track opens N folder level(s), starting with the
/// NEXT track"; negative N means "this closes N level(s) after this
/// track". A track's OWN indent is the running depth *before* its delta
/// applies — a folder-start track sits at its parent's depth, and its
/// children (the following tracks, until the levels it opened are
/// closed) sit one level deeper. Kept as a side table rather than folded
/// into `plan_rows`'s tuple shape, to avoid rippling into its two
/// existing consumers (this file's TCP column, `main_window.rs`'s).
pub fn folder_depths(tracks: &[Track]) -> Vec<u32> {
    let mut depths = Vec::with_capacity(tracks.len());
    let mut depth: i32 = 0;
    for track in tracks {
        depths.push(depth.max(0) as u32);
        depth += track.folder_depth;
    }
    depths
}

/// `envcp_min_height` from the theme — the floor a lane cannot resize
/// below (the view model's, which the resize gesture clamps to).
pub const ENVELOPE_LANE_MIN_H: f32 = timeline_view_model::ENVELOPE_LANE_MIN_H;

/// The ruler's band, above the lanes.
const RULER_H: f32 = 26.0;

/// The markers/regions band, directly below the ruler — REAPER's own
/// marker/region lane. Only rendered in `ArrangementView`'s live,
/// unified-scroll layout (see its module doc); `ArrangePreview`'s
/// screenshot path doesn't have live marker/region data to show.
const MARKER_BAND_H: f32 = 20.0;
/// The bands under the ruler: regions, markers, tempo, key, chords.
const BANDS: f32 = 5.0;

/// One second of timeline, in pixels, at the default zoom.
///
/// Chosen so a 4/4 bar at 120 BPM is 80px — items read at a glance and an
/// eight-bar loop fits a small window. Zoom is a prop; this is its seed.
const PX_PER_SECOND: f32 = 40.0;

/// The arrange area for a caller that has the data in hand.
///
/// Pure, like `ChannelStripPreview` and `TrackRow`: tracks and items in,
/// markup out, no backend, no context — so a test, a screenshot or the
/// main-window composition can draw it without a DAW attached.
/// [`ArrangementView`] is the live wrapper.
#[component]
pub fn ArrangePreview(
    tracks: Vec<Track>,
    #[props(default)] items: Vec<Item>,
    /// Item content previews, by item guid. An item with no entry draws
    /// its plain block — previews arrive as they are fetched.
    #[props(default)]
    previews: HashMap<String, ItemPreview>,
    /// Visible envelopes, by track guid, drawn over the lane the way
    /// REAPER overlays them.
    #[props(default)]
    envelopes: HashMap<String, Vec<EnvelopePreview>>,
    /// Envelopes in their **own lanes** under the track, by track guid —
    /// where FX parameter automation and automation items live. Heights
    /// come with the data; [`plan_rows`] turns them into the vertical
    /// plan both this panel and the TCP column walk.
    #[props(default)]
    env_lanes: HashMap<String, Vec<EnvelopeLaneView>>,
    /// Disable when a host owns the viewport. This keeps the ruler and
    /// lanes in the host's coordinate system without nested scroll areas.
    #[props(default = true)]
    scrollable: bool,
    /// What the host can actually see, in canvas coordinates:
    /// `(left, top, width, height)`, where the canvas' origin is the
    /// first lane's top-left. Rows, items and grid lines outside it plus
    /// an overscan margin are not mounted at all.
    ///
    /// Only a host that owns the scroll can know this, so it is opt-in:
    /// without it the canvas mounts everything, which is what a
    /// screenshot of a whole arrangement wants. A host that supplies it
    /// must keep it live — a stale window culls away what the user just
    /// scrolled to.
    #[props(default)]
    viewport: Option<(f32, f32, f32, f32)>,
    width: f32,
    height: f32,
    /// Zoom, as pixels per second of timeline.
    #[props(default = PX_PER_SECOND)]
    pixels_per_second: f32,
    /// The tempo the ruler's bars are spaced by. One number for now — a
    /// tempo *map* changes the arithmetic from a stride to a walk, and
    /// nothing here draws tempo changes yet.
    #[props(default = 120.0)]
    bpm: f64,
    /// The lane pitch. Defaults to the TCP's row so the two panels line
    /// up; the caller that draws taller rows passes what it drew.
    #[props(default = crate::art::geometry::tcp::ROW_H)]
    row_h: f32,
    /// A lane was dragged to a new height: `(track guid, lane index,
    /// height)`. `None` makes the lanes fixed, which is what a
    /// screenshot wants.
    #[props(default)]
    on_lane_resize: Option<EventHandler<(String, usize, f32)>>,
    /// Playback cursor, in seconds — a `Signal`, not a plain `f32`, and
    /// read ONLY inside the small `PositionCursor` leaf this renders,
    /// never here. A live position tick lands at ~30Hz; if this
    /// component's own body read the value (to pass a plain `f32` down),
    /// Dioxus would re-run this ENTIRE render — every track row, every
    /// bar/beat line, every item — 30 times a second, which is exactly
    /// what made the arrange view unusably slow. Pushing the read down to
    /// a component that renders nothing but a 1px div means only that
    /// div's own tiny render re-runs on each tick.
    play_position: ReadSignal<f32>,
    /// Edit cursor, in seconds — independent of the playhead while
    /// transport runs. Same reasoning as `play_position`.
    edit_position: ReadSignal<f32>,
    /// Fired with `(scroll_left, scroll_top)` on every scroll of the
    /// lanes area — `ArrangementView` mirrors the vertical component into
    /// the TCP column, which lives outside this component and has no
    /// other way to stay lined up with the lanes as they scroll.
    #[props(default)]
    on_scroll: Option<EventHandler<(f32, f32)>>,
) -> Element {
    // Every colour from the window's look (`arrange.*`, `ruler.*`,
    // `grid.*`, the cursors).
    let look = use_look();
    let ground = look.arrange.ground.css();
    let ruler_bg = look.ruler.ground.css();
    let ruler_ink = look.ruler.ink_dim.css();
    let rule = look.ruler.rule.css();
    let bar_line = look.arrange.grid_bar.css();
    let beat_line = look.arrange.grid_beat.css();
    let lane_rule = look.arrange.divider.css();
    let edit_cursor_colour = look.arrange.edit_cursor.css();
    let play_cursor_colour = look.arrange.playhead.css();

    // The lanes area is a REAL scrollable region (native `overflow:scroll`
    // — always-visible scrollbars, per the module doc: Blitz supports
    // `scroll`, not `auto`, and this is what the user actually asked for
    // — a fixed-size "camera" with visible bars showing there's more to
    // scroll to, not the box itself growing to fit the content). The
    // ruler has no scrollbar of its own; it mirrors the lanes' `onscroll`
    // via `scroll_x` the same way `on_scroll` lets `ArrangementView`
    // mirror it into the TCP column, which lives outside this component
    // entirely and has no other way to stay lined up with the lanes.
    let mut scroll_x = use_signal(|| 0.0f32);

    // 4/4 until the tempo map is wired; the ruler numbers measures.
    let bar_secs = 240.0 / bpm.max(1.0);
    let bar_px = bar_secs as f32 * pixels_per_second;
    // Beat lines only when they have room to be lines rather than moiré.
    let beat_px = bar_px / 4.0;
    let draw_beats = beat_px >= 12.0;

    let lanes_h = height - RULER_H;

    // The vertical plan: tracks interleaved with their envelope lanes.
    let plan = plan_rows(&tracks, &env_lanes, row_h);
    let track_top = |i: usize| -> f32 {
        plan.iter()
            .find(|(k, _, _)| *k == ArrangeRowKind::Track(i))
            .map(|(_, top, _)| *top)
            .unwrap_or(i as f32 * (row_h + 1.0))
    };

    // The full scrollable canvas — NOT the viewport. Wide enough to cover
    // every item plus a screen's worth of run-off room to scroll into
    // (REAPER always leaves some blank timeline past the last item), and
    // never narrower than the viewport itself so an empty/short project
    // doesn't render a canvas smaller than its own window.
    let content_secs = items
        .iter()
        .map(|it| it.position.as_seconds() as f32 + it.length.as_seconds() as f32)
        .fold(0.0f32, f32::max)
        + width / pixels_per_second.max(1.0);
    let content_w = if scrollable {
        (content_secs * pixels_per_second).max(width)
    } else {
        width
    };
    let overflow = if scrollable { "scroll" } else { "visible" };
    let content_h = plan
        .iter()
        .map(|(_, top, h)| top + h)
        .fold(0.0f32, f32::max)
        .max(lanes_h);
    let bars = (content_w / bar_px).ceil() as usize + 1;
    // Which of those bars the host can actually see. Without a viewport
    // the whole ruler is drawn, which is what a screenshot of a whole
    // arrangement wants.
    const RULER_OVERSCAN: f32 = 320.0;
    let ruler_range = match viewport {
        Some((x, _, w, _)) if bar_px > 0.0 => {
            let lo = ((x - RULER_OVERSCAN) / bar_px).floor().max(0.0) as usize;
            let hi = ((x + w.max(0.0) + RULER_OVERSCAN) / bar_px).ceil().max(0.0) as usize;
            lo..hi.min(bars)
        }
        _ => 0..bars,
    };

    rsx! {
        div {
            style: "position:relative; width:{width}px; height:{height}px; \
                    background:{ground}; overflow:hidden; \
                    display:flex; flex-direction:column;",

            // ── The ruler ── no scrollbar of its own; mirrors the lanes'
            // real horizontal scroll via `scroll_x`.
            div {
                style: "position:relative; height:{RULER_H}px; flex:0 0 auto; \
                        background:{ruler_bg}; border-bottom:1px solid {rule}; \
                        overflow:hidden;",
                div {
                    style: "position:relative; transform:translateX(-{scroll_x()}px);",
                    // Only the bars in view get a number.
                    //
                    // This ran the whole song — ninety-odd numbered nodes
                    // for a three-minute take, all of them off screen but
                    // all of them real. Each carries text, so a zoom
                    // moved every one and had its label shaped again:
                    // measured, the ruler was most of the six
                    // milliseconds a zoom frame spent building inline
                    // layout. The lanes below have been culled to the
                    // viewport since they were first hosted; the ruler
                    // over them was simply missed.
                    for bar in (0..bars).filter(|bar| ruler_range.contains(bar)) {
                        div {
                            key: "r{bar}",
                            style: "position:absolute; left:{bar as f32 * bar_px}px; top:0; \
                                    height:{RULER_H}px; border-left:1px solid {bar_line}; \
                                    padding-left:4px; font-size:9px; \
                                    line-height:{RULER_H}px; color:{ruler_ink}; \
                                    font-family:Fira Sans, DejaVu Sans, sans-serif;",
                            "{bar + 1}"
                        }
                    }
                }
            }

            // ── The lanes ── the real scrollable "camera": fixed at
            // `{width}x{lanes_h}`, `overflow:scroll` so both bars are
            // always visible (Blitz supports `scroll`, not `auto` — see
            // the module doc — which suits this anyway: the user wants
            // the scrollbars to show there's more to see, not to hide
            // until needed). The inner canvas below is what actually
            // grows with content; this viewport never does.
            div {
                style: "position:relative; flex:1 1 0; min-height:0; \
                        overflow:{overflow}; cursor:default;",
                onscroll: move |evt: ScrollEvent| {
                    let x = evt.scroll_left() as f32;
                    let y = evt.scroll_top() as f32;
                    scroll_x.set(x);
                    if let Some(cb) = on_scroll {
                        cb.call((x, y));
                    }
                },
                ArrangeCanvas {
                    tracks: tracks.clone(),
                    items: items.clone(),
                    previews: previews.clone(),
                    envelopes: envelopes.clone(),
                    env_lanes: env_lanes.clone(),
                    viewport,
                    width: content_w,
                    height: content_h,
                    pixels_per_second,
                    row_h,
                    bar_px,
                    beat_px,
                    draw_beats,
                    bars,
                    on_lane_resize,
                    play_position,
                    edit_position,
                }
            }
        }
    }
}

/// A single 1px cursor line, positioned from a `ReadSignal` it reads
/// itself — see `ArrangePreview`'s `play_position` doc for why. Reading
/// the signal HERE, in a component whose entire render is this one div,
/// means a ~30Hz position tick re-renders only this, not the arrange
/// view's whole track/item/bar tree.
#[component]
fn PositionCursor(
    position: ReadSignal<f32>,
    pixels_per_second: f32,
    height: f32,
    colour: String,
) -> Element {
    rsx! {
        div {
            style: "position:absolute; top:0; left:{position() * pixels_per_second}px; \
                    width:1px; height:{height}px; background:{colour}; \
                    pointer-events:none;",
        }
    }
}

/// The arrange lanes' actual content — grid, per-track tint, items,
/// envelopes, envelope lanes, cursors — sized to the full scrollable
/// canvas (`width`/`height` here are the CONTENT size, not a viewport).
/// Extracted so both `ArrangePreview`'s own scroll box (screenshots) and
/// `ArrangementView`'s unified TCP+lanes scroll surface (its module doc
/// explains why there's only one scroll there, not two kept in sync) can
/// render identical content without duplicating this.
#[component]
fn ArrangeCanvas(
    tracks: Vec<Track>,
    #[props(default)] items: Vec<Item>,
    #[props(default)] previews: HashMap<String, ItemPreview>,
    #[props(default)] envelopes: HashMap<String, Vec<EnvelopePreview>>,
    #[props(default)] env_lanes: HashMap<String, Vec<EnvelopeLaneView>>,
    /// The visible window in canvas coordinates — see
    /// [`ArrangePreview`]'s prop of the same name. `None` mounts the
    /// whole canvas.
    #[props(default)]
    viewport: Option<(f32, f32, f32, f32)>,
    /// The content canvas size — NOT a viewport; the caller already
    /// worked out how much timeline/track space there is to draw.
    width: f32,
    height: f32,
    #[props(default = PX_PER_SECOND)] pixels_per_second: f32,
    #[props(default = crate::art::geometry::tcp::ROW_H)] row_h: f32,
    bar_px: f32,
    beat_px: f32,
    draw_beats: bool,
    bars: usize,
    #[props(default)] on_lane_resize: Option<EventHandler<(String, usize, f32)>>,
    /// A press on an envelope lane: where, and whether it adds a point.
    #[props(default)] on_envelope_press: Option<EventHandler<EnvelopePress>>,
    play_position: ReadSignal<f32>,
    edit_position: ReadSignal<f32>,
    /// Fired with an item's guid on plain click (select), or with `None`
    /// on a click that hit empty lane space (deselect all) — REAPER's
    /// `MM_CTX_ITEMLOWER_CLK` / `MM_CTX_TRACK_CLK` defaults.
    #[props(default)]
    on_item_click: Option<EventHandler<(Option<String>, bool)>>,
    /// Items someone else has selected, by guid, with their colour.
    #[props(default)]
    outlined: Vec<(String, u16)>,
    /// Tracks whose lanes are shown, by guid: how many lanes, and the
    /// comp's areas as (lane index, start, end) seconds.
    #[props(default)]
    lane_bands: Vec<LaneBand>,
) -> Element {
    let look = use_look();
    let bar_line = look.arrange.grid_bar.css();
    let beat_line = look.arrange.grid_beat.css();
    let lane_rule = look.arrange.divider.css();
    let edit_cursor_colour = look.arrange.edit_cursor.css();
    let play_cursor_colour = look.arrange.playhead.css();

    let content_w = width;
    let content_h = height;
    let plan = plan_rows(&tracks, &env_lanes, row_h);
    // One pass over the plan, not a linear search per lookup: culling
    // asks for a track's top once per item, and a scan there turned the
    // canvas into `items × rows` work every frame.
    let tops: Vec<f32> = (0..tracks.len())
        .map(|i| {
            plan.iter()
                .find(|(k, _, _)| *k == ArrangeRowKind::Track(i))
                .map(|(_, top, _)| *top)
                .unwrap_or(i as f32 * (row_h + 1.0))
        })
        .collect();
    let track_top = |i: usize| -> f32 { tops[i] };

    // ── What is actually on screen ──
    //
    // A whole song at readable zoom is a canvas many screens wide and
    // several tall, and every node in it costs a style/layout resolve on
    // every frame — including frames that only scrolled. So the canvas
    // mounts the window plus a margin and nothing else. The margin is
    // what keeps a scroll from showing bare ground for a frame; it is
    // in canvas pixels, not rows, because both axes scroll.
    const OVERSCAN: f32 = 320.0;
    // Vertically the margin is bigger, because the host tells this canvas
    // about vertical movement far less often than horizontal: a timeline
    // re-render is expensive and a vertical scroll does not change any of
    // the horizontal layout, so the host commits that axis a screenful at
    // a time. The overscan is what covers the drift in between, and must
    // stay ahead of the host's step (`COMMIT_TIMELINE_Y`).
    const OVERSCAN_Y: f32 = 560.0;
    let cull = viewport.map(|(x, y, w, h)| {
        (
            x - OVERSCAN,
            y - OVERSCAN_Y,
            x + w.max(0.0) + OVERSCAN,
            y + h.max(0.0) + OVERSCAN_Y,
        )
    });
    let across =
        |left: f32, right: f32| cull.is_none_or(|(x0, _, x1, _)| right >= x0 && left <= x1);
    let down = |top: f32, bottom: f32| cull.is_none_or(|(_, y0, _, y1)| bottom >= y0 && top <= y1);
    // The grid is a line per bar over the whole width, so it is culled
    // by index rather than by filtering: at 16x zoom the bars off screen
    // outnumber the ones on it by an order of magnitude.
    let bar_span = |px: f32| -> std::ops::Range<usize> {
        match cull {
            Some((x0, _, x1, _)) if px > 0.0 => {
                let lo = (x0 / px).floor().max(0.0) as usize;
                let hi = (x1 / px).ceil().max(0.0) as usize;
                lo..hi
            }
            _ => 0..usize::MAX,
        }
    };
    let bar_range = bar_span(bar_px);
    let beat_range = bar_span(beat_px);

    rsx! {
        div {
            style: "position:relative; width:{content_w}px; height:{content_h}px;",

            // The grid, behind everything: a line per bar, and per
            // beat when the zoom leaves room for them.
            for bar in (1..bars).filter(|bar| bar_range.contains(bar)) {
                div {
                    key: "b{bar}",
                    style: "position:absolute; left:{bar as f32 * bar_px}px; top:0; \
                            width:1px; height:{content_h}px; background:{bar_line};",
                }
            }
            if draw_beats {
                for beat in (1..bars * 4).filter(|beat| beat_range.contains(beat)) {
                    if beat % 4 != 0 {
                        div {
                            key: "t{beat}",
                            style: "position:absolute; left:{beat as f32 * beat_px}px; \
                                    top:0; width:1px; height:{content_h}px; \
                                    background:{beat_line};",
                        }
                    }
                }
            }

            // A lane per track, on the TCP's pitch: row plus one
            // divider. The lane carries the track's colour as a tint
            // faint enough to organise without shouting.
            for (i, track) in tracks
                .iter()
                .enumerate()
                .filter(|(i, _)| down(track_top(*i), track_top(*i) + row_h))
            {
                {
                    let top = track_top(i);
                    let tint = track
                        .color
                        .map(|c| look.track(Some(rgb(c))).alpha(0.05).css())
                        .unwrap_or_else(|| "transparent".to_string());
                    let bands = lane_bands.iter().find(|(guid, _, _)| *guid == track.guid).map(|(_, lanes, areas)| (*lanes, areas.clone()));
                    rsx! {
                        div {
                            key: "{track.guid}",
                            "data-track": "{track.guid}",
                            "data-track-name": "{track.name}",
                            style: "position:absolute; left:0; top:{top}px; \
                                    width:{content_w}px; height:{row_h}px; \
                                    background:{tint}; \
                                    border-bottom:1px solid {lane_rule};",
                            // Empty lane space, plain click — REAPER's
                            // `MM_CTX_TRACK_CLK` default ("Deselect all
                            // items"). Items sit above this div and stop
                            // their own clicks from reaching it.
                            onclick: move |_| {
                                if let Some(cb) = on_item_click {
                                    cb.call((None, false));
                                }
                            },
                            // Its lanes, when shown: a rule between each, and
                            // the comp's areas on the lanes they take from.
                            if let Some((lanes, areas)) = bands {
                                // Each lane by its number from the top: what a
                                // comp swipe is made on.
                                for n in 0..lanes {
                                    div {
                                        key: "lane{n}",
                                        "data-take-lane": "{n + 1}",
                                        style: "position:absolute; left:0; top:{row_h * n as f32 / lanes as f32}px; width:{content_w}px; \
                                                height:{row_h / lanes as f32}px; pointer-events:none;",
                                    }
                                }
                                for n in 1..lanes {
                                    div {
                                        key: "rule{n}",
                                        style: "position:absolute; left:0; top:{row_h * n as f32 / lanes as f32}px; width:{content_w}px; \
                                                height:0; border-top:1px dashed {lane_rule}; pointer-events:none;",
                                    }
                                }
                                for (n, (lane, start, end)) in areas.iter().copied().enumerate() {
                                    div {
                                        key: "area{n}",
                                        "data-comp-area": "{lane}:{start}-{end}",
                                        "data-comp-lane": "{lane + 1}",
                                        style: "position:absolute; left:{start as f32 * pixels_per_second}px; \
                                                top:{row_h * lane as f32 / lanes as f32}px; \
                                                width:{(end - start) as f32 * pixels_per_second}px; height:{row_h / lanes as f32}px; \
                                                background:{look.lanes.comp_active.alpha(0.18).css()}; border:1px solid {look.lanes.comp_active.alpha(0.6).css()}; \
                                                box-sizing:border-box; pointer-events:none;",
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // The items, over the lanes and the grid.
            for item in items.iter().filter(|item| {
                let left = item.position.as_seconds() as f32 * pixels_per_second;
                across(left, left + item.length.as_seconds() as f32 * pixels_per_second)
            }) {
                {
                    let lane = tracks.iter().position(|tr| tr.guid == item.track_guid);
                    match lane {
                        Some(i) if down(track_top(i), track_top(i) + row_h) => rsx! {
                            ArrangeItem {
                                key: "{item.guid}",
                                item: item.clone(),
                                track_colour: tracks[i].color,
                                track_name: tracks[i].name.clone(),
                                top: track_top(i),
                                height: row_h,
                                pixels_per_second,
                                preview: previews.get(&item.guid).cloned(),
                                outline: outlined.iter().find(|(guid, _)| *guid == item.guid).map(|(_, hue)| *hue),
                                on_click: move |(guid, add): (String, bool)| {
                                    if let Some(cb) = on_item_click {
                                        cb.call((Some(guid), add));
                                    }
                                },
                            }
                        },
                        // An item whose track is not in the list, or
                        // whose lane is scrolled off, draws nothing —
                        // better than inventing a lane.
                        _ => rsx! {},
                    }
                }
            }

            // Envelopes over their lanes, above the items — REAPER's
            // overlay order.
            for (guid, lanes) in envelopes.iter() {
                {
                    let lane = tracks.iter().position(|tr| &tr.guid == guid);
                    match lane {
                        Some(i) => rsx! {
                            for (e, env) in lanes.iter().enumerate() {
                                EnvelopeLane {
                                    key: "{guid}/{e}",
                                    envelope: env.clone(),
                                    top: track_top(i),
                                    height: row_h,
                                    width: content_w,
                                    pixels_per_second,
                                }
                            }
                        },
                        None => rsx! {},
                    }
                }
            }

            // The envelope lanes themselves: a darker ground than the
            // track lanes, the envelope across it, automation items
            // as blocks on top.
            for (kind, top, h) in plan.iter() {
                if let ArrangeRowKind::EnvelopeLane { track, lane } = kind {
                    {
                        let view = &env_lanes[&tracks[*track].guid][*lane];
                        let (guid, lane_index, lane_h) = (tracks[*track].guid.clone(), *lane, *h);
                        let marks: Vec<(usize, f32, f32)> = view
                            .envelope
                            .points
                            .iter()
                            .enumerate()
                            .map(|(n, (time, value))| (n, time * pixels_per_second, 2.0 + (1.0 - value.clamp(0.0, 1.0)) * (lane_h - 4.0)))
                            .collect();
                        rsx! {
                            div {
                                key: "el{track}-{lane}",
                                "data-envelope-lane": "{view.envelope.name}",
                                "data-track-name": "{tracks[*track].name}",
                                style: "position:absolute; left:0; top:{top}px; \
                                        width:{content_w}px; height:{h}px; \
                                        background:{look.lanes.ground.css()}; \
                                        border-bottom:1px solid {lane_rule};",
                                // A press: a point taken hold of, or (Shift) one added.
                                onmousedown: move |evt: MouseEvent| {
                                    if let Some(press) = on_envelope_press {
                                        let at = evt.element_coordinates();
                                        let client = evt.client_coordinates();
                                        let lane_v = 1.0 - ((at.y - 2.0) / f64::from((lane_h - 4.0).max(1.0))).clamp(0.0, 1.0);
                                        evt.stop_propagation();
                                        press.call(EnvelopePress {
                                            guid: guid.clone(),
                                            lane: lane_index,
                                            seconds: at.x / f64::from(pixels_per_second.max(f32::EPSILON)),
                                            lane_value: lane_v,
                                            add: evt.modifiers().shift(),
                                            draw: evt.modifiers().ctrl() || evt.modifiers().meta(),
                                            client: (client.x, client.y),
                                            height: f64::from(lane_h),
                                        });
                                    }
                                },
                                // Its points, where a press takes hold of one.
                                for (n, x, y) in marks.iter().copied() {
                                    div {
                                        key: "pt{n}",
                                        "data-envelope-point": "{n + 1}",
                                        style: "position:absolute; left:{x - 3.0}px; top:{y - 3.0}px; width:6px; height:6px; \
                                                border-radius:3px; background:{look.lanes.point.css()}; pointer-events:none;",
                                    }
                                }
                            }
                            EnvelopeLane {
                                envelope: view.envelope.clone(),
                                top: *top,
                                height: *h,
                                width: content_w,
                                pixels_per_second,
                            }
                            for (a, ai) in view.automation_items.iter().enumerate() {
                                AutomationItemBlock {
                                    key: "ai{track}-{lane}-{a}",
                                    item: ai.clone(),
                                    top: *top,
                                    height: *h,
                                    pixels_per_second,
                                    colour: envelope_colour(&view.envelope, &look),
                                }
                            }
                            if let Some(resize) = on_lane_resize {
                                {
                                    let guid = tracks[*track].guid.clone();
                                    let lane = *lane;
                                    rsx! {
                                        // The lane's foot: pressed, the lane follows the
                                        // pointer's height; let go, one edit sets it.
                                        div {
                                            "data-lane-foot": "{view.envelope.name}",
                                            "data-track-name": "{tracks[*track].name}",
                                            style: "position:absolute; left:0; top:{*top + *h - 2.0}px; \
                                                    width:{content_w}px; height:5px; cursor:ns-resize; z-index:3;",
                                            onmousedown: move |evt: MouseEvent| {
                                                evt.stop_propagation();
                                                resize.call((guid.clone(), lane, evt.client_coordinates().y as f32));
                                            },
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Edit cursor, then play cursor on top (REAPER's own
            // z-order — the playhead reads over a coincident edit
            // cursor since it's the one that's usually moving). Each
            // is its own leaf component so the ~30Hz position ticks
            // re-render a single 1px div, not this whole tree — see
            // `PositionCursor`'s doc.
            PositionCursor {
                position: edit_position,
                pixels_per_second,
                height: content_h,
                colour: edit_cursor_colour,
            }
            PositionCursor {
                position: play_position,
                pixels_per_second,
                height: content_h,
                colour: play_cursor_colour,
            }
        }
    }
}

/// One item on a lane.
///
/// REAPER's item is a block of the track's colour with a thin darker
/// outline and its label set small in the top-left; muted items fade and
/// a selected item brightens its border. The fades and per-take lanes
/// come later — this is the block.
#[component]
fn ArrangeItem(
    item: Item,
    track_colour: Option<u32>,
    /// Its track's name (what a script names an item by: "the first item of track Kick").
    #[props(default)]
    track_name: String,
    top: f32,
    height: f32,
    pixels_per_second: f32,
    #[props(default)] preview: Option<ItemPreview>,
    /// Fired with the item's guid on plain click — REAPER's own default
    /// `MM_CTX_ITEMLOWER_CLK` behavior ("select item"). `None` draws a
    /// non-interactive item (`MainWindowPreview`'s screenshot use).
    #[props(default)]
    /// A click: the item's guid, and whether it adds to the selection
    /// (the add-to-selection keys held: Ctrl, Cmd on macOS).
    on_click: Option<EventHandler<(String, bool)>>,
    /// Someone else has it selected: their colour (a hue, 0 to 359).
    #[props(default)]
    outline: Option<u16>,
) -> Element {
    let look = use_look();
    let left = item.position.as_seconds() as f32 * pixels_per_second;
    let w = (item.length.as_seconds() as f32 * pixels_per_second).max(2.0);

    // The item's own colour beats the track's, as in REAPER.
    let colour = item.color.or(track_colour);
    let body = colour
        .map(|c| crate::art::dress::panel_tint(art(look.track(Some(rgb(c))))))
        .unwrap_or(art(look.tracks.none));
    let edge = match (item.selected, outline) {
        (true, _) => look.items.selected.css(),
        (false, Some(hue)) => format!("hsl({hue} 70% 60%)"),
        (false, None) => body.shade(-0.45).css(),
    };
    // The label: the look's brightest ink or deepest surface, whichever
    // reads on the item's body.
    let ink = ink_on(&look, ::theme::Color::rgba(body.r, body.g, body.b, 255));
    // A fade handle shows when its item has that fade or is selected; else
    // it's an unpainted place to grab (REAPER shows it on hover).
    let shown = |fade: f64| if fade > 0.0 || item.selected { 0.7 } else { 0.0 };
    let (handle_in, handle_out) = (shown(item.fade_in), shown(item.fade_out));
    // What a fade covers, shaded in the look's fade colour.
    let fade_shade = look.items.fade.alpha(0.38).css();
    let alpha = if item.muted { 0.45 } else { 1.0 };
    let label = item.label.clone().unwrap_or_default();
    let box_h = height - 3.0;
    // The content band: the label's row belongs to the label, the rest to
    // the preview, which is how REAPER divides an item.
    let band_top = if label.is_empty() { 2.0 } else { 12.0 };
    let band_h = (box_h - band_top - 2.0).max(0.0);
    // Peaks are the item's own colour pulled dark — content on the block,
    // not a second surface.
    let mark = body.shade(-0.38);

    // A host with peaks draws an audio item's waveform; without, the block.
    let waves = try_use_context::<Waves>().is_some();
    let guid = item.guid.clone();
    let cursor = if on_click.is_some() {
        "pointer"
    } else {
        "default"
    };
    rsx! {
        div {
            "data-item": "{item.guid}",
            "data-item-name": "{label}",
            "data-item-track-name": "{track_name}",
            "data-selected": "{item.selected}",
            style: "position:absolute; left:{left}px; top:{top + 1.0}px; \
                    width:{w}px; height:{box_h}px; \
                    background:{body.css()}; border:1px solid {edge}; \
                    border-radius:3px; opacity:{alpha}; overflow:hidden; \
                    cursor:{cursor};",
            onclick: move |evt: MouseEvent| {
                if let Some(cb) = on_click {
                    let held = held_of(&evt);
                    cb.call((guid.clone(), held == timeline_view_model::bindings::Bindings::default().add_to_selection));
                }
            },
            // Its edges (a drag within 6 px trims) and its fades: the shaded
            // corner a fade covers and the handle where it ends, in the top
            // quarter (a drag there sets the fade). None of these take the
            // pointer: the lanes decide what a press took hold of.
            div { "data-edge": "start", style: "position:absolute; left:0; top:0; width:6px; height:100%; pointer-events:none;" }
            div { "data-edge": "end", style: "position:absolute; right:0; top:0; width:6px; height:100%; pointer-events:none;" }
            if item.fade_in > 0.0 {
                div {
                    style: "position:absolute; left:0; top:0; width:{item.fade_in as f32 * pixels_per_second}px; height:100%; \
                            background:linear-gradient(to top left, transparent 49%, {fade_shade} 51%); pointer-events:none;",
                }
            }
            if item.fade_out > 0.0 {
                div {
                    style: "position:absolute; right:0; top:0; width:{item.fade_out as f32 * pixels_per_second}px; height:100%; \
                            background:linear-gradient(to top right, transparent 49%, {fade_shade} 51%); pointer-events:none;",
                }
            }
            div {
                "data-fade": "in",
                style: "position:absolute; left:{(item.fade_in as f32 * pixels_per_second - 4.0).max(0.0)}px; top:0; width:8px; height:6px; \
                        background:{ink}; opacity:{handle_in}; border-radius:0 0 2px 2px; pointer-events:none;",
            }
            div {
                "data-fade": "out",
                style: "position:absolute; right:{(item.fade_out as f32 * pixels_per_second - 4.0).max(0.0)}px; top:0; width:8px; height:6px; \
                        background:{ink}; opacity:{handle_out}; border-radius:0 0 2px 2px; pointer-events:none;",
            }
            match &preview {
                Some(ItemPreview::Waveform(amps)) if !amps.is_empty() && band_h > 3.0 => rsx! {
                    Waveform {
                        amps: amps.clone(),
                        width: w,
                        top: band_top,
                        height: band_h,
                        colour: mark.css(),
                    }
                },
                Some(ItemPreview::Notes(notes)) if !notes.is_empty() && band_h > 3.0 => rsx! {
                    NoteRoll {
                        notes: notes.clone(),
                        length: item.length.as_seconds() as f32,
                        width: w,
                        top: band_top,
                        height: band_h,
                        colour: mark.css(),
                    }
                },
                Some(ItemPreview::Lights(lights)) if band_h > 3.0 => rsx! {
                    LightClips {
                        lights: lights.clone(),
                        pixels_per_second,
                        top: band_top,
                        height: band_h,
                        ink: ink.clone(),
                    }
                },
                None if waves && band_h > 3.0 && item.media.is_some() => rsx! {
                    ItemWaveform {
                        media: item.media.clone().unwrap_or_default(),
                        offset: item.offset.as_seconds(),
                        length: item.length.as_seconds(),
                        rate: item.rate,
                        points: timeline_view_model::waveform::points_for(w),
                        top: band_top,
                        height: band_h,
                        colour: mark.css(),
                    }
                },
                _ => rsx! {},
            }
            if !label.is_empty() {
                div {
                    style: "position:absolute; left:0; top:0; width:{w}px; \
                            padding:1px 4px; font-size:9px; line-height:11px; \
                            color:{ink}; white-space:nowrap; overflow:hidden; \
                            text-overflow:ellipsis; \
                            font-family:Fira Sans, DejaVu Sans, sans-serif;",
                    "{label}"
                }
            }
        }
    }
}

/// A lighting item's clips, each on its lane in its cue's colour with its
/// name, its fades shaded at its edges (what the show composes, as myDMX's
/// timeline shows it). A muted clip is drawn hollow.
#[component]
pub fn LightClips(lights: timeline_view_model::LightPreview, pixels_per_second: f32, top: f32, height: f32, ink: String) -> Element {
    let lanes = lights.lanes.len().max(1) as f32;
    let lane_h = height / lanes;
    rsx! {
        for (n, clip) in lights.clips.iter().enumerate() {
            {
                let colour = clip.colour.clone().unwrap_or_else(|| "#8a8f98".to_owned());
                let (left, width) = (clip.start * pixels_per_second, (clip.length * pixels_per_second).max(2.0));
                let (fade_in, fade_out) = (clip.fade_in * pixels_per_second, clip.fade_out * pixels_per_second);
                let body = if clip.muted { "transparent".to_owned() } else { colour.clone() };
                let opacity = 0.35 + 0.55 * clip.intensity.clamp(0.0, 1.0);
                rsx! {
                    div {
                        key: "{n}",
                        "data-light-clip": "{clip.name}",
                        "data-light-lane": "{clip.lane + 1}",
                        style: "position:absolute; left:{left}px; top:{top + lane_h * clip.lane as f32 + 1.0}px; width:{width}px; height:{(lane_h - 2.0).max(2.0)}px; \
                                background:{body}; border:1px solid {colour}; border-radius:2px; box-sizing:border-box; opacity:{opacity}; overflow:hidden; pointer-events:none;",
                        if fade_in > 0.5 {
                            div { style: "position:absolute; left:0; top:0; width:{fade_in}px; height:100%; background:linear-gradient(to top left, transparent 49%, rgba(0,0,0,0.45) 51%);" }
                        }
                        if fade_out > 0.5 {
                            div { style: "position:absolute; right:0; top:0; width:{fade_out}px; height:100%; background:linear-gradient(to top right, transparent 49%, rgba(0,0,0,0.45) 51%);" }
                        }
                        div {
                            style: "position:absolute; left:3px; top:0; font-size:9px; line-height:{(lane_h - 2.0).max(2.0)}px; color:#000; white-space:nowrap; font-family:Fira Sans, DejaVu Sans, sans-serif;",
                            "{clip.name}"
                        }
                    }
                }
            }
        }
    }
}

/// The waveform, as one filled shape mirrored about the centre line.
///
/// A polygon rather than per-column strokes: the skill's stroke trap
/// (resvg halves a stroke over its own path) and one shape instead of
/// hundreds. The viewBox is one unit per block and the `<svg>` stretches
/// to the item — `preserve_aspect_ratio: none`, the same move the fader's
/// stretch band makes.
#[component]
pub fn Waveform(amps: Vec<f32>, width: f32, top: f32, height: f32, colour: String) -> Element {
    let n = amps.len();
    // Above ~4 blocks per pixel the polygon outruns what the pixel can
    // show; fold blocks together so the shape stays a few hundred points.
    //
    // Quantised to a power of two, which is what makes a zoom affordable.
    // The `d` string below is a few hundred coordinates, and it is an
    // ATTRIBUTE: rewriting it means dioxus diffs it, blitz re-parses it
    // and the node is restyled. Taken straight from the pixel width, it
    // changed on every zoom notch, so every visible item rewrote its
    // whole path several times a second. On a ladder it changes only
    // when the item's width actually doubles — the shape carries the
    // same detail, and the frames in between write nothing at all.
    let max_points = (width as usize).clamp(64, 512).next_power_of_two().min(512);
    let folded: Vec<f32> = if n > max_points {
        let per = n as f32 / max_points as f32;
        (0..max_points)
            .map(|i| {
                let a = (i as f32 * per) as usize;
                let b = (((i + 1) as f32 * per) as usize).min(n);
                amps[a..b.max(a + 1)].iter().fold(0.0f32, |m, v| m.max(*v))
            })
            .collect()
    } else {
        amps
    };
    let count = folded.len().max(2);
    let span = count - 1;

    // Top edge left to right, bottom edge right to left — one closed shape.
    let mut d = String::with_capacity(count * 24);
    for (i, a) in folded.iter().enumerate() {
        let y = 1.0 - (*a).clamp(0.0, 1.0) * 0.96;
        d.push_str(if i == 0 { "M" } else { "L" });
        d.push_str(&format!(" {i} {y:.3} "));
    }
    for (i, a) in folded.iter().enumerate().rev() {
        let y = 1.0 + (*a).clamp(0.0, 1.0) * 0.96;
        d.push_str(&format!("L {i} {y:.3} "));
    }
    d.push('Z');

    rsx! {
        svg {
            style: "position:absolute; left:0; top:{top}px; display:block; \
                    width:{width}px; height:{height}px;",
            width: "{width}",
            height: "{height}",
            preserve_aspect_ratio: "none",
            view_box: "0 0 {span} 2",
            xmlns: "http://www.w3.org/2000/svg",
            path { d: "{d}", fill: "{colour}", fill_opacity: "0.85" }
            // The centre line survives silence — an empty bar still reads
            // as audio, which is REAPER's behaviour.
            rect { x: "0", y: "0.985", width: "{span}", height: "0.03",
                   fill: "{colour}", fill_opacity: "0.5" }
        }
    }
}

/// An audio item's waveform, from its media's peaks: worked out again only
/// when its peaks arrive or change (the version) or its zoom bucket
/// (`points`) or the part of the media it plays does. A zoom inside the
/// bucket re-renders the item, not this; a playhead move, neither.
#[component]
fn ItemWaveform(media: media::MediaId, offset: f64, length: f64, rate: f64, points: usize, top: f32, height: f32, colour: String) -> Element {
    let waves: Option<Waves> = try_use_context();
    let asking = waves.clone();
    let offline = use_memo(use_reactive!(|media| {
        let store = asking.as_ref()?.media.clone()?;
        Some(media::MediaStore::availability(&*store, media) == media::Availability::Offline)
    }));
    let wave = use_memo(use_reactive!(|media, offset, length, rate, points| {
        let waves = waves.clone()?;
        let _ = waves.version.read();
        let peaks = media::PeakStore::peaks(&*waves.store, media)?;
        Some(Rc::new(timeline_view_model::waveform::waveform(&peaks, offset, length, rate, points)))
    }));
    if offline() == Some(true) {
        // Its file isn't here (nor its proxy): silent until relinked.
        return rsx! {
            div {
                "data-offline": "{media.0}",
                style: "position:absolute; left:0; right:0; top:{top}px; height:{height}px; \
                        display:flex; align-items:center; justify-content:center; \
                        font-size:10px; font-style:italic; color:{colour}; \
                        border-top:1px dashed {colour}; border-bottom:1px dashed {colour}; \
                        font-family:Fira Sans, DejaVu Sans, sans-serif;",
                "Offline"
            }
        };
    }
    rsx! {
        div {
            "data-waveform": "{points}",
            style: "position:absolute; left:0; right:0; top:{top}px; height:{height}px;",
            WavePath { wave, colour }
        }
    }
}

/// The waveform's shape: one filled path mirrored about the middle, one
/// unit a point across and stretched to its box (`preserve_aspect_ratio:
/// none`), so a wider or narrower item draws the same path.
#[component]
fn WavePath(wave: ReadSignal<Option<Rc<Vec<f32>>>>, colour: String) -> Element {
    if let Some(renders) = try_use_context::<Rc<Renders>>() {
        renders.waveforms.set(renders.waveforms.get() + 1);
    }
    let Some(amps) = wave() else {
        return rsx! {};
    };
    let span = amps.len().max(2) - 1;
    // Each point at the middle of its slice, the edges held out to the box.
    let mut d = String::with_capacity(amps.len() * 24 + 16);
    for (i, a) in amps.iter().enumerate() {
        let y = 1.0 - a.clamp(0.0, 1.0) * 0.96;
        d.push_str(&format!("{} {i} {y:.4} ", if i == 0 { "M" } else { "L" }));
    }
    for (i, a) in amps.iter().enumerate().rev() {
        let y = 1.0 + a.clamp(0.0, 1.0) * 0.96;
        d.push_str(&format!("L {i} {y:.4} "));
    }
    d.push('Z');
    rsx! {
        svg {
            style: "position:absolute; left:0; top:0; display:block; width:100%; height:100%;",
            preserve_aspect_ratio: "none",
            view_box: "0 0 {span} 2",
            xmlns: "http://www.w3.org/2000/svg",
            path { d: "{d}", fill: "{colour}", fill_opacity: "0.85" }
            rect { x: "0", y: "0.985", width: "{span}", height: "0.03", fill: "{colour}", fill_opacity: "0.5" }
        }
    }
}

/// The note preview — pitch rows across the item, REAPER's MIDI block.
///
/// Rows are normalised to the notes the item actually has, padded a
/// semitone either side, so a two-note bassline does not draw as two
/// hairlines at the bottom of a 128-row grid.
#[component]
pub fn NoteRoll(
    notes: Vec<NotePreview>,
    length: f32,
    width: f32,
    top: f32,
    height: f32,
    colour: String,
) -> Element {
    let lo = notes
        .iter()
        .map(|n| n.pitch)
        .min()
        .unwrap_or(60)
        .saturating_sub(1);
    let hi = notes
        .iter()
        .map(|n| n.pitch)
        .max()
        .unwrap_or(72)
        .saturating_add(1);
    let rows = (hi - lo + 1).max(2) as f32;
    let secs = length.max(0.001);

    rsx! {
        svg {
            style: "position:absolute; left:0; top:{top}px; display:block; \
                    width:{width}px; height:{height}px;",
            width: "{width}",
            height: "{height}",
            preserve_aspect_ratio: "none",
            view_box: "0 0 {secs} {rows}",
            xmlns: "http://www.w3.org/2000/svg",
            for (i, n) in notes.iter().enumerate() {
                rect {
                    key: "{i}",
                    x: "{n.start}",
                    // Row 0 at the top is the highest pitch.
                    y: "{(hi - n.pitch) as f32 + 0.15}",
                    width: "{n.length.max(secs * 0.004)}",
                    height: "0.7",
                    fill: "{colour}",
                    fill_opacity: "0.9",
                }
            }
        }
    }
}

/// One envelope drawn over its lane: the line, and a square at each point.
///
/// Drawn in pixel space — the `<svg>`'s viewBox is its own box, no
/// stretching — so the stroke stays a true 1.2px whatever the zoom, which
/// a `preserve_aspect_ratio: none` band cannot promise. Only the value
/// line for now: REAPER's fill-free look. Square shapes step, everything
/// else draws linear until curves matter.
#[component]
fn EnvelopeLane(
    envelope: EnvelopePreview,
    top: f32,
    height: f32,
    width: f32,
    pixels_per_second: f32,
) -> Element {
    let look = use_look();
    let ink = envelope_colour(&envelope, &look).css();
    // Two rows of margin so a full-scale envelope does not sit on the
    // lane divider.
    let (pad, h) = (2.0, height - 4.0);
    let y_of = |v: f32| pad + (1.0 - v.clamp(0.0, 1.0)) * h;

    // Linear between points, with the first value held back to the
    // origin and the last held to the end of the view — REAPER's rule.
    // Shape (square, bezier) refines this later; the *hold* semantics are
    // the part a viewer misreads if absent.
    let mut d = String::new();
    let mut last_y = None;
    for (i, (time, value)) in envelope.points.iter().enumerate() {
        let x = time * pixels_per_second;
        let y = y_of(*value);
        if i == 0 {
            d.push_str(&format!("M 0 {y:.2} L {x:.2} {y:.2} "));
        } else {
            d.push_str(&format!("L {x:.2} {y:.2} "));
        }
        last_y = Some(y);
    }
    if let Some(y) = last_y {
        d.push_str(&format!("L {width:.2} {y:.2}"));
    }

    rsx! {
        svg {
            style: "position:absolute; left:0; top:{top}px; display:block; \
                    width:{width}px; height:{height}px; pointer-events:none;",
            width: "{width}",
            height: "{height}",
            view_box: "0 0 {width} {height}",
            xmlns: "http://www.w3.org/2000/svg",
            path {
                d: "{d}",
                fill: "none",
                stroke: "{ink}",
                stroke_width: "1.2",
                stroke_opacity: "0.9",
            }
            for (i, (time, value)) in envelope.points.iter().enumerate() {
                rect {
                    key: "{i}",
                    x: "{time * pixels_per_second - 2.0}",
                    y: "{y_of(*value) - 2.0}",
                    width: "4",
                    height: "4",
                    fill: "{ink}",
                }
            }
        }
    }
}

/// One automation item on an envelope lane.
///
/// REAPER's shape: a translucent block in the envelope's own colour with
/// a thin header carrying the name (and the pool mark — a pooled
/// instance edits its siblings, so it must be tellable), the envelope
/// segment drawn inside the body. The lane's underlying envelope shows
/// through around it, which is what makes an AI read as a *window onto*
/// automation rather than a second kind of media item.
#[component]
fn AutomationItemBlock(
    item: AutomationItemView,
    top: f32,
    height: f32,
    pixels_per_second: f32,
    colour: crate::theme::Color,
) -> Element {
    let lane_ground = use_look().lanes.ground.css();
    let left = item.start * pixels_per_second;
    let w = (item.length * pixels_per_second).max(8.0);
    let header_h = 10.0f32;
    let body_h = (height - header_h - 3.0).max(4.0);
    let ink = colour.css();
    let header_bg = colour.shade(-0.55).css();
    let name = if item.pooled {
        format!("∞ {}", item.name)
    } else {
        item.name.clone()
    };

    // The segment, in the body's pixel space.
    let mut d = String::new();
    for (i, (time, value)) in item.points.iter().enumerate() {
        let x = (time * pixels_per_second).min(w);
        let y = (1.0 - value.clamp(0.0, 1.0)) * (body_h - 4.0) + 2.0;
        d.push_str(if i == 0 { "M" } else { "L" });
        d.push_str(&format!(" {x:.2} {y:.2} "));
    }

    rsx! {
        div {
            style: "position:absolute; left:{left}px; top:{top + 1.0}px; \
                    width:{w}px; height:{height - 3.0}px; \
                    border:1px solid {ink}; border-radius:2px; \
                    background:{lane_ground}; overflow:hidden;",
            div {
                style: "height:{header_h}px; background:{header_bg}; \
                        font-size:7px; line-height:{header_h}px; padding:0 3px; \
                        color:{ink}; white-space:nowrap; overflow:hidden; \
                        font-family:Fira Sans, DejaVu Sans, sans-serif;",
                "{name}"
            }
            svg {
                style: "display:block;",
                width: "{w}", height: "{body_h}",
                view_box: "0 0 {w} {body_h}",
                xmlns: "http://www.w3.org/2000/svg",
                path {
                    d: "{d}",
                    fill: "none",
                    stroke: "{ink}",
                    stroke_width: "1.1",
                    stroke_opacity: "0.95",
                }
            }
        }
    }
}

/// The live arrangement view: [`ArrangePreview`]'s lanes beside the track
/// panel, under the ruler and the marker and region lanes, fed from the
/// project and the timeline it's handed, every edit handed to `execute`.
///
/// (Old Studio's view polled a live `daw_control::Daw` for its items,
/// markers, regions and envelopes, subscribed to the transport for the
/// playhead, and ran a keybind profile through `architect-input`. The
/// data comes in as props now; the keymap is not on rewrite, so keys do
/// nothing yet: `timeline_view_model::gesture::transport_command` is what
/// a resolved key asks for.)
#[component]
pub fn ArrangementView(
    /// The project, as it is now.
    project: ProjectState,
    /// This person's presence and this window's view: selection, the edit
    /// cursor, zoom, folds.
    timeline: Timeline,
    /// The playhead, in seconds: a signal read only by the cursor's own
    /// leaf (see [`ArrangePreview`]'s `play_position`).
    play_position: ReadSignal<f32>,
    /// Where every edit goes: the project's, the timeline's and the
    /// transport's actions.
    execute: Callback<Edit, Result<(), Refusal>>,
    /// The session workflow modes to show in `LeftToolbar`/
    /// `ModeIndicator` — see the module doc on why `daw-ui` doesn't
    /// define this list itself. Empty hides both.
    #[props(default)]
    modes: Vec<ModeOption>,
    /// The active mode's slug. Ignored (nothing highlights) if it
    /// doesn't match any entry in `modes`.
    #[props(default)]
    active_mode_slug: String,
    /// Fired with the clicked mode's slug — the caller owns the actual
    /// state (see the module doc on why `daw-ui` can't safely do this
    /// itself for a standalone, non-REAPER host).
    #[props(default)]
    on_mode_change: Option<EventHandler<String>>,
    /// Mode-specific toolbar actions, supplied by the caller — same
    /// reason `modes` is caller-supplied: `daw-ui` doesn't know what
    /// each session mode's toolbar should contain. Rendered in
    /// `TopToolbar` ahead of the always-present zoom actions.
    #[props(default)]
    top_actions: Vec<ToolbarAction>,
    /// Where the pointer is over the lanes, as time and track (none when it
    /// leaves them): what a person's presence carries. Honours the scroll.
    #[props(default)]
    on_pointer: Option<EventHandler<Option<timeline_view_model::gesture::PointerAt>>>,
    /// The lanes scrolled to `(left, top)` pixels: for what a host draws
    /// over them (pointers) to line up.
    #[props(default)]
    on_scroll: Option<EventHandler<(f64, f64)>>,
    /// Items other people have selected, each with their colour (a hue):
    /// outlined in it. Changes only when a selection does.
    #[props(default)]
    others_selected: Vec<(item::ItemId, u16)>,
    /// How wide the track panel is drawn, in pixels; narrower than its full
    /// width it shows the start of each row (number, name, first controls)
    /// and gives the lanes the rest. `None`: full width.
    #[props(default)]
    track_panel_width: Option<f32>,
    /// The session's media files, each with its length in seconds: the
    /// media browser, dragged onto a lane.
    #[props(default)]
    media: Vec<(String, f64)>,
) -> Element {
    let look = use_look();
    let row_w = track_panel_width.map_or(ROW_W, |width| width.clamp(40.0, ROW_W));
    // A track's name being typed: this window's only, never sent.
    let mut renaming = use_signal(|| None::<gesture::Renaming>);
    // A meter or a key being typed in the song's bands: this window's only.
    let mut retyping = use_signal(|| None::<song_lanes::Retyping>);
    // A track panel knob held: which, whose, its value and where it was grabbed.
    let mut knob_held = use_signal(|| None::<(gesture::Knob, mixer::StripId, f64, f32)>);
    // A track picked up by its number, until it's let go over another.
    let mut track_held = use_signal(|| None::<track::TrackId>);
    // An envelope point taken hold of, and the press it was taken by.
    let mut point_held = use_signal(|| None::<(automation::EnvelopeId, usize, EnvelopePress)>);
    // A line being drawn on an envelope lane (Ctrl+drag), from its press.
    let mut draw_held = use_signal(|| None::<(automation::EnvelopeId, EnvelopePress)>);
    // An envelope lane's foot held: whose, its height, and where it was grabbed.
    let mut lane_held = use_signal(|| None::<(automation::EnvelopeId, f32, f32)>);
    // A template picked up from the browser, and where it was picked up.
    let mut template_held = use_signal(|| None::<(&'static str, f64, f64)>);
    // A media file picked up from the browser: its id and length.
    let mut media_held = use_signal(|| None::<(String, f64)>);
    // Every edit goes one way: to `execute`, a refusal reported.
    let run = move |edit: Option<Edit>| {
        if let Some(edit) = edit
            && let Err(why) = execute.call(edit)
        {
            tracing::warn!("arrangement: {why}");
        }
    };
    // The track panel's strip controls are the mixer's: they read the
    // mixer's store and hand their edits to the mixer's `Execute`, which
    // passes them on to this view's.
    use_context_provider(|| {
        mixer_view::controls::Execute(Callback::new(move |edit: mixer_view_model::Edit| {
            execute.call(edit.into()).map_err(timeline_view_model::mixer_refusal)
        }))
    });
    let store = use_track_store();
    let strips = mixer_view_model::strips(&project, Some(&timeline));
    use_strips(store, strips.clone());

    let mut size = use_signal(|| Option::<(f32, f32)>::None);
    // The view's mounted handle, kept for measuring it.
    let measured = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<std::rc::Rc<MountedData>>)));
    // The scroll surface's place in the window and its scroll, for the
    // pointer: plain cells, so neither a move nor a scroll re-renders this.
    let scrolled = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    let origin = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    // The surface itself, to measure again: on mount it may not be laid out yet.
    let surface = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<std::rc::Rc<MountedData>>)));
    // The edit cursor, as a signal its own leaf reads (as the playhead's).
    let edit_at = timeline.presence.edit_cursor as f32;
    let edit_position = use_memo(use_reactive!(|edit_at| edit_at));
    // Horizontal zoom is the window's View (`timeline`); vertical zoom, a
    // multiplier on the TCP/arrange shared row pitch (REAPER's "track
    // height" zoom), is this panel's own: no contract keeps it.
    let view = timeline.view.clone();
    let pixels_per_second = view.zoom as f32;
    let mut vzoom = use_signal(|| 1.0f32);
    let row_h = crate::art::geometry::tcp::ROW_H * vzoom();

    let (tracks, depths) = mixer_view_model::visible(&strips, &view.folded);
    let item_list = timeline_view_model::items(&project, Some(&timeline));
    let markers = timeline_view_model::markers(&project, Some(&timeline));
    let regions = timeline_view_model::regions(&project, Some(&timeline));
    let ruler = timeline_view_model::ruler(&project);
    // Drawn at the box the dock gives, measured on mount — the same move
    // the mixer makes, for the same reason.
    let (w, h) = size.read().unwrap_or(UNMEASURED);

    // The TCP's spacer + row plan mirror `MainWindowPreview`'s "TCP |
    // arrangement" block exactly — one row list, two renderings, sharing
    // `plan_rows` so an envcp lane is exactly as tall on both sides.
    let env_lanes_snapshot = timeline_view_model::envelope_lanes(&project);
    let plan = plan_rows(&tracks, &env_lanes_snapshot, row_h);
    let env_lanes_for_resize = env_lanes_snapshot.clone();

    let arrange_w = (w - row_w).max(0.0);
    // Each lane's track (none for an envelope lane), top and height: what
    // the pointer is mapped over.
    let pointer_rows: Vec<(Option<track::TrackId>, f32, f32)> = plan
        .iter()
        .map(|(kind, top, height)| {
            let track = match kind {
                ArrangeRowKind::Track(i) => match tracks[*i].id {
                    mixer::StripId::Track(track) => Some(track),
                    mixer::StripId::Master(_) => None,
                },
                ArrangeRowKind::EnvelopeLane { .. } => None,
            };
            (track, *top, *height)
        })
        .collect();
    // The fills as the look gives them (a pack sets them see-through); the edges solid.
    let (selection_fill, selection_edge) = (look.arrange.selection.css(), look.arrange.selection.alpha(0.6).css());
    let (razor_fill, razor_edge) = (look.arrange.razor.css(), look.arrange.razor.alpha(0.85).css());
    // Each razor area's box: on its track's row, across its time.
    let razor_boxes: Vec<(String, f32, f32, f32, f32)> = timeline
        .presence
        .razor
        .iter()
        .filter_map(|area| {
            let (_, top, height) = pointer_rows.iter().find(|(track, _, _)| *track == Some(area.track))?;
            let name = project.tracks.get(area.track).map(|track| track.name.clone()).unwrap_or_default();
            let left = area.range.start as f32 * pixels_per_second;
            Some((name, left, *top, (area.range.length() as f32 * pixels_per_second).max(1.0), *height))
        })
        .collect();
    let outlined: Vec<(String, u16)> = others_selected.iter().map(|(item, hue)| (timeline_view_model::item_guid(*item), *hue)).collect();
    // The lanes of each track whose lanes are shown, top first, and its
    // comp's areas (lane index, start, end): drawn in its row, swiped on.
    let shown_lanes: Vec<ShownLanes> = timeline_view_model::lanes_shown(&project, &view)
        .iter()
        .filter_map(|track| {
            let comping = project.comping(project::lanes::Owner::Track(*track));
            let lanes: Vec<comping::LaneId> = comping.lanes().iter().map(|lane| lane.id).collect();
            if lanes.is_empty() {
                return None;
            }
            let areas = comping
                .active_comp()
                .or_else(|| comping.comps().first())
                .map(|comp| comp.areas.iter().filter_map(|area| Some((lanes.iter().position(|lane| *lane == area.lane)?, area.start, area.end))).collect())
                .unwrap_or_default();
            Some((*track, lanes, areas))
        })
        .collect();
    let lane_bands: Vec<LaneBand> = shown_lanes
        .iter()
        .map(|(track, lanes, areas)| (mixer_view_model::guid_of(mixer::StripId::Track(*track)), lanes.len(), areas.clone()))
        .collect();
    // Where the pointer is in the lanes, from the window's coordinates:
    // time, track and, on a track whose lanes are shown, the lane. `None`
    // over the track panel or the ruler.
    let locate: Locate = {
        let (origin, scrolled, rows, lanes) = (origin.clone(), scrolled.clone(), pointer_rows.clone(), shown_lanes.clone());
        std::rc::Rc::new(move |client_x: f64, client_y: f64| {
            let ((left, top), (across, down)) = (origin.get(), scrolled.get());
            let x = client_x - left + across - f64::from(row_w);
            let y = client_y - top + down - f64::from(RULER_H + BANDS * MARKER_BAND_H);
            if x < 0.0 || y < 0.0 {
                return None;
            }
            let at = gesture::pointer_at(x, y, f64::from(pixels_per_second), &rows);
            let lane = rows
                .iter()
                .find(|(_, top, height)| (f64::from(*top)..f64::from(*top + *height)).contains(&y))
                .and_then(|(track, top, height)| {
                    let (_, lanes, _) = lanes.iter().find(|(shown, _, _)| Some(*shown) == *track)?;
                    timeline_view_model::drag::lane_at(y - f64::from(*top), f64::from(*height), lanes)
                });
            Some((at, lane))
        })
    };
    // The track whose row is at a window height (the track panel's rows and
    // the lanes share their heights), for a track let go over another.
    let track_at_y = {
        let (origin, scrolled, rows) = (origin.clone(), scrolled.clone(), pointer_rows.clone());
        move |client_y: f64| -> Option<track::TrackId> {
            let ((_, top), (_, down)) = (origin.get(), scrolled.get());
            let y = client_y - top + down - f64::from(RULER_H + BANDS * MARKER_BAND_H);
            rows.iter().find(|(_, row_top, height)| (f64::from(*row_top)..f64::from(*row_top + *height)).contains(&y)).and_then(|(track, _, _)| *track)
        }
    };
    let project_for_reorder = project.clone();
    let locate_for_drop = locate.clone();
    // What a press took hold of, until it's let go: a plain cell, so a
    // drag re-renders nothing until the edit it ends in.
    let grabbed = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<timeline_view_model::drag::Grab>)));
    // A drag just ended in an edit: the click the window sends after it is not a click.
    let just_dragged = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
    // Where a press on the ruler began (pixels into it), until it's let go.
    let ruler_from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<f32>)));
    // What a drag does, by where it starts and the keys held: data (the owner's defaults).
    let bindings = std::rc::Rc::new(timeline_view_model::bindings::Bindings::default());
    // The view's scroll (a zoom about the pointer moves it) onto the surface.
    let (scroll_px, scroll_top) = (view.scroll * view.zoom, view.top);
    let (following, following_scroll) = (surface.clone(), scrolled.clone());
    use_effect(use_reactive!(|scroll_px, scroll_top| {
        let (surface, scrolled) = (following.clone(), following_scroll.clone());
        let Some(data) = surface.borrow().clone() else { return };
        let (across, down) = scrolled.get();
        if (across - scroll_px).abs() > 0.5 || (down - scroll_top).abs() > 0.5 {
            scrolled.set((scroll_px.max(0.0), scroll_top.max(0.0)));
            spawn(async move {
                // A surface that can't scroll stays where it is.
                let _ = data.scroll(dioxus::html::geometry::PixelsVector2D::new(scroll_px.max(0.0), scroll_top.max(0.0)), ScrollBehavior::Instant).await;
            });
        }
    }));

    // TCP and the arrange lanes are ONE scroll surface below (see the
    // module doc) — no separate scroll container to keep in sync, so
    // this computes the same content-canvas math `ArrangePreview` does
    // for its own (non-live, screenshot-only) scroll box.
    let bar_secs = gesture::bar_seconds(ruler.bpm, ruler.beats_per_bar);
    let bar_px = bar_secs as f32 * pixels_per_second;
    let beat_px = bar_px / ruler.beats_per_bar.max(1) as f32;
    let draw_beats = beat_px >= 12.0;
    let content_secs = item_list
        .iter()
        .map(|it| it.position.as_seconds() as f32 + it.length.as_seconds() as f32)
        .fold(0.0f32, f32::max)
        + arrange_w / pixels_per_second.max(1.0);
    let content_w = (content_secs * pixels_per_second).max(arrange_w);
    let content_h = plan
        .iter()
        .map(|(_, top, rh)| top + rh)
        .fold(0.0f32, f32::max)
        .max(h - RULER_H - BANDS * MARKER_BAND_H);
    let bars = (content_w / bar_px).ceil() as usize + 1;

    let ruler_bg = look.ruler.ground.css();
    let ruler_ink = look.ruler.ink_dim.css();
    let rule = look.ruler.rule.css();
    let bar_line = look.arrange.grid_bar.css();
    let header_ground = look.chrome.surface_bar.css();
    let (header_ink, header_chip) = (look.chrome.text_dim.css(), look.chrome.control.css());
    let header_rule = look.chrome.border.css();
    let band_ground = look.ruler.region.css();
    let panel_ground = look.tcp.column.css();
    let lanes_ground = look.arrange.ground.css();

    let zoom_view = view.clone();
    let zoom_in_view = view.clone();
    let zoom_actions = vec![
        ToolbarAction {
            id: "zoom-out".to_string(),
            label: "Zoom out".to_string(),
            glyph: "\u{2212}".to_string(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| run(Some(gesture::zoom_by(&zoom_view, 0.8)))),
        },
        ToolbarAction {
            id: "zoom-in".to_string(),
            label: "Zoom in".to_string(),
            glyph: "+".to_string(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| run(Some(gesture::zoom_by(&zoom_in_view, 1.25)))),
        },
        ToolbarAction {
            id: "zoom-reset".to_string(),
            label: "Reset".to_string(),
            glyph: "\u{21bb}".to_string(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| run(Some(gesture::zoom_reset()))),
        },
        ToolbarAction {
            id: "vzoom-out".to_string(),
            label: "Row \u{2212}".to_string(),
            glyph: String::new(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| vzoom.set((vzoom() * 0.8).max(0.4))),
        },
        ToolbarAction {
            id: "vzoom-in".to_string(),
            label: "Row +".to_string(),
            glyph: String::new(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| vzoom.set((vzoom() * 1.25).min(3.0))),
        },
        ToolbarAction {
            id: "vzoom-reset".to_string(),
            label: "Row \u{21bb}".to_string(),
            glyph: String::new(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| vzoom.set(1.0)),
        },
    ];

    rsx! {
        div {
            style: "height:100%; width:100%; outline:none; overflow:hidden; display:flex; flex-direction:column;",
            tabindex: "0",
            // `s` splits the selected items at the edit cursor (REAPER's).
            // While a track's name is being typed, every key is the name's.
            onkeydown: {
                let (project, timeline) = (project.clone(), timeline.clone());
                move |evt: KeyboardEvent| {
                    if let Some(typing) = retyping() {
                        evt.prevent_default();
                        evt.stop_propagation();
                        match song_lanes::retype_key(&typing, &evt.key().to_string(), &project) {
                            song_lanes::Retyped::Still(next) => retyping.set(Some(next)),
                            song_lanes::Retyped::Done(edit) => {
                                retyping.set(None);
                                run(edit);
                            }
                        }
                        return;
                    }
                    if let Some(typing) = renaming() {
                        evt.prevent_default();
                        evt.stop_propagation();
                        let current = project.tracks.get(typing.track).map(|track| track.name.clone()).unwrap_or_default();
                        match gesture::rename_key(&typing, &evt.key().to_string(), &current) {
                            gesture::Typed::Still(next) => renaming.set(Some(next)),
                            gesture::Typed::Done(edit) => {
                                renaming.set(None);
                                run(edit);
                            }
                        }
                        return;
                    }
                    let held = evt.modifiers();
                    if evt.key().to_string().eq_ignore_ascii_case("s") && !(held.ctrl() || held.alt() || held.meta()) {
                        evt.prevent_default();
                        for edit in timeline_view_model::drag::split_selected(&project, &timeline) {
                            run(Some(edit));
                        }
                    }
                }
            },
            // (Old Studio's keybind dispatch sat here, `onkeydown` on a
            // focusable div: the keymap isn't on rewrite yet.)
            // `onmounted` gives the initial box; `onresize` (a real
            // ResizeObserver under the hood) is what keeps it current —
            // without it the arrange area stayed pinned to whatever size
            // it happened to be when this component first mounted, never
            // following the window/dock afterwards.
            // A track panel knob let go: one edit, the mixer's drag rule.
            onmouseup: move |evt: MouseEvent| {
                // A template let go over the arrangement (not where it was picked
                // up): inserted at the bottom, one step.
                if let Some((file, seconds)) = media_held() {
                    media_held.set(None);
                    let at = evt.client_coordinates();
                    if let Some((at, _)) = locate_for_drop(at.x, at.y) {
                        run(gesture::media_drop(&project_for_reorder, &file, seconds, at));
                    }
                }
                if let Some((name, x, y)) = template_held() {
                    template_held.set(None);
                    let at = evt.client_coordinates();
                    if (at.x - x).hypot(at.y - y) > 10.0 {
                        match timeline_view_model::templates::group(name).map(|template| timeline_view_model::templates::insert(&project_for_reorder, &template)) {
                            Some(Ok(edit)) => run(Some(edit)),
                            Some(Err(why)) => tracing::info!(template = name, refused = %why, "a template wasn't inserted"),
                            None => {}
                        }
                    }
                }
                if let Some((id, height, grab_y)) = lane_held() {
                    lane_held.set(None);
                    let dy = evt.client_coordinates().y as f32 - grab_y;
                    if dy.abs() >= 1.0 {
                        run(Some(gesture::resize_lane(id, height + dy)));
                    }
                }
                if let Some((id, press)) = draw_held() {
                    draw_held.set(None);
                    let at = evt.client_coordinates();
                    let seconds = press.seconds + (at.x - press.client.0) / f64::from(pixels_per_second.max(f32::EPSILON));
                    let lane = press.lane_value - (at.y - press.client.1) / (press.height - 4.0).max(1.0);
                    run(timeline_view_model::envelope::draw_line(&project_for_reorder, id, (press.seconds, press.lane_value), (seconds, lane.clamp(0.0, 1.0))));
                }
                if let Some((id, index, press)) = point_held() {
                    point_held.set(None);
                    let at = evt.client_coordinates();
                    let seconds = press.seconds + (at.x - press.client.0) / f64::from(pixels_per_second.max(f32::EPSILON));
                    let lane = press.lane_value - (at.y - press.client.1) / (press.height - 4.0).max(1.0);
                    run(timeline_view_model::envelope::move_point(&project_for_reorder, id, index, seconds, lane));
                }
                if let Some(dragged) = track_held() {
                    track_held.set(None);
                    let onto = track_at_y(evt.client_coordinates().y);
                    run(gesture::reorder(&project_for_reorder, dragged, onto));
                }
                if let Some((knob, strip, value, grab_y)) = knob_held() {
                    knob_held.set(None);
                    let fine = evt.modifiers().shift();
                    run(Some(gesture::knob_release(knob, strip, value, grab_y, evt.client_coordinates().y as f32, fine)));
                }
            },
            onresize: move |evt| {
                if let Ok(size_box) = evt.get_content_box_size()
                    && size_box.width > 0.0
                    && size_box.height > 0.0
                {
                    size.set(Some((size_box.width as f32, size_box.height as f32)));
                }
            },
            onmounted: move |evt| {
                *measured.borrow_mut() = Some(evt.data());
                // Mounted before it's laid out: ask again after each of the
                // next few layouts until the box has a size.
                spawn(async move {
                    for _ in 0..8 {
                        if let Ok(rect) = evt.get_client_rect().await
                            && rect.size.width > 0.0
                            && rect.size.height > 0.0
                        {
                            size.set(Some((rect.size.width as f32, rect.size.height as f32)));
                            return;
                        }
                        Yield(false).await;
                    }
                });
            },
            // Mode dropdown (shows + changes the active mode) + the zoom
            // actions + the keybind profile picker, sharing one header row.
            div {
                style: "display:flex; flex-direction:row; align-items:center; \
                        justify-content:space-between; gap:8px; \
                        background:{header_ground}; \
                        border-bottom:1px solid {header_rule};",
                div { style: "display:flex; align-items:center; gap:8px; padding:4px 0 4px 6px;",
                    // The media browser: the session's files, dragged onto a lane.
                    if !media.is_empty() {
                        div {
                            "data-media-browser": "",
                            style: "display:flex; align-items:center; gap:4px; font-size:10px; color:{header_ink};",
                            "Media"
                            for (file, seconds) in media.iter().cloned() {
                                {
                                    let name = file.rsplit('/').next().unwrap_or(&file).trim_end_matches(".wav").to_owned();
                                    rsx! {
                                        div {
                                            key: "{file}",
                                            "data-media-file": "{name}",
                                            style: "padding:2px 6px; border-radius:3px; background:{header_chip}; cursor:grab; white-space:nowrap;",
                                            onmousedown: move |evt: MouseEvent| {
                                                evt.stop_propagation();
                                                media_held.set(Some((file.clone(), seconds)));
                                            },
                                            "{name}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // The template browser: drag one onto the arrangement.
                    div {
                        "data-template-browser": "",
                        style: "display:flex; align-items:center; gap:4px; font-size:10px; color:{header_ink};",
                        "Templates"
                        for name in timeline_view_model::templates::OFFERED {
                            div {
                                key: "{name}",
                                "data-template": "{name}",
                                style: "padding:2px 6px; border-radius:3px; background:{header_chip}; cursor:grab; white-space:nowrap;",
                                onmousedown: move |evt: MouseEvent| {
                                    evt.stop_propagation();
                                    let at = evt.client_coordinates();
                                    template_held.set(Some((name, at.x, at.y)));
                                },
                                "{name}"
                            }
                        }
                    }
                    if !modes.is_empty() {
                        ModeDropdown {
                            modes: modes.clone(),
                            active_slug: active_mode_slug.clone(),
                            on_mode_change: move |slug: String| {
                                if let Some(handler) = &on_mode_change {
                                    handler.call(slug);
                                }
                            },
                        }
                    }
                }
                TopToolbar {
                    actions: top_actions.into_iter().chain(zoom_actions).collect::<Vec<_>>(),
                }
                // (The keybind profile picker: not on rewrite, with the keymap.)
            }
            div {
                style: "flex:1 1 0; min-height:0; display:flex;",
                // ── TCP + arrange lanes: ONE scroll surface, not two kept
                // in sync. A previous version scrolled the lanes natively
                // and mirrored the position into the TCP column via a
                // signal + transform — every scroll event forced a
                // re-render of this whole component to update that
                // transform, which is exactly the kind of full-tree churn
                // that made the view laggy (the same class of bug the
                // ~30Hz position cursor had — see `PositionCursor`'s doc).
                // There is no signal, no mirroring, and so no lag to fix:
                // the TCP column (`position:sticky; left:0`) and the
                // ruler (`position:sticky; top:0`, nested so its own
                // corner patch also sticks left) are just ordinary
                // content inside the ONE div below that actually scrolls.
                // The browser's compositor moves them together in the
                // same paint, the way a frozen pane in a spreadsheet
                // does — there is no code path where they could drift
                // apart.
                div {
                    style: "position:relative; flex:1 1 0; min-width:0; \
                            overflow:scroll; cursor:default; background:{lanes_ground};",
                    onmounted: {
                        let (origin, surface) = (origin.clone(), surface.clone());
                        move |evt: MountedEvent| {
                            let data = evt.data();
                            *surface.borrow_mut() = Some(data.clone());
                            let origin = origin.clone();
                            spawn(async move {
                                if let Ok(rect) = data.get_client_rect().await {
                                    origin.set((rect.origin.x, rect.origin.y));
                                }
                            });
                        }
                    },
                    // Where the surface is now: measured each time the
                    // pointer comes in (the dock may have moved it).
                    onmouseenter: {
                        let (origin, surface) = (origin.clone(), surface.clone());
                        move |_| {
                            let Some(data) = surface.borrow().clone() else { return };
                            let origin = origin.clone();
                            spawn(async move {
                                if let Ok(rect) = data.get_client_rect().await {
                                    origin.set((rect.origin.x, rect.origin.y));
                                }
                            });
                        }
                    },
                    onscroll: {
                        let (scrolled, view) = (scrolled.clone(), view.clone());
                        move |evt: ScrollEvent| {
                            let at = (evt.scroll_left(), evt.scroll_top());
                            scrolled.set(at);
                            // The wheel (or a scrollbar) scrolled the surface: the
                            // window's view follows, so what it shows is its state.
                            for edit in gesture::scrolled(&view, at.0, at.1) {
                                run(Some(edit));
                            }
                            if let Some(handler) = on_scroll {
                                handler.call(at);
                            }
                        }
                    },
                    // A press takes hold of an item's body or edge, a lane
                    // to swipe, or empty space to select time; letting go
                    // is the one edit that gesture asks for.
                    onmousedown: {
                        let (locate, grabbed, project, timeline, bindings) = (locate.clone(), grabbed.clone(), project.clone(), timeline.clone(), bindings.clone());
                        move |evt: MouseEvent| {
                            let held = held_of(&evt);
                            let at = evt.client_coordinates();
                            grabbed.set(locate(at.x, at.y).and_then(|(at, lane)| {
                                timeline_view_model::drag::press(&project, &timeline, at, lane, f64::from(pixels_per_second), held, &bindings)
                            }));
                        }
                    },
                    onmouseup: {
                        let (locate, grabbed, project, timeline, just_dragged) = (locate.clone(), grabbed.clone(), project.clone(), timeline.clone(), just_dragged.clone());
                        let bindings = bindings.clone();
                        move |evt: MouseEvent| {
                            let Some(grab) = grabbed.take() else { return };
                            let held = held_of(&evt);
                            let at = evt.client_coordinates();
                            if let Some((at, _)) = locate(at.x, at.y) {
                                let edits = timeline_view_model::drag::release(&project, &timeline, grab, at, held, &bindings);
                                just_dragged.set(!edits.is_empty());
                                for edit in edits {
                                    run(Some(edit));
                                }
                            }
                        }
                    },
                    // The pointer, as time and track: from the window's
                    // coordinates, less where this surface is, plus its scroll.
                    onmousemove: {
                        let (origin, scrolled, rows) = (origin.clone(), scrolled.clone(), pointer_rows.clone());
                        move |evt: MouseEvent| {
                            if let Some(handler) = on_pointer {
                                let at = evt.client_coordinates();
                                let ((left, top), (across, down)) = (origin.get(), scrolled.get());
                                let x = at.x - left + across - f64::from(row_w);
                                let y = at.y - top + down - f64::from(RULER_H + BANDS * MARKER_BAND_H);
                                handler.call(Some(gesture::pointer_at(x, y, f64::from(pixels_per_second), &rows)));
                            }
                        }
                    },
                    onmouseleave: move |_| {
                        if let Some(handler) = on_pointer {
                            handler.call(None);
                        }
                    },
                    // Wheel zoom — `zoom.styx`'s real FastTrackStudio scheme:
                    // Alt+wheel zooms vertically (row height), Shift+Alt+wheel
                    // zooms horizontally (timeline), Ctrl+Alt+wheel zooms
                    // both. Plain wheel is left alone — that's the native
                    // scroll this whole view is built on (see the module
                    // doc), not something to intercept.
                    onwheel: move |evt: WheelEvent| {
                        let m = evt.modifiers();
                        // Ctrl+wheel: the timeline zooms about the time
                        // under the pointer (the view's scroll first taken
                        // from the surface, which scrolls natively).
                        if (m.ctrl() || m.meta()) && !m.alt() {
                            evt.prevent_default();
                            let dy = evt.delta().strip_units().y;
                            let at = evt.client_coordinates();
                            if let Some((at, _)) = locate(at.x, at.y) {
                                let (across, _) = scrolled.get();
                                let from = across / view.zoom.max(f64::EPSILON);
                                if (from - view.scroll).abs() * view.zoom > 0.5 {
                                    run(Some(timeline::TimelineAction::ScrollTo { at: from }.into()));
                                }
                                let scrolled_view = timeline::View { scroll: from, ..view.clone() };
                                run(Some(timeline_view_model::drag::zoom_around(&scrolled_view, if dy < 0.0 { 1.25 } else { 0.8 }, at.seconds)));
                            }
                            return;
                        }
                        // The wheel: the tracks scroll (Shift: the time), as the
                        // view's own state, which the surface then follows.
                        if !m.alt() {
                            evt.prevent_default();
                            let by = match evt.delta() {
                                dioxus::html::geometry::WheelDelta::Lines(lines) => gesture::WheelBy::Notches(lines.y),
                                dioxus::html::geometry::WheelDelta::Pixels(px) => gesture::WheelBy::Pixels(px.y),
                                dioxus::html::geometry::WheelDelta::Pages(pages) => gesture::WheelBy::Pages(pages.y),
                            };
                            run(Some(gesture::wheel(&view, by, f64::from(h), m.shift())));
                            return;
                        }
                        evt.prevent_default();
                        let dy = evt.delta().strip_units().y;
                        let factor = if dy < 0.0 { 1.1 } else { 0.9 };
                        if m.ctrl() {
                            run(Some(gesture::zoom_by(&view, f64::from(factor))));
                            vzoom.set((vzoom() * factor).clamp(0.4, 3.0));
                        } else if m.shift() {
                            run(Some(gesture::zoom_by(&view, f64::from(factor))));
                        } else {
                            vzoom.set((vzoom() * factor).clamp(0.4, 3.0));
                        }
                    },
                    div {
                        style: "position:relative; width:{row_w + content_w}px; \
                                height:{RULER_H + BANDS * MARKER_BAND_H + content_h}px;",

                        // Ruler row — sticky to the top; scrolls
                        // horizontally with everything else.
                        div {
                            style: "display:flex; flex-direction:row; position:sticky; \
                                    top:0; z-index:15; height:{RULER_H}px; \
                                    width:{row_w + content_w}px; background:{ruler_bg}; \
                                    border-bottom:1px solid {rule};",
                            // The corner: sticky to the left WITHIN the
                            // already-sticky-top ruler, so it alone stays
                            // put in both directions — the one patch that
                            // needs to, since it sits over the TCP column.
                            div {
                                style: "position:sticky; left:0; z-index:2; flex:0 0 auto; \
                                        width:{row_w}px; height:{RULER_H}px; \
                                        background:{ruler_bg};",
                            }
                            div {
                                "data-ruler": "time",
                                style: "position:relative; flex:1 1 auto; overflow:hidden; cursor:text;",
                                // Plain click moves the edit cursor — REAPER's
                                // own default for `MM_CTX_RULER_CLK` with no
                                // modifier held (the modified variants in
                                // `mouse-profile.styx` are alternates on top
                                // of this base behavior). `element_coordinates`
                                // is already relative to this box's own
                                // origin, which is the timeline's zero — no
                                // scroll-offset math needed, native scroll
                                // already accounts for it.
                                onclick: move |evt: MouseEvent| {
                                    let x = evt.element_coordinates().x as f32;
                                    run(Some(gesture::seek(x, pixels_per_second)));
                                },
                                // A drag across it selects that time.
                                onmousedown: {
                                    let ruler_from = ruler_from.clone();
                                    move |evt: MouseEvent| ruler_from.set(Some(evt.element_coordinates().x as f32))
                                },
                                onmouseup: {
                                    let ruler_from = ruler_from.clone();
                                    move |evt: MouseEvent| {
                                        if let Some(from) = ruler_from.take() {
                                            run(gesture::ruler_drag(from, evt.element_coordinates().x as f32, pixels_per_second));
                                        }
                                    }
                                },
                                for bar in 0..bars {
                                    div {
                                        key: "r{bar}",
                                        "data-bar": "{bar + 1}",
                                        style: "position:absolute; left:{bar as f32 * bar_px}px; top:0; \
                                                height:{RULER_H}px; border-left:1px solid {bar_line}; \
                                                padding-left:4px; font-size:9px; \
                                                line-height:{RULER_H}px; color:{ruler_ink}; \
                                                font-family:Fira Sans, DejaVu Sans, sans-serif; \
                                                pointer-events:none;",
                                        "{bar + 1}"
                                    }
                                }
                            }
                        }

                        // Regions lane, then Markers lane — REAPER's own
                        // default ruler layout (two fixed lanes above the
                        // track area; `Marker::lane`/`Region::lane` only
                        // add MORE lanes past v7.62, out of scope here).
                        // What the Organize toolbar's Count In/=START/
                        // section/=END buttons actually write
                        // (`session::keyflow::actions::dispatch` against
                        // the real `daw-standalone` backend, not REAPER).
                        // Both sticky to the top just below the ruler,
                        // same nested-sticky-corner trick, so the whole
                        // stack reads as one frozen header while still
                        // scrolling horizontally with the timeline.
                        //
                        // Clicking either lane's empty space also moves
                        // the edit cursor — same behavior as the ruler
                        // itself (REAPER's `MM_CTX_MARKERLANES` has no
                        // unmodified override, so the base ruler-click
                        // behavior applies there too).
                        for (lane_index, label, lane_top) in [
                            ("regions", "Regions", RULER_H),
                            ("markers", "Markers", RULER_H + MARKER_BAND_H),
                        ] {
                            {
                                rsx! {
                                div {
                                    key: "{lane_index}",
                                    style: "display:flex; flex-direction:row; position:sticky; \
                                            top:{lane_top}px; z-index:14; height:{MARKER_BAND_H}px; \
                                            width:{row_w + content_w}px; \
                                            background:{band_ground}; \
                                            border-bottom:1px solid {rule};",
                                    div {
                                        style: "position:sticky; left:0; z-index:2; flex:0 0 auto; \
                                                width:{row_w}px; height:{MARKER_BAND_H}px; \
                                                background:{band_ground}; \
                                                font-size:9px; color:{ruler_ink}; display:flex; \
                                                align-items:center; padding-left:4px; \
                                                font-family:Fira Sans, DejaVu Sans, sans-serif;",
                                        "{label}"
                                    }
                                    div {
                                        style: "position:relative; flex:1 1 auto; overflow:hidden; cursor:text;",
                                        onclick: move |evt: MouseEvent| {
                                            let x = evt.element_coordinates().x as f32;
                                            run(Some(gesture::seek(x, pixels_per_second)));
                                        },
                                        if lane_index == "regions" {
                                            for region in regions.iter() {
                                                {
                                                    let start = region.time_range.start.seconds().unwrap_or(0.0) as f32;
                                                    let end = region.time_range.end.seconds().unwrap_or(0.0) as f32;
                                                    let left = start * pixels_per_second;
                                                    let w = ((end - start) * pixels_per_second).max(2.0);
                                                    let ground = region.color.map_or(look.ruler.region, rgb);
                                                    let (bg, region_ink) = (ground.css(), ink_on(&look, ground));
                                                    rsx! {
                                                        div {
                                                            key: "region-{region.id:?}",
                                                            title: "{region.name}",
                                                            style: "position:absolute; left:{left}px; top:2px; \
                                                                    width:{w}px; height:{MARKER_BAND_H - 4.0}px; \
                                                                    background:{bg}; border-radius:2px; \
                                                                    overflow:hidden; white-space:nowrap; \
                                                                    font-size:9px; font-weight:600; color:{region_ink}; \
                                                                    padding:0 4px; line-height:{MARKER_BAND_H - 4.0}px; \
                                                                    font-family:Fira Sans, DejaVu Sans, sans-serif; \
                                                                    pointer-events:none;",
                                                            "{region.name}"
                                                        }
                                                    }
                                                }
                                            }
                                        } else {
                                            for marker in markers.iter() {
                                                {
                                                    let pos = marker.position.seconds().unwrap_or(0.0) as f32;
                                                    let left = pos * pixels_per_second;
                                                    let ground = marker.color.map_or(look.ruler.marker, rgb);
                                                    let (bg, marker_ink) = (ground.css(), ink_on(&look, ground));
                                                    rsx! {
                                                        div {
                                                            key: "marker-{marker.id:?}",
                                                            title: "{marker.name}",
                                                            style: "position:absolute; left:{left}px; top:2px; \
                                                                    max-width:120px; height:{MARKER_BAND_H - 4.0}px; \
                                                                    background:{bg}; border-radius:2px; \
                                                                    overflow:hidden; white-space:nowrap; \
                                                                    font-size:9px; font-weight:600; color:{marker_ink}; \
                                                                    padding:0 4px; line-height:{MARKER_BAND_H - 4.0}px; \
                                                                    font-family:Fira Sans, DejaVu Sans, sans-serif; \
                                                                    pointer-events:none;",
                                                            "{marker.name}"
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

                        // The song's tempo and key, under the markers.
                        SongBands {
                            tempo: song_lanes::tempo_marks(&project),
                            keys: song_lanes::key_marks(&project),
                            chords: song_lanes::chord_marks(&project),
                            top: RULER_H + 2.0 * MARKER_BAND_H,
                            row_w,
                            content_w,
                            pixels_per_second,
                            bar_seconds: bar_secs,
                            retyping: retyping(),
                            on_add_tempo: {
                                let project = project.clone();
                                move |at: f64| run(Some(song_lanes::add_tempo_point(&project, at)))
                            },
                            on_retype: {
                                let song = song_lanes::SongHead::of(&project);
                                move |what: song_lanes::Retype| retyping.set(Some(song_lanes::Retyping { what, typed: String::new(), song: song.clone() }))
                            },
                            // A chord typed where the band was double-clicked:
                            // the chart's chord there, or a first chart.
                            on_chords: {
                                let project = project.clone();
                                move |at: f64| {
                                    let what = song_lanes::retype_chords_at(&project, at);
                                    retyping.set(Some(song_lanes::Retyping { what, typed: String::new(), song: song_lanes::SongHead::of(&project) }));
                                }
                            },
                        }

                        // TCP — sticky to the left; scrolls vertically
                        // with everything else (it's ordinary flow
                        // content directly below the ruler, not absolute
                        // — that's what lets `position:sticky` work).
                        div {
                            "data-tcp": "",
                            style: "position:sticky; left:0; z-index:10; width:{row_w}px; overflow:hidden; \
                                    background:{panel_ground};",
                            for (kind , _ , row_height) in plan.iter().copied() {
                                match kind {
                                    ArrangeRowKind::Track(i) => rsx! {
                                        TrackRow {
                                            key: "{tracks[i].guid}",
                                            track: tracks[i].clone(),
                                            index: i as u32,
                                            height: row_h,
                                            depth: depths[i],
                                            collapsed: matches!(tracks[i].id, mixer::StripId::Track(track) if view.is_folded(track)),
                                            onfoldertoggle: {
                                                let (track, timeline) = (tracks[i].clone(), timeline.clone());
                                                move |_| run(mixer_view_model::fold(&track, &timeline).map(Edit::from))
                                            },
                                            selected: tracks[i].selected,
                                            renaming: match (renaming(), tracks[i].id) {
                                                (Some(typing), mixer::StripId::Track(track)) if typing.track == track => Some(typing.typed),
                                                _ => None,
                                            },
                                            onknob: {
                                                let (id, project) = (tracks[i].id, project.clone());
                                                move |(knob, y): (gesture::Knob, f32)| {
                                                    // The track panel shows tracks' knobs (the master has none here).
                                                    if let mixer::StripId::Track(track) = id {
                                                        let strip = project.mixer.strip(track);
                                                        let value = match knob {
                                                            gesture::Knob::Volume => strip.gain,
                                                            gesture::Knob::Pan => strip.pan,
                                                        };
                                                        knob_held.set(Some((knob, id, value, y)));
                                                    }
                                                }
                                            },
                                            onenvelopes: {
                                                let (id, project) = (tracks[i].id, project.clone());
                                                move |()| {
                                                    if let mixer::StripId::Track(track) = id {
                                                        run(timeline_view_model::envelope::show_envelopes(&project, track));
                                                    }
                                                }
                                            },
                                            onhits: {
                                                let (id, project) = (tracks[i].id, project.clone());
                                                move |()| {
                                                    if let mixer::StripId::Track(track) = id {
                                                        run(Some(timeline_view_model::editing_ui::hits(&project, track)));
                                                    }
                                                }
                                            },
                                            onbestcomp: {
                                                let id = tracks[i].id;
                                                move |()| {
                                                    if let mixer::StripId::Track(track) = id {
                                                        run(Some(timeline_view_model::editing_ui::best_comp(track)));
                                                    }
                                                }
                                            },
                                            onselect: {
                                                let id = tracks[i].id;
                                                move |add: bool| {
                                                    if let mixer::StripId::Track(track) = id {
                                                        run(Some(gesture::select_track(track, add)));
                                                    }
                                                }
                                            },
                                            ongrab: {
                                                let id = tracks[i].id;
                                                move |()| {
                                                    if let mixer::StripId::Track(track) = id {
                                                        track_held.set(Some(track));
                                                    }
                                                }
                                            },
                                            onrename: {
                                                let id = tracks[i].id;
                                                move |()| {
                                                    if let mixer::StripId::Track(track) = id {
                                                        renaming.set(Some(gesture::Renaming { track, typed: String::new() }));
                                                    }
                                                }
                                            },
                                        }
                                    },
                                    ArrangeRowKind::EnvelopeLane { track, lane } => {
                                        let view = &env_lanes_snapshot[&tracks[track].guid][lane];
                                        let fx_param = view.envelope.name.contains('/');
                                        rsx! {
                                            EnvcpRow {
                                                key: "e{track}-{lane}",
                                                name: view.envelope.name.clone(),
                                                height: row_height,
                                                fx_param,
                                                armed: true,
                                            }
                                        }
                                    }
                                }
                            }
                            // The empty space under the last track: a
                            // double-click adds a track (REAPER's).
                            div {
                                "data-tcp-empty": "",
                                style: "width:{row_w}px; height:{(h - RULER_H - BANDS * MARKER_BAND_H - plan.iter().map(|(_, top, height)| top + height).fold(0.0_f32, f32::max)).max(MARKER_BAND_H)}px; \
                                        background:{look.chrome.surface_deep.css()};",
                                ondoubleclick: {
                                    let project = project.clone();
                                    move |_| run(Some(gesture::add_track(&project)))
                                },
                            }
                        }

                        // Arrange content — absolute, laid out to the
                        // right of the TCP and below the ruler, in the
                        // SAME scroll box as both.
                        div {
                            "data-lanes": "origin",
                            style: "position:absolute; left:{row_w}px; top:{RULER_H + BANDS * MARKER_BAND_H}px;",
                            // This person's razor areas: a tinted box on each
                            // track's row, the pointer passing through to the lanes.
                            for (n, (name, left, top, width, height)) in razor_boxes.iter().cloned().enumerate() {
                                div {
                                    key: "razor{n}",
                                    "data-razor": "{n}",
                                    "data-track-name": "{name}",
                                    style: "position:absolute; left:{left}px; top:{top}px; width:{width}px; height:{height}px; \
                                            background:{razor_fill}; border:1px solid {razor_edge}; \
                                            box-sizing:border-box; pointer-events:none; z-index:6;",
                                }
                            }
                            // This person's time selection, over every lane: a
                            // light band the pointer passes through.
                            if let Some(range) = timeline.presence.time_selection {
                                div {
                                    "data-time-selection": "{range.start:.3}-{range.end:.3}",
                                    style: "position:absolute; left:{range.start as f32 * pixels_per_second}px; top:0; \
                                            width:{((range.end - range.start) as f32 * pixels_per_second).max(1.0)}px; height:{content_h}px; \
                                            background:{selection_fill}; border-left:1px solid {selection_edge}; \
                                            border-right:1px solid {selection_edge}; pointer-events:none; z-index:5;",
                                }
                            }
                            ArrangeCanvas {
                                lane_bands,
                                tracks,
                                items: item_list,
                                outlined,
                                // A MIDI item's notes; an audio item's waveform comes from
                                // the peak store (`Waves`). Envelopes over the media lane:
                                // not drawn yet.
                                // A lighting item's clips, on its lanes.
                                previews: {
                                    let mut previews = timeline_view_model::note_previews(&project);
                                    previews.extend(timeline_view_model::light_previews(&project));
                                    previews
                                },
                                envelopes: HashMap::new(),
                                env_lanes: env_lanes_snapshot,
                                width: content_w,
                                height: content_h,
                                pixels_per_second,
                                row_h,
                                bar_px,
                                beat_px,
                                draw_beats,
                                bars,
                                play_position,
                                edit_position,
                                // A plain click: this item and nothing else, or
                                // nothing on empty lane space. The selection is
                                // the timeline's, so it shows when the new
                                // presence comes back.
                                on_item_click: {
                                    let just_dragged = just_dragged.clone();
                                    move |(guid, add): (Option<String>, bool)| {
                                    // The click that ends a drag isn't a click.
                                    if just_dragged.replace(false) {
                                        return;
                                    }
                                    run(Some(gesture::select_item(guid.as_deref().and_then(timeline_view_model::item_of), add)));
                                }
                                },
                                // A drag sets the lane's height in the document.
                                // (Old Studio wrote each move through too; each is
                                // a "Automation lane" step until the document
                                // coalesces a gesture.)
                                on_envelope_press: {
                                    let (lanes, project) = (env_lanes_for_resize.clone(), project.clone());
                                    move |press: EnvelopePress| {
                                        let Some(id) = lanes.get(&press.guid).and_then(|lanes| lanes.get(press.lane)).map(|view| view.id) else { return };
                                        let pps = f64::from(pixels_per_second);
                                        if press.draw {
                                            draw_held.set(Some((id, press)));
                                            return;
                                        }
                                        match timeline_view_model::envelope::point_at(&project, id, press.seconds, press.lane_value, pps, press.height) {
                                            Some(index) => point_held.set(Some((id, index, press))),
                                            None if press.add => run(timeline_view_model::envelope::add_point(&project, id, press.seconds, press.lane_value)),
                                            None => {}
                                        }
                                    }
                                },
                                // A lane's foot pressed: held until it's let go.
                                on_lane_resize: {
                                    let lanes = env_lanes_for_resize.clone();
                                    move |(guid, lane, grab_y): (String, usize, f32)| {
                                        let view = lanes.get(&guid).and_then(|lanes| lanes.get(lane));
                                        if let Some(view) = view {
                                            lane_held.set(Some((view.id, view.height, grab_y)));
                                        }
                                    }
                                },
                            }
                        }
                    }
                }
                RightToolbar { actions: vec![] }
            }
        }
    }
}


// What a key, a ruler click, an item click and a lane drag ask for are the
// view model's (`timeline_view_model::gesture`): old
// `execute_transport_action`, `seek_to_seconds`, `select_only_item` and
// `move_edit_cursor_by_measure` called the engine; `fetch_preview` read
// peaks and MIDI notes no contract offers yet.

/// A press on an envelope lane: which track's lane, where in time and at
/// what height (0 at the foot, 1 at the top), whether Shift adds a point,
/// and the window position and lane height the drag that may follow is
/// measured from.
#[derive(Debug, Clone, PartialEq)]
pub struct EnvelopePress {
    pub guid: String,
    pub lane: usize,
    pub seconds: f64,
    pub lane_value: f64,
    pub add: bool,
    /// Ctrl held: a line drawn from here to where it's let go.
    pub draw: bool,
    pub client: (f64, f64),
    pub height: f64,
}

/// The modifier keys an event was sent with, as the bindings read them:
/// Cmd counts as Ctrl (macOS), Option is Alt.
fn held_of(evt: &MouseEvent) -> timeline_view_model::bindings::Held {
    let held = evt.modifiers();
    timeline_view_model::bindings::Held { ctrl: held.ctrl() || held.meta(), shift: held.shift(), alt: held.alt() }
}

/// The song's tempo and key bands under the ruler, sticky as the regions
/// and markers are: each tempo change with its meter, each key change. A
/// double-click on the tempo band adds a tempo point there; on a meter or a
/// key, starts typing a new one (shown as it's typed).
#[component]
fn SongBands(
    tempo: Vec<song_lanes::TempoMark>,
    keys: Vec<song_lanes::KeyMark>,
    chords: Vec<song_lanes::ChordMark>,
    top: f32,
    row_w: f32,
    content_w: f32,
    pixels_per_second: f32,
    /// A bar's length: tempo points and key changes land on the nearest bar.
    bar_seconds: f64,
    retyping: Option<song_lanes::Retyping>,
    on_add_tempo: EventHandler<f64>,
    on_retype: EventHandler<song_lanes::Retype>,
    on_chords: EventHandler<f64>,
) -> Element {
    let look = use_look();
    let (ground, ink, rule) = (look.ruler.ground.css(), look.ruler.ink_dim.css(), look.ruler.rule.css());
    // A tempo, a meter and a key: each its own chip colour from the look.
    let (tempo_chip, meter_chip, key_chip) = (look.ruler.region.css(), look.chrome.control_active.css(), look.chrome.accent.shade(-0.35).css());
    let chord_chip = look.ruler.marker.shade(-0.3).css();
    let typed = |what: &song_lanes::Retype| retyping.as_ref().filter(|r| &r.what == what).map(|r| format!("{}|", r.typed));
    let band = |n: f32| format!(
        "display:flex; flex-direction:row; position:sticky; top:{}px; z-index:14; height:{MARKER_BAND_H}px; width:{}px; background:{ground}; border-bottom:1px solid {rule};",
        top + n * MARKER_BAND_H,
        row_w + content_w
    );
    let label = format!(
        "position:sticky; left:0; z-index:2; flex:0 0 auto; width:{row_w}px; height:{MARKER_BAND_H}px; background:{ground}; font-size:9px; color:{ink}; display:flex; align-items:center; padding-left:4px; font-family:Fira Sans, DejaVu Sans, sans-serif;"
    );
    let chip = |left: f32, colour: &str| format!(
        "position:absolute; left:{left}px; top:2px; height:{}px; line-height:{}px; padding:0 4px; border-radius:2px; background:{colour}; color:#fff; font-size:9px; font-weight:600; white-space:nowrap; font-family:Fira Sans, DejaVu Sans, sans-serif;",
        MARKER_BAND_H - 4.0,
        MARKER_BAND_H - 4.0
    );
    rsx! {
        div { style: "{band(0.0)}",
            div { style: "{label}", "Tempo" }
            div {
                "data-song-band": "tempo",
                style: "position:relative; flex:1 1 auto; overflow:hidden;",
                ondoubleclick: move |evt: MouseEvent| on_add_tempo.call(song_lanes::on_bar(evt.element_coordinates().x / f64::from(pixels_per_second.max(f32::EPSILON)), bar_seconds)),
                for mark in tempo.iter() {
                    {
                        let what = song_lanes::Retype::Signature { index: mark.index };
                        let meter = typed(&what).unwrap_or_else(|| format!("{}/{}", mark.signature.numerator, mark.signature.denominator));
                        let bpm_shown = typed(&song_lanes::Retype::Tempo { index: mark.index }).unwrap_or_else(|| format!("{:.0}", mark.bpm));
                        let left = mark.at as f32 * pixels_per_second;
                        rsx! {
                            div {
                                key: "t{mark.at}",
                                "data-tempo-point": "{mark.index.map_or(0, |i| i + 1)}",
                                "data-at": "{mark.at:.3}",
                                style: "{chip(left, &tempo_chip)}",
                                ondoubleclick: {
                                    let what = song_lanes::Retype::Tempo { index: mark.index };
                                    move |evt: MouseEvent| {
                                        evt.stop_propagation();
                                        on_retype.call(what.clone());
                                    }
                                },
                                "{bpm_shown}"
                            }
                            div {
                                "data-signature": "{mark.index.map_or(0, |i| i + 1)}",
                                style: "{chip(left + 30.0, &meter_chip)}",
                                ondoubleclick: move |evt: MouseEvent| {
                                    evt.stop_propagation();
                                    on_retype.call(what.clone());
                                },
                                "{meter}"
                            }
                        }
                    }
                }
            }
        }
        div { style: "{band(1.0)}",
            div { style: "{label}", "Key" }
            div {
                "data-song-band": "key",
                style: "position:relative; flex:1 1 auto; overflow:hidden;",
                ondoubleclick: move |evt: MouseEvent| {
                    let at = song_lanes::on_bar(evt.element_coordinates().x / f64::from(pixels_per_second.max(f32::EPSILON)), bar_seconds);
                    on_retype.call(song_lanes::Retype::Key { at });
                },
                for mark in keys.iter() {
                    div {
                        key: "k{mark.at}",
                        "data-key": "{mark.name}",
                        style: "{chip(mark.at as f32 * pixels_per_second, &key_chip)} pointer-events:none;",
                        "{mark.name}"
                    }
                }
                if let Some(typing) = retyping.as_ref().and_then(|r| match r.what { song_lanes::Retype::Key { at } => Some((at, r.typed.clone())), _ => None }) {
                    div {
                        "data-key-typing": "",
                        style: "{chip(typing.0 as f32 * pixels_per_second, &key_chip)} pointer-events:none;",
                        "{typing.1}|"
                    }
                }
            }
        }
        div { style: "{band(2.0)}",
            div { style: "{label}", "Chords" }
            div {
                "data-song-band": "chords",
                style: "position:relative; flex:1 1 auto; overflow:hidden;",
                ondoubleclick: move |evt: MouseEvent| on_chords.call(f64::from(evt.element_coordinates().x as f32 / pixels_per_second.max(f32::EPSILON))),
                for (n, chord) in chords.iter().enumerate() {
                    div {
                        key: "c{n}",
                        "data-chord": "{chord.name}",
                        "data-chord-bar": "{chord.bar}",
                        style: "{chip(chord.start as f32 * pixels_per_second, &chord_chip)} pointer-events:none;",
                        "{chord.name}"
                    }
                }
                if let Some((at, typed)) = retyping.as_ref().and_then(|r| match r.what {
                    song_lanes::Retype::Chords => Some((0.0, r.typed.clone())),
                    song_lanes::Retype::Chord { at, .. } => Some((at, r.typed.clone())),
                    _ => None,
                }) {
                    div {
                        "data-chords-typing": "",
                        style: "{chip(at as f32 * pixels_per_second, &chord_chip)} pointer-events:none;",
                        "{typed}|"
                    }
                }
            }
        }
    }
}

/// A track's take lanes drawn: its key, how many, and each lane's band
/// (index, top, height).
type LaneBand = (String, usize, Vec<(usize, f64, f64)>);

/// A track whose lanes show, its lanes, and each lane's band.
type ShownLanes = (track::TrackId, Vec<comping::LaneId>, Vec<(usize, f64, f64)>);

/// Where a point of the canvas is: the time and track under it, and the
/// take lane, if one.
type Locate = std::rc::Rc<dyn Fn(f64, f64) -> Option<(gesture::PointerAt, Option<comping::LaneId>)>>;

/// The view's box until it's measured: large, so the ruler, its bars and
/// the lanes reach past any window and the surface clips them. (A measure
/// is refused while the document is busy, which is whenever a task asks,
/// and Blitz sends no resize events, so the view may never learn its size:
/// a host that knows it should say. Was 800 × 600: the ruler and lanes
/// stopped there in every window.)
const UNMEASURED: (f32, f32) = (3840.0, 2160.0);

/// Pending once, then ready: lets the host lay out (and poll again) before
/// what follows runs.
struct Yield(bool);

impl std::future::Future for Yield {
    type Output = ();

    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        if self.0 {
            return std::task::Poll::Ready(());
        }
        self.0 = true;
        cx.waker().wake_by_ref();
        std::task::Poll::Pending
    }
}
