//! The arrangement view — ruler, bands, lanes, items, envelopes, cursors —
//! every part of it a page of the look's pack (`crate::painted`).
//!
//! The view lays things out (where each row, item, bar and mark is, from
//! the view model) and says what each shows; the pack draws it. The lanes
//! share the track panel's row pitch (a row plus its divider), so a row in
//! one panel is the same row in the other.
//!
//! # What Blitz allows here
//!
//! Checked against blitz.is/status/css before this was built: flexbox and
//! absolute positioning are solid, `overflow:scroll` works but `auto` does
//! not, and there is no `position:sticky` — so the ruler is a sibling of
//! the lane area rather than a sticky header, and scrolling is deferred
//! until the panel needs it (the preview draws a window, not a viewport).

use std::{cell::Cell, collections::HashMap, rc::Rc};

use crate::painted::{self, picture, place};
use crate::tcp::{EmptyPanel, EnvcpRow, TrackRow, panel_width};
use ::theme::pages::Values;
use crate::toolbars::{ModeDropdown, ModeOption, RightToolbar, ToolbarAction, TopToolbar};
use crate::prelude::*;
use ::theme::{current::use_look, look::Look};
use mixer_store::{use_strips, use_track_store};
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
    /// Renders of other people's pointers' leaf.
    pub pointers: Cell<u32>,
    /// Renders of everyone's selections' leaf.
    pub selections: Cell<u32>,
}

impl Renders {
    /// Every count, by name.
    pub fn all(&self) -> Vec<(&'static str, u32)> {
        vec![("waveform", self.waveforms.get()), ("pointers", self.pointers.get()), ("selections", self.selections.get())]
    }

    /// One more render of `part`, when a host counts them.
    pub(crate) fn count(part: impl Fn(&Renders) -> &Cell<u32>) {
        if let Some(renders) = try_use_context::<Rc<Renders>>() {
            let cell = part(&renders);
            cell.set(cell.get() + 1);
        }
    }
}

/// An envelope's colour, from the look's lane tokens: `lane.volume`,
/// `lane.pan` (pan and width), `lane.other`, handed to its pages as
/// `lane.tint`. (Old `EnvelopePreview::colour`.)
fn envelope_colour(envelope: &EnvelopePreview, look: &Look) -> ::theme::Color {
    let name = envelope.name.to_ascii_lowercase();
    if name.contains("volume") {
        look.lanes.volume
    } else if name.contains("pan") || name.contains("width") {
        look.lanes.pan
    } else {
        look.lanes.other
    }
}

/// A project colour (`0xRRGGBB`) as a look colour.
fn rgb(c: u32) -> ::theme::Color {
    painted::rgb(c)
}

/// A page put in the canvas at `left, top`: its picture, the pointer
/// passing through (what a press takes hold of is the view model's).
fn placed(drawn: &::theme::pages::Drawn, left: f32, top: f32, z: i32) -> Element {
    rsx! {
        div {
            style: "position:absolute; left:{left}px; top:{top}px; line-height:0; pointer-events:none; z-index:{z};",
            dangerous_inner_html: "{drawn.svg}",
        }
    }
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
/// The tool bar over the arrangement.
const HEADER_H: f32 = 30.0;
/// The bands under the ruler: regions, markers, tempo, and (unless a
/// window leaves them out) key and chords.
const fn bands(key_and_chords: bool) -> f32 {
    if key_and_chords { 5.0 } else { 3.0 }
}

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
    #[props(default = 70.0)]
    row_h: f32,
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
    /// Who this person is: their edit cursor is a presence page.
    #[props(default)]
    me: timeline_view_model::people::Someone,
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
    use_context_provider(painted::PageCache::default);
    let ground = look.arrange.ground.css();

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

    let ruler = painted::draw(&look, "ruler", (width, RULER_H + 1.0), &Values::new(), "ruler");
    rsx! {
        div {
            style: "position:relative; width:{width}px; height:{height}px; \
                    background:{ground}; overflow:hidden; \
                    display:flex; flex-direction:column;",

            // ── The ruler ── no scrollbar of its own; mirrors the lanes'
            // real horizontal scroll via `scroll_x`.
            div {
                style: "position:relative; height:{RULER_H + 1.0}px; flex:0 0 auto; overflow:hidden;",
                {picture(&ruler, 0.0, 0.0)}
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
                        RulerBar { key: "r{bar}", bar, left: bar as f32 * bar_px, width: bar_px, beats: 4 }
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
                    play_position,
                    edit_position,
                    me: me.clone(),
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
    /// Its page: `cursor.play` or `cursor.edit`.
    role: &'static str,
    /// Whose it is, for a presence page (`cursor.edit`: this person's).
    #[props(default)]
    person: Option<timeline_view_model::people::Someone>,
) -> Element {
    let look = use_look();
    // The cursor's picture changes only with its height, whose it is and
    // the look: a move is the box's left, nothing redrawn.
    let drawn = use_memo(use_reactive!(|height, look, person| {
        let (values, width) = match &person {
            Some(me) => (
                crate::presence::person_values(&timeline_view_model::people::Someone { is_me: true, ..me.clone() }),
                crate::presence::authored(&look, role, (1.0, height)).0,
            ),
            None => (Values::new(), 1.0),
        };
        (painted::draw(&look, role, (width, height), &values, role), width)
    }));
    let width = drawn.read().1;
    rsx! {
        div {
            "data-cursor": "{role}",
            style: "position:absolute; top:0; left:{position() * pixels_per_second}px; \
                    width:{width}px; height:{height}px; line-height:0; pointer-events:none; z-index:7;",
            dangerous_inner_html: "{drawn.read().0.svg}",
        }
    }
}

/// One bar on the ruler, drawn by `ruler.bar`: its line, its number and a
/// tick per beat. Its box carries `data-bar` (what "… at bar 5" points at).
#[component]
fn RulerBar(bar: usize, left: f32, width: f32, beats: u32) -> Element {
    let look = use_look();
    let values = Values::new()
        .flag("tick.bar", true)
        .text("tick.label", &(bar + 1).to_string())
        .flag("tick.labelled", true)
        .num("tick.beats", f64::from(beats))
        .num("tick.beat_w", f64::from(width / beats.max(1) as f32));
    let drawn = painted::draw(&look, "ruler.bar", (width, RULER_H), &values, &format!("bar{bar}"));
    rsx! {
        div {
            "data-bar": "{bar + 1}",
            style: "position:absolute; left:{left}px; top:0; width:{width}px; height:{RULER_H}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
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
    #[props(default = 70.0)] row_h: f32,
    bar_px: f32,
    beat_px: f32,
    draw_beats: bool,
    bars: usize,
    play_position: ReadSignal<f32>,
    edit_position: ReadSignal<f32>,
    /// Who this person is: their edit cursor is a presence page.
    #[props(default)]
    me: timeline_view_model::people::Someone,
    /// Fired with an item's guid on plain click (select), or with `None`
    /// on a click that hit empty lane space (deselect all) — REAPER's
    /// `MM_CTX_ITEMLOWER_CLK` / `MM_CTX_TRACK_CLK` defaults.
    #[props(default)]
    on_item_click: Option<EventHandler<(Option<String>, bool)>>,
    /// Items someone else has selected, by guid, with their colour.
    #[props(default)]
    /// Tracks whose lanes are shown, by guid: how many lanes, and the
    /// comp's areas as (lane index, start, end) seconds.
    #[props(default)]
    lane_bands: Vec<LaneBand>,
) -> Element {
    let look = use_look();
    // One line of the grid, drawn once for this height: every bar (and
    // beat) line is the same picture, placed.
    let bar_line = painted::draw(&look, "grid.bar", (1.0, height), &Values::new().flag("tick.bar", true), "grid-bar");
    let beat_line = painted::draw(&look, "grid.beat", (1.0, height), &Values::new(), "grid-beat");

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

            // The grid, each lane's ground and the items are the canvas's
            // (`arrangement-canvas`), painted under this.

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
                    let bands = lane_bands.iter().find(|(guid, _, _)| *guid == track.guid).map(|(_, lanes, areas)| (*lanes, areas.clone()));
                    let own = track.color.map(rgb);
                    let lane = painted::draw(
                        &look,
                        "lane.track",
                        (content_w, row_h + 1.0),
                        &Values::new()
                            .color("track.color", look.track(own))
                            .flag("track.has_color", own.is_some())
                            .flag("track.selected", track.selected)
                            .color("track.tint", look.track(own))
                            .flag("track.mute", track.muted)
                            .flag("lane.alt", i % 2 == 1)
                            .num("lane.takes", bands.as_ref().map_or(0.0, |(lanes, _)| *lanes as f64)),
                        &format!("lane{}", track.guid),
                    );
                    let take = |n: usize, lanes: usize, active: bool| {
                        painted::draw(
                            &look,
                            "lane.take",
                            (content_w, row_h / lanes as f32),
                            &Values::new()
                                .num("take.index", n as f64)
                                .num("take.count", lanes as f64)
                                .flag("take.active", active)
                                .color("track.color", look.track(own))
                                .flag("track.has_color", own.is_some()),
                            &format!("take{}-{n}", track.guid),
                        )
                    };
                    rsx! {
                        div {
                            key: "{track.guid}",
                            "data-track": "{track.guid}",
                            "data-track-name": "{track.name}",
                            style: "position:absolute; left:0; top:{top}px; \
                                    width:{content_w}px; height:{row_h + 1.0}px;",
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
                                                height:{row_h / lanes as f32}px; line-height:0; pointer-events:none;",
                                        dangerous_inner_html: "{take(n, lanes, areas.iter().any(|(lane, _, _)| *lane == n)).svg}",
                                    }
                                }
                                for (n, (lane, start, end)) in areas.iter().copied().enumerate() {
                                    {
                                        let (w, h) = (((end - start) as f32 * pixels_per_second).max(1.0), row_h / lanes as f32);
                                        let area = painted::draw(&look, "comp.area", (w, h), &Values::new().num("take.index", lane as f64).num("take.count", lanes as f64), &format!("comp{}-{n}", track.guid));
                                        rsx! {
                                            div {
                                                key: "area{n}",
                                                "data-comp-area": "{lane}:{start}-{end}",
                                                "data-comp-lane": "{lane + 1}",
                                                style: "position:absolute; left:{start as f32 * pixels_per_second}px; \
                                                        top:{row_h * lane as f32 / lanes as f32}px; width:{w}px; height:{h}px; \
                                                        line-height:0; pointer-events:none;",
                                                dangerous_inner_html: "{area.svg}",
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // The items on screen, as the boxes scripts and tests find
            // them by (the canvas draws them).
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
                                EnvelopeOver {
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
                        let lane_h = *h;
                        let tint = envelope_colour(&view.envelope, &look);
                        let own = tracks[*track].color.map(rgb);
                        let points: Vec<(f32, f32)> = view.envelope.points.clone();
                        let drawn = painted::draw_with(
                            &look,
                            "lane.envelope",
                            (content_w, lane_h + 1.0),
                            &Values::new()
                                .text("lane.name", &view.envelope.name)
                                .color("lane.tint", tint)
                                .color("track.color", look.track(own))
                                .flag("track.has_color", own.is_some()),
                            &format!("env{track}-{lane}"),
                            Some(&format!("{pixels_per_second}:{points:?}")),
                            &mut |canvas, slot| {
                                if slot.name == "curve" {
                                    crate::slots::curve(canvas, slot, &points, pixels_per_second);
                                }
                            },
                        );
                        // Where the lane's foot is (the page says): what a
                        // resize takes hold of.
                        let foot = place(&drawn, "foot");
                        let point = painted::draw(&look, "envelope.point", (7.0, 7.0), &Values::new().color("lane.tint", tint).flag("point.selected", false), "pt");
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
                                        width:{content_w}px; height:{h + 1.0}px;",
                                {picture(&drawn, 0.0, 0.0)}
                                // Its points, where a press takes hold of one.
                                for (n, x, y) in marks.iter().copied() {
                                    div {
                                        key: "pt{n}",
                                        "data-envelope-point": "{n + 1}",
                                        style: "position:absolute; left:{x - 3.5}px; top:{y - 3.5}px; width:7px; height:7px; \
                                                line-height:0; pointer-events:none;",
                                        dangerous_inner_html: "{point.svg}",
                                    }
                                }
                            }
                            for (a, ai) in view.automation_items.iter().enumerate() {
                                AutomationItemBlock {
                                    key: "ai{track}-{lane}-{a}",
                                    item: ai.clone(),
                                    top: *top,
                                    height: *h,
                                    pixels_per_second,
                                    colour: tint,
                                }
                            }
                            if let Some(foot) = foot {
                                {
                                    rsx! {
                                        // The lane's foot, where the page puts it: its
                                        // press is the lane height tool's (#1138).
                                        div {
                                            style: "position:absolute; left:0; top:{*top}px; width:{content_w}px; height:0; z-index:3;",
                                            div {
                                                "data-lane-foot": "{view.envelope.name}",
                                                "data-track-name": "{tracks[*track].name}",
                                                style: "{foot} cursor:ns-resize;",
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // The cursors are the canvas's (`arrangement_canvas::cursor`).
        }
    }
}

/// The page an item of `kind` is drawn by (`item.audio`, `item.midi`, …);
/// one the pack lacks is FTS's.
pub(crate) fn item_page(kind: &str, media: bool) -> &'static str {
    match kind {
        "audio" if media => "item.audio",
        // A shut folder's span: drawn as audio, its children's waveforms in it.
        "folder" => "item.audio",
        "midi" => "item.midi",
        "cue" | "lighting" | "light" => "item.lighting",
        "video" => "item.video",
        _ => "item.empty",
    }
}

/// One item on a lane, drawn by its kind's page: the pack draws the block,
/// its name, its fades and edges and how it shows selected, muted, locked
/// or offline; the view fills its slot (`%peaks`, `%notes`, `%swatches`)
/// with what only the engine has, in the ink the page gives it.
///
/// Its edges and fade handles are boxes where the page puts its hit areas
/// (`data-edge`, `data-fade`), for a person or a script to aim at; what a
/// press there does is the view model's (`drag::press`).
/// What an item's page is handed: its name, colour, state and fades.
pub(crate) fn item_values(look: &Look, item: &Item, track_colour: Option<u32>, offline: bool, pixels_per_second: f32) -> Values {
    let label = item.label.clone().unwrap_or_default();
    let own = item.color.or(track_colour).map(rgb);
    Values::new()
        .text("item.name", &label)
        .flag("item.labelled", !label.is_empty())
        .color("item.color", own.map_or(look.tracks.none, |c| look.track(Some(c))))
        .flag("item.selected", item.selected)
        .flag("item.muted", item.muted)
        .flag("item.locked", false)
        .flag("item.offline", offline)
        .num("item.fade_in", item.fade_in * f64::from(pixels_per_second))
        .num("item.fade_out", item.fade_out * f64::from(pixels_per_second))
        .flag("item.handles", item.selected)
        .flag("item.loops", false)
        .num("item.loop_x", 0.0)
        .num("item.takes", 1.0)
        .num("item.take", 0.0)
}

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
    /// A click: the item's guid, and whether it adds to the selection
    /// (the add-to-selection keys held: Ctrl, Cmd on macOS). `None` draws
    /// a non-interactive item.
    #[props(default)]
    on_click: Option<EventHandler<(String, bool)>>,
) -> Element {
    let look = use_look();
    let left = item.position.as_seconds() as f32 * pixels_per_second;
    let w = (item.length.as_seconds() as f32 * pixels_per_second).max(2.0);
    let box_h = height - 3.0;
    let label = item.label.clone().unwrap_or_default();

    // Whether its media is offline, and whether its peaks are here (the
    // canvas draws the waveform; this only names it).
    let waves: Option<Waves> = try_use_context();
    let points = timeline_view_model::waveform::points_for(w);
    let offline = waves
        .as_ref()
        .and_then(|waves| Some(media::MediaStore::availability(&**waves.media.as_ref()?, item.media.clone()?) == media::Availability::Offline))
        .unwrap_or(false);
    let has_wave = waves.as_ref().zip(item.media.clone()).is_some_and(|(waves, media)| {
        let _ = waves.version.read();
        media::PeakStore::peaks(&*waves.store, media).is_some()
    });

    let values = item_values(&look, &item, track_colour, offline, pixels_per_second);
    let page = item_page(&item.kind, item.media.is_some());
    // Where the page puts its hit areas and slot: the canvas draws the item,
    // these are only its named boxes.
    let drawn = look.pages.places(page, (f64::from(w), f64::from(box_h)), &values);
    let _ = (&preview, &label);
    let guid = item.guid.clone();
    let cursor = if on_click.is_some() { "pointer" } else { "default" };
    let edge = |name: &str| {
        drawn
            .target(name)
            .map_or_else(|| "display:none;".to_owned(), |at| format!("position:absolute; left:{}px; top:{}px; width:{}px; height:{}px;", at.x0, at.y0, at.width(), at.height()))
    };
    let (start, end, fade_in, fade_out) = (edge("start"), edge("end"), edge("fade-in"), edge("fade-out"));
    rsx! {
        div {
            "data-item": "{item.guid}",
            "data-item-name": "{label}",
            "data-item-track-name": "{track_name}",
            "data-selected": "{item.selected}",
            style: "position:absolute; left:{left}px; top:{top + 1.0}px; width:{w}px; height:{box_h}px; cursor:{cursor};",
            onclick: move |evt: MouseEvent| {
                if let Some(cb) = on_click {
                    let held = held_of(&evt);
                    cb.call((guid.clone(), held == timeline_view_model::bindings::Bindings::default().add_to_selection));
                }
            },
            // Where the page puts its edges and fade handles; none take the
            // pointer: the lanes decide what a press took hold of.
            div { "data-edge": "start", style: "{start} pointer-events:none;" }
            div { "data-edge": "end", style: "{end} pointer-events:none;" }
            div { "data-fade": "in", style: "{fade_in} pointer-events:none;" }
            div { "data-fade": "out", style: "{fade_out} pointer-events:none;" }
            // What its slot holds, named for whoever looks for it.
            if let (Some(at), true) = (drawn.slots.iter().find(|(name, _, _)| name == "peaks").map(|(_, at, _)| *at), has_wave && !offline && page == "item.audio") {
                div {
                    "data-waveform": "{points}",
                    style: "position:absolute; left:{at.x0}px; top:{at.y0}px; width:{at.width()}px; height:{at.height()}px; pointer-events:none;",
                }
            }
            if offline {
                div {
                    "data-offline": "{item.media.as_ref().map(|m| m.0.clone()).unwrap_or_default()}",
                    style: "position:absolute; left:0; top:0; width:{w}px; height:{box_h}px; pointer-events:none;",
                }
            }
        }
    }
}

/// A waveform's points as one number: what a drawn item is cached by.
fn hash_of(amps: &[f32]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for amp in amps {
        amp.to_bits().hash(&mut hasher);
    }
    hasher.finish()
}

/// An envelope drawn over its track's lane (REAPER's overlay): only the
/// curve, in the ink the pack's `lane.envelope` gives its own.
#[component]
fn EnvelopeOver(envelope: EnvelopePreview, top: f32, height: f32, width: f32, pixels_per_second: f32) -> Element {
    let look = use_look();
    let tint = envelope_colour(&envelope, &look);
    let lane = painted::draw(&look, "lane.envelope", (width, height), &Values::new().text("lane.name", &envelope.name).color("lane.tint", tint), "over");
    let ink = lane.slot("curve").map_or_else(|| tint.css(), |(_, ink)| ink.to_owned());
    let curve = crate::slots::curve_path(&envelope.points, kurbo::Rect::new(0.0, 0.0, f64::from(width), f64::from(height)), pixels_per_second).to_svg();
    let svg = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"{height}\" style=\"display:block\"><path d=\"{curve}\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.2\"/></svg>");
    rsx! {
        div {
            style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{height}px; line-height:0; pointer-events:none; color:{ink};",
            dangerous_inner_html: "{svg}",
        }
    }
}

/// One automation item on an envelope lane, drawn by `automation.item`: the
/// item's segment in its `%curve` slot.
#[component]
fn AutomationItemBlock(item: AutomationItemView, top: f32, height: f32, pixels_per_second: f32, colour: ::theme::Color) -> Element {
    let look = use_look();
    let left = item.start * pixels_per_second;
    let w = (item.length * pixels_per_second).max(8.0);
    let values = Values::new().text("item.name", &item.name).flag("automation.pooled", item.pooled).color("lane.tint", colour);
    let points = item.points.clone();
    let drawn = painted::draw_with(&look, "automation.item", (w, height - 3.0), &values, &format!("ai{}", item.name), Some(&format!("{pixels_per_second}:{points:?}")), &mut |canvas, slot| {
        if slot.name == "curve" {
            crate::slots::curve(canvas, slot, &points, pixels_per_second);
        }
    });
    rsx! {
        div {
            "data-automation-item": "{item.name}",
            style: "position:absolute; left:{left}px; top:{top + 1.0}px; width:{w}px; height:{height - 3.0}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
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
    /// Everyone else here and what each is doing (their selections, razor
    /// areas, pointer, what they're in the middle of): drawn over the lanes
    /// by the look's presence pages (`crate::presence`). Read only by those
    /// pages' leaves.
    #[props(default)]
    people: Option<ReadSignal<Vec<timeline_view_model::people::Someone>>>,
    /// Who this person is (name, colour, role): their own presence is
    /// `timeline`'s, drawn by the same pages with `person.is_me`.
    #[props(default)]
    me: timeline_view_model::people::Someone,
    /// The tool the pointer would take up here and what this person is in
    /// the middle of, as they change: their presence, for the others.
    #[props(default)]
    on_gesture: Option<EventHandler<(timeline::Tool, Option<timeline::Gesture>)>>,
    /// What the view draws, as `tool::Geometry` (its lanes, items and
    /// their pages' hit areas, this person's selection), each time it
    /// changes: what tools, overlays and annotations work over (#1138).
    #[props(default)]
    on_geometry: Option<EventHandler<std::sync::Arc<::tool::Geometry>>>,
    /// Whether the key and chord bands show under the ruler (a window may
    /// leave them out to give the lanes the room).
    #[props(default = true)]
    key_and_chords: bool,
    /// How wide the track panel is drawn, in pixels; narrower than its full
    /// width it shows the start of each row (number, name, first controls)
    /// and gives the lanes the rest. `None`: full width.
    #[props(default)]
    track_panel_width: Option<f32>,
    /// The session's media files, each with its length in seconds: the
    /// media browser, dragged onto a lane.
    #[props(default)]
    media: Vec<(String, f64)>,
    /// How long the view must rest after a scroll or a zoom before the
    /// document is told, milliseconds: while it moves, only the canvas
    /// paints (nothing renders again). 0: told at once, as each move is
    /// made (a test's).
    #[props(default)]
    view_settle_ms: u32,
) -> Element {
    let look = use_look();
    use_context_provider(painted::PageCache::default);
    let full_w = panel_width(&look);
    let row_w = track_panel_width.map_or(full_w, |width| width.clamp(40.0, full_w));
    // A track's name being typed: this window's only, never sent.
    let mut renaming = use_signal(|| None::<gesture::Renaming>);
    // A meter or a key being typed in the song's bands: this window's only.
    let mut retyping = use_signal(|| None::<song_lanes::Retyping>);
    // A track panel knob held: which, whose, its value and where it was grabbed.
    let mut knob_held = use_signal(|| None::<(gesture::Knob, mixer::StripId, f64, f32)>);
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
        mixer_store::Execute(Callback::new(move |edit: mixer_view_model::Edit| {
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
    // The tools (#1138): the scene they read, kept up to date.
    let scene = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(timeline_view_model::tools::Scene::default())));
    // Where the canvas is looking: set by a render, and by a scroll or a zoom
    // between renders (`moving`).
    let aim = use_hook(arrangement_canvas::Aim::new);
    // Where the play cursor is: fed from the transport by a leaf of its own
    // (no element: the canvas draws it, gliding between reports).
    let play = use_hook(arrangement_canvas::Play::new);
    // Scroll and zoom move the view here first (old Studio's widget did):
    // the canvas paints them on its next frame, and the document is told at
    // most once per round trip (`crate::moving`).
    let moving = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(crate::moving::Moving::default())));
    let mut moved = use_signal(|| 0u64);
    // When the view last moved, and whether a send is waiting for it to rest.
    let resting = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((std::time::Instant::now(), false))));
    // The canvas's box and how far the rows scroll (width, height, the
    // furthest top), and the document's view: what a move between renders
    // reads.
    let bounds = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64, 0.0f64))));
    let document_view = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(timeline::View::default())));
    let origin = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    // The surface itself, to measure again: on mount it may not be laid out yet.
    let surface = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<std::rc::Rc<MountedData>>)));
    // Pointer moves over the lanes, counted to measure the surface again now and then.
    let moves = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0u32)));
    // The edit cursor, as a signal its own leaf reads (as the playhead's).
    let edit_at = timeline.presence.edit_cursor as f32;
    let edit_position = use_memo(use_reactive!(|edit_at| edit_at));
    // Horizontal zoom is the window's View (`timeline`); vertical zoom, a
    // multiplier on the TCP/arrange shared row pitch (REAPER's "track
    // height" zoom), is this panel's own: no contract keeps it.
    *document_view.borrow_mut() = timeline.view.clone();
    let view = moving.borrow_mut().settle(&timeline.view);
    // What's moved here and not yet sent (the last send arrived): sent now.
    if !resting.get().1 {
        for action in moving.borrow_mut().to_send(&timeline.view) {
            spawn(async move { run(Some(Edit::Timeline(action))) });
        }
    }
    let pixels_per_second = view.zoom as f32;
    let band_count = bands(key_and_chords);
    let mut vzoom = use_signal(|| 1.0f32);
    // What a tool asked for, done: its edits run, the rows' height set.
    // A scroll or a zoom, here first: the view moved, the canvas told,
    // the pointer's mapping and the tools' scene with it; the document
    // told when nothing sent is still on its way.
    let move_view = {
        let resting = resting.clone();
        let (moving, scene, aim, scrolled, bounds, document_view) = (moving.clone(), scene.clone(), aim.clone(), scrolled.clone(), bounds.clone(), document_view.clone());
        use_callback(move |action: timeline::TimelineAction| {
            let current = scene.borrow().timeline.view.clone();
            let Some(next) = moving.borrow_mut().apply(&current, &action) else { return };
            let (width, height, furthest) = bounds.get();
            let across = (next.scroll * next.zoom).max(0.0);
            let down = next.top.clamp(0.0, furthest);
            scrolled.set((across, down));
            aim.set(arrangement_canvas::Camera { scroll: across / next.zoom.max(f64::EPSILON), zoom: next.zoom, top: down, width, height });
            {
                let mut held = scene.borrow_mut();
                held.timeline.view = next;
                (held.across, held.down) = (across, down);
            }
            *moved.write() += 1;
            if view_settle_ms == 0 {
                for action in moving.borrow_mut().to_send(&document_view.borrow()) {
                    run(Some(Edit::Timeline(action)));
                }
                return;
            }
            // Told once the view has rested: one waiting task at a time,
            // waiting again while moves keep coming.
            resting.set((std::time::Instant::now(), resting.get().1));
            if !resting.get().1 {
                resting.set((resting.get().0, true));
                let (moving, document_view, resting) = (moving.clone(), document_view.clone(), resting.clone());
                spawn(async move {
                    let settle = std::time::Duration::from_millis(u64::from(view_settle_ms));
                    loop {
                        let since = resting.get().0.elapsed();
                        if since >= settle {
                            break;
                        }
                        futures_timer::Delay::new(settle - since).await;
                    }
                    resting.set((resting.get().0, false));
                    for action in moving.borrow_mut().to_send(&document_view.borrow()) {
                        run(Some(Edit::Timeline(action)));
                    }
                });
            }
        })
    };
    let acted = move |acts: Vec<timeline_view_model::tools::Act>| {
        for act in acts {
            match act {
                timeline_view_model::tools::Act::Edit(Edit::Timeline(action)) | timeline_view_model::tools::Act::View(Edit::Timeline(action))
                    if crate::moving::moves_view(&action) =>
                {
                    move_view.call(action);
                }
                timeline_view_model::tools::Act::Edit(edit) | timeline_view_model::tools::Act::View(edit) => run(Some(edit)),
                timeline_view_model::tools::Act::Rows(factor) => {
                    let mut rows = vzoom;
                    rows.set((rows() * factor).clamp(timeline_view_model::tools::ROWS_RANGE.0, timeline_view_model::tools::ROWS_RANGE.1));
                }
                timeline_view_model::tools::Act::RowsTo(to) => {
                    let mut rows = vzoom;
                    if (rows() - to).abs() > f32::EPSILON {
                        rows.set(to.clamp(timeline_view_model::tools::ROWS_RANGE.0, timeline_view_model::tools::ROWS_RANGE.1));
                    }
                }
            }
        }
    };
    let row_h = crate::tcp::row_height(&look) * vzoom();

    let (tracks, depths) = mixer_view_model::visible(&strips, &view.folded);
    let mut item_list = timeline_view_model::items(&project, Some(&timeline));
    // A shut folder's lane shows its children's items merged (old Studio's):
    // only a folder on screen, its children hidden by the fold.
    let shut: Vec<track::TrackId> = view
        .folded
        .iter()
        .copied()
        .filter(|folder| tracks.iter().any(|strip| strip.id == mixer::StripId::Track(*folder)))
        .collect();
    let spans = timeline_view_model::folds::spans(&project, &shut);
    item_list.extend(timeline_view_model::folds::rows(&project, &spans, &timeline.presence.items));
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
    // Where things are in the lanes, for presence: rows, tracks, items.
    let presence_lanes = crate::presence::Lanes {
        rows: pointer_rows.clone(),
        tracks: project.tracks.all().iter().map(|track| (track.id, track.name.clone())).collect(),
        items: project
            .items
            .all()
            .iter()
            .map(|item| crate::presence::Placed {
                id: item.id,
                track: item.track,
                start: item.position,
                end: item.end(),
                name: timeline_view_model::item_name(item),
                colour: tracks.iter().find(|strip| strip.id == mixer::StripId::Track(item.track)).and_then(|strip| strip.color).map_or(look.tracks.none, |c| look.track(Some(painted::rgb(c)))),
            })
            .collect(),
        pixels_per_second,
        width: 0.0,
        height: 0.0,
    };
    // Other people, their pointers left out: what the selections leaf
    // reads, so a pointer moving redraws only the pointers.
    let no_one = use_signal(Vec::new);
    let people: ReadSignal<Vec<timeline_view_model::people::Someone>> = people.unwrap_or_else(|| no_one.into());
    let still = use_memo(move || people.read().iter().map(timeline_view_model::people::Someone::without_pointer).collect::<Vec<_>>());
    let everyone = use_memo(move || people.read().clone());
    // This person, with what they have: their presence is the timeline's.
    let me_now = timeline_view_model::people::Someone { presence: timeline.presence.clone(), is_me: true, ..me.clone() };
    // What this person is in the middle of: set as the pointer moves while
    // a press holds something, read only by the selections leaf.
    let mut mine = use_signal(|| None::<timeline::Gesture>);
    let mut told = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((timeline::Tool::Pointer, false))));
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
            // Over the sticky track panel or ruler: not the lanes.
            if client_x - left < f64::from(row_w) || client_y - top < f64::from(RULER_H + band_count * MARKER_BAND_H) {
                return None;
            }
            let x = client_x - left + across - f64::from(row_w);
            let y = client_y - top + down - f64::from(RULER_H + band_count * MARKER_BAND_H);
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
    // Where a window point is in the geometry's coordinates (the lanes':
    // time 0 at x 0, the first lane's top at y 0): over the sticky ruler
    // and bands it's above the lanes (y negative), whatever the scroll;
    // over the sticky track panel it's none.
    let lanes_at = {
        let (origin, scrolled, scene) = (origin.clone(), scrolled.clone(), scene.clone());
        std::rc::Rc::new(move |client_x: f64, client_y: f64| {
            let ((left, top), (across, down)) = (origin.get(), scrolled.get());
            // The tools read the scroll this point was mapped with (a pan
            // keeps what's under the pointer there), and the lanes' size.
            {
                let mut held = scene.borrow_mut();
                (held.across, held.down) = (across, down);
                held.lanes_px = f64::from(arrange_w);
                held.page_px = f64::from(h);
            }
            let (local_x, local_y) = (client_x - left, client_y - top);
            let (panel, header) = (f64::from(row_w), f64::from(RULER_H + band_count * MARKER_BAND_H));
            if local_x < 0.0 || local_y < 0.0 {
                return None;
            }
            // Over the panel it's left of the lanes (x negative, unscrolled).
            let x = if local_x < panel { local_x - panel } else { local_x + across - panel };
            let y = if local_y < header { local_y - header } else { local_y + down - header };
            Some(::tool::Point { x, y })
        })
    };
    let project_for_drop = project.clone();
    let locate_for_drop = locate.clone();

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
        .max(h - RULER_H - band_count * MARKER_BAND_H);
    // The lanes' canvas: what it paints, built again only when that
    // changes (an edit, a fold, new peaks, another look; never a scroll or
    // a zoom), and where the view is, which a scroll moves between renders.
    let previews = {
        let mut previews = timeline_view_model::note_previews(&project);
        previews.extend(timeline_view_model::light_previews(&project));
        previews
    };
    let waves: Option<Waves> = try_use_context();
    let wave_version = waves.as_ref().map_or(0, |waves| *waves.version.read());
    let bar_starts: Vec<f64> = (0..(f64::from(content_secs) / bar_secs.max(f64::EPSILON)).ceil() as usize + 1).map(|bar| bar as f64 * bar_secs).collect();
    let canvas_lanes = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(CanvasFrom, std::rc::Rc<arrangement_canvas::Lanes>)>)));
    let lanes_now = {
        let from = CanvasFrom { edit: timeline.presence.edit_cursor, selection: timeline.presence.time_selection.map(|range| (range.start, range.end)), spans: spans.clone(), depths: depths.clone(), folded: view.folded.clone(), renaming: renaming.peek().as_ref().map(|typing| (typing.track, typing.typed.clone())), panel: row_w, tracks: tracks.clone(), plan: plan.clone(), items: item_list.clone(), previews: previews.clone(), look: std::sync::Arc::as_ptr(&look) as usize, waves: wave_version, bars: bar_starts.clone(), beats: ruler.beats_per_bar, top: RULER_H + band_count * MARKER_BAND_H };
        let mut held = canvas_lanes.borrow_mut();
        match held.as_ref() {
            Some((was, lanes)) if *was == from => lanes.clone(),
            _ => {
                let typed = renaming.peek().clone();
                let heads = crate::canvas::Heads { depths: &depths, folded: &view.folded, renaming: typed.as_ref().map(|typing| (typing.track, typing.typed.as_str())) };
                let mut lanes = crate::canvas::lanes(&look, &tracks, &heads, &plan, &item_list, &spans, &previews, waves.as_ref().map(|waves| (waves, wave_version)), try_consume_context::<Rc<Renders>>());
                lanes.panel = f64::from(row_w);
                (lanes.bars, lanes.beats_per_bar) = (bar_starts, ruler.beats_per_bar);
                (lanes.ruler, lanes.top) = (f64::from(RULER_H), f64::from(RULER_H + band_count * MARKER_BAND_H));
                lanes.edit = Some(timeline.presence.edit_cursor);
                lanes.selection = timeline.presence.time_selection.map(|range| (range.start, range.end));
                let colour = |c: ::theme::look::Color| ::theme::pages::paint_of(c);
                lanes.colours = arrangement_canvas::Colours { play: colour(look.arrange.playhead), edit: colour(look.arrange.edit_cursor), selection: colour(look.arrange.selection) };
                let lanes = std::rc::Rc::new(lanes);
                *held = Some((from, lanes.clone()));
                lanes
            }
        }
    };
    let mut lanes_signal = use_signal(|| lanes_now.clone());
    if !std::rc::Rc::ptr_eq(&lanes_signal.peek(), &lanes_now) {
        lanes_signal.set(lanes_now);
    }
    let lanes_h = (h - HEADER_H - RULER_H - band_count * MARKER_BAND_H).max(0.0);
    let aim_at = {
        let aim = aim.clone();
        move |(across, down): (f64, f64)| {
            let zoom = f64::from(pixels_per_second).max(f64::EPSILON);
            aim.set(arrangement_canvas::Camera { scroll: across / zoom, zoom, top: down, width: f64::from(arrange_w), height: f64::from(lanes_h + RULER_H + band_count * MARKER_BAND_H) });
        }
    };
    // Where the view is scrolled: the view's own state (nothing scrolls
    // natively), the rows no further than the last at the top (REAPER's).
    let rows_total = plan.iter().map(|(_, top, height)| top + height).fold(0.0f32, f32::max);
    let across = (view.scroll * view.zoom).max(0.0);
    let down = view.top.clamp(0.0, f64::from((rows_total - row_h).max(0.0)));
    scrolled.set((across, down));
    aim_at((across, down));
    bounds.set((f64::from(arrange_w), f64::from(lanes_h + RULER_H + band_count * MARKER_BAND_H), f64::from((rows_total - row_h).max(0.0))));
    let (across_px, down_px) = (across as f32, down as f32);
    // The geometry: what the tools read (the host's), and what's published
    // to whoever listens, only when it changed.
    let published = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<std::sync::Arc<::tool::Geometry>>)));
    {
        let colours: Vec<(track::TrackId, Option<u32>)> = tracks
            .iter()
            .filter_map(|strip| match strip.id {
                mixer::StripId::Track(id) => Some((id, strip.color)),
                mixer::StripId::Master(_) => None,
            })
            .collect();
        let take_lanes: Vec<(track::TrackId, Vec<comping::LaneId>)> = shown_lanes.iter().map(|(track, lanes, _)| (*track, lanes.clone())).collect();
        let panel_rows: Vec<(track::TrackId, f32, f32, Vec<(String, kurbo::Rect)>)> = plan
            .iter()
            .filter_map(|(kind, top, height)| match kind {
                ArrangeRowKind::Track(i) => match tracks[*i].id {
                    mixer::StripId::Track(track) => Some((
                        track,
                        *top,
                        *height,
                        crate::tcp::row_targets(&look, &tracks[*i], *i as u32, row_h, depths[*i], tracks[*i].selected, view.is_folded(track)),
                    )),
                    mixer::StripId::Master(_) => None,
                },
                ArrangeRowKind::EnvelopeLane { .. } => None,
            })
            .collect();
        let envelopes: Vec<(automation::EnvelopeId, f32, f32, String)> = plan
            .iter()
            .filter_map(|(kind, top, height)| match kind {
                ArrangeRowKind::EnvelopeLane { track, lane } => env_lanes_snapshot.get(&tracks[*track].guid).and_then(|lanes| lanes.get(*lane)).map(|view| (view.id, *top, *height, view.envelope.name.clone())),
                ArrangeRowKind::Track(_) => None,
            })
            .collect();
        let laid = crate::geometry::Laid {
            rows: &pointer_rows,
            colours: &colours,
            items: &item_list,
            take_lanes: &take_lanes,
            envelopes: &envelopes,
            panel: (row_w, &panel_rows),
            ruler: (-(RULER_H + band_count * MARKER_BAND_H), RULER_H),
            pixels_per_second,
            size: (content_w, content_h),
            visible: ((view.scroll * view.zoom) as f32, view.top as f32, arrange_w, h),
        };
        let last = published.borrow().clone();
        let revision = last.as_ref().map_or(1, |last| last.revision + 1);
        let now = crate::geometry::publish(&look, &timeline, &laid, revision);
        let same = last.as_ref().is_some_and(|last| last.anchors == now.anchors && last.size == now.size && last.visible == now.visible && last.axes == now.axes);
        if !same {
            let now = std::sync::Arc::new(now);
            *published.borrow_mut() = Some(now.clone());
            if let Some(handler) = on_geometry {
                handler.call(now);
            }
        }
    }
    // The tools (#1138): the scene they read, kept up to date, and the host
    // that hands them the lanes' presses.
    {
        let mut held = scene.borrow_mut();
        held.project = project.clone();
        held.timeline = timeline.clone();
        held.timeline.view = view.clone();
        held.pixels_per_second = f64::from(pixels_per_second);
        held.rows = vzoom();
    }
    let tools = use_hook({
        let scene = scene.clone();
        move || {
            let bindings = timeline_view_model::bindings::Bindings::default();
            scene.borrow_mut().bindings = bindings.clone();
            let mut host = tool_host::host::Host::new(
                vec![
                    Box::new(timeline_view_model::tools::Drag::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Ruler::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Arrange::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Envelope::new(scene.clone())),
                    Box::new(timeline_view_model::tools::LaneHeight::new()),
                    Box::new(timeline_view_model::tools::Reorder::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Pan::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Zoom::new(scene.clone())),
                ],
                timeline_view_model::tools::profile(&bindings),
            );
            // The arrangement's own keys and wheel: the current tool, always.
            host.arm(timeline_view_model::tools::ARRANGE);
            tool_host::Shared::new(host)
        }
    });
    let bars = (content_w / bar_px).ceil() as usize + 1;

    // The pack's pictures of what spans the view: the tool bar, the
    // ruler and its corner, and each band and its name.
    let header = crate::toolbars::ground(&look, w.max(1.0), HEADER_H);
    let ruler_corner = painted::draw(&look, "ruler.corner", (row_w, RULER_H), &Values::new(), "ruler-corner");
    let ruler_ground = painted::draw(&look, "ruler", (content_w, RULER_H), &Values::new(), "ruler");
    let band = |label: &str| {
        let values = Values::new().text("band.label", label);
        (
            painted::draw(&look, "band.head", (row_w, MARKER_BAND_H), &values, &format!("head-{label}")),
            painted::draw(&look, "band", (content_w, MARKER_BAND_H), &values, &format!("band-{label}")),
        )
    };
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
            // (No ↻: the window's fonts have no glyph for it.)
            glyph: String::new(),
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
            label: "Row reset".to_string(),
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
                let (project, tools, published) = (project.clone(), tools.clone(), published.clone());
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
                    // `z` held is the zoom (old Studio's): the zoom tool
                    // armed until it's let go.
                    if is_zoom_key(&evt) {
                        evt.prevent_default();
                        tools.0.borrow_mut().arm(timeline_view_model::tools::ZOOM);
                        return;
                    }
                    // Every other key goes to the tool host: the gesture
                    // under way's, else the armed tool's (the arrangement's
                    // own: `s` splits).
                    let Some(geometry) = published.borrow().clone() else { return };
                    let held = evt.modifiers();
                    let keys = ::tool::Held { ctrl: held.ctrl(), shift: held.shift(), alt: held.alt(), meta: held.meta() };
                    let armed = tools.0.borrow().armed().map(str::to_owned);
                    let effects = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Key { name: evt.key().to_string(), held: keys });
                    // A key a tool used (an edit, a gesture it belongs to, a
                    // tool armed) stops here; any other goes on to the
                    // window's bindings.
                    if !effects.commit.is_empty() || effects.holding.is_some() || effects.armed != armed {
                        evt.prevent_default();
                        evt.stop_propagation();
                    }
                    acted(live(effects));
                }
            },
            onkeyup: {
                let tools = tools.clone();
                move |evt: KeyboardEvent| {
                    if is_zoom_key(&evt) {
                        tools.0.borrow_mut().arm(timeline_view_model::tools::ARRANGE);
                    }
                }
            },
            // Focus gone, the zoom key can't be let go here: the
            // arrangement's own tool again.
            onfocusout: {
                let tools = tools.clone();
                move |_| {
                    if tools.0.borrow().armed() == Some(timeline_view_model::tools::ZOOM) {
                        tools.0.borrow_mut().arm(timeline_view_model::tools::ARRANGE);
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
                        run(gesture::media_drop(&project_for_drop, &file, seconds, at));
                    }
                }
                if let Some((name, x, y)) = template_held() {
                    template_held.set(None);
                    let at = evt.client_coordinates();
                    if (at.x - x).hypot(at.y - y) > 10.0 {
                        match timeline_view_model::templates::group(name).map(|template| timeline_view_model::templates::insert(&project_for_drop, &template)) {
                            Some(Ok(edit)) => run(Some(edit)),
                            Some(Err(why)) => tracing::info!(template = name, refused = %why, "a template wasn't inserted"),
                            None => {}
                        }
                    }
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
                style: "position:relative; flex:0 0 auto; height:{HEADER_H}px; display:flex; flex-direction:row; align-items:center; \
                        justify-content:space-between; gap:8px; overflow:hidden;",
                {picture(&header, 0.0, 0.0)}
                div { style: "position:relative; display:flex; align-items:center; gap:8px; padding:0 0 0 6px;",
                    // The media browser: the session's files, dragged onto a lane.
                    if !media.is_empty() {
                        div {
                            "data-media-browser": "",
                            style: "display:flex; align-items:center; gap:4px;",
                            BrowserHead { label: "Media" }
                            for (file, seconds) in media.iter().cloned() {
                                {
                                    let name = file.rsplit('/').next().unwrap_or(&file).trim_end_matches(".wav").to_owned();
                                    rsx! {
                                        BrowserChip {
                                            key: "{file}",
                                            label: name.clone(),
                                            attribute: "data-media-file",
                                            onpress: move |_: MouseEvent| media_held.set(Some((file.clone(), seconds))),
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // The template browser: drag one onto the arrangement.
                    div {
                        "data-template-browser": "",
                        style: "display:flex; align-items:center; gap:4px;",
                        BrowserHead { label: "Templates" }
                        for name in timeline_view_model::templates::OFFERED {
                            BrowserChip {
                                key: "{name}",
                                label: name.to_string(),
                                attribute: "data-template",
                                onpress: move |evt: MouseEvent| {
                                    let at = evt.client_coordinates();
                                    template_held.set(Some((name, at.x, at.y)));
                                },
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
                style: "flex:1 1 0; min-height:0; display:flex; position:relative; background:{lanes_ground};",
                // The lanes painted by themselves (grid, grounds, items),
                // under the scroll surface where the lanes show: it stays
                // put, and paints what the surface's scroll shows.
                PlayFeed { position: play_position, play: play.clone() }
                arrangement_canvas::Canvas {
                    lanes: lanes_signal,
                    aim: aim.clone(),
                    play: Some(play.clone()),
                    moved: Some(moved.into()),
                    // Its box is the window's: a resize reaches the view through it.
                    onsize: move |(width, height): (f64, f64)| {
                        let now = (width as f32, height as f32 + HEADER_H);
                        if size.peek().is_none_or(|was| (was.0 - now.0).abs() > 0.5 || (was.1 - now.1).abs() > 0.5) {
                            size.set(Some(now));
                        }
                    },
                    style: "position:absolute; left:0; top:0; right:0; bottom:0;",
                }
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
                    style: "position:relative; z-index:1; flex:1 1 0; min-width:0; \
                            overflow:hidden; cursor:default;",
                    onmounted: {
                        let (origin, surface) = (origin.clone(), surface.clone());
                        move |evt: MountedEvent| {
                            let data = evt.data();
                            *surface.borrow_mut() = Some(data.clone());
                            spawn(measure_origin(data, origin.clone()));
                        }
                    },
                    // Where the surface is now: measured each time the
                    // pointer comes in (the dock may have moved it).
                    onmouseenter: {
                        let (origin, surface) = (origin.clone(), surface.clone());
                        move |_| {
                            let Some(data) = surface.borrow().clone() else { return };
                            spawn(measure_origin(data, origin.clone()));
                        }
                    },
                    onscroll: {
                        let (scrolled, view, aim_at) = (scrolled.clone(), view.clone(), aim_at.clone());
                        move |evt: ScrollEvent| {
                            let at = (evt.scroll_left(), evt.scroll_top());
                            scrolled.set(at);
                            // The canvas follows on its next frame.
                            aim_at(at);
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
                    // A press, a move and a release in the lanes go to the
                    // tool host (#1138), in the lanes' own coordinates: the
                    // tool the profile picks does the gesture's maths.
                    onmousedown: {
                        let (lanes_at, tools, published) = (lanes_at.clone(), tools.clone(), published.clone());
                        move |evt: MouseEvent| {
                            let at = evt.client_coordinates();
                            let (Some(at), Some(geometry)) = (lanes_at(at.x, at.y), published.borrow().clone()) else { return };
                            // A press may itself be the edit (Shift on an envelope lane adds a point).
                            let effects = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Down { at, held: tool_held_of(&evt), button: button_of(&evt), clicks: 1 });
                            acted(live(effects));
                        }
                    },
                    // A double-click: a press of two in a row, and its release
                    // (after the first press and release, as their own).
                    ondoubleclick: {
                        let (lanes_at, tools, published) = (lanes_at.clone(), tools.clone(), published.clone());
                        move |evt: MouseEvent| {
                            let client = evt.client_coordinates();
                            let (Some(at), Some(geometry)) = (lanes_at(client.x, client.y), published.borrow().clone()) else { return };
                            let held = tool_held_of(&evt);
                            let pressed = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Down { at, held, button: button_of(&evt), clicks: 2 });
                            acted(live(pressed));
                            let released = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Up { at, held });
                            acted(live(released));
                        }
                    },
                    onmouseup: {
                        let (lanes_at, tools, published, scene) = (lanes_at.clone(), tools.clone(), published.clone(), scene.clone());
                        move |evt: MouseEvent| {
                            let Some(geometry) = published.borrow().clone() else { return };
                            let holding = scene.borrow().holding;
                            let at = evt.client_coordinates();
                            // Let go past the view: the gesture is dropped.
                            let raw = match lanes_at(at.x, at.y) {
                                Some(at) => tool_host::host::Raw::Up { at, held: tool_held_of(&evt) },
                                None => tool_host::host::Raw::Key { name: "Escape".into(), held: tool::Held::default() },
                            };
                            let effects = tools.0.borrow_mut().input(&geometry, &raw);
                            // Let go: nothing in the middle any more.
                            if mine.peek().is_some() {
                                mine.set(None);
                            }
                            if let (Some(handler), Some(tool)) = (on_gesture, holding) {
                                handler.call((tool, None));
                            }
                            // What the tool did: an edit, or a click's selection.
                            acted(live(effects));
                        }
                    },
                    // The pointer, as time and track: from the window's
                    // coordinates, less where this surface is, plus its scroll.
                    onmousemove: {
                        let (origin, scrolled, rows) = (origin.clone(), scrolled.clone(), pointer_rows.clone());
                        let (lanes_at, tools, published, scene, told) = (lanes_at.clone(), tools.clone(), published.clone(), scene.clone(), told.clone());
                        let (surface, moves) = (surface.clone(), moves.clone());
                        move |evt: MouseEvent| {
                            // Measured again now and then: what's above the
                            // lanes can change with the pointer inside them.
                            moves.set(moves.get().wrapping_add(1));
                            if moves.get() % 32 == 0
                                && let Some(data) = surface.borrow().clone()
                            {
                                spawn(measure_origin(data, origin.clone()));
                            }
                            if let Some(handler) = on_pointer {
                                let at = evt.client_coordinates();
                                let ((left, top), (across, down)) = (origin.get(), scrolled.get());
                                let x = at.x - left + across - f64::from(row_w);
                                let y = at.y - top + down - f64::from(RULER_H + band_count * MARKER_BAND_H);
                                handler.call(Some(gesture::pointer_at(x, y, f64::from(pixels_per_second), &rows)));
                            }
                            let Some(geometry) = published.borrow().clone() else { return };
                            let client = evt.client_coordinates();
                            let at = lanes_at(client.x, client.y);
                            if let Some(at) = at {
                                let effects = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Move { at, held: tool_held_of(&evt) });
                                acted(live(effects));
                            }
                            // The tool held (or a press here would take up), and
                            // what the gesture would do if let go now: presence,
                            // drawn here and sent to the others.
                            let (tool, going) = {
                                let scene = scene.borrow();
                                match (scene.holding, at) {
                                    (Some(tool), _) => (tool, scene.gesture.clone()),
                                    (None, Some(at)) => (timeline_view_model::tools::tool_of(&scene, &geometry, at, tool_held_of(&evt)), None),
                                    (None, None) => (timeline::Tool::Pointer, None),
                                }
                            };
                            let changed = *mine.peek() != going;
                            if changed {
                                mine.set(going.clone());
                            }
                            if changed || told.get() != (tool, going.is_some()) {
                                told.set((tool, going.is_some()));
                                if let Some(handler) = on_gesture {
                                    handler.call((tool, going));
                                }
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
                    // The wheel goes to the tool host: the arrangement's own
                    // tool zooms (Ctrl), scrolls (plain, Shift the time) and
                    // sets the rows' height (Alt), as the view's own state.
                    onwheel: {
                        let (lanes_at, tools, published, scene, scrolled) = (lanes_at.clone(), tools.clone(), published.clone(), scene.clone(), scrolled.clone());
                        move |evt: WheelEvent| {
                            evt.prevent_default();
                            let Some(geometry) = published.borrow().clone() else { return };
                            // The DOM's convention, as a tool's: positive is down
                            // and right.
                            let lines = match evt.delta() {
                                dioxus::html::geometry::WheelDelta::Lines(lines) => lines.y,
                                dioxus::html::geometry::WheelDelta::Pixels(px) => px.y / gesture::WHEEL_NOTCH_PX,
                                dioxus::html::geometry::WheelDelta::Pages(pages) => pages.y * f64::from(h) / gesture::WHEEL_NOTCH_PX,
                            };
                            {
                                let mut held = scene.borrow_mut();
                                held.across = scrolled.get().0;
                                held.page_px = f64::from(h);
                            }
                            let m = evt.modifiers();
                            let client = evt.client_coordinates();
                            // Over the track panel: no time under the pointer.
                            let at = lanes_at(client.x, client.y).unwrap_or(::tool::Point { x: -1.0, y: -1.0 });
                            let keys = ::tool::Held { ctrl: m.ctrl(), shift: m.shift(), alt: m.alt(), meta: m.meta() };
                            let across = match evt.delta() {
                                dioxus::html::geometry::WheelDelta::Lines(lines) => lines.x,
                                dioxus::html::geometry::WheelDelta::Pixels(px) => px.x / gesture::WHEEL_NOTCH_PX,
                                dioxus::html::geometry::WheelDelta::Pages(pages) => pages.x * f64::from(w) / gesture::WHEEL_NOTCH_PX,
                            };
                            let effects = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Wheel { at, lines, across, held: keys });
                            acted(live(effects));
                        }
                    },
                    div {
                        style: "position:relative; left:-{across_px}px; top:-{down_px}px; width:{row_w + content_w}px; \
                                height:{RULER_H + band_count * MARKER_BAND_H + content_h}px;",

                        // Ruler row — sticky to the top; scrolls
                        // horizontally with everything else.
                        div {
                            style: "display:flex; flex-direction:row; position:absolute; left:0; \
                                    top:{down_px}px; z-index:15; height:{RULER_H}px; \
                                    width:{row_w + content_w}px;",
                            // The corner: sticky to the left WITHIN the
                            // already-sticky-top ruler, so it alone stays
                            // put in both directions — the one patch that
                            // needs to, since it sits over the TCP column.
                            div {
                                style: "position:relative; left:{across_px}px; z-index:2; flex:0 0 auto; \
                                        width:{row_w}px; height:{RULER_H}px; line-height:0;",
                                dangerous_inner_html: "{ruler_corner.svg}",
                            }
                            div {
                                "data-ruler": "time",
                                style: "position:relative; flex:1 1 auto; overflow:hidden; cursor:text;",
                                // Its click (seek) and drag (time) are the ruler
                                // tool's (#1138), through the lanes' handlers.
                                // (The canvas paints the ruler under this box.)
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
                                let (head, ground) = band(label);
                                rsx! {
                                div {
                                    key: "{lane_index}",
                                    style: "display:flex; flex-direction:row; position:absolute; left:0; \
                                            top:{down_px + lane_top}px; z-index:14; height:{MARKER_BAND_H}px; \
                                            width:{row_w + content_w}px;",
                                    div {
                                        style: "position:relative; left:{across_px}px; z-index:2; flex:0 0 auto; \
                                                width:{row_w}px; height:{MARKER_BAND_H}px; line-height:0;",
                                        dangerous_inner_html: "{head.svg}",
                                    }
                                    div {
                                        style: "position:relative; flex:1 1 auto; overflow:hidden; cursor:text;",
                                        onclick: move |evt: MouseEvent| {
                                            let x = evt.element_coordinates().x as f32;
                                            run(Some(gesture::seek(x, pixels_per_second)));
                                        },
                                        {picture(&ground, 0.0, 0.0)}
                                        if lane_index == "regions" {
                                            for region in regions.iter() {
                                                {
                                                    let start = region.time_range.start.seconds().unwrap_or(0.0) as f32;
                                                    let end = region.time_range.end.seconds().unwrap_or(0.0) as f32;
                                                    rsx! {
                                                        Mark {
                                                            key: "region-{region.id:?}",
                                                            role: "band.region",
                                                            label: region.name.clone(),
                                                            color: region.color,
                                                            left: start * pixels_per_second,
                                                            width: ((end - start) * pixels_per_second).max(2.0),
                                                        }
                                                    }
                                                }
                                            }
                                        } else {
                                            for marker in markers.iter() {
                                                Mark {
                                                    key: "marker-{marker.id:?}",
                                                    role: "band.marker",
                                                    label: marker.name.clone(),
                                                    color: marker.color,
                                                    left: marker.position.seconds().unwrap_or(0.0) as f32 * pixels_per_second,
                                                    width: chip_width(&marker.name).min(120.0),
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
                            scrolled: (across_px, down_px),
                            key_and_chords,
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
                            style: "position:absolute; left:{across_px}px; top:{RULER_H + band_count * MARKER_BAND_H}px; z-index:10; width:{row_w}px; overflow:hidden;",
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
                                            painted: true,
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
                                                tint: envelope_colour(&view.envelope, &look),
                                            }
                                        }
                                    }
                                }
                            }
                            // The empty space under the last track: a
                            // double-click adds a track (REAPER's).
                            EmptyPanel {
                                height: (h - HEADER_H - RULER_H - band_count * MARKER_BAND_H - plan.iter().map(|(_, top, height)| top + height).fold(0.0_f32, f32::max)).max(MARKER_BAND_H),
                                onadd: {
                                    let project = project.clone();
                                    move |()| run(Some(gesture::add_track(&project)))
                                },
                            }
                        }

                        // Arrange content — absolute, laid out to the
                        // right of the TCP and below the ruler, in the
                        // SAME scroll box as both.
                        div {
                            "data-lanes": "origin",
                            style: "position:absolute; left:{row_w}px; top:{RULER_H + band_count * MARKER_BAND_H}px;",
                            // Everyone's presence, this person's own included:
                            // selections, razor areas, edit cursors, what each
                            // is in the middle of; the pointers in their own
                            // leaf. The look's presence pages draw them.
                            crate::presence::Selections {
                                people: still,
                                me: me_now.clone(),
                                mine,
                                lanes: crate::presence::Lanes { width: content_w, height: content_h, ..presence_lanes.clone() },
                            }
                            crate::presence::Pointers {
                                people: everyone,
                                // No items: a pointer is placed by rows alone,
                                // so an edit doesn't redraw the pointers.
                                lanes: crate::presence::Lanes { width: content_w, height: content_h, items: Vec::new(), ..presence_lanes.clone() },
                            }
                            ArrangeCanvas {
                                lane_bands,
                                tracks,
                                items: item_list,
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
                                // What's on screen: the view's scroll and the
                                // lanes' box. Rows and items outside it (and an
                                // overscan) aren't mounted.
                                viewport: Some(((view.scroll * view.zoom) as f32, view.top as f32, arrange_w, h)),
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
                                me: me.clone(),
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

/// The button an event was sent for, as a tool reads it.
fn button_of(evt: &MouseEvent) -> ::tool::Button {
    use dioxus::html::input_data::MouseButton;
    match evt.trigger_button() {
        Some(MouseButton::Secondary) => ::tool::Button::Right,
        Some(MouseButton::Auxiliary) => ::tool::Button::Middle,
        Some(MouseButton::Fourth) => ::tool::Button::Back,
        Some(MouseButton::Fifth) => ::tool::Button::Forward,
        Some(MouseButton::Primary | MouseButton::Unknown) | None => ::tool::Button::Left,
    }
}

/// The modifier keys an event was sent with, as a tool reads them.
fn tool_held_of(evt: &MouseEvent) -> ::tool::Held {
    let held = evt.modifiers();
    ::tool::Held { ctrl: held.ctrl(), shift: held.shift(), alt: held.alt(), meta: held.meta() }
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
    /// How far the view is scrolled across and down: the bands stay at the
    /// top, their heads at the left.
    scrolled: (f32, f32),
    /// Whether the key and chord bands show.
    key_and_chords: bool,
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
    let typed = |what: &song_lanes::Retype| retyping.as_ref().filter(|r| &r.what == what).map(|r| r.typed.clone());
    let band = |n: f32| {
        format!(
            "display:flex; flex-direction:row; position:absolute; left:0; top:{}px; z-index:14; height:{MARKER_BAND_H}px; width:{}px;",
            scrolled.1 + top + n * MARKER_BAND_H,
            row_w + content_w
        )
    };
    let head = format!("position:relative; left:{}px; z-index:2; flex:0 0 auto; width:{row_w}px; height:{MARKER_BAND_H}px; line-height:0;", scrolled.0);
    let pictures = |label: &str| {
        let values = Values::new().text("band.label", label);
        (
            painted::draw(&look, "band.head", (row_w, MARKER_BAND_H), &values, &format!("head-{label}")),
            painted::draw(&look, "band", (content_w, MARKER_BAND_H), &values, &format!("band-{label}")),
        )
    };
    let (tempo_head, tempo_band) = pictures("Tempo");
    let (key_head, key_band) = pictures("Key");
    let (chord_head, chord_band) = pictures("Chords");
    rsx! {
        div { style: "{band(0.0)}",
            div { style: "{head}", dangerous_inner_html: "{tempo_head.svg}" }
            div {
                "data-song-band": "tempo",
                style: "position:relative; flex:1 1 auto; overflow:hidden;",
                ondoubleclick: move |evt: MouseEvent| on_add_tempo.call(song_lanes::on_bar(evt.element_coordinates().x / f64::from(pixels_per_second.max(f32::EPSILON)), bar_seconds)),
                {picture(&tempo_band, 0.0, 0.0)}
                for mark in tempo.iter() {
                    {
                        let what = song_lanes::Retype::Signature { index: mark.index };
                        let tempo_what = song_lanes::Retype::Tempo { index: mark.index };
                        let (meter, meter_typing) = typed(&what).map_or_else(|| (format!("{}/{}", mark.signature.numerator, mark.signature.denominator), false), |t| (t, true));
                        let (bpm, bpm_typing) = typed(&tempo_what).map_or_else(|| (format!("{:.0}", mark.bpm), false), |t| (t, true));
                        let left = mark.at as f32 * pixels_per_second;
                        let number = mark.index.map_or(0, |i| i + 1);
                        rsx! {
                            Chip {
                                key: "t{mark.at}",
                                role: "band.tempo",
                                text: bpm,
                                typing: bpm_typing,
                                left,
                                attribute: ("data-tempo-point", number.to_string()),
                                at: format!("{:.3}", mark.at),
                                ondoubleclick: move |evt: MouseEvent| {
                                    evt.stop_propagation();
                                    on_retype.call(tempo_what.clone());
                                },
                            }
                            Chip {
                                role: "band.signature",
                                text: meter,
                                typing: meter_typing,
                                left: left + 30.0,
                                attribute: ("data-signature", number.to_string()),
                                ondoubleclick: move |evt: MouseEvent| {
                                    evt.stop_propagation();
                                    on_retype.call(what.clone());
                                },
                            }
                        }
                    }
                }
            }
        }
        if key_and_chords {
        div { style: "{band(1.0)}",
            div { style: "{head}", dangerous_inner_html: "{key_head.svg}" }
            div {
                "data-song-band": "key",
                style: "position:relative; flex:1 1 auto; overflow:hidden;",
                ondoubleclick: move |evt: MouseEvent| {
                    let at = song_lanes::on_bar(evt.element_coordinates().x / f64::from(pixels_per_second.max(f32::EPSILON)), bar_seconds);
                    on_retype.call(song_lanes::Retype::Key { at });
                },
                {picture(&key_band, 0.0, 0.0)}
                for mark in keys.iter() {
                    Chip { key: "k{mark.at}", role: "band.key", text: mark.name.clone(), left: mark.at as f32 * pixels_per_second, attribute: ("data-key", mark.name.clone()) }
                }
                if let Some((at, typed)) = retyping.as_ref().and_then(|r| match r.what { song_lanes::Retype::Key { at } => Some((at, r.typed.clone())), _ => None }) {
                    Chip { role: "band.key", text: typed, typing: true, left: at as f32 * pixels_per_second, attribute: ("data-key-typing", String::new()) }
                }
            }
        }
        div { style: "{band(2.0)}",
            div { style: "{head}", dangerous_inner_html: "{chord_head.svg}" }
            div {
                "data-song-band": "chords",
                style: "position:relative; flex:1 1 auto; overflow:hidden;",
                ondoubleclick: move |evt: MouseEvent| on_chords.call(f64::from(evt.element_coordinates().x as f32 / pixels_per_second.max(f32::EPSILON))),
                {picture(&chord_band, 0.0, 0.0)}
                for (n, chord) in chords.iter().enumerate() {
                    Chip { key: "c{n}", role: "band.chord", text: chord.name.clone(), left: chord.start as f32 * pixels_per_second, attribute: ("data-chord", chord.name.clone()), bar: Some(chord.bar) }
                }
                if let Some((at, typed)) = retyping.as_ref().and_then(|r| match r.what {
                    song_lanes::Retype::Chords => Some((0.0, r.typed.clone())),
                    song_lanes::Retype::Chord { at, .. } => Some((at, r.typed.clone())),
                    _ => None,
                }) {
                    Chip { role: "band.chord", text: typed, typing: true, left: at as f32 * pixels_per_second, attribute: ("data-chords-typing", String::new()) }
                }
            }
        }
        }
    }
}

/// How wide a chip is for its text: about 6 px a character at the pages'
/// 9 px semibold, and its padding.
fn chip_width(text: &str) -> f32 {
    text.chars().count() as f32 * 6.0 + 10.0
}

/// A mark on a song band (a tempo, a meter, a key, a chord), drawn by its
/// page; `attribute` is the `data-` name a script finds it by.
#[component]
fn Chip(
    role: &'static str,
    text: String,
    #[props(default)] typing: bool,
    left: f32,
    attribute: (&'static str, String),
    /// A tempo point's time (`data-at`).
    #[props(default)]
    at: Option<String>,
    /// A chord's bar (`data-chord-bar`).
    #[props(default)]
    bar: Option<u32>,
    #[props(default)] ondoubleclick: Option<EventHandler<MouseEvent>>,
) -> Element {
    let look = use_look();
    let width = chip_width(&text) + if typing { 6.0 } else { 0.0 };
    let drawn = painted::draw(&look, role, (width, MARKER_BAND_H - 4.0), &Values::new().text("mark.text", &text).flag("mark.typing", typing), &format!("{role}-{left}"));
    let (name, value) = attribute;
    let pointer = if ondoubleclick.is_some() { "auto" } else { "none" };
    rsx! {
        div {
            "data-tempo-point": if name == "data-tempo-point" { "{value}" },
            "data-signature": if name == "data-signature" { "{value}" },
            "data-key": if name == "data-key" { "{value}" },
            "data-key-typing": if name == "data-key-typing" { "" },
            "data-chord": if name == "data-chord" { "{value}" },
            "data-chords-typing": if name == "data-chords-typing" { "" },
            "data-chord-bar": bar.map(|bar| bar.to_string()),
            "data-at": at,
            style: "position:absolute; left:{left}px; top:2px; width:{width}px; height:{MARKER_BAND_H - 4.0}px; line-height:0; pointer-events:{pointer};",
            ondoubleclick: move |evt| {
                if let Some(handler) = ondoubleclick {
                    handler.call(evt);
                }
            },
            dangerous_inner_html: "{drawn.svg}",
        }
    }
}

/// A region or a marker on its band, drawn by `band.region` or
/// `band.marker`, its own colour when it has one.
#[component]
fn Mark(role: &'static str, label: String, color: Option<u32>, left: f32, width: f32) -> Element {
    let look = use_look();
    let values = Values::new()
        .text("marker.label", &label)
        .flag("marker.has_color", color.is_some())
        .color("marker.color", color.map_or(look.ruler.marker, rgb));
    let drawn = painted::draw(&look, role, (width, MARKER_BAND_H - 4.0), &values, &format!("{role}-{left}"));
    rsx! {
        div {
            title: "{label}",
            style: "position:absolute; left:{left}px; top:2px; width:{width}px; height:{MARKER_BAND_H - 4.0}px; line-height:0; pointer-events:none;",
            dangerous_inner_html: "{drawn.svg}",
        }
    }
}

/// A browser's name in the tool bar, drawn by `browser.head`.
#[component]
fn BrowserHead(label: &'static str) -> Element {
    let look = use_look();
    let width = chip_width(label) + 4.0;
    let drawn = painted::draw(&look, "browser.head", (width, 20.0), &Values::new().text("band.label", label), &format!("head-{label}"));
    rsx! {
        div { style: "position:relative; flex:0 0 auto; width:{width}px; height:20px; line-height:0;", dangerous_inner_html: "{drawn.svg}" }
    }
}

/// A file or template in a browser, drawn by `browser.chip`: pressed, it's
/// picked up to be let go over the lanes. `attribute` says which browser's
/// (`data-media-file` or `data-template`).
#[component]
fn BrowserChip(label: String, attribute: &'static str, onpress: EventHandler<MouseEvent>) -> Element {
    let look = use_look();
    let width = chip_width(&label) + 6.0;
    let drawn = painted::draw(&look, "browser.chip", (width, 18.0), &Values::new().text("chip.label", &label), &format!("chip-{label}"));
    rsx! {
        div {
            "data-media-file": if attribute == "data-media-file" { "{label}" },
            "data-template": if attribute == "data-template" { "{label}" },
            style: "position:relative; flex:0 0 auto; width:{width}px; height:18px; line-height:0; cursor:grab;",
            onmousedown: move |evt: MouseEvent| {
                evt.stop_propagation();
                onpress.call(evt);
            },
            dangerous_inner_html: "{drawn.svg}",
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

/// Measures where the lanes' surface is in the window, into `origin`. A
/// measurement made while the document is busy (inside an event, during a
/// render) is refused, so it's tried again on the next turns until it lands;
/// one left at its first value puts every pointer position off by whatever
/// was laid out above the lanes after they mounted (the transport panel).
async fn measure_origin(data: std::rc::Rc<MountedData>, origin: std::rc::Rc<std::cell::Cell<(f64, f64)>>) {
    for _ in 0..240 {
        if let Ok(rect) = data.get_client_rect().await {
            origin.set((rect.origin.x, rect.origin.y));
            return;
        }
        YieldOnce(false).await;
    }
}

/// Gives the executor one turn.
struct YieldOnce(bool);

impl std::future::Future for YieldOnce {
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

/// What the view does with a tool's effects now: what it commits, and the
/// view's own moves (a pan, a zoom) it previews, applied as they come.
fn live(effects: tool_host::host::Effects<timeline_view_model::tools::Act>) -> Vec<timeline_view_model::tools::Act> {
    let mut acts = effects.commit;
    if let tool_host::host::Preview::Show { actions, .. } = effects.preview {
        acts.extend(actions.into_iter().filter(timeline_view_model::tools::Act::is_live));
    }
    acts
}

/// The zoom key: `z` by where it is on the keyboard (old Studio's
/// `KeyCode::KeyZ`), with no Ctrl, Alt or Super (Ctrl+Z is undo).
fn is_zoom_key(evt: &KeyboardEvent) -> bool {
    let held = evt.modifiers();
    evt.code() == Code::KeyZ && !(held.ctrl() || held.meta() || held.alt())
}

/// What the lanes' canvas was built from: built again when any of it changes.
#[derive(PartialEq)]
struct CanvasFrom {
    edit: f64,
    selection: Option<(f64, f64)>,
    spans: Vec<timeline_view_model::folds::Span>,
    depths: Vec<u32>,
    folded: Vec<track::TrackId>,
    renaming: Option<(track::TrackId, String)>,
    panel: f32,
    tracks: Vec<Track>,
    plan: Vec<(ArrangeRowKind, f32, f32)>,
    items: Vec<Item>,
    previews: HashMap<String, ItemPreview>,
    look: usize,
    waves: u64,
    bars: Vec<f64>,
    beats: u32,
    top: f32,
}

/// The transport's position, told to the canvas's play cursor: a leaf of
/// its own, so the playhead moving renders nothing else, and no element.
#[component]
fn PlayFeed(position: ReadSignal<f32>, play: arrangement_canvas::Play) -> Element {
    play.report(f64::from(position()), web_time::Instant::now());
    rsx! {}
}
