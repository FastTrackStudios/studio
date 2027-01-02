//! The arrangement view — ruler, bands, lanes, items, envelopes, cursors —
//! every part of it a page of the look's pack (`timeline_lanes::painted`).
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

use crate::prelude::*;
use crate::tcp::{EmptyPanel, EnvcpRow, RowsFor, TrackRow, panel_width};
use crate::toolbars::{ModeDropdown, ModeOption, RightToolbar, ToolbarAction, TopToolbar};
use ::theme::pages::Values;
use ::theme::{current::use_look, look::Look};
use mixer_store::{use_meters, use_strips, use_track_store};
use mixer_view_model::Strip as Track;
use project::ProjectState;
use timeline::Timeline;
use timeline_lanes::painted::{self, picture, place};
use timeline_view_model::{
    AutomationItemView, Edit, EnvelopeLaneView, EnvelopePreview, ItemPreview, ItemRow as Item, NotePreview, Refusal, edge, gesture,
    song_lanes,
};

// What an item shows of its content (`ItemPreview`, `NotePreview`), an
// envelope's points (`EnvelopePreview`), an envelope in its own lane
// (`EnvelopeLaneView`) and an automation item (`AutomationItemView`) are
// the view model's (`timeline_view_model`), built there from the
// contracts. An audio item's waveform is drawn from its media's peaks
// (`Waves`, the host's peak store), through the view model's `waveform`.

/// Display gain in half octaves, independent of the item's audio gain.
#[derive(Clone)]
pub struct PeakZoom(pub Signal<i8>);

/// The rides being written, kept by the host from the engine's writer: their
/// lanes are drawn before the song has them.
#[derive(Clone, Copy, PartialEq)]
pub struct RidingHost(pub ReadSignal<timeline_view_model::riding::Riding>);

/// Where the envelopes (and hands) put the tracks' volume and pan now.
#[derive(Clone, Copy, PartialEq)]
pub struct PanelRides(pub ReadSignal<Vec<mixer_view_model::rides::Ride>>);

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

/// Where lighting, video and image items' pictures come from (#1144): the
/// host's maker (Studio's `lighting-pictures`, the engine's evaluator off
/// the window thread, and `media-pictures`), asked for an item's picture
/// with what it's drawn from (the project's lighting parts, and its video
/// and image items) and two keys, that show's and the item's. Provided as
/// context by the host; without it, a lighting item draws its swatches and
/// the others their page alone.
#[derive(Clone)]
pub struct ItemPictures(pub std::sync::Arc<PictureMaker>);

/// An item's picture, made by the host: the show, the item, (the show's key,
/// the item's key); none for an item that has none.
pub type PictureMaker = dyn Fn(std::sync::Arc<ProjectState>, item::ItemId, (u64, u64)) -> Option<arrangement_canvas::Picture> + Send + Sync;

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
    /// Renders of the arrangement itself (its whole tree is diffed again):
    /// an edit's, never a scroll's or a zoom's.
    pub arrangement: Cell<u32>,
}

impl Renders {
    /// Every count, by name.
    pub fn all(&self) -> Vec<(&'static str, u32)> {
        vec![
            ("waveform", self.waveforms.get()),
            ("pointers", self.pointers.get()),
            ("selections", self.selections.get()),
            ("arrangement", self.arrangement.get()),
        ]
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
pub(crate) fn envelope_colour(envelope: &EnvelopePreview, look: &Look) -> ::theme::Color {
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
    (row_h, rows): (f32, f32),
    takes: &HashMap<String, usize>,
) -> Vec<(ArrangeRowKind, f32, f32)> {
    let mut out = Vec::new();
    let mut top = 0.0f32;
    for (i, track) in tracks.iter().enumerate() {
        // A track whose take lanes show grows by them, under its head
        // (old Studio's lane stack: the view model's `lane_stack`).
        let count = takes.get(&track.guid).copied().unwrap_or(0);
        // Its own height (saved with the song) times the rows' zoom, or the look's.
        let own = track.height.map_or(row_h, |height| height as f32 * rows);
        let row_h = own * (1.0 + timeline_view_model::drag::TAKE_LANE_SHARE as f32 * count as f32);
        out.push((ArrangeRowKind::Track(i), top, row_h));
        top += row_h + 1.0;
        if let Some(track_lanes) = lanes.get(&track.guid) {
            for (l, lane) in track_lanes.iter().enumerate().filter(|(_, lane)| !lane.over_media) {
                let h = lane.height.max(ENVELOPE_LANE_MIN_H);
                out.push((ArrangeRowKind::EnvelopeLane { track: i, lane: l }, top, h));
                top += h + 1.0;
            }
        }
    }
    out
}

/// How many take lanes each track shows, by its guid: what its row grows by.
pub(crate) fn take_lane_counts(project: &ProjectState, view: &timeline::View) -> HashMap<String, usize> {
    timeline_view_model::lanes_shown(project, view)
        .iter()
        .map(|track| {
            (
                mixer_view_model::guid_of(mixer::StripId::Track(*track)),
                timeline_view_model::folds::stack(project, &view.folded, *track).lanes().len(),
            )
        })
        .filter(|(_, count)| *count > 0)
        .chain(kinds_by_guid(project, view).into_iter().map(|(guid, kinds)| (guid, kinds.len())))
        .collect()
}

/// Each track with a lane for each kind of item in `view`, by its guid.
fn kinds_by_guid(project: &ProjectState, view: &timeline::View) -> HashMap<String, Vec<String>> {
    timeline_view_model::kind_lanes::of(project, view)
        .into_iter()
        .map(|(track, kinds)| (mixer_view_model::guid_of(mixer::StripId::Track(track)), kinds))
        .collect()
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
const RULER_H: f32 = 20.0;

/// The markers/regions band, directly below the ruler — REAPER's own
/// marker/region lane. Only rendered in `ArrangementView`'s live,
/// unified-scroll layout (see its module doc); `ArrangePreview`'s
/// screenshot path doesn't have live marker/region data to show.
const MARKER_BAND_H: f32 = 20.0;
#[derive(Clone, Copy)]
struct Header {
    /// All of it.
    tall: f32,
    /// Where the bar numbers' row starts, and its height.
    ruler: (f32, f32),
    /// How tall the ruler's page is, from the top.
    page: f32,
    /// Where the bands start, and how tall each is.
    bands: (f32, f32),
}

impl Header {
    /// Over `bands` bands; over a panel with no lanes, nothing at all.
    fn of(bands: f32, only_tracks: bool, height: f32) -> Header {
        if only_tracks {
            return Header {
                tall: 0.0,
                ruler: (0.0, 0.0),
                page: 0.0,
                bands: (0.0, 0.0),
            };
        }
        Header {
            tall: height + bands * MARKER_BAND_H,
            ruler: (0.0, height),
            page: height,
            bands: (height, MARKER_BAND_H),
        }
    }
}

/// The tool bar over the arrangement.
const HEADER_H: f32 = 30.0;
/// The TCP toolbar under the last track.
const BELOW_TRACKS_H: f32 = 34.0;
/// The toolbars' ground over the arrangement and its track panel: a shade
/// lighter than the window's bars above (Logic's).
const TOOLBAR_GROUND: &str = "#222327";
/// The dark line under and beside those toolbars (Logic's: dark, not light).
const TOOLBAR_SEAM: &str = "#0d0e10";
/// The bands under the ruler: regions, markers, tempo, and (unless a
/// window leaves them out) key and chords.
const fn bands(key_and_chords: bool) -> f32 {
    if key_and_chords { 5.0 } else { 3.0 }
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
        "video" | "image" => "item.video",
        // A patch change: its patch's name in its patch's colour.
        "patch" => "item.empty",
        _ => "item.empty",
    }
}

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
        // A shut folder's item, and a take on a lane shown (their bodies fainter).
        .flag("item.folder", &*item.kind == "folder")
        .flag("item.in_lane", false)
        .flag("item.locked", item.locked)
        .flag("item.offline", offline)
        .num("item.fade_in", item.fade_in * f64::from(pixels_per_second))
        .num("item.fade_out", item.fade_out * f64::from(pixels_per_second))
        .flag("item.handles", item.selected)
        .flag("item.loops", false)
        .num("item.loop_x", 0.0)
        .num("item.takes", 1.0)
        .num("item.take", 0.0)
}

/// The list of effects to add, asked for by a track that has none.
#[derive(Clone, Copy, PartialEq)]
pub struct AddEffect {
    pub track: track::TrackId,
    /// Its top left, in the box it's drawn in.
    pub at: (f64, f64),
    /// That box's size.
    pub room: (f64, f64),
    /// Told that it shut, whether an effect was picked or not.
    pub shut: EventHandler<()>,
}

/// The live arrangement view: the lanes beside the track
/// panel, under the ruler and the marker and region lanes, fed from the
/// project and the timeline it's handed, every edit handed to `execute`.
///
/// (Old Studio's view polled a live `daw_control::Daw` for its items,
/// markers, regions and envelopes, subscribed to the transport for the
/// playhead, and ran a keybind profile through `architect-input`. The
/// data comes in as props now; the keymap is not on rewrite, so keys do
/// nothing yet: `timeline_view_model::gesture::transport_command` is what
/// a resolved key asks for.)
/// What the song's marks are read from.
/// (The project with only those, the rest as a new one's, and the chart's
/// item.)
type SongFrom = (Option<item::Item>, ProjectState);
/// The song's tempo, key and chord marks.
type SongMarks = (Vec<song_lanes::TempoMark>, Vec<song_lanes::KeyMark>, Vec<song_lanes::ChordMark>);

/// The items an edit of the selection takes along, and what they were found
/// from: the song, the selection, and whether groups are left alone.
struct Along {
    from: (ProjectState, Vec<item::ItemId>, bool),
    found: crate::presence::Shared<Vec<item::ItemId>>,
}

/// A project handed to a view: the same as the last one handed (no new
/// render) when [`ProjectState::same_as`] says so, which looks at no item
/// (a whole comparison walked 25,000 of them on every render of the window).
#[derive(Clone)]
pub struct ProjectProp(pub ProjectState);

impl PartialEq for ProjectProp {
    fn eq(&self, other: &ProjectProp) -> bool {
        self.0.same_as(&other.0)
    }
}

impl From<ProjectState> for ProjectProp {
    fn from(project: ProjectState) -> ProjectProp {
        ProjectProp(project)
    }
}

#[component]
pub fn ArrangementView(
    /// The project, as it is now.
    #[props(into)]
    project: ProjectProp,
    /// This person's presence and this window's view: selection, the edit
    /// cursor, zoom, folds.
    timeline: Timeline,
    #[props(default = 48000)] sample_rate: u32,
    /// The playhead, in seconds: a signal read only by the cursor's own
    /// leaf (see [`ArrangePreview`]'s `play_position`).
    play_position: ReadSignal<f32>,
    /// Whether the transport plays, as it says: the play cursor glides
    /// only then, and lands exactly where it's put otherwise. None: it
    /// guesses from how the position moves.
    #[props(default)]
    playing: Option<ReadSignal<bool>>,
    /// Where every edit goes: the project's, the timeline's and the
    /// transport's actions.
    execute: Callback<Edit, Result<(), Refusal>>,
    /// An item or a folder double-clicked: opened in its editor, wherever
    /// the window has one.
    #[props(default)]
    on_open: Option<EventHandler<timeline_view_model::tools::Opens>>,
    /// A phone opens the master's effects on the same page as a track's.
    #[props(default)]
    on_master_fx: Option<EventHandler<()>>,
    /// Draws the list of effects to add to a track that has none, under its FX
    /// button. Without it the press asks `on_open` for the track's effects.
    add_effect: Option<Callback<AddEffect, Element>>,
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
    /// Whether the view draws its own tool bar (the media and template
    /// browsers, `top_actions`, the zoom) over the ruler. Off where the
    /// window carries its commands (Session's window: its title bar's icons).
    #[props(default = true)]
    toolbar: bool,
    /// The ruler's global tracks open (regions, markers, tempo, and the
    /// key and chords where shown), or condensed to the regions and markers
    /// alone (Logic's global tracks, folded).
    #[props(default = true)]
    bands_open: bool,
    /// The transport's loop range, seconds (none: no range): drawn across
    /// the bar ruler, yellow while `looping`, grey while not (Logic's cycle).
    #[props(default)]
    loop_range: Option<(f64, f64)>,
    /// Whether the transport loops `loop_range`.
    #[props(default)]
    looping: bool,
    /// What sits over the ruler's left end, above the track panel, the
    /// ruler's height: the window's track toolbar.
    #[props(default)]
    corner: Option<Element>,
    /// What sits in the track panel under the last track, scrolled with
    /// the tracks (REAPER's TCP toolbar): the window's way to a new track
    /// where tracks go.
    #[props(default)]
    below_tracks: Option<Element>,
    /// The window's top toolbar: drawn as the view's header row, its own
    /// zoom (horizontal, then vertical) at the row's right.
    #[props(default)]
    top_bar: Option<Element>,
    /// Where the pointer is over the lanes, as time and track (none when it
    /// leaves them): what a person's presence carries. Honours the scroll.
    #[props(default)]
    on_pointer: Option<EventHandler<Option<timeline_view_model::gesture::PointerAt>>>,
    /// Where the lanes are drawn now: scrolled `left` pixels across, at
    /// `zoom` pixels a second, told each time the view moves (a scroll or a
    /// zoom moves it before the document hears): for what a host draws over
    /// them (its pointer's hairline) to line up.
    #[props(default)]
    on_scroll: Option<EventHandler<(f64, f64)>>,
    /// The multi-tool on: its zones over the points selected on an envelope.
    #[props(default)]
    multi_tool: bool,
    /// Places a window found in the recordings: drawn on their tracks.
    #[props(default)]
    found: Option<ReadSignal<Vec<crate::Found>>>,
    /// Why the last best comp chose the take each phrase has: on the group's
    /// row.
    #[props(default)]
    reasons: Option<ReadSignal<crate::Reasons>>,
    /// Those reasons are put away.
    #[props(default)]
    on_reasons_shut: Option<EventHandler<()>>,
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
    /// What a gesture held here is gone, or in someone else's hand: said to
    /// this person.
    #[props(default)]
    on_removed: Option<EventHandler<String>>,
    /// What the view draws, as `tool::Geometry` (its lanes, items and
    /// their pages' hit areas, this person's selection), each time it
    /// changes: what tools, overlays and annotations work over (#1138).
    #[props(default)]
    on_geometry: Option<EventHandler<std::sync::Arc<::tool::Geometry>>>,
    /// What the arrangement costs, measured for whoever reports for the
    /// window (`crate::ArrangementMeter`).
    #[props(default)]
    meter: Option<crate::ArrangementMeter>,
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
    /// What the pointer drags in from outside this view (a browser's files,
    /// the desktop's), where it is in the window: drawn where it would land.
    #[props(default)]
    dropping: Option<ReadSignal<Option<timeline_view_model::dropping::Dropping>>>,
    /// How long the view must rest after a scroll or a zoom before the
    /// document is told, milliseconds: while it moves, only the canvas
    /// paints (nothing renders again). 0: told at once, as each move is
    /// made (a test's).
    #[props(default)]
    view_settle_ms: u32,
    /// A handle a host moves the view through as a scroll or a zoom moves
    /// it (the scripted run on the owner's screen, `studio --bench`).
    #[props(default)]
    driver: Option<Driver>,
    /// A host's hold on the pointer (an agent's, `session point`): a press,
    /// a move, a release and the wheel given to the same functions the
    /// mouse's events are, so they're drawn as they go and commit what the
    /// mouse would.
    #[props(default)]
    pointer: Option<crate::AgentPointer>,
    /// Who the track panel's rows are for: which of the look's pages draws
    /// them, and says where they're pressed.
    #[props(default)]
    rows_for: RowsFor,
    /// Only the track panel, as wide as the view: no lanes beside it, no
    /// ruler and no bands over it, and nothing painted behind it. Every row
    /// is as tall as its page is drawn, whatever the rows' zoom.
    #[props(default)]
    only_tracks: bool,
    /// What the host draws inside one of the items (`crate::inside`).
    #[props(default)]
    inside: Option<crate::Inside>,
) -> Element {
    // The tool bar's row, when the view draws one.
    let overview = timeline.view.overview && !only_tracks;
    let header_h =
        if toolbar || top_bar.is_some() { HEADER_H } else { 0.0 } + if overview { arrangement_overview::TALL as f32 } else { 0.0 };
    Renders::count(|renders| &renders.arrangement);
    let _rendering = meter.as_ref().map(crate::ArrangementMeter::rendering);
    let _span = tracing::info_span!("arrangement.render").entered();
    let project = project.0;
    let follow_automation = !project.automation.leave_points;
    let follow_ink = if follow_automation { "#ffffff" } else { "#969eab" };
    let look = use_look();
    use_context_provider(painted::PageCache::default);
    // A track's name being typed: this window's only, never sent.
    let menu = use_signal(|| None::<crate::arrangement_menu::Menu>);
    let over = try_use_context::<components::Over>();
    // A menu opens over the whole window: a short arrangement cut it off.
    let window_room = try_use_context::<components::WindowRoom>().map(|room| (room.0)());
    let mut curve_menu = use_signal(crate::arrangement_menu::CurveMenu::default);
    let tempo_draft = use_signal(|| None::<(tool::Point, String)>);
    let mark_draft = use_signal(Vec::<project::ProjectAction>::new);
    let drafting = use_signal(|| None::<timeline_view_model::envelope::Draft>);
    let mut renaming = use_signal(|| None::<gesture::Renaming>);
    // An armed track's input list, open under its field (tools' coordinates).
    let choosing_input = use_signal(|| None::<(track::TrackId, ::tool::Rect)>);
    let adding_effect = use_signal(|| None::<(track::TrackId, ::tool::Rect)>);
    // A meter or a key being typed in the song's bands: this window's only.
    let mut retyping = use_signal(|| None::<song_lanes::Retyping>);
    // A template picked up from the browser, and where it was picked up.
    let mut template_held = use_signal(|| None::<(&'static str, f64, f64)>);
    // A media file picked up from the browser: its id and length.
    let mut media_held = use_signal(|| None::<(String, f64)>);
    // Either of them, once it's on its way: drawn where it would land.
    let mut held_here = use_signal(|| None::<timeline_view_model::dropping::Dropping>);
    // Every edit goes one way: to `execute`, a refusal reported.
    let run = move |edit: Option<Edit>| {
        if let Some(edit) = edit
            && let Err(why) = execute.call(edit)
        {
            tracing::warn!("arrangement: {why}");
        }
    };
    let pending = timeline.view.confirm_tracks.clone();
    use_effect(use_reactive!(|pending| {
        if let Some(&id) = pending.first() {
            let mut menu = menu;
            menu.set(Some(crate::arrangement_menu::Menu {
                target: timeline_view_model::tools::Target::RemoveTracks(id),
                at: tool::Point { x: 0., y: 0. },
                rename: false,
                finger: false,
            }));
            run(Some(timeline::TimelineAction::ConfirmTrackRemoval { tracks: Vec::new() }.into()));
        }
    }));
    // The track panel's strip controls are the mixer's: they read the
    // mixer's store and hand their edits to the mixer's `Execute`, which
    // passes them on to this view's.
    use_context_provider(|| {
        mixer_store::Execute(Callback::new(move |edit: mixer_view_model::Edit| {
            execute.call(edit.into()).map_err(timeline_view_model::mixer_refusal)
        }))
    });
    let store = use_track_store();
    let mut strips = mixer_view_model::strips(&project, Some(&timeline));
    mixer_store::use_missing_ports(&mut strips);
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
    // Bumped by `PlayFeed` when the play cursor jumps: the canvas repaints it.
    let play_jumps = use_signal(|| 0u64);
    // The strips' levels, for the heads' meters: copied in by a leaf of its
    // own, so a meter moving renders nothing else, and no element.
    let levels = use_hook(arrangement_canvas::Levels::new);
    // What's drawn over the lanes for the people here: handed to the
    // canvas by the presence leaves.
    let overlay = use_hook(arrangement_canvas::Overlay::new);
    // Which items are selected, for the canvas to tell the accessibility tree.
    let selected_items = use_hook(arrangement_canvas::Selected::new);
    // Others' pointers glide on a window drawn on the display's clock; one
    // drawing frame for frame (a test, a harness) draws them where they are.
    overlay.glide(try_consume_context::<crate::builder::Apart>().is_some_and(|apart| apart.0));
    // The edit cursor and time selection: set as they change, drawn on the
    // canvas's moving layer (moving them draws no item again).
    let edits = use_hook(arrangement_canvas::Edits::new);
    edits.set(
        Some(timeline.presence.edit_cursor),
        timeline.presence.time_selection.map(|range| (range.start, range.end)),
    );
    // Scroll and zoom move the view here first (old Studio's widget did):
    // the canvas paints them on its next frame, and the document is told at
    // most once per round trip (`timeline_lanes::moving`).
    let moving = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(timeline_lanes::moving::Moving::default())));
    let mut moved = use_signal(|| 0u64);
    // The zoom and the rows' zoom as the view is drawn now, moved with it
    // (a zoom tool's drag, the wheel): read only by the zoom sliders, so
    // they follow in real time without the arrangement drawn again.
    let mut live_zoom = use_signal(|| (0.0f64, 0.0f64));
    // When the view last moved, and whether a send is waiting for it to rest.
    let resting = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((web_time::Instant::now(), false))));
    // When the view was last scrolled or zoomed here, if it has been.
    let view_moved = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<web_time::Instant>)));
    // The canvas's box and how far the rows scroll (width, height, the
    // furthest top), and the document's view: what a move between renders
    // reads.
    let bounds = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64, 0.0f64))));
    // All the rows together at a rows' zoom of 1, and the lanes' height.
    let rows_room = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    let document_view = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(timeline::View::default())));
    let origin = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((0.0f64, 0.0f64))));
    // What the lanes' box adds to a point in it, for a menu over the window.
    let layer = window_room.map_or((0.0, 0.0), |_| (origin.get().0 as f32, origin.get().1 as f32));
    // The surface itself, to measure again: on mount it may not be laid out yet.
    let surface = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<std::rc::Rc<MountedData>>)));
    // Pointer moves over the lanes, counted to measure the surface again now and then.
    let moves = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0u32)));
    // The edit cursor, as a signal its own leaf reads (as the playhead's).
    let edit_at = timeline.presence.edit_cursor as f32;
    let edit_position = use_memo(use_reactive!(|edit_at| edit_at));
    // Both zooms are the window's View (`timeline`): time's, and the rows'
    // (`View::rows`, a multiple of the look's track height, REAPER's
    // "track height" zoom).
    *document_view.borrow_mut() = timeline.view.clone();
    let mut view = moving.borrow_mut().settle(&timeline.view);
    let riding = try_use_context::<RidingHost>();
    let ridden = use_memo(move || riding.map(|host| host.0.read().lanes()).unwrap_or_default());
    // The song's automation with the lanes being ridden: kept, so the lanes are made once.
    let with_ridden = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(automation::Automation, _, automation::Automation)>)));
    let ridden_song = {
        let mut ridden = ridden.read().clone();
        if view.automation {
            ridden.alone.clear();
        }
        // With the lanes hidden, a ride's own is shown alone.
        view.automation |= !ridden.alone.is_empty();
        (view.automation && !ridden.is_empty()).then(|| {
            let mut kept = with_ridden.borrow_mut();
            let kept = match &mut *kept {
                Some(kept) if kept.0 == project.automation && kept.1 == ridden => kept,
                kept => {
                    let shown = ridden.shown(&project);
                    kept.insert((project.automation.clone(), ridden, shown))
                }
            };
            ProjectState {
                automation: kept.2.clone(),
                ..project.clone()
            }
        })
    };
    if *live_zoom.peek() != (view.zoom, view.rows) {
        live_zoom.set((view.zoom, view.rows));
    }
    // What's moved here and not yet sent (the last send arrived): sent now.
    if !resting.get().1 {
        for action in moving.borrow_mut().sends(&timeline.view) {
            spawn(async move { run(Some(Edit::Timeline(action))) });
        }
    }
    let pixels_per_second = view.zoom as f32;
    let follow = view.follow;
    // Condensed, one lane under the ruler as tall as its numbers' row
    // (Logic's): sections, markers and the key's changes, their names
    // stacked small where they meet. The chords are the chart track's to
    // show, not the ruler's.
    let rows = timeline_lanes::bands::ONE_ROW as f32;
    let band_count = match (only_tracks, bands_open) {
        (true, _) => 0.0,
        (false, true) => bands(key_and_chords),
        (false, false) => rows,
    };
    let header = Header::of(band_count, only_tracks, RULER_H * view.rulers.rows().count() as f32);
    let header_tall = header.tall;
    // The rows' zoom the panel's bounds and the geometry are laid out at
    // (this render's), and the one moved to since. The canvas's lanes are
    // laid out once at the look's height, and its camera carries the rows'
    // zoom (`arrangement_canvas::Plan`): a rows' zoom settling lays nothing
    // out again (old Studio's: a view change is a transform, not data).
    let rows_laid = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(1.0f64)));
    let rows_moved = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(1.0f64)));
    rows_laid.set(view.rows);
    rows_moved.set(view.rows);
    // What a tool asked for, done: its edits run, the rows' height set.
    // A scroll or a zoom, here first: the view moved, the canvas told,
    // the pointer's mapping and the tools' scene with it; the document
    // told when nothing sent is still on its way.
    let hand = use_hook(crate::fingers::Hand::default);
    let move_camera = {
        let (resting, view_moved) = (resting.clone(), view_moved.clone());
        let (moving, scene, aim, scrolled, bounds, document_view) = (
            moving.clone(),
            scene.clone(),
            aim.clone(),
            scrolled.clone(),
            bounds.clone(),
            document_view.clone(),
        );
        let rows_moved = rows_moved.clone();
        let rows_room = rows_room.clone();
        use_callback(move |action: timeline::TimelineAction| {
            let current = scene.borrow().timeline.view.clone();
            let Some(mut next) = moving.borrow_mut().apply(&current, &action) else {
                return;
            };
            let zooms = (next.zoom, next.rows);
            let (width, height, _) = bounds.get();
            // The rows drawn taller or shorter than laid out scroll until
            // the last is against the bottom, as they will once laid out.
            let (tall, lanes_h) = rows_room.get();
            let across = (next.scroll * next.zoom).max(0.0);
            let down = next.top.clamp(0.0, (tall * next.rows - lanes_h).max(0.0));
            // Keep the pending view and the camera together. Otherwise
            // overscrolling takes just as many notches to unwind.
            if down != next.top {
                next.top = down;
                moving
                    .borrow_mut()
                    .apply(&next, &timeline::TimelineAction::ScrollTracks { top: down });
            }
            scrolled.set((across, down));
            if let Some(handler) = on_scroll {
                handler.call((across, next.zoom));
            }
            rows_moved.set(next.rows);
            aim.set(arrangement_canvas::Camera {
                scroll: across / next.zoom.max(f64::EPSILON),
                zoom: next.zoom,
                top: down,
                width,
                height,
                rows: next.rows,
            });
            {
                let mut held = scene.borrow_mut();
                held.rows = next.rows as f32;
                held.pixels_per_second = next.zoom;
                held.timeline.view = next;
                (held.across, held.down) = (across, down);
            }
            *moved.write() += 1;
            if *live_zoom.peek() != zooms {
                live_zoom.set(zooms);
            }
            view_moved.set(Some(web_time::Instant::now()));
            if view_settle_ms == 0 {
                for action in moving.borrow_mut().sends(&document_view.borrow()) {
                    run(Some(Edit::Timeline(action)));
                }
                return;
            }
            // Told once the view has rested: one waiting task at a time,
            // waiting again while moves keep coming.
            resting.set((web_time::Instant::now(), resting.get().1));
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
                    for action in moving.borrow_mut().sends(&document_view.borrow()) {
                        run(Some(Edit::Timeline(action)));
                    }
                });
            }
        })
    };
    let mut catch = use_signal(crate::fingers::Catch::default);
    let move_view = {
        let scene = scene.clone();
        let hand = hand.clone();
        use_callback(move |action: timeline::TimelineAction| {
            if let timeline::TimelineAction::ScrollTo { at } = action
                && follow
                && !hand.panning()
            {
                let scene = scene.borrow();
                let x = (f64::from(*play_position.peek()) - at) * scene.timeline.view.zoom;
                let pause = catch.peek().panned(x, scene.lanes_px);
                catch.set(pause);
            }
            move_camera.call(action);
        })
    };
    // A host's driver moves the view as a scroll or a zoom does, and reads
    // where it's drawn.
    if let Some(driver) = &driver {
        let scene = scene.clone();
        *driver.0.borrow_mut() = Some((
            Rc::new(move |action| move_view.call(action)),
            Rc::new(move || scene.borrow().timeline.view.clone()),
        ));
    }
    // The rows' zoom moved here first, as a scroll is: `factor` times as
    // tall as now, or to `to`.
    // Where on the lanes (px down from their top on screen) a rows' zoom
    // holds still: the wheel's pointer, when a wheel zooms them.
    let rows_anchor = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0.0f64)));
    // The rows' least and most in this view (its lanes' height, set as it's
    // laid out below): a line a track to one taking most of the lanes.
    let rows_limits = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((timeline::MIN_ROWS, timeline::MAX_ROWS))));
    let zoom_rows = {
        let (scene, rows_anchor, rows_limits) = (scene.clone(), rows_anchor.clone(), rows_limits.clone());
        use_callback(move |(factor, to): (f64, Option<f64>)| {
            let (now, top) = {
                let held = scene.borrow();
                (held.timeline.view.rows, held.down)
            };
            let (least, most) = rows_limits.get();
            let rows = to.unwrap_or(now * factor).clamp(least, most);
            if (now - rows).abs() > f64::EPSILON {
                // The row under the anchor stays under it: the scroll grows
                // with the rows (kept in pixels, it slid toward the top).
                let at = rows_anchor.get().max(0.0);
                let top = ((top + at) * rows / now.max(f64::EPSILON) - at).max(0.0);
                move_view.call(timeline::TimelineAction::SetRows { rows });
                move_view.call(timeline::TimelineAction::ScrollTracks { top });
            }
            rows_anchor.set(0.0);
        })
    };
    // What runs an action a tool of yours asks for by name: the window's.
    let calls_here = try_consume_context::<timeline_view_model::tools::Calls>();
    let calls = use_callback(move |(call, live): (action_call::Call, bool)| {
        if let Some(calls) = &calls_here {
            (calls.0)(call, live);
        }
    });
    let make_track = try_use_context::<crate::MakeTrack>();
    let writer = try_use_context::<timeline_view_model::tools::PanelWriter>();
    scene.borrow_mut().writer = writer.clone();
    // The host keeps its driver and the driver this scene: a writer left in
    // it would keep the window, its song and its engine once it's closed.
    use_drop({
        let scene = scene.clone();
        move || {
            let _writer = scene.borrow_mut().writer.take();
        }
    });
    let release_knob = use_callback(move |()| {
        if let Some(writer) = &writer {
            (writer.touch)(None);
        }
    });
    let knobs = scene.borrow().knobs.clone();
    let panel = levels.clone();
    let show_knobs = use_callback(move |()| {
        if let Some(held) = knobs.take() {
            panel.hold(
                held.into_iter()
                    .filter_map(|(id, drag, value)| {
                        use arrangement_canvas::Knob;
                        use mixer_view_model::hit::Drag;
                        let knob = match drag {
                            Drag::Volume => Knob::Volume {
                                gain: value,
                                fader: mixer_view_model::fader::fader_position(value),
                            },
                            Drag::Pan => Knob::Pan(value),
                            _ => return None,
                        };
                        Some((mixer_view_model::guid_of(id), knob))
                    })
                    .collect(),
            );
        }
    });
    // Motion may arrive faster than frames. Keep one range for the
    // next render. A release commits immediately and supersedes it.
    let pending_loop = use_signal(RulerPreview::default);
    let send_loop = use_effect(move || {
        let mut pending = pending_loop;
        let latest = pending.write().0.take();
        if let Some(edits) = latest {
            for edit in edits {
                run(Some(edit));
            }
        }
    });
    let notice = mixer_store::LockNotice::use_new();
    let acted = move |acts: Vec<timeline_view_model::tools::Act>| {
        show_knobs.call(());
        // An envelope lane under the hand, drawn as it goes; gone once the
        // drag says nothing of it (let go, cancelled).
        let draft = acts.iter().find_map(|act| match act {
            timeline_view_model::tools::Act::Draft(draft) => Some((**draft).clone()),
            _ => None,
        });
        let change: Vec<_> = acts
            .iter()
            .filter_map(|act| match act {
                timeline_view_model::tools::Act::MarkDraft(action) => Some(project::ProjectAction::from(action.clone())),
                _ => None,
            })
            .collect();
        let tempo = acts.iter().find_map(|act| match act {
            timeline_view_model::tools::Act::TempoDraft(at, text) => Some((*at, text.clone())),
            _ => None,
        });
        let mut tempo_draft = tempo_draft;
        if *tempo_draft.peek() != tempo {
            tempo_draft.set(tempo);
        }
        let mut mark_draft = mark_draft;
        if *mark_draft.peek() != change {
            mark_draft.set(change)
        }
        let mut drafting = drafting;
        if *drafting.peek() != draft {
            drafting.set(draft);
        }
        let mut pending = pending_loop;
        if !acts.is_empty() && pending.write().replace(&acts) {
            let mut send = send_loop;
            send.mark_dirty();
            return;
        }
        for act in acts {
            match act {
                timeline_view_model::tools::Act::Edit(Edit::Timeline(action))
                | timeline_view_model::tools::Act::View(Edit::Timeline(action))
                    if timeline_lanes::moving::moves_view(&action) =>
                {
                    move_view.call(action);
                }
                timeline_view_model::tools::Act::Edit(edit) | timeline_view_model::tools::Act::View(edit) => run(Some(edit)),
                timeline_view_model::tools::Act::Locked(id) => notice.show(id),
                timeline_view_model::tools::Act::ReleaseKnob => release_knob.call(()),
                timeline_view_model::tools::Act::Rows(factor) => zoom_rows.call((f64::from(factor), None)),
                timeline_view_model::tools::Act::NewTrack(new) => match make_track {
                    Some(crate::MakeTrack(make)) => make.call(new),
                    None => run(Some(new.edit)),
                },
                timeline_view_model::tools::Act::Rename(track) => {
                    let mut typing = renaming;
                    typing.set(Some(gesture::Renaming {
                        track,
                        typed: String::new(),
                    }));
                }
                timeline_view_model::tools::Act::Retype(typing) => {
                    let mut retyped = retyping;
                    retyped.set(Some(typing));
                }
                timeline_view_model::tools::Act::Menu { target, at, rename } => {
                    if rename
                        && matches!(target, timeline_view_model::tools::Target::Automation(mixer::StripId::Master(_)))
                        && let Some(open) = on_master_fx
                    {
                        open.call(());
                        continue;
                    }
                    let mut menu = menu;
                    let mut curve_menu = curve_menu;
                    curve_menu.set(Default::default());
                    menu.set(Some(crate::arrangement_menu::Menu {
                        target,
                        at,
                        rename,
                        finger: false,
                    }));
                }
                timeline_view_model::tools::Act::MarkDraft(_)
                | timeline_view_model::tools::Act::TempoDraft(..)
                | timeline_view_model::tools::Act::Draft(_) => {}
                timeline_view_model::tools::Act::RowsTo(to) => zoom_rows.call((1.0, Some(f64::from(to)))),
                timeline_view_model::tools::Act::Call { call, live } => calls.call((call, live)),
                timeline_view_model::tools::Act::Open(what) => {
                    if let Some(on_open) = on_open {
                        on_open.call(what);
                    }
                }
                timeline_view_model::tools::Act::AddEffect { track, field } => {
                    if add_effect.is_some() {
                        let mut adding = adding_effect;
                        adding.set(Some((track, field)));
                    } else if let Some(on_open) = on_open {
                        on_open.call(timeline_view_model::tools::Opens::Effects(track));
                    }
                }
                timeline_view_model::tools::Act::ChooseInput { track, field } => {
                    let mut choosing = choosing_input;
                    let open = choosing.peek().is_some_and(|(open, _)| open == track);
                    choosing.set(if open { None } else { Some((track, field)) });
                }
            }
        }
    };
    let row_h = rows_for.height(&look) * view.rows as f32;

    for strip in strips.iter_mut().filter(|strip| strip.hidden_in_arrangement) {
        strip.hidden_in_arrangement = !ridden.read().is_on(&project, strip.id);
    }
    let (mut tracks, mut depths) = mixer_view_model::visible(&strips, &view.folded);
    let master_shown = timeline_view_model::envelope::master_shown(ridden_song.as_ref().unwrap_or(&project), &view);
    if master_shown {
        tracks.push(mixer_view_model::master(&project));
        depths.push(0);
    }
    // A shut folder's lane shows its children's items merged (old Studio's):
    // only a folder on screen, its children hidden by the fold.
    let shut: Vec<track::TrackId> = view
        .folded
        .iter()
        .copied()
        .filter(|folder| tracks.iter().any(|strip| strip.id == mixer::StripId::Track(*folder)))
        .collect();
    // What's made from the project's items, made again only when they (or
    // the selection, a fold, the look) change: never for a scroll or a zoom.
    // Built apart from the frames where the host draws on the display's
    // clock (`builder::Apart`): the newest build made is drawn until the one
    // asked for is (see `builder`); in place otherwise.
    let planned = try_consume_context::<crate::builder::Planned>();
    let builder = {
        let apart = try_consume_context::<crate::builder::Apart>().is_some_and(|apart| apart.0);
        use_hook(|| {
            apart.then(|| {
                std::rc::Rc::new(crate::builder::Builder::start(
                    planned.clone(),
                    crate::prelude::dioxus_vdom::schedule_update_any(),
                    crate::prelude::dioxus_vdom::current_scope_id(),
                ))
            })
        })
    };
    let built = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<crate::builder::Built>)));
    // What this person is in the middle of (see `mine` below).
    let mine_signal = use_signal(|| None::<timeline::Gesture>);
    // And every item it takes along (this window's own: presence is the one held).
    let landings = use_signal(Vec::<timeline_view_model::drag::land::Landing>::new);
    // The last build asked for: what it was made from, and its number.
    let asked_for = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(DerivedFrom, u64, u64)>)));
    if let Some(builder) = &builder
        && let Some(made) = builder.take()
    {
        if built.borrow().as_ref().is_some_and(|seen| seen.asked >= made.asked) {
            // A late completion must not overwrite a newer cache hit.
            builder.retire(made);
        } else if let Some(old) = built.borrow_mut().replace(made) {
            builder.retire(old);
        }
    }
    // An item let go where it was dragged stays drawn there (the drag's
    // ghost) until the build that has it moved is drawn: never back where
    // it was for the frames a build takes.
    let ghost = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(Ghost::Gone)));
    if let Ghost::Until(asked) = ghost.get()
        && built.borrow().as_ref().is_some_and(|made| made.asked >= asked)
    {
        ghost.set(Ghost::Gone);
        let mut mine = mine_signal;
        if mine.peek().is_some() {
            mine.set(None);
        }
    }
    let kinds = kinds_by_guid(&project, &view);
    let derived_from = DerivedFrom {
        kinds: view.kinds_split.clone(),
        open_takes: timeline.view.lanes_shown.clone(),
        muted_folders: shut.iter().copied().filter(|id| project.mixer.strip(*id).muted).collect(),
        project: ProjectState {
            items: project.items.clone(),
            tracks: project.tracks.clone(),
            compings: project.compings.clone(),
            editing: project.editing.clone(),
            tempo: project.tempo.clone(),
            show: project.show.clone(),
            patch: project.patch.clone(),
            fixtures: project.fixtures.clone(),
            ..ProjectState::default()
        },
        colours: tracks.iter().map(|strip| (strip.id, strip.color)).collect(),
        shut: shut.clone(),
        look: std::sync::Arc::as_ptr(&look) as usize,
    };
    let mut derived = {
        let held = use_hook(|| {
            std::rc::Rc::new(std::cell::RefCell::new(
                crate::builder::Inline::<DerivedFrom, Look, Derived>::default(),
            ))
        });
        // What each item's fields made, kept while they're unchanged.
        let memo = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(timeline_view_model::ItemsMemo::default())));
        match built.borrow().as_ref() {
            // Apart: the newest build's.
            Some(made) => made.derived.clone(),
            None => {
                let (revision, mut derived) = held.borrow_mut().read(&derived_from, &look, |revision| {
                    Derived::of(&project, &timeline, &look, &tracks, &shut, revision, &mut memo.borrow_mut())
                });
                derived.revision = revision;
                derived
            }
        }
    };
    use timeline_view_model::hits::{self, Press, Selection};
    let hit_quantize = try_consume_context::<Signal<hits::Quantize>>();
    let local_selection = use_signal(Selection::default);
    let selection = try_consume_context::<Signal<Selection>>().unwrap_or(local_selection);
    let mut lane_tip = use_signal(|| None::<(f64, f64, String)>);
    // What the row's control under the pointer is, and which one that is:
    // nothing once it's pressed, until the pointer is on another.
    let mut row_tip = use_signal(|| None::<components::ToldWords>);
    let row_on = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<String>)));
    let hit_guide = use_signal(|| None::<f64>);
    let hit_drag = use_hook(|| Rc::new(std::cell::RefCell::new(None::<hits::Drag>)));
    let hit_snap = timeline_view_model::snapping::Snapping::of(&view, timeline_view_model::ruler(&project), false);
    let preview = if mark_draft.read().is_empty() {
        None
    } else {
        project.apply_all(&mark_draft.read()).ok()
    };
    let shown = preview.as_ref().unwrap_or(&project);
    let markers = timeline_view_model::markers(shown, Some(&timeline));
    let regions = timeline_view_model::regions(shown, Some(&timeline));
    let ruler = timeline_view_model::ruler(&project);
    // Drawn at the box the dock gives, measured on mount — the same move
    // the mixer makes, for the same reason.
    let (w, h) = size.read().unwrap_or(UNMEASURED);
    let full_w = panel_width(&look);
    let sliding = track_panel_width == Some(0.) && !only_tracks;
    let panel = use_signal(|| None::<f32>);
    let row_w = match panel().filter(|_| sliding).or(track_panel_width) {
        _ if only_tracks => w,
        // None at all: the lanes from edge to edge.
        Some(width) if width <= 0.0 => 0.0,
        Some(width) if sliding => width.min(w),
        Some(width) => width.clamp(40.0, full_w),
        None => full_w,
    };

    // The TCP's spacer + row plan mirror `MainWindowPreview`'s "TCP |
    // arrangement" block exactly — one row list, two renderings, sharing
    // `plan_rows` so an envcp lane is exactly as tall on both sides.
    // Automation hidden (the default): no envelope lanes under the tracks.
    let lanes_memo = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(timeline_view_model::LanesMemo::default())));
    let (mut env_lanes_snapshot, lanes_made) = if view.automation {
        let song = ridden_song.as_ref().unwrap_or(&project);
        lanes_memo.borrow_mut().lanes(song, drafting.read().as_ref())
    } else {
        Default::default()
    };
    // Edge scrolling during a swipe must leave the lane under the pointer in place.
    let last_window = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None)));
    let window = if scene.borrow().holding.is_some() {
        last_window.get()
    } else {
        let range = (view.scroll, view.scroll + f64::from((w - row_w).max(0.0)) / view.zoom);
        last_window.set(Some(range));
        Some(range)
    };
    // The lanes of each track whose lanes are shown, top first, and its
    // comp's areas (lane index, start, end): drawn in its row, swiped on.
    let shown_lanes: Vec<ShownLanes> = timeline_view_model::lanes_shown(&project, &view)
        .iter()
        .filter_map(|track| {
            let comping = timeline_view_model::folds::stack(&project, &view.folded, *track);
            let mut lanes = visible_lanes(*track, &comping, &derived.spans, window);
            timeline_view_model::takes::that_show(&project, &view, *track, &mut lanes);
            if lanes.is_empty() {
                return None;
            }
            let areas = comping
                .comp_to_edit()
                .map(|comp| {
                    comp.areas
                        .iter()
                        .filter_map(|area| {
                            Some((
                                lanes.iter().position(|lane| *lane == area.lane)?,
                                area.start,
                                area.end,
                                (area.fade_in, area.fade_out),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some((*track, lanes, areas))
        })
        .collect();
    let lane_bands: Vec<LaneBand> = shown_lanes
        .iter()
        .map(|(track, lanes, areas)| {
            (
                mixer_view_model::guid_of(mixer::StripId::Track(*track)),
                lanes.clone(),
                areas.clone(),
            )
        })
        .collect();
    // Which lanes show, in what order: what an item's place in its row is by.
    let lane_order: Vec<_> = shown_lanes.iter().map(|(track, lanes, _)| (*track, lanes.clone())).collect();
    let take_counts = lane_bands
        .iter()
        .map(|(guid, lanes, _)| (guid.clone(), lanes.len()))
        .chain(kinds.iter().map(|(guid, kinds)| (guid.clone(), kinds.len())))
        .collect();
    let pending = drafting.read().as_ref().and_then(|draft| draft.selection.clone());
    let point_selection = pending.as_ref().or(timeline.presence.envelope_points.as_ref());
    if let Some(set) = point_selection
        && let Some(lane) = env_lanes_snapshot.values_mut().flatten().find(|lane| lane.id == set.envelope)
    {
        let draft = drafting.read();
        if let Some(env) = draft
            .as_ref()
            .map(|d| &d.envelope)
            .filter(|env| env.id == set.envelope)
            .or_else(|| project.automation.get(set.envelope))
        {
            if lane.readout.is_empty()
                && let Some(id) = set.ids.last()
                && let Some(point) = env.index_of(*id).and_then(|i| env.points.get(i))
            {
                lane.readout = timeline_view_model::envelope::said(&env.target, point.value);
                if let Some(author) = timeline_view_model::envelope::author_said(&env.author_of(*id)) {
                    lane.readout = format!("{} · {author}", lane.readout);
                }
            }
            let ids: std::collections::BTreeSet<_> = set.ids.iter().collect();
            lane.selected = env
                .point_ids
                .iter()
                .enumerate()
                .filter_map(|(i, id)| ids.contains(id).then_some(i))
                .collect();
        }
    }
    // Both sides of the splitter share their plan, including after a pinch.
    if rows_for != RowsFor::Mouse {
        for track in &mut tracks {
            // A height set with a mouse is for a big screen: rows for fingers
            // are all one height, so a phone shows as many as fit.
            track.height = None;
        }
    }
    let plan = plan_rows(&tracks, &env_lanes_snapshot, (row_h, view.rows as f32), &take_counts);
    let base_plan = plan_rows(&tracks, &env_lanes_snapshot, (rows_for.height(&look), 1.0), &take_counts);

    // Where each ridden control's lane is, on the canvas's rows.
    let ride_rows: Vec<RideRow> = base_plan
        .iter()
        .filter(|_| !ridden.read().is_empty())
        .filter_map(|(kind, top, height)| {
            let control = control_of(kind, &tracks, &env_lanes_snapshot, ridden_song.as_ref().unwrap_or(&project))?;
            Some((control, *top, *height))
        })
        .collect();

    let waves: Option<Waves> = try_use_context();
    let pictures: Option<ItemPictures> = try_use_context();
    let zoom = try_use_context::<PeakZoom>().map_or(0, |w| *w.0.read());
    let scale = 2.0_f64.powf(f64::from(zoom) / 2.0);
    let wave_version = waves.as_ref().map_or(0, |waves| key_of_parts((*waves.version.read(), zoom)));
    // Apart: a build asked for whenever what it's made from changed.
    if let Some(builder) = &builder {
        let envelope_rows: Vec<(&String, usize)> = env_lanes_snapshot.iter().map(|(guid, lanes)| (guid, lanes.len())).collect();
        let items_from_now = key_of_parts((
            format!("{base_plan:?}"),
            format!("{lane_bands:?}"),
            format!("{envelope_rows:?}"),
            wave_version,
            view.concert,
        ));
        let mut asked = asked_for.borrow_mut();
        let changed = asked
            .as_ref()
            .is_none_or(|(from, key, _)| *from != derived_from || *key != items_from_now);
        if changed {
            let number = asked.as_ref().map_or(1, |(_, _, number)| number + 1);
            // Open take lanes use spans from the preceding build to plan
            // the rows. Keep their ordinary handoff and drag completion.
            if ghost.get() == Ghost::Gone
                && timeline.view.lanes_shown.is_empty()
                && let Some(made) = builder.reuse(&derived_from, items_from_now, &look, number)
            {
                derived = made.derived.clone();
                *built.borrow_mut() = Some(made);
            } else {
                builder.ask(crate::builder::Job {
                    inputs: (derived_from.clone(), items_from_now),
                    asked: number,
                    project: project.clone(),
                    timeline: timeline.clone(),
                    look: look.clone(),
                    tracks: tracks.clone(),
                    shut: shut.clone(),
                    plan: base_plan.clone(),
                    takes: lane_bands.clone(),
                    kinds: kinds.clone(),
                    envelopes: env_lanes_snapshot.clone(),
                    waves: waves
                        .as_ref()
                        .map(|waves| (waves.store.clone(), waves.media.clone(), wave_version, scale)),
                    pictures: pictures.clone(),
                });
            }
            *asked = Some((derived_from.clone(), items_from_now, number));
            if ghost.get() == Ghost::Asked {
                ghost.set(Ghost::Until(number));
            }
        } else if ghost.get() == Ghost::Asked {
            // Let go, and nothing to build: the ghost goes now.
            ghost.set(Ghost::Gone);
            let mut mine = mine_signal;
            if mine.peek().is_some() {
                mine.set(None);
            }
        }
    }
    let spans = derived.spans.clone();
    let item_list = derived.items.clone();
    if let Some(planned) = planned {
        planned.drawn.store(item_list.len(), std::sync::atomic::Ordering::Relaxed);
    }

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
    // The rows at the look's height, as the canvas lays its lanes out: its
    // camera carries the rows' zoom onto what presence places (rows already
    // zoomed were zoomed twice, further off the further down).
    let presence_lanes = crate::presence::Lanes {
        rows: base_plan
            .iter()
            .zip(&pointer_rows)
            .map(|((_, top, height), (track, _, _))| (*track, *top, *height))
            .collect(),
        tracks: project.tracks.all().iter().map(|track| (track.id, track.name.clone())).collect(),
        folders: project
            .tracks
            .all()
            .iter()
            .filter_map(|track| Some((track.id, track.parent?)))
            .collect(),
        items: derived.placed.clone(),
        spans: derived.spans.clone(),
        banded: timeline_view_model::lanes_shown(&project, &view),
        pixels_per_second,
        width: 0.0,
        height: 0.0,
    };
    let inside_on = inside.filter(|_| !only_tracks).and_then(|inside| {
        let placed = presence_lanes.item(inside.item)?;
        let (top, height) = placed.within(presence_lanes.row(placed.track)?);
        let (top, height) = (f64::from(top), f64::from(height));
        let (start, end) = (placed.start, placed.end);
        Some((inside, crate::inside::OnLanes { start, end, top, height }))
    });
    // The rows as drawn, for the line where dragged tracks would land: with
    // no lanes the canvas has nowhere to draw it, and the panel does.
    let drop_rows = only_tracks.then(|| crate::presence::Lanes {
        rows: pointer_rows.clone(),
        items: crate::presence::Shared::default(),
        spans: crate::presence::Shared::default(),
        ..presence_lanes.clone()
    });
    // Other people, their pointers left out: what the selections leaf
    // reads, so a pointer moving redraws only the pointers.
    let no_one = use_signal(Vec::new);
    let people: ReadSignal<Vec<timeline_view_model::people::Someone>> = people.unwrap_or_else(|| no_one.into());
    let still = use_memo(move || {
        people
            .read()
            .iter()
            .map(timeline_view_model::people::Someone::without_pointer)
            .collect::<Vec<_>>()
    });
    let everyone = use_memo(move || people.read().clone());
    // What's in their hands, for a drag here to leave alone.
    use_effect({
        let scene = scene.clone();
        move || scene.borrow_mut().in_hand = timeline_view_model::people::in_hand(&people.read())
    });
    scene.borrow_mut().me.clone_from(&me.key);
    let say_whose = {
        let scene = scene.clone();
        use_callback(move |()| {
            let refused = scene.borrow_mut().refused.take();
            if let (Some(held), Some(handler)) = (refused, on_removed) {
                handler.call(format!("{} is moving this item.", held.by));
            }
        })
    };
    // This person, with what they have: their presence is the timeline's.
    let me_now = timeline_view_model::people::Someone {
        presence: timeline.presence.clone(),
        is_me: true,
        ..me.clone()
    };
    // What an edit of their selection takes along (its groups, the kit's
    // other mics): looked for again only when it, or the song, changes.
    let was_along = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<Along>)));
    let along = {
        let mut was = was_along.borrow_mut();
        let from = (project.clone(), timeline.presence.items.clone(), view.independent);
        if !was
            .as_ref()
            .is_some_and(|was| was.from.1 == from.1 && was.from.2 == from.2 && was.from.0.same_as(&from.0))
        {
            let found = if from.1.is_empty() || from.2 {
                Vec::new()
            } else {
                let all = item_editing::with_followers(&project, &from.1);
                all.into_iter().skip(from.1.len()).collect()
            };
            *was = Some(Along {
                from,
                found: crate::presence::Shared::new(found),
            });
        }
        was.as_ref().map(|was| was.found.clone()).unwrap_or_default()
    };
    // What this person is in the middle of: set as the pointer moves while
    // a press holds something, read only by the selections leaf.
    let mut mine = mine_signal;
    let mut told = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((timeline::Tool::Pointer, false))));
    // The pointer over the lanes: where it last was (lanes' coordinates),
    // and the cursor the tool it would take up shows (a leaf of its own:
    // Ctrl pressed shows the razor's without the arrangement rendering).
    let last_at = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<::tool::Point>)));
    let mut cursor_now = use_signal(|| "default");
    // Where the pointer is in the lanes, from the window's coordinates:
    // time, track and, on a track whose lanes are shown, the lane. `None`
    // over the track panel or the ruler.
    let locate: Locate = {
        let (origin, scrolled, rows, lanes) = (origin.clone(), scrolled.clone(), pointer_rows.clone(), shown_lanes.clone());
        std::rc::Rc::new(move |client_x: f64, client_y: f64| {
            let ((left, top), (across, down)) = (origin.get(), scrolled.get());
            // Over the sticky track panel or ruler: not the lanes.
            if client_x - left < f64::from(row_w) || client_y - top < f64::from(header_tall) {
                return None;
            }
            let x = client_x - left + across - f64::from(row_w);
            let y = client_y - top + down - f64::from(header_tall);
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
    // Where something let go there starts: on the grid, on this view alone.
    let locate_for_drop: Locate = {
        let (origin, locate) = (origin.clone(), locate.clone());
        let (project, view) = (project.clone(), view.clone());
        Rc::new(move |x, y| {
            let (left, top) = origin.get();
            if x >= left + f64::from(w) || y >= top + f64::from(h - header_h) {
                return None;
            }
            locate(x, y).map(|(at, lane)| (timeline_view_model::dropping::snapped(&project, &view, at), lane))
        })
    };
    if let Some(driver) = &driver {
        *driver.1.borrow_mut() = Some(locate_for_drop.clone());
    }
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
            let (panel, header) = (f64::from(row_w), f64::from(header_tall));
            if local_x < 0.0 || local_y < 0.0 {
                return None;
            }
            // Over the panel it's left of the lanes (x negative, unscrolled).
            let x = if local_x < panel {
                local_x - panel
            } else {
                local_x + across - panel
            };
            let y = if local_y < header {
                local_y - header
            } else {
                local_y + down - header
            };
            Some(::tool::Point { x, y })
        })
    };
    let project_for_drop = project.clone();
    let project_for_drag = project.clone();

    // TCP and the arrange lanes are ONE scroll surface below (see the
    // module doc) — no separate scroll container to keep in sync, so
    // this computes the same content-canvas math `ArrangePreview` does
    // for its own (non-live, screenshot-only) scroll box.
    let bar_secs = gesture::bar_seconds(ruler.bpm, ruler.beats_per_bar);
    let bar_px = bar_secs as f32 * pixels_per_second;
    let beat_px = bar_px / ruler.beats_per_bar.max(1) as f32;
    let draw_beats = beat_px >= 12.0;
    let content_secs = derived.end as f32 + arrange_w / pixels_per_second.max(1.0);
    let content_w = (content_secs * pixels_per_second).max(arrange_w);
    let content_h = plan.iter().map(|(_, top, rh)| top + rh).fold(0.0f32, f32::max).max(h - header_tall);
    // The lanes' canvas: what it paints, built again only when that
    // changes (an edit, a fold, new peaks, another look; never a scroll or
    // a zoom), and where the view is, which a scroll moves between renders.
    let previews = derived.previews.clone();
    // The bars as far as the song and as long again (ten minutes at least):
    // never read from the zoom, so a zoom never lays the lanes out again.
    let bars_to = (derived.end * 2.0).max(600.0);
    // The tempo map's own bars: every tempo and meter change taken.
    let bar_starts: Vec<f64> = song_lanes::bar_starts(&project.tempo, bars_to);
    let bar_marks = bar_starts.clone();
    let song_marks = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(SongFrom, SongMarks)>)));
    let published_from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0u64)));
    // A publish put off while the view moved, and the view at rest since:
    // read here, so its rest renders this again to publish.
    let publish_waiting = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
    let rested = use_signal(|| 0u64);
    let _ = rested();
    let layout = use_hook(|| Rc::new(crate::builder::Layout::default()));
    // The height a panel row's hit areas are laid out at: a finger's row's
    // own, and the mouse row head without any take lanes beneath it.
    let laid_h = |height: f32, own: Option<u32>| {
        if rows_for == RowsFor::Mouse {
            own.map_or(row_h, |h| h as f32 * view.rows as f32)
        } else {
            height
        }
    };
    // Each panel row's hit areas, by its track, with what they were laid
    // out from: laid out again only when its row changed.
    let row_targets_memo = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(HashMap::<track::TrackId, RowTargets>::new())));
    let canvas_lanes = use_hook(|| {
        std::rc::Rc::new(std::cell::RefCell::new(
            None::<(CanvasFrom, std::rc::Rc<arrangement_canvas::Lanes>)>,
        ))
    });
    let kept_items = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<crate::canvas::KeptItems>)));
    let shown_memo = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(crate::canvas::ShownMemo::default())));
    let lanes_now = {
        // The song's tempo, key and chord marks, read again only when what
        // they're read from changes (the chart's item, the marks, tempo,
        // key and written chart): building the chord chart was half of what
        // a render for a view's change cost.
        let song = {
            let read = ProjectState {
                marks: project.marks.clone(),
                tempo: project.tempo.clone(),
                key: project.key.clone(),
                chart: project.chart.clone(),
                ..ProjectState::default()
            };
            // The chart's item, as the build found it.
            let from = (derived.chart.clone(), read);
            let mut held = song_marks.borrow_mut();
            match held.as_ref() {
                Some((was, song)) if *was == from => song.clone(),
                _ => {
                    let song = (
                        song_lanes::tempo_marks(&project),
                        song_lanes::key_marks(&project),
                        song_lanes::chord_marks(&project),
                    );
                    *held = Some((from, song.clone()));
                    song
                }
            }
        };
        let given = built.borrow().as_ref().map(|made| (made.items.clone(), made.runs.clone()));
        let from = CanvasFrom {
            selected_hits: selection.read().clone(),
            regions: regions.clone(),
            markers: markers.clone(),
            song: song.clone(),
            retyping: retyping.read().clone(),
            key_and_chords,
            spans: spans.clone(),
            depths: depths.clone(),
            folded: view.folded.clone(),
            renaming: renaming.read().as_ref().map(|typing| (typing.track, typing.typed.clone())),
            panel: row_w,
            rows: rows_for,
            tracks: tracks.clone(),
            plan: base_plan.clone(),
            derived: derived.revision,
            look: std::sync::Arc::as_ptr(&look) as usize,
            waves: wave_version,
            bars: bar_starts.clone(),
            beats: ruler.beats_per_bar,
            rulers: view.rulers,
            sample_rate,
            top: header_tall,
            takes: lane_bands.clone(),
            kinds: kinds.clone(),
            envelopes: env_lanes_snapshot.clone(),
            concert: view.concert,
        };
        let mut held = canvas_lanes.borrow_mut();
        match held.as_ref() {
            Some((was, lanes)) if *was == from => lanes.clone(),
            _ => {
                let typed = renaming.peek().clone();
                let heads = crate::canvas::Heads {
                    rows: rows_for,
                    depths: &depths,
                    folded: &view.folded,
                    renaming: typed.as_ref().map(|typing| (typing.track, typing.typed.as_str())),
                    width: row_w,
                };
                let below = crate::canvas::Below {
                    folders: None,
                    takes: &lane_bands,
                    kinds: &kinds,
                    envelopes: &env_lanes_snapshot,
                    lanes: &derived.lanes,
                    roles: &derived.roles,
                    hits: &derived.hits,
                    strips: &derived.strips,
                    selected_hits: Some(&from.selected_hits),
                    fields: &derived.fields,
                    tempo: derived.tempo,
                    faces: &derived.faces,
                    pictures: pictures.as_ref().zip(derived.show.as_ref()),
                    concert: view.concert,
                };
                if let Some(meter) = &meter {
                    meter.lanes_built();
                }
                let items_from = key_of_parts((derived.revision, std::sync::Arc::as_ptr(&look) as usize, view.concert, &lane_order));
                let mut lanes = crate::canvas::lanes(
                    &look,
                    &tracks,
                    &heads,
                    &base_plan,
                    &item_list,
                    &spans,
                    &previews,
                    &below,
                    waves.as_ref().map(|waves| {
                        (
                            crate::canvas::Stores {
                                store: &waves.store,
                                scale,
                                media: waves.media.as_ref(),
                            },
                            wave_version,
                        )
                    }),
                    try_consume_context::<Rc<Renders>>(),
                    (items_from, &kept_items, &shown_memo),
                    given.clone(),
                );
                lanes.panel = f64::from(row_w);
                lanes.bar_beats = song_lanes::bar_beats(&project.tempo, &bar_starts);
                lanes.bars = bar_starts;
                lanes.rulers = view.rulers;
                lanes.sample_rate = sample_rate;
                (lanes.ruler, lanes.top) = (f64::from(header.page), f64::from(header_tall));
                lanes.narrow = row_w == 0.0;
                // (The edit cursor and the time selection: the moving layer's.)
                let typing = retyping.peek().clone();
                let shown = crate::song_bands::song_bands(
                    &regions,
                    &markers,
                    (&song.0, &song.1, &song.2),
                    typing.as_ref(),
                    (key_and_chords || !bands_open, key_and_chords && bands_open),
                    &lanes.bars,
                );
                if only_tracks {
                    // What's behind the page shows through, under the last row too.
                    lanes.foot = None;
                } else {
                    (lanes.bands, lanes.marks, lanes.drops) = timeline_lanes::bands::bands(
                        &look,
                        &shown.shown(!bands_open),
                        f64::from(header.bands.0),
                        f64::from(header.bands.1),
                    );
                }

                let colour = |c: ::theme::look::Color| ::theme::pages::paint_of(c);
                lanes.colours = arrangement_canvas::Colours {
                    play: colour(look.arrange.playhead),
                    edit: colour(look.arrange.edit_cursor),
                    selection: colour(look.arrange.selection),
                };
                let lanes = std::rc::Rc::new(lanes);
                *held = Some((from, lanes.clone()));
                lanes
            }
        }
    };
    // The bar ruler's meter changes, loop range, the project's end
    // (Logic's) and the comments on the mix: on the lanes built, a copy made
    // only when they change (a loop range dragged draws no item again).
    let lanes_now = {
        let marks = crate::song_bands::ruler_marks(
            &song_lanes::tempo_marks(&project),
            (loop_range, looping),
            derived.end,
            &project.comments,
        );
        if lanes_now.ruler_marks == marks {
            lanes_now
        } else {
            let marked = std::rc::Rc::new(arrangement_canvas::Lanes {
                ruler_marks: marks,
                ..(*lanes_now).clone()
            });
            if let Some((_, held)) = canvas_lanes.borrow_mut().as_mut() {
                *held = marked.clone();
            }
            marked
        }
    };
    let mut lanes_signal = use_signal(|| lanes_now.clone());
    if !std::rc::Rc::ptr_eq(&lanes_signal.peek(), &lanes_now) {
        lanes_signal.set(lanes_now);
    }
    let lanes_h = (h - header_h - header_tall).max(0.0);
    // Over the name filter's own way back, when both are on.
    let above_filter = if timeline.view.track_filter.is_empty() { 10 } else { 46 };
    let within = timeline.presence.time_selection;
    let starred_lanes: Vec<crate::stars::StarredLane> = shown_lanes
        .iter()
        .filter_map(|(track, lanes, _)| {
            let (_, top, height) = pointer_rows.iter().find(|(row, _, _)| *row == Some(*track))?;
            Some((*track, lanes, *top, f64::from(*height)))
        })
        .flat_map(|(track, lanes, top, height)| {
            lanes
                .iter()
                .enumerate()
                .map(move |(n, lane)| (track, *lane, top, height, lanes.len(), n))
        })
        .map(|(track, lane, top, height, count, n)| {
            let (down, tall) = timeline_view_model::drag::lane_band(height, count, n);
            crate::stars::StarredLane {
                track,
                lane,
                top: top + down as f32,
                height: tall as f32,
                rating: timeline_view_model::takes::rating(&project, &view, track, lane, within),
            }
        })
        .collect();
    let mut rows_range = crate::zoom_sliders::rows_range(f64::from(lanes_h), f64::from(crate::tcp::row_height(&look)));
    if rows_for != RowsFor::Mouse {
        rows_range.0 = rows_range.0.max(if matches!(rows_for, RowsFor::Fingers { arm: true }) {
            1.0
        } else {
            44. / 72.
        });
    }
    rows_limits.set(rows_range);
    let aim_at = {
        let (aim, rows_moved) = (aim.clone(), rows_moved.clone());
        move |(across, down): (f64, f64)| {
            let zoom = f64::from(pixels_per_second).max(f64::EPSILON);
            let rows = rows_moved.get();
            aim.set(arrangement_canvas::Camera {
                scroll: across / zoom,
                zoom,
                top: down,
                width: f64::from(arrange_w),
                height: f64::from(lanes_h + header_tall),
                rows,
            });
        }
    };
    // Where the view is scrolled: the view's own state (nothing scrolls
    // natively), the last row against the bottom edge.
    let rows_total = plan.iter().map(|(_, top, height)| top + height).fold(0.0f32, f32::max);
    let shift = hand.anchor(&view.folded).and_then(|(id, was)| {
        plan.iter().find_map(|(kind, top, _)| {
            matches!(kind, ArrangeRowKind::Track(i) if tracks[*i].id == mixer::StripId::Track(id)).then_some(f64::from(*top) - was)
        })
    });
    let (scroll_height, down) = folder_scroll(sliding, rows_total, lanes_h, view.top, shift.unwrap_or_default());
    if shift.is_some() && down != view.top {
        spawn(async move { move_view.call(timeline::TimelineAction::ScrollTracks { top: down }) });
    }
    let across = (view.scroll * view.zoom).max(0.0);
    scrolled.set((across, down));
    aim_at((across, down));
    // The view moved by the document (a zoom button, a key): the host told,
    // after this render (a handler setting state mid-render renders again).
    {
        let told = use_hook(|| std::rc::Rc::new(std::cell::Cell::new((f64::NAN, f64::NAN))));
        let now = (across, view.zoom);
        if told.get() != now {
            told.set(now);
            if let Some(handler) = on_scroll {
                spawn(async move { handler.call(now) });
            }
        }
    }
    bounds.set((
        f64::from(arrange_w),
        f64::from(lanes_h + header_tall),
        f64::from((scroll_height - lanes_h).max(0.0)),
    ));
    rows_room.set((f64::from(scroll_height) / view.rows.max(f64::EPSILON), f64::from(lanes_h)));
    // Master follows every track. Bring a newly shown lane into view,
    // without jumping there when restoring the saved viewport on open.
    let shown_master = env_lanes_snapshot
        .get("master")
        .into_iter()
        .flatten()
        .filter(|lane| !lane.over_media)
        .map(|lane| lane.id)
        .collect::<Vec<_>>();
    let previous = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(shown_master.clone())));
    let opened = shown_master.iter().position(|id| !previous.borrow().contains(id));
    *previous.borrow_mut() = shown_master;
    let was_master = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(master_shown)));
    let just_shown = !was_master.replace(master_shown) && master_shown;
    let reveal_row = if let Some(index) = opened {
        plan.iter()
            .filter(|(kind, _, _)| matches!(kind,ArrangeRowKind::EnvelopeLane{track,..} if tracks[*track].id==mixer::StripId::MASTER))
            .nth(index)
    } else if just_shown {
        plan.last()
    } else {
        None
    };
    if let Some((_, top, height)) = reveal_row
        && f64::from(top + height) > down + f64::from(lanes_h)
    {
        let reveal = f64::from((top + height - lanes_h).max(0.));
        spawn(async move { move_view.call(timeline::TimelineAction::ScrollTracks { top: reveal }) });
    }
    // A ride begun on a lane out of sight, by a hand elsewhere (the mixer,
    // an effect's window): the lane and its track are scrolled to, once.
    let ridden_before = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(Vec::<parameters::Address>::new())));
    let ridden_now: Vec<parameters::Address> = ridden.read().addresses().cloned().collect();
    let begun = ridden_now.iter().find(|address| !ridden_before.borrow().contains(address)).cloned();
    *ridden_before.borrow_mut() = ridden_now;
    if let Some(begun) = begun.filter(|_| scene.borrow().holding.is_none())
        && let Some(at) = plan.iter().position(|(kind, _, _)| {
            control_of(kind, &tracks, &env_lanes_snapshot, ridden_song.as_ref().unwrap_or(&project)).as_ref() == Some(&begun)
        })
    {
        let (_, top, height) = &plan[at];
        let row = plan[..at].iter().rfind(|(kind, _, _)| matches!(kind, ArrangeRowKind::Track(_)));
        let (first, last) = (row.map_or(*top, |(_, top, _)| *top), top + height);
        let reveal = if f64::from(last) > down + f64::from(lanes_h) {
            Some((last - lanes_h).max(0.0))
        } else {
            (f64::from(first) < down).then_some(first)
        };
        if let Some(reveal) = reveal {
            spawn(async move { move_view.call(timeline::TimelineAction::ScrollTracks { top: f64::from(reveal) }) });
        }
    }
    if let Some(crate::NewTrack(mut pending)) = try_use_context::<crate::NewTrack>()
        && let Some(id) = pending()
        && let Some((_, top, height)) = plan
            .iter()
            .find(|(kind, _, _)| matches!(kind,ArrangeRowKind::Track(i) if tracks[*i].id==mixer::StripId::Track(id)))
    {
        // Scrolled to only if some of it is out of sight.
        let (first, last) = (f64::from(*top), f64::from(top + height));
        let reveal = if last > down + f64::from(lanes_h) {
            Some((last - f64::from(lanes_h)).max(0.0))
        } else {
            (first < down).then_some(first)
        };
        spawn(async move {
            if pending.peek().as_ref() != Some(&id) {
                return;
            }
            pending.set(None);
            if let Some(top) = reveal {
                move_view.call(timeline::TimelineAction::ScrollTracks { top });
            }
            renaming.set(Some(gesture::Renaming {
                track: id,
                typed: String::new(),
            }));
        });
    }
    let (across_px, down_px) = (across as f32, down as f32);
    // The geometry: what the tools read (the host's), and what's published
    // to whoever listens, only when it changed.
    let published = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<std::sync::Arc<::tool::Geometry>>)));
    // What the tools read: the published geometry as the view is drawn now
    // (a scroll or a zoom moves the canvas before the next render
    // publishes; read at the old zoom, every point would be off).
    let drawn_geometry: DrawnGeometry = {
        let kept = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<(GeometryAt, std::sync::Arc<::tool::Geometry>)>)));
        let (published, scene, rows_laid) = (published.clone(), scene.clone(), rows_laid.clone());
        std::rc::Rc::new(move || as_drawn(published.borrow().as_ref()?, &scene.borrow(), rows_laid.get(), &kept))
    };
    // The envelope lanes as drawn (their points, their items), by track in
    // order: a point added, moved or removed is laid out again.
    let envelopes_drawn = key_of_parts((
        lanes_made,
        point_selection.map(|set| (set.envelope, &set.ids)),
        view.automation.then(|| format!("{:?}", drafting.read())),
    ));
    // Published again only when what it's laid out from changed: an edit's
    // first render (the build asked for not made yet) lays out nothing new.
    let publish_from = key_of_parts(format!(
        "{} {:?} {} {} {} {} {} {} {:?} {:?} {:?} {:?} {:?} {:?} {:?} {} {} {}",
        derived.revision,
        pointer_rows,
        pixels_per_second,
        content_w,
        content_h,
        row_w,
        h,
        arrange_w,
        (across_px, down_px),
        timeline.presence,
        view.folded,
        tracks
            .iter()
            .map(|track| (track.id, track.color, track.selected, &track.name))
            .collect::<Vec<_>>(),
        (&regions, &markers),
        (
            renaming.peek().as_ref().map(|typing| typing.track),
            retyping.peek().as_ref().map(|typing| typing.typed.clone())
        ),
        (&lane_order, envelopes_drawn),
        wave_version,
        key_and_chords,
        std::sync::Arc::as_ptr(&look) as usize,
    ));
    // And once more of a staff on screen is engraved, while one was missing.
    let staves_made = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0_u64)));
    let staves_watched = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
    let publish_from = publish_from ^ staves_made.get().rotate_left(17);
    // While the view moves (a zoom or a scroll in the last
    // `PUBLISH_REST_MS`), published once it rests: until then the tools read
    // the last geometry at the zoom drawn (`as_drawn`). A publish for every
    // notch of a wheel was 50 to 90 ms each on the golden session, every
    // item's place changed.
    let changed = published_from.get() != publish_from;
    // (A window on its own clock, a test's, publishes frame for frame.)
    let on_display = try_consume_context::<crate::builder::Apart>().is_some_and(|apart| apart.0);
    let still_moving = on_display
        && view_settle_ms > 0
        && view_moved
            .get()
            .is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(PUBLISH_REST_MS));
    let publish_now = changed && (!still_moving || published_from.get() == 0);
    if publish_now {
        published_from.set(publish_from);
    } else if changed && !publish_waiting.get() {
        // Rendered again once the view has rested, to publish then.
        publish_waiting.set(true);
        let (view_moved, publish_waiting, mut rested) = (view_moved.clone(), publish_waiting.clone(), rested);
        spawn(async move {
            let rest = std::time::Duration::from_millis(PUBLISH_REST_MS);
            while let Some(since) = view_moved.get().map(|at| at.elapsed())
                && since < rest
            {
                futures_timer::Delay::new(rest - since).await;
            }
            publish_waiting.set(false);
            *rested.write() += 1;
        });
    }
    let result = if publish_now {
        let colours: Vec<(track::TrackId, Option<u32>)> = tracks
            .iter()
            .filter_map(|strip| match strip.id {
                mixer::StripId::Track(id) => Some((id, strip.color)),
                mixer::StripId::Master(_) => None,
            })
            .collect();
        let take_lanes: Vec<crate::geometry::TakeLanes> = shown_lanes
            .iter()
            .map(|(track, lanes, areas)| {
                (
                    *track,
                    lanes.clone(),
                    areas.iter().map(|(lane, from, to, _)| (*lane, *from, *to)).collect(),
                )
            })
            .collect();
        // The panel's rows near what's on screen (a screen's height either
        // side): laying out every row's page for its hit areas was most of
        // what publishing still cost.
        let panel_rows: Vec<crate::geometry::PanelRow> = {
            let mut memo = row_targets_memo.borrow_mut();
            let mut now = HashMap::new();
            let rows = plan
                .iter()
                .filter(|(_, top, height)| top + height >= down_px - h && *top <= down_px + 2.0 * h)
                .filter_map(|(kind, top, height)| match kind {
                    ArrangeRowKind::Track(i) => match tracks[*i].id {
                        mixer::StripId::Track(track) => {
                            let from = (
                                tracks[*i].clone(),
                                *i as u32,
                                (rows_for, row_w.to_bits(), laid_h(*height, tracks[*i].height).to_bits()),
                                depths[*i],
                                view.is_folded(track),
                                std::sync::Arc::as_ptr(&look) as usize,
                            );
                            let targets = match memo.remove(&track) {
                                Some((was, targets)) if was == from => targets,
                                _ => std::sync::Arc::new(crate::tcp::row_targets(
                                    &look,
                                    rows_for,
                                    &tracks[*i],
                                    (row_w, laid_h(*height, tracks[*i].height)),
                                    depths[*i],
                                    tracks[*i].selected,
                                    view.is_folded(track),
                                )),
                            };
                            now.insert(track, (from, targets.clone()));
                            Some((tracks[*i].id, *top, *height, targets))
                        }
                        mixer::StripId::Master(_) => Some((
                            tracks[*i].id,
                            *top,
                            *height,
                            std::sync::Arc::new(crate::tcp::row_targets(
                                &look,
                                rows_for,
                                &tracks[*i],
                                (row_w, laid_h(*height, tracks[*i].height)),
                                0,
                                false,
                                false,
                            )),
                        )),
                    },
                    ArrangeRowKind::EnvelopeLane { .. } => None,
                })
                .collect();
            *memo = now;
            rows
        };
        let mut envelopes = Vec::new();
        for (kind, top, height) in &plan {
            let (track, own) = match *kind {
                ArrangeRowKind::Track(track) => (track, None),
                ArrangeRowKind::EnvelopeLane { track, lane } => (track, Some(lane)),
            };
            let Some(lanes) = env_lanes_snapshot.get(&tracks[track].guid) else {
                continue;
            };
            for (index, view) in lanes.iter().enumerate() {
                if !own.map_or(view.over_media, |lane| lane == index) {
                    continue;
                }
                envelopes.push(crate::geometry::EnvelopeLane {
                    id: view.id,
                    name: view.envelope.name.clone(),
                    track: tracks[track].id,
                    top: *top,
                    height: *height,
                    points: view.envelope.points.clone(),
                    over_media: view.over_media,
                });
            }
        }
        // The bands under the ruler, and the tempo band's chips (each tempo
        // mark's tempo, its meter 30 px on), as the canvas draws them.
        let band_top = header.bands.0 - header_tall;
        let names: &[&'static str] = match (bands_open, key_and_chords) {
            _ if only_tracks => &[],
            (false, _) => &["regions"],
            (true, true) => &["regions", "markers", "tempo", "key", "chords"],
            (true, false) => &["regions", "markers", "tempo"],
        };
        // Condensed, the one lane.
        let heights = |n: usize| {
            if !bands_open && n == 0 {
                header.bands.1 * rows
            } else {
                header.bands.1
            }
        };
        let band_rows: Vec<(&'static str, f32, f32)> = names
            .iter()
            .enumerate()
            .map(|(n, name)| (*name, band_top + (0..n).map(heights).sum::<f32>(), heights(n)))
            .collect();
        let chips: Vec<(&'static str, Option<usize>, f64, f64)> = {
            let typing = retyping.read().clone();
            let typed = |what: &song_lanes::Retype| typing.as_ref().filter(|r| &r.what == what).map(|r| r.typed.clone());
            song_lanes::tempo_marks(&project)
                .iter()
                .flat_map(|mark| {
                    let left = mark.at * f64::from(pixels_per_second);
                    let bpm = typed(&song_lanes::Retype::Tempo { index: mark.index }).unwrap_or_else(|| format!("{:.0}", mark.bpm));
                    let meter = typed(&song_lanes::Retype::Signature { index: mark.index })
                        .unwrap_or_else(|| format!("{}/{}", mark.signature.numerator, mark.signature.denominator));
                    [
                        ("tempo", mark.index, left, timeline_lanes::bands::chip_width(&bpm, false)),
                        (
                            "signature",
                            mark.index,
                            left + 30.0,
                            timeline_lanes::bands::chip_width(&meter, false),
                        ),
                    ]
                })
                .collect()
        };
        let region_marks: Vec<(String, f64, f64)> = regions
            .iter()
            .map(|region| {
                (
                    region.name.clone(),
                    region.time_range.start.seconds().unwrap_or(0.0),
                    region.time_range.end.seconds().unwrap_or(0.0),
                )
            })
            .collect();
        let marker_marks: Vec<(String, f64, f64)> = markers
            .iter()
            .map(|marker| {
                let at = marker.position.seconds().unwrap_or(0.0);
                (marker.name.clone(), at, at)
            })
            .collect();
        let track_names = presence_lanes.tracks.clone();
        let renaming = renaming.peek().as_ref().map(|typing| typing.track);
        let (look, timeline, derived, pointer_rows, item_list) = (
            look.clone(),
            timeline.clone(),
            derived.clone(),
            pointer_rows.clone(),
            item_list.clone(),
        );
        let (previews, concert) = (derived.previews.clone(), timeline.view.concert);
        let waves = waves.as_ref().map(|w| (w.store.clone(), w.media.clone()));
        let last = published.borrow().clone();
        let make: crate::builder::Publish = Box::new(move |cache| {
            // What's known of each item's media: offline, or its waveform drawn.
            let media = |item: &Item| -> crate::geometry::Media {
                let Some(waves) = waves.as_ref() else {
                    return crate::geometry::Media::default();
                };
                let Some(id) = item.media.clone() else {
                    return crate::geometry::Media::default();
                };
                // Offline: the media isn't here. Its waveform is still drawn from
                // peaks the session carries (the canvas's rule).
                let held = media::PeakStore::peaks(&*waves.0, id.clone()).is_some();
                let offline = {
                    let mut memo = cache.offline.borrow_mut();
                    if memo.0 != wave_version {
                        *memo = (wave_version, HashMap::new());
                    }
                    *memo.1.entry(id.clone()).or_insert_with(|| {
                        waves
                            .1
                            .as_ref()
                            .is_some_and(|store| media::MediaStore::availability(&**store, id.clone()) == media::Availability::Offline)
                    })
                };
                let waveform = held && item_page(&item.kind, true) == "item.audio";
                crate::geometry::Media {
                    offline: offline.then(|| id.0.clone()),
                    waveform,
                }
            };
            let scores = |item: &Item| match previews.get(&*item.guid) {
                Some(ItemPreview::Score(score)) => {
                    // Where it's drawn is the same in any ink.
                    let ink = ::theme::pages::paint_of(look.items.score_ink);
                    let inks = score_items::Inks { notes: ink, staff: ink };
                    Some(crate::score::ScoreDetail::new(
                        score.clone(),
                        (inks, ink),
                        (item.length.as_seconds(), concert),
                    ))
                }
                _ => None,
            };
            let waits = crate::geometry::Waits::default();
            let laid = crate::geometry::Laid {
                kept: &cache.kept,
                scores: &scores,
                waits: &waits,
                regions: &region_marks,
                markers: &marker_marks,
                bands: &band_rows,
                chips: &chips,
                rows: &pointer_rows,
                colours: &colours,
                items: &item_list,
                spans: &derived.spans,
                take_lanes: &take_lanes,
                kinds: &kinds,
                lanes: &derived.lanes,
                envelopes: &envelopes,
                names: &track_names,
                media: &media,
                panel: (row_w, &panel_rows),
                empty: (rows_total, (lanes_h + down_px - rows_total).max(MARKER_BAND_H)),
                renaming,
                ruler: (header.ruler.0 - header_tall, header.ruler.1),
                bars: &bar_marks,
                pixels_per_second,
                size: (content_w, content_h),
                visible: (across_px, down_px, arrange_w, h),
            };
            let revision = last.as_ref().map_or(1, |last| last.revision + 1);
            let publishing = web_time::Instant::now();
            let _span = tracing::info_span!("arrangement.publish").entered();
            let now = crate::geometry::publish(&look, &timeline, &laid, revision);
            let same = last.as_ref().is_some_and(|last| {
                last.anchors == now.anchors && last.size == now.size && last.visible == now.visible && last.axes == now.axes
            });
            crate::builder::Published {
                key: publish_from,
                geometry: (!same).then(|| std::sync::Arc::new(now)),
                elapsed: publishing.elapsed(),
                waits: waits.get(),
            }
        });
        if let Some(builder) = &builder {
            builder.publish(make);
            None
        } else {
            Some(make(&layout))
        }
    } else {
        builder.as_ref().and_then(|builder| builder.take_geometry())
    };
    if let Some(result) = result {
        if let Some(meter) = &meter {
            meter.published(result.elapsed);
        }
        if on_display && result.waits && !staves_watched.replace(true) {
            // A staff's notes are told once it's engraved: published again
            // when one is, looked for a few seconds at most.
            let (staves_made, staves_watched, mut rested) = (staves_made.clone(), staves_watched.clone(), rested);
            spawn(async move {
                for _ in 0..STAVES_LOOKS {
                    futures_timer::Delay::new(std::time::Duration::from_millis(STAVES_LOOK_MS)).await;
                    if crate::score::made() != staves_made.get() {
                        break;
                    }
                }
                staves_watched.set(false);
                if staves_made.replace(crate::score::made()) != crate::score::made() {
                    *rested.write() += 1;
                }
            });
        }
        if result.key == published_from.get()
            && let Some(now) = result.geometry
        {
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
        held.hits = derived.hits.clone();
        held.timeline = timeline.clone();
        held.timeline.view = view.clone();
        // Playback can turn the page before the first pointer event.
        (held.across, held.down) = scrolled.get();
        held.lanes_px = f64::from(arrange_w);
        held.page_px = f64::from(h);
        held.pixels_per_second = f64::from(pixels_per_second);
        held.rows = view.rows as f32;
        held.multi_tool = multi_tool;
    }
    // A press in the lanes while `z` held the zoom tool: `z` let go then
    // was the tool's, not the zoom group's first key.
    let zoom_dragged = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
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
                    Box::new(timeline_view_model::tools::Panel::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Bands::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Open::new(scene.clone())),
                    Box::new(timeline_view_model::tools::Clips::new(scene.clone())),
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
    // The window's mouse map (your changes over the factory's): the drag's
    // bindings and the tools' profile follow it as it changes.
    let mouse_seen = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0u64)));
    // Your tools, added to the arrangement's own as they change.
    let yours_seen = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0u64)));
    if let Some(yours) = try_consume_context::<timeline_view_model::tools::YourTools>() {
        let (version, make) = yours.0.borrow().clone();
        if yours_seen.replace(version) != version {
            tools.0.borrow_mut().set_added(make());
        }
    }
    // The look's own tool profile, once this person has said yes to it,
    // over the bindings'.
    let look_profile = try_use_context::<LookProfile>().and_then(|profile| profile.0.read().clone());
    let look_seen = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(None::<::tool::Profile>)));
    let look_changed = *look_seen.borrow() != look_profile;
    let map = try_consume_context::<timeline_view_model::bindings::MouseMap>();
    let map_changed = map.as_ref().is_some_and(|map| {
        let version = map.0.borrow().0;
        mouse_seen.replace(version) != version
    });
    if map_changed || look_changed {
        if let Some(map) = map.filter(|_| map_changed) {
            scene.borrow_mut().bindings = map.0.borrow().1.clone();
        }
        let base = timeline_view_model::tools::profile(&scene.borrow().bindings);
        let profile = look_profile.as_ref().map_or_else(|| base.clone(), |theirs| theirs.over(&base));
        tools.0.borrow_mut().set_profile(profile);
        *look_seen.borrow_mut() = look_profile;
    }
    let bars = (content_w / bar_px).ceil() as usize + 1;

    // The tool bar's picture (the ruler, the bands and the corner are the
    // canvas's).
    let header = crate::toolbars::ground(&look, w.max(1.0), HEADER_H);
    // On a phone's page the page's own ground shows.
    let lanes_ground = if only_tracks {
        "transparent".to_owned()
    } else {
        look.arrange.ground.css()
    };

    let zoom_view = view.clone();
    let zoom_in_view = view.clone();
    let concert = view.concert;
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
            on_click: EventHandler::new(move |_| zoom_rows.call((0.8, None))),
        },
        ToolbarAction {
            id: "vzoom-in".to_string(),
            label: "Row +".to_string(),
            glyph: String::new(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| zoom_rows.call((1.25, None))),
        },
        ToolbarAction {
            id: "vzoom-reset".to_string(),
            label: "Row reset".to_string(),
            glyph: String::new(),
            active: false,
            color: None,
            on_click: EventHandler::new(move |_| zoom_rows.call((1.0, Some(1.0)))),
        },
        // Transposing parts at concert pitch (every staff in the song's
        // key), or as their players read them.
        ToolbarAction {
            id: "concert-pitch".to_string(),
            label: "Concert pitch".to_string(),
            glyph: String::new(),
            active: concert,
            color: None,
            on_click: EventHandler::new(move |_| run(Some(timeline::TimelineAction::SetConcertPitch { on: !concert }.into()))),
        },
    ];

    // Ctrl, Alt or Shift pressed or let go with the pointer still: the
    // tool it would take up now (Ctrl: the razor), its cursor and presence.
    let held_changed = {
        let (scene, drawn_geometry, last_at, told) = (scene.clone(), drawn_geometry.clone(), last_at.clone(), told.clone());
        std::rc::Rc::new(move |evt: &KeyboardEvent| {
            if !matches!(evt.key().to_string().as_str(), "Control" | "Alt" | "Shift" | "Meta") {
                return;
            }
            let (Some(at), Some(geometry)) = (last_at.get(), drawn_geometry()) else {
                return;
            };
            let held = evt.modifiers();
            let keys = ::tool::Held {
                ctrl: held.ctrl(),
                shift: held.shift(),
                alt: held.alt(),
                meta: held.meta(),
            };
            let ((tool, own), holding) = {
                let scene = scene.borrow();
                (
                    scene.holding.map_or_else(
                        || timeline_view_model::tools::over(&scene, &geometry, at, keys),
                        |tool| (tool, scene.cursor),
                    ),
                    scene.holding.is_some(),
                )
            };
            let cursor = own.unwrap_or_else(|| cursor_of(tool, holding));
            let mut cursor_now = cursor_now;
            if *cursor_now.peek() != cursor {
                cursor_now.set(cursor);
            }
            if told.get().0 != tool && !holding {
                told.set((tool, false));
                if let Some(handler) = on_gesture {
                    handler.call((tool, None));
                }
            }
        })
    };
    // A drag held at the lanes' edge: the view follows it, a step a frame
    // until it's let go or comes back in, panning (or, with the window's
    // Zoom preferences, zooming out), the drag fed again at the pointer
    // each step so what's dragged goes with the view (`edge`).
    let edge_held = use_hook(|| Rc::new(Cell::new(EdgeHeld::default())));
    let refeed = use_hook(|| Rc::new(std::cell::RefCell::new(None::<MoveFn>)));
    // Reconcile by id, never by row or by a version of the song.
    let lost_name = renaming
        .peek()
        .as_ref()
        .is_some_and(|draft| project.tracks.get(draft.track).is_none());
    let lost_drag = scene.borrow().grab.is_some_and(|grab| grab.missing(&project));
    if lost_name {
        renaming.set(None);
    }
    if lost_drag {
        tools.0.borrow_mut().input(
            &tool::Geometry::default(),
            &tool_host::host::Raw::Key {
                name: "Escape".into(),
                held: tool::Held::NONE,
            },
        );
        edge_held.set(EdgeHeld::default());
        ghost.set(Ghost::Gone);
        mine.set(None);
        let mut landings = landings;
        landings.set(Vec::new());
        told.set((timeline::Tool::Pointer, false));
        if let Some(handler) = on_gesture {
            handler.call((timeline::Tool::Pointer, None));
        }
    }
    if (lost_name || lost_drag)
        && let Some(handler) = on_removed
    {
        handler.call(
            if lost_name {
                "The track was removed."
            } else {
                "The item was removed."
            }
            .into(),
        );
    }

    // Keep one native editor mounted for the whole rename. Its selection
    // and IME preedit belong to the input, never to a project snapshot.
    let name_field=renaming.peek().as_ref().map(|draft|{
        let track=draft.track;
        let rect=drawn_geometry().and_then(|g|g.get(&format!("tcp:{}@name",track.0)).map(|a|a.rect)).unwrap_or_default();
        let left=f64::from(row_w)+rect.x;
        let top=f64::from(header_tall - down_px)+rect.y;
        let (width,height)=(rect.w.max(48.0),rect.h.max(18.0));
        let current=project.tracks.get(track).map(|t|t.name.clone()).unwrap_or_default();
        rsx!{
            input {
                key:"{track.0}",
                "data-track-rename":"{track.0}",
                r#type:"text",
                style:"position:absolute; z-index:5; left:{left}px; top:{top}px; width:{width}px; height:{height}px; box-sizing:border-box; padding:0 3px; font-size:12px; background:#0b0b0d; color:#f4f4f5; border:1px solid #3b82f6; outline:none;",
                onmounted: move |evt:MountedEvent|async move {let _=evt.set_focus(true).await;},
                onmousedown:move |evt:MouseEvent|evt.stop_propagation(),
                ondoubleclick:move |evt:MouseEvent|evt.stop_propagation(),
                oninput:move |evt:FormEvent|{if let Some(name)=renaming.write().as_mut(){name.typed=evt.value();}},
                onkeydown:move |evt:KeyboardEvent|{
                    evt.stop_propagation();
                    if !evt.is_composing() && matches!(evt.key().to_string().as_str(),"Enter"|"Escape") {
                        evt.prevent_default();
                        if let Some(name)=renaming.take() && let gesture::Typed::Done(edit)=gesture::rename_key(&name,&evt.key().to_string(),&current){run(edit);}
                    }
                },
                onblur:move |_|renaming.set(None),
            }
        }
    });
    let drag_zooming = try_consume_context::<timeline_view_model::tools::ZoomingCell>();
    // A callback of the view's: its loop ends with the view, whoever drags.
    let hold_at_edge = {
        let (edge_held, refeed, origin, bounds, scene) = (edge_held.clone(), refeed.clone(), origin.clone(), bounds.clone(), scene.clone());
        let (rows_anchor, rows_laid) = (rows_anchor.clone(), rows_laid.clone());
        let header = f64::from(header_tall);
        use_callback(move |(at, keys): (At, ::tool::Held)| {
            let ((left, top), (width, height, _)) = (origin.get(), bounds.get());
            let lanes_left = left + f64::from(row_w);
            let push = edge::Push {
                across: edge::push(
                    at.0,
                    edge::Reach {
                        start: lanes_left,
                        end: lanes_left + width,
                    },
                ),
                down: edge::push(
                    at.1,
                    edge::Reach {
                        start: top + header,
                        end: top + height,
                    },
                ),
            };
            let ticking = edge_held.get().ticking;
            edge_held.set(EdgeHeld {
                at,
                keys,
                push,
                ticking: ticking || push.any(),
            });
            if ticking || !push.any() {
                return;
            }
            let (edge_held, refeed, bounds, scene, rows_anchor, rows_laid) = (
                edge_held.clone(),
                refeed.clone(),
                bounds.clone(),
                scene.clone(),
                rows_anchor.clone(),
                rows_laid.clone(),
            );
            let zooming = drag_zooming.as_ref().map(|cell| cell.0.clone());
            spawn(async move {
                let mut stepped = web_time::Instant::now();
                loop {
                    futures_timer::Delay::new(std::time::Duration::from_millis(EDGE_STEP_MS)).await;
                    // A step as far as the time since the last asks, so a
                    // slow frame doesn't slow the pan.
                    let frames = (stepped.elapsed().as_secs_f64() * 1000.0 / EDGE_STEP_MS as f64).clamp(1.0, EDGE_MOST_FRAMES);
                    stepped = web_time::Instant::now();
                    let now = edge_held.get();
                    let (view, holding) = {
                        let scene = scene.borrow();
                        (scene.timeline.view.clone(), scene.holding)
                    };
                    if !now.push.any() || !follows_edge(holding) {
                        edge_held.set(EdgeHeld { ticking: false, ..now });
                        break;
                    }
                    let (width, height, furthest) = bounds.get();
                    let lanes = edge::Lanes {
                        width,
                        height: height - header,
                        furthest_top: furthest * view.rows / rows_laid.get().max(f64::EPSILON),
                    };
                    let drag = zooming.as_ref().map(|cell| cell.get().drag).unwrap_or_default();
                    let push = edge::Push {
                        across: now.push.across * frames,
                        down: now.push.down * frames,
                    };
                    for step in edge::follow(&view, push, drag, lanes) {
                        match step {
                            edge::Follow::View(action) => move_view.call(action),
                            edge::Follow::Rows { factor, held } => {
                                rows_anchor.set(if held == edge::Held::Top { 0.0 } else { lanes.height });
                                zoom_rows.call((factor, None));
                            }
                        }
                    }
                    let motion = refeed.borrow().clone();
                    if let Some(motion) = motion {
                        motion(now.at, now.keys, true);
                    }
                }
            });
        })
    };
    // The pointer's input, one function a kind, in the window's
    // coordinates: the mouse's handlers below call these, and so does an
    // agent's pointer (`AgentPointer`), so a gesture an agent makes is the
    // mouse's, drawn as it goes and committed as the mouse would commit it.
    // Each answers what the tools committed.
    let pointing = {
        // A press takes hold of an item's body or edge, a lane to swipe, or
        // empty space to select time; letting go is the one edit that
        // gesture asks for. A press, a move and a release in the lanes go to
        // the tool host (#1138), in the lanes' own coordinates: the tool the
        // profile picks does the gesture's maths.
        let hit_press = {
            let marks = derived.hits.clone();
            let drag = hit_drag.clone();
            Rc::new(move |geometry: &::tool::Geometry, at, held, button, double| {
                if button != ::tool::Button::Left {
                    return None;
                }
                if marks.is_empty() && selection.peek().ids.is_empty() {
                    return None;
                }
                drag.borrow_mut().take();
                let mut selected = selection.peek().clone();
                let press = hits::press(&marks, geometry, at, held, hit_snap, &mut selected, double);
                if press.is_none() {
                    selected = Selection::default();
                }
                if *selection.peek() != selected {
                    let mut selection = selection;
                    selection.set(selected);
                }
                match press? {
                    Press::Drag(start) => {
                        if !double {
                            let lone = found.map(|found| crate::found::lone_markers(&found.peek())).unwrap_or_default();
                            *drag.borrow_mut() = Some(start.alone_at(&lone));
                        }
                        Some(Vec::new())
                    }
                    Press::Edit(edit) => {
                        let acts = vec![timeline_view_model::tools::Act::Edit(edit)];
                        acted(acts.clone());
                        Some(acts)
                    }
                }
            })
        };
        let press: PressFn = {
            let hit_press = hit_press.clone();
            let (lanes_at, tools, drawn_geometry) = (lanes_at.clone(), tools.clone(), drawn_geometry.clone());
            let (zoom_dragged, ghost_down) = (zoom_dragged.clone(), ghost.clone());
            std::rc::Rc::new(move |(x, y): At, held: ::tool::Held, button: ::tool::Button| {
                let mut mine = mine;
                // A new press: a ghost still drawn from the last goes.
                if ghost_down.replace(Ghost::Gone) != Ghost::Gone && mine.peek().is_some() {
                    mine.set(None);
                }
                let (Some(at), Some(geometry)) = (lanes_at(x, y), drawn_geometry()) else {
                    return Vec::new();
                };
                if tools.0.borrow().armed() == Some(timeline_view_model::tools::ARRANGE)
                    && let Some(acts) = hit_press(&geometry, at, held, button, false)
                {
                    return acts;
                }
                if tools.0.borrow().armed() == Some(timeline_view_model::tools::ZOOM) {
                    zoom_dragged.set(true);
                }
                // A press may itself be the edit (Shift on an envelope lane adds a point).
                let effects = tools.0.borrow_mut().input(
                    &geometry,
                    &tool_host::host::Raw::Down {
                        at,
                        held,
                        button,
                        clicks: 1,
                    },
                );
                let committed = effects.commit.clone();
                acted(live(effects));
                committed
            })
        };
        // A press of two in a row, and its release.
        let double: PressFn = {
            let (lanes_at, tools, drawn_geometry) = (lanes_at.clone(), tools.clone(), drawn_geometry.clone());
            std::rc::Rc::new(move |(x, y): At, held: ::tool::Held, button: ::tool::Button| {
                let (Some(at), Some(geometry)) = (lanes_at(x, y), drawn_geometry()) else {
                    return Vec::new();
                };
                if tools.0.borrow().armed() == Some(timeline_view_model::tools::ARRANGE)
                    && let Some(acts) = hit_press(&geometry, at, held, button, true)
                {
                    return acts;
                }
                let pressed = tools.0.borrow_mut().input(
                    &geometry,
                    &tool_host::host::Raw::Down {
                        at,
                        held,
                        button,
                        clicks: 2,
                    },
                );
                let mut committed = pressed.commit.clone();
                acted(live(pressed));
                let released = tools.0.borrow_mut().input(&geometry, &tool_host::host::Raw::Up { at, held });
                committed.extend(released.commit.iter().cloned());
                acted(live(released));
                committed
            })
        };
        let release: ReleaseFn = {
            let hit_drag = hit_drag.clone();
            let marks = derived.hits.clone();
            let (lanes_at, tools, drawn_geometry, scene, origin) = (
                lanes_at.clone(),
                tools.clone(),
                drawn_geometry.clone(),
                scene.clone(),
                origin.clone(),
            );
            let (ghost_up, keep_ghost) = (ghost.clone(), builder.is_some());
            std::rc::Rc::new(move |(x, y): At, held: ::tool::Held| {
                let mut mine = mine;
                let Some(geometry) = drawn_geometry() else { return Vec::new() };
                if let Some(drag) = hit_drag.borrow_mut().take() {
                    let mut guide = hit_guide;
                    guide.set(None);
                    if lane_tip.peek().is_some() {
                        let mut tip = lane_tip;
                        tip.set(None);
                    }
                    // Dragged past the view's edge: as far as it goes.
                    let (left, top) = origin.get();
                    let Some(at) = lanes_at(x.max(left), y.max(top)) else {
                        return Vec::new();
                    };
                    let mut selected = selection.peek().clone();
                    let edit = drag.release(&marks, &geometry, at, &mut selected);
                    if *selection.peek() != selected {
                        let mut selection = selection;
                        selection.set(selected);
                    }
                    let acts: Vec<_> = edit.into_iter().map(timeline_view_model::tools::Act::Edit).collect();
                    acted(acts.clone());
                    return acts;
                }
                let holding = scene.borrow().holding;
                // Let go past the view's top or left (outside the
                // window too): the gesture ends at its edge.
                let (left, top) = origin.get();
                let raw = match lanes_at(x.max(left), y.max(top)) {
                    Some(at) => tool_host::host::Raw::Up { at, held },
                    None => tool_host::host::Raw::Key {
                        name: "Escape".into(),
                        held: tool::Held::default(),
                    },
                };
                let effects = tools.0.borrow_mut().input(&geometry, &raw);
                // Let go: nothing in the middle any more; an item
                // moved stays drawn where it was let go until the
                // build that has it there is (`Ghost`).
                let moved = matches!(*mine.peek(), Some(timeline::Gesture::Item { .. })) && !effects.commit.is_empty();
                let had = mine.peek().is_some();
                if moved && keep_ghost {
                    ghost_up.set(Ghost::Asked);
                } else if had {
                    mine.set(None);
                }
                // Told it's over: the tool held, or the gesture a
                // tool that takes up none was in the middle of.
                if let Some(handler) = on_gesture
                    && (holding.is_some() || had)
                {
                    handler.call((holding.unwrap_or(timeline::Tool::Pointer), None));
                }
                // What the tool did: an edit, or a click's selection, under
                // one `gesture` span naming the tool held.
                let committed = effects.commit.clone();
                let _span = tracing::info_span!("gesture", tool = ?holding.unwrap_or(timeline::Tool::Pointer), committed = committed.len())
                    .entered();
                acted(live(effects));
                say_whose.call(());
                committed
            })
        };
        // A move, `pressed` while a button is held.
        let motion: MoveFn = {
            let showing_lanes = view.automation;
            let hit_drag = hit_drag.clone();
            let (origin, scrolled, rows) = (origin.clone(), scrolled.clone(), pointer_rows.clone());
            let (rows_laid, rows_moved) = (rows_laid.clone(), rows_moved.clone());
            let (lanes_at, tools, drawn_geometry, scene, told) =
                (lanes_at.clone(), tools.clone(), drawn_geometry.clone(), scene.clone(), told.clone());
            let (last_at, row_on) = (last_at.clone(), row_on.clone());
            std::rc::Rc::new(move |(client_x, client_y): At, keys: ::tool::Held, pressed: bool| {
                let (mut mine, mut cursor_now) = (mine, cursor_now);
                // Held past the view's top or left: at its edge, so a
                // drag goes on along it.
                let held = scene.borrow().holding.is_some() || hit_drag.borrow().is_some();
                let at = match held {
                    true => {
                        let (left, top) = origin.get();
                        lanes_at(client_x.max(left), client_y.max(top))
                    }
                    false => lanes_at(client_x, client_y),
                };
                let Some(geometry) = drawn_geometry() else { return Vec::new() };
                let over_panel = !held && !pressed && at.is_some_and(|point| point.x < 0.);
                let on = at
                    .filter(|_| over_panel)
                    .and_then(|at| Some((at, timeline_view_model::tools::row_control_at(&geometry, at)?)));
                let on_id = on.as_ref().map(|(_, (control, _))| control.id.to_string());
                if *row_on.borrow() != on_id {
                    row_on.replace(on_id);
                    let (mut signal, (left, top)) = (row_tip, origin.get());
                    signal.set(on.and_then(|(at, on)| {
                        let (says, rect) = (timeline_view_model::tools::row_says(&scene.borrow(), on)?, on.0.rect);
                        let (across, down) = (client_x - left - at.x, client_y - top - at.y);
                        Some((says, [rect.x + across, rect.y + down, rect.w, rect.h]))
                    }));
                }
                // A hit dragged up or down says how strong it gets.
                let harder = at.and_then(|at| hit_drag.borrow().as_ref().filter(|_| pressed)?.strength_said(at));
                if over_panel || showing_lanes || harder.is_some() || lane_tip.peek().is_some() {
                    let tip = at.and_then(|at| {
                        let text = if let Some(harder) = harder {
                            harder
                        } else if over_panel {
                            timeline_view_model::tools::track_name_at(&geometry, at)?.to_owned()
                        } else {
                            let scene = scene.borrow();
                            let (id, _, value) = timeline_view_model::tools::on_lane(&geometry, at)?;
                            let env = scene.project.automation.get(id)?;
                            timeline_view_model::envelope::said(&env.target, timeline_view_model::value_at_lane(&env.target, value))
                        };
                        let (left, top) = origin.get();
                        Some((
                            (client_x - left + 14.).min(f64::from(w) - 86.),
                            (client_y - top - 32.).max(0.),
                            text,
                        ))
                    });
                    if *lane_tip.peek() != tip {
                        let mut signal = lane_tip;
                        signal.set(tip);
                    }
                }
                if hit_drag.borrow().is_some() {
                    let mut guide = hit_guide;
                    if !pressed {
                        hit_drag.borrow_mut().take();
                        guide.set(None);
                    } else if let Some(at) = at {
                        guide.set(
                            hit_drag
                                .borrow()
                                .as_ref()
                                .filter(|drag| drag.stronger(at).is_none())
                                .and_then(|drag| drag.target(&geometry, at))
                                .and_then(|t| geometry.to_px(::tool::Along::X, "seconds", t))
                                .map(|x| x - scrolled.get().0 + f64::from(row_w)),
                        );
                    }
                    return Vec::new();
                }
                // Let go outside the window (no release came here): the
                // first move with no button held lets go where it is.
                let holding = scene.borrow().holding;
                if holding.is_some() && !pressed {
                    let raw = match at {
                        Some(at) => tool_host::host::Raw::Up { at, held: keys },
                        None => tool_host::host::Raw::Key {
                            name: "Escape".into(),
                            held: tool::Held::default(),
                        },
                    };
                    let effects = tools.0.borrow_mut().input(&geometry, &raw);
                    if mine.peek().is_some() {
                        mine.set(None);
                    }
                    if let (Some(handler), Some(tool)) = (on_gesture, holding) {
                        handler.call((tool, None));
                    }
                    let committed = effects.commit.clone();
                    acted(live(effects));
                    return committed;
                }
                let mut committed = Vec::new();
                if let Some(at) = at {
                    let effects = tools
                        .0
                        .borrow_mut()
                        .input(&geometry, &tool_host::host::Raw::Move { at, held: keys });
                    committed.clone_from(&effects.commit);
                    acted(live(effects));
                    say_whose.call(());
                }
                // The tool held (or a press here would take up), and
                // what the gesture would do if let go now: presence,
                // drawn here and sent to the others.
                let ((tool, own), going) = {
                    let scene = scene.borrow();
                    match (scene.holding, at) {
                        (Some(tool), _) => ((tool, scene.cursor), scene.gesture.clone()),
                        // A gesture a tool that takes up no timeline
                        // tool is in the middle of (tracks dragged in
                        // the panel): drawn and sent the same.
                        (None, _) if scene.gesture.is_some() => ((timeline::Tool::Pointer, None), scene.gesture.clone()),
                        (None, Some(at)) => (timeline_view_model::tools::over(&scene, &geometry, at, keys), None),
                        (None, None) => ((timeline::Tool::Pointer, None), None),
                    }
                };
                let mut landings = landings;
                // (Kept once it's let go, until the build that has it: `Ghost`.)
                if going.is_some() && *landings.peek() != scene.borrow().landings {
                    landings.set(scene.borrow().landings.clone());
                }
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
                last_at.set(at);
                if pressed && follows_edge(scene.borrow().holding) {
                    hold_at_edge.call(((client_x, client_y), keys));
                }
                let cursor = own.unwrap_or_else(|| cursor_of(tool, scene.borrow().holding.is_some()));
                if *cursor_now.peek() != cursor {
                    cursor_now.set(cursor);
                }
                // Where the pointer is, at the view as the tool left it
                // (a pan moved it under the pointer just now).
                if let Some(handler) = on_pointer {
                    let ((left, top), (across, down)) = (origin.get(), scrolled.get());
                    let x = client_x - left + across - f64::from(row_w);
                    let y = client_y - top + down - f64::from(header_tall);
                    // At the zoom and rows drawn now, which a scroll or a zoom
                    // moves ahead of the render the rows were laid out in.
                    let pps = scene.borrow().pixels_per_second;
                    let y = y * rows_laid.get() / rows_moved.get().max(f64::EPSILON);
                    handler.call(Some(gesture::pointer_at(x, y, pps, &rows)));
                }
                committed
            })
        };
        // The wheel, `lines` down and `across` right.
        let wheel: WheelFn = {
            let (lanes_at, tools, published, scene, scrolled, rows_anchor) = (
                lanes_at.clone(),
                tools.clone(),
                published.clone(),
                scene.clone(),
                scrolled.clone(),
                rows_anchor.clone(),
            );
            // What a zoom holds still: the window's settings, read at each turn.
            let zooming = try_consume_context::<timeline_view_model::tools::ZoomingCell>();
            std::rc::Rc::new(move |(client_x, client_y): At, (lines, across): (f64, f64), keys: ::tool::Held| {
                // The wheel scrolls and zooms about the pointer at the view as it is
                // drawn, and hits nothing: the published geometry as it is (made
                // again at every notch of a zoom, it cost tens of milliseconds).
                let Some(geometry) = published.borrow().clone() else {
                    return Vec::new();
                };
                let zooming = zooming.as_ref().map(|cell| cell.0.get()).unwrap_or_default();
                {
                    let mut held = scene.borrow_mut();
                    held.across = scrolled.get().0;
                    held.page_px = f64::from(h);
                    held.zooming = zooming;
                }
                // Over the track panel: no time under the pointer.
                let at = lanes_at(client_x, client_y).unwrap_or(::tool::Point { x: -1.0, y: -1.0 });
                // A rows' zoom holds still the row the settings say
                // (the one under the pointer unless chosen otherwise).
                rows_anchor.set(zooming.rows.anchor(at.y - scrolled.get().1, f64::from(lanes_h)));
                let effects = {
                    let _span = tracing::info_span!("arrangement.wheel.tools").entered();
                    tools.0.borrow_mut().input(
                        &geometry,
                        &tool_host::host::Raw::Wheel {
                            at,
                            lines,
                            across,
                            held: keys,
                        },
                    )
                };
                let _span = tracing::info_span!("arrangement.wheel.acted").entered();
                let committed = effects.commit.clone();
                acted(live(effects));
                committed
            })
        };
        *refeed.borrow_mut() = Some(motion.clone());
        Pointing {
            press,
            double,
            release,
            motion,
            wheel,
        }
    };
    // The fingers' (`crate::fingers`): the view moved as the wheel moves it,
    // and what they hold given to the same functions as the mouse's.
    let finger_places = use_callback(move |(seconds, lets_go): (f64, bool)| {
        for edit in gesture::seek(seconds, 1.0) {
            run(Some(edit));
        }
        if lets_go {
            run(Some(gesture::select_item(None, false)));
        }
    });
    let finger_follows = use_callback(move |on: bool| run(Some(Edit::Timeline(timeline::TimelineAction::SetFollow { on }))));
    let fold = use_callback(move |action| run(Some(Edit::Timeline(action))));
    hand.does(crate::fingers::Does {
        panel: sliding.then(|| crate::fingers::Panel {
            width: row_w,
            room: w,
            split: panel,
            folded: view.folded.clone(),
            fold,
            folders: std::rc::Rc::new(
                tracks
                    .iter()
                    .filter_map(|strip| {
                        let mixer::StripId::Track(id) = strip.id else { return None };
                        Some((id, (strip.depth, mixer_view_model::fold(strip, &timeline)?)))
                    })
                    .collect(),
            ),
            pages: look.pages.clone(),
        }),
        edited: {
            let groups = project.editing.groups().iter().flat_map(|group| &group.tracks);
            std::rc::Rc::new(groups.filter(|track| track.lanes.is_some()).map(|track| track.track).collect())
        },
        pointing: pointing.clone(),
        drop_it: {
            let (tools, geometry, scene) = (tools.clone(), drawn_geometry.clone(), scene.clone());
            std::rc::Rc::new(move || {
                let Some(geometry) = geometry() else { return };
                let holding = scene.borrow().holding;
                let effects = tools.0.borrow_mut().input(
                    &geometry,
                    &tool_host::host::Raw::Key {
                        name: "Escape".into(),
                        held: ::tool::Held::default(),
                    },
                );
                acted(live(effects));
                let mut mine = mine;
                if mine.peek().is_some() {
                    mine.set(None);
                }
                if let (Some(handler), Some(tool)) = (on_gesture, holding) {
                    handler.call((tool, None));
                }
            })
        },
        move_view,
        scene: scene.clone(),
        geometry: drawn_geometry.clone(),
        lanes_at: lanes_at.clone(),
        corner: {
            let origin = origin.clone();
            let lanes_corner = (f64::from(row_w), f64::from(header_tall));
            std::rc::Rc::new(move || (origin.get().0 + lanes_corner.0, origin.get().1 + lanes_corner.1))
        },
        room: timeline_view_model::fingers::seen::Room {
            width: f64::from(arrange_w),
            height: f64::from(lanes_h),
            end: derived.end,
            tall: rows_room.get().0,
            rows: rows_range,
        },
        place: finger_places,
        snapped: {
            let snapping = timeline_view_model::snapping::Snapping::of(&view, ruler, false);
            std::rc::Rc::new(move |at| snapping.time(at))
        },
        playing,
        playhead: play_position,
        following: follow,
        follow: finger_follows,
        menu,
    });
    // An agent's pointer: placed in the window as the mouse would be (its
    // timeline terms through the geometry drawn now), then given to the
    // same functions.
    let agent_at = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(None::<At>)));
    let agent_down = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
    // The feed served last, taken back when the arrangement goes.
    let serving = use_hook(|| Rc::new(std::cell::RefCell::new(None::<crate::agent_pointer::Feed>)));
    let leaving = (pointer.clone(), serving.clone());
    use_drop(move || {
        if let (Some(agent), Some(feed)) = (&leaving.0, leaving.1.borrow().as_ref()) {
            agent.leave(feed);
        }
    });
    if let Some(agent) = &pointer {
        let (pointing, agent_at, agent_down) = (pointing.clone(), agent_at.clone(), agent_down.clone());
        let (drawn_geometry, origin, scrolled, scene, lanes_at) = (
            drawn_geometry.clone(),
            origin.clone(),
            scrolled.clone(),
            scene.clone(),
            lanes_at.clone(),
        );
        let lanes_corner = (f64::from(row_w), f64::from(header_tall));
        let size = (f64::from(w), f64::from(h));
        // A tool armed by name (`arrangement.arm_tool`: a held `z`): a new
        // zoom hold, not yet dragged.
        let arm = {
            let (tools, reading, zoom_dragged) = (tools.clone(), tools.clone(), zoom_dragged.clone());
            crate::agent_pointer::Arm {
                arm: std::rc::Rc::new(move |tool: &str| {
                    if tool == timeline_view_model::tools::ZOOM && tools.0.borrow().armed() != Some(tool) {
                        zoom_dragged.set(false);
                    }
                    tools.0.borrow_mut().arm(tool)
                }),
                armed: std::rc::Rc::new(move || reading.0.borrow().armed().map(str::to_owned)),
            }
        };
        let feed: crate::agent_pointer::Feed = std::rc::Rc::new(move |input: crate::PointerInput| {
            let place = |target: &timeline_view_model::pointing::Target| -> Result<At, timeline_view_model::pointing::Unplaced> {
                if let timeline_view_model::pointing::Target::Window { x, y } = target {
                    return Ok((*x, *y));
                }
                let geometry =
                    drawn_geometry().ok_or_else(|| timeline_view_model::pointing::Unplaced("the arrangement hasn't drawn yet".into()))?;
                let at = timeline_view_model::pointing::in_lanes(&geometry, target)?.unwrap_or_default();
                let (left, top) = origin.get();
                Ok(timeline_view_model::pointing::in_window(
                    at,
                    (left + lanes_corner.0, top + lanes_corner.1),
                    scrolled.get(),
                ))
            };
            let from = agent_at.get();
            let here = || {
                from.ok_or_else(|| {
                    timeline_view_model::pointing::Unplaced("the pointer isn't anywhere yet: press or move it somewhere first".into())
                })
            };
            // Over a point first, as a mouse comes to where it presses or lets go.
            let over = |at: At, held: ::tool::Held| {
                if from == Some(at) {
                    Vec::new()
                } else {
                    (pointing.motion)(at, held, agent_down.get())
                }
            };
            let (at, committed) = match input {
                crate::PointerInput::Place { at } => (place(&at)?, Vec::new()),
                crate::PointerInput::Press { at, held, button, clicks } => {
                    let at = place(&at)?;
                    let (left, top) = origin.get();
                    if lanes_at(at.0, at.1).is_none() || at.0 > left + size.0 || at.1 > top + size.1 {
                        return Err(timeline_view_model::pointing::Unplaced(format!(
                            "({:.0}, {:.0}) isn't over the arrangement (scrolled away?)",
                            at.0, at.1
                        )));
                    }
                    let mut committed = over(at, held);
                    committed.extend((pointing.press)(at, held, button));
                    if clicks >= 2 {
                        // The first press and release, then the double-click's own.
                        committed.extend((pointing.release)(at, held));
                        committed.extend((pointing.double)(at, held, button));
                    }
                    agent_down.set(clicks < 2);
                    (at, committed)
                }
                crate::PointerInput::Move { to, held } => {
                    let at = place(&to)?;
                    (at, (pointing.motion)(at, held, agent_down.get()))
                }
                crate::PointerInput::Release { at, held } => {
                    let at = match at {
                        Some(at) => place(&at)?,
                        None => here()?,
                    };
                    let mut committed = over(at, held);
                    agent_down.set(false);
                    committed.extend((pointing.release)(at, held));
                    (at, committed)
                }
                crate::PointerInput::Wheel { at, lines, across, held } => {
                    let at = match at {
                        Some(at) => place(&at)?,
                        None => here()?,
                    };
                    (at, (pointing.wheel)(at, (lines, across), held))
                }
            };
            agent_at.set(Some(at));
            Ok(crate::Pointed {
                from,
                at,
                committed,
                holding: scene.borrow().holding,
                gesture: mine.peek().clone(),
            })
        });
        *serving.borrow_mut() = Some(feed.clone());
        agent.serve(feed, arm);
    }
    let quantize_scene = scene.clone();
    let crossed = |top: f64, bottom: f64| {
        plan.iter()
            .filter_map(|(kind, y, h)| {
                let ArrangeRowKind::EnvelopeLane { track, lane } = kind else {
                    return None;
                };
                if f64::from(*y) >= bottom || f64::from(*y + *h) <= top {
                    return None;
                }
                Some((env_lanes_snapshot.get(&tracks[*track].guid)?.get(*lane)?.id, *y, *h))
            })
            .collect::<Vec<_>>()
    };
    rsx! {
        div {
            style: "height:100%; width:100%; outline:none; overflow:hidden; display:flex; flex-direction:column;",
            tabindex: "0",
            // `s` splits the selected items at the edit cursor (REAPER's).
            // While a track's name is being typed, every key is the name's.
            onkeydown: {
                let selected_strip=timeline.presence.tracks.last().copied().map(mixer::StripId::Track).unwrap_or(mixer::StripId::MASTER);
                let presence=timeline::Presence{tracks:Vec::new(),time_selection:timeline.presence.time_selection,edit_cursor:timeline.presence.edit_cursor,envelope_points:timeline.presence.envelope_points.clone(),..Default::default()};
                let editing_points=view.automation;
                let (project, tools, drawn_geometry, zoom_dragged) = (project.clone(), tools.clone(), drawn_geometry.clone(), zoom_dragged.clone());
                let held_changed = held_changed.clone();
                move |evt: KeyboardEvent| {
                    let _span = tracing::info_span!("arrangement.key").entered();
                    held_changed(&evt);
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
                    // Right-click can leave focus on the arrangement, outside the menu.
                    let key = evt.key().to_string();
                    let mut menu = menu;
                    if key == "Escape" && menu.peek().is_some() {
                        evt.prevent_default();
                        evt.stop_propagation();
                        menu.set(None);
                        return;
                    }
                    // `z` held, the zoom tool, is the keymap's: a held binding
                    // (`arrangement.arm_tool`, armed as it goes down and let
                    // go as it comes up), beside the zoom group it starts.
                    // Every other key goes to the tool host: the gesture
                    // under way's, else the armed tool's (the arrangement's
                    // own: `s` splits).
                    let Some(geometry) = drawn_geometry() else { return };
                    let held = evt.modifiers();
                    let keys = ::tool::Held { ctrl: held.ctrl(), shift: held.shift(), alt: held.alt(), meta: held.meta() };
                    if let Some(timeline_view_model::tools::Target::Curve(id,seconds))=menu().map(|m|m.target) {
                        evt.prevent_default();
                        evt.stop_propagation();
                        let edit=curve_menu.write().key(&project,&presence,id,seconds,&key,keys.shift);
                        if edit.is_some(){menu.set(None);run(edit);}
                        return;
                    }
                    // A menu or a window opened from here leaves the focus
                    // here: no key edits under it.
                    if over.as_ref().is_some_and(|over| over.covers().is_some()) {
                        return;
                    }
                    if (keys.ctrl || keys.meta) && keys.alt && matches!(key.as_str(),"a"|"l"|"p") {
                        evt.prevent_default();
                        evt.stop_propagation();
                        if key=="p" {
                            if let Some(edit)=timeline_view_model::envelope::next_lane(&project,&presence,selected_strip) {
                                run(Some(Edit::Timeline(timeline::TimelineAction::ShowAllAutomation{on:true})));
                                run(Some(edit));
                            }
                        } else if key=="l" {run(Some(Edit::Timeline(timeline::TimelineAction::ShowLastTouched)));}
                        else {
                            let mut menu=menu;
                            menu.set(Some(crate::arrangement_menu::Menu{target:timeline_view_model::tools::Target::Automation(selected_strip),at:tool::Point{x:0.,y:0.},rename:false,finger:false}));
                        }
                        return;
                    }
                    if editing_points && (keys.ctrl || keys.meta) && keys.alt && key=="i" {
                        let lane=presence.envelope_points.as_ref().map(|s|s.envelope).or_else(||
                            project.automation.envelopes().iter().find(|e|e.visible && timeline_view_model::envelope::lane_track(&project,e)==Some(selected_strip)).map(|e|e.id));
                        if let Some(id)=lane {
                            evt.prevent_default();evt.stop_propagation();
                            let mut menu=menu;
                            curve_menu.set(Default::default());
                            menu.set(Some(crate::arrangement_menu::Menu{target:timeline_view_model::tools::Target::Curve(id,presence.edit_cursor),at:tool::Point{x:0.,y:0.},rename:false,finger:false}));
                            return;
                        }
                    }
                    if editing_points && let Some(set)=presence.envelope_points.as_ref().filter(|set|project.automation.get(set.envelope).is_some_and(|env|env.visible)) {
                        use timeline_view_model::envelope;
                        let used = if key=="Enter" && let Some(&point)=set.ids.first() {
                            let mut menu=menu;
                            menu.set(Some(crate::arrangement_menu::Menu{target:timeline_view_model::tools::Target::Point(set.envelope,point),at:tool::Point{x:0.,y:0.},rename:true,finger:false}));
                            true
                        } else if let Some(edit)=envelope::key(&project,set,&key,keys) {
                            run(Some(edit));
                            true
                        } else {false};
                        if used {evt.prevent_default();evt.stop_propagation();return;}
                    }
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
                let (tools, zoom_dragged) = (tools.clone(), zoom_dragged.clone());
                let held_changed = held_changed.clone();
                move |evt: KeyboardEvent| {
                    held_changed(&evt);
                    // The zoom tool dragged while its key was held: that key
                    // was no sequence's first, and the window drops it.
                    if tools.0.borrow().armed() == Some(timeline_view_model::tools::ZOOM) && zoom_dragged.replace(false) {
                        evt.prevent_default();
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
            onmousemove: move |evt: MouseEvent| {
                if media_held.peek().is_none() && template_held.peek().is_none() {
                    return;
                }
                use timeline_view_model::dropping::{Dropping, Held, Offered};
                let at = evt.client_coordinates();
                let at = (at.x, at.y);
                // Let go of outside the window.
                if evt.held_buttons().is_empty() {
                    media_held.set(None);
                    template_held.set(None);
                    held_here.set(None);
                    return;
                }
                let on_its_way = held_here.peek().as_ref().map(|now| now.held.clone());
                let held = on_its_way.or_else(|| {
                    if let Some((file, seconds)) = &*media_held.peek() {
                        let name = file.rsplit('/').next().unwrap_or(file).to_owned();
                        return Some(Held::Files { files: vec![Offered { name, seconds: Some(*seconds), plays: true }], apart: false });
                    }
                    let (name, x, y) = (*template_held.peek())?;
                    let template = timeline_view_model::templates::group(name)?;
                    ((at.0 - x).hypot(at.1 - y) > 10.0).then(|| Held::Template {
                        name: name.to_owned(),
                        refused: timeline_view_model::templates::insert(&project_for_drag, &template).err(),
                    })
                });
                held_here.set(held.map(|held| Dropping { held, at }));
            },
            onmouseup: move |evt: MouseEvent| {
                if held_here.peek().is_some() {
                    held_here.set(None);
                }
                // A template let go over the arrangement (not where it was picked
                // up): inserted at the bottom, one step.
                if let Some((file, seconds)) = media_held() {
                    media_held.set(None);
                    let at = evt.client_coordinates();
                    if let Some((at, _)) = locate_for_drop(at.x, at.y) {
                        run(Some(gesture::media_drop(&project_for_drop, &file, seconds, at)));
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
            // The window's top toolbar, its zoom at the right.
            if let Some(bar) = top_bar.clone() {
                div {
                    "data-top-toolbar": "",
                    // Not clipped: the grid's menu hangs below it (the bar's own
                    // content clips itself).
                    style: "position:relative; z-index:20; flex:0 0 auto; height:{HEADER_H}px; display:flex; align-items:center; gap:8px; padding:0 10px; overflow:visible; \
                            border-bottom:1px solid {TOOLBAR_SEAM}; background:{TOOLBAR_GROUND};",
                    div { style: "flex:1 1 0; min-width:0; overflow:hidden; display:flex; align-items:center; gap:6px;", {bar} }
                    button {
                        title: if master_shown { "Hide the Master track" } else { "Show the Master track" },
                        "aria-pressed": "{master_shown}",
                        style: crate::snap_controls::bar_switch(master_shown),
                        onclick: move |_| run(Some(Edit::Timeline(timeline::TimelineAction::ShowMaster { on: !master_shown }))),
                        "Master"
                    }
                    button {
                        title: if follow_automation { "Automation follows clips: a clip moved takes its automation with it (Ctrl+Alt+P)" }
                            else { "Automation stays where it is when a clip is moved (Ctrl+Alt+P)" },
                        "aria-pressed": "{follow_automation}",
                        "data-follow-automation": "{follow_automation}",
                        style: crate::snap_controls::bar_switch(follow_automation),
                        onclick: move |_| run(Some(project::ProjectAction::from(automation::AutomationAction::SetAutomationFollowsItems { on: !follow_automation }).into())),
                        // An envelope under a clip.
                        svg { width: "16", height: "14", view_box: "0 0 16 14", style: "width:16px; height:14px;",
                            rect { x: "1", y: "1", width: "14", height: "5", rx: "1.2", fill: "none", stroke: "{follow_ink}", stroke_width: "1.3" }
                            path { d: "M1.5 12.5L5.5 9l4 2.5 5-3.5", fill: "none", stroke: "{follow_ink}", stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" }
                        }
                        "Follows clips"
                    }
                    crate::snap_controls::FollowButton {
                        follow, continuous:view.continuous, paused: catch()!=crate::fingers::Catch::Following,
                        choose:move |action| {catch.set(crate::fingers::Catch::Following);run(Some(Edit::Timeline(action)));},
                    }
                    crate::snap_controls::SnapControls {
                        ripple: view.ripple,
                        independent: view.independent,
                        snap: view.snap,
                        grid: view.grid, rulers:view.rulers,
                        label: timeline_view_model::snapping::label(view.grid, ruler, view.zoom),
                        relative: view.snap_relative,
                        targets: view.targets,
                        on_action: move |action: timeline::TimelineAction| run(Some(action.into())),
                    }
                    crate::zoom_sliders::LiveZoomSliders {
                        live: live_zoom,
                        range: rows_range,
                        // One track filling the lanes: rows at this.
                        fill_rows: f64::from(lanes_h) / f64::from(crate::tcp::row_height(&look)).max(1.0),
                        on_zoom: move |zoom: f64| run(Some(timeline::TimelineAction::SetZoom { zoom }.into())),
                        on_rows: move |rows: f64| zoom_rows.call((1.0, Some(rows))),
                    }
                }
            }
            if toolbar && top_bar.is_none() {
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
            } }
            if overview {
                OverviewHere {
                    project: ProjectProp(project.clone()),
                    aim: aim.clone(),
                    moved,
                    at: (view.scroll, view.zoom, f64::from(arrange_w)),
                    people,
                    playhead: play_position,
                    onask: move |ask| match ask {
                        arrangement_overview::Ask::Seek(seconds) => run(Some(gesture::play_from(seconds))),
                        arrangement_overview::Ask::Look(stretch) => {
                            let zoom = (f64::from(arrange_w) / stretch.length().max(f64::EPSILON)).clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM);
                            move_view.call(timeline::TimelineAction::SetZoom { zoom });
                            move_view.call(timeline::TimelineAction::ScrollTo { at: stretch.from });
                        }
                    },
                }
            }
            div {
                style: "flex:1 1 0; min-height:0; display:flex; position:relative; background:{lanes_ground};",
                // The track toolbar, over the track panel as tall as the ruler
                // and its lanes (Logic's), a shade lighter than the window's bars.
                // Under the last track, in the track panel, centred across it,
                // scrolled with the tracks; out of sight once scrolled up
                // under the ruler.
                if let Some(below) = below_tracks.clone() {
                    BelowTracks {
                        moved,
                        live: LiveView { scrolled: scrolled.clone(), rows_laid: rows_laid.clone(), rows_moved: rows_moved.clone() },
                        header: header_tall,
                        rows_end: plan.iter().map(|(_, top, rh)| top + rh).fold(0.0f32, f32::max),
                        height: h,
                        width: row_w,
                        {below}
                    }
                }
                if let Some(corner) = corner.clone().filter(|_| !only_tracks) {
                    div {
                        "data-track-toolbar": "",
                        style: "position:absolute; left:0; top:0; width:{row_w}px; height:{header_tall}px; z-index:6; display:flex; align-items:center; gap:4px; padding:0 6px; \
                                box-sizing:border-box; background:{TOOLBAR_GROUND}; border-bottom:1px solid {TOOLBAR_SEAM}; border-right:1px solid {TOOLBAR_SEAM};",
                        {corner}
                    }
                }
                // The lanes painted by themselves (grid, grounds, items),
                // under the scroll surface where the lanes show: it stays
                // put, and paints what the surface's scroll shows.
                if multi_tool {
                    ZoneMarks {
                        moved,
                        live: LiveView { scrolled: scrolled.clone(), rows_laid: rows_laid.clone(), rows_moved: rows_moved.clone() },
                        tools: tools.clone(),
                        geometry: Drawn(drawn_geometry.clone()),
                        left: row_w,
                        top: header_tall,
                    }
                }
                mixer_store::UnlockVolume { notice }
                PlayFeed { position: play_position, playing, play: play.clone(), jumps: play_jumps }
                crate::fingers::Following {
                    position: play_position,
                    follow,
                    continuous:view.continuous,
                    catch,
                    hand: crate::fingers::HandProp(hand.clone()),
                    move_view:move_camera,
                    scene: crate::fingers::SceneProp(scene.clone()),
                }
                if !timeline.view.track_filter.is_empty(){
                    button {"data-clear-track-filter":"yes",style:"position:absolute;z-index:9;bottom:10px;left:10px;max-width:220px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;padding:5px 9px;border-radius:5px;background:#252a33;border:1px solid #515969;color:#f4f5fa;",
                        title:"Clear track filter",onclick:move |_|run(Some(timeline::TimelineAction::SetTrackFilter{pattern:String::new()}.into())),
                        "Clear filter · {timeline.view.track_filter} ×"
                    }
                }
                if view.takes_from > 0 {
                    button { "data-clear-takes-from": "yes",
                        style: "position:absolute;z-index:9;bottom:{above_filter}px;left:10px;white-space:nowrap;padding:5px 9px;border-radius:5px;background:#252a33;border:1px solid #515969;color:#f4f5fa;",
                        title: "Show every take",
                        onclick: move |_| run(Some(timeline::TimelineAction::ShowTakesFrom { stars: 0 }.into())),
                        "Takes with {view.takes_from}+ stars ×"
                    }
                }
                if !only_tracks && !starred_lanes.is_empty() {
                    crate::stars::TakeStars {
                        lanes: starred_lanes,
                        moved,
                        live: LiveView { scrolled: scrolled.clone(), rows_laid: rows_laid.clone(), rows_moved: rows_moved.clone() },
                        left: row_w,
                        top: header_tall,
                        width: arrange_w,
                        height: lanes_h,
                        fingers: matches!(rows_for, crate::tcp::RowsFor::Fingers { .. }),
                        onrate: {
                            let scene = scene.clone();
                            move |(track, lane, stars)| {
                                let edit = {
                                    let scene = scene.borrow();
                                    timeline_view_model::takes::rate(&scene.project, &scene.timeline, track, lane, stars)
                                };
                                run(edit);
                            }
                        },
                        onopen: move |(track, lane, x, y)| {
                            let mut menu = menu;
                            menu.set(Some(crate::arrangement_menu::Menu {
                                target: timeline_view_model::tools::Target::Takes(track, Some(lane)),
                                at: ::tool::Point { x, y },
                                rename: false,
                                finger: true,
                            }));
                        },
                    }
                }
                if let Some(reasons) = reasons.filter(|_| !only_tracks) {
                    crate::reasons::ReasonChips {
                        reasons,
                        moved,
                        live: LiveView { scrolled: scrolled.clone(), rows_laid: rows_laid.clone(), rows_moved: rows_moved.clone() },
                        open: lane_order.iter().map(|(track, lanes)| (*track, lanes.len())).collect::<Vec<_>>(),
                        lanes: crate::presence::Lanes { rows: pointer_rows.clone(), items: crate::presence::Shared::default(), spans: crate::presence::Shared::default(), ..presence_lanes.clone() },
                        left: row_w,
                        top: header_tall,
                        width: arrange_w,
                        height: lanes_h,
                        fingers: matches!(rows_for, crate::tcp::RowsFor::Fingers { .. }),
                        shut: move |()| if let Some(shut) = on_reasons_shut { shut.call(()) },
                    }
                }
                // An armed track's input list, under its field: the tools'
                // coordinates back to this box's (`lanes_at`, the other way).
                {crate::arrangement_menu::show(menu, curve_menu, rows_for, (&project, &timeline), crossed, {
                    use timeline_view_model::tools::Target;
                    let (across, down) = scrolled.get();
                    let left = match menu().map(|menu| menu.target) {
                        Some(Target::Track(_) | Target::Promote(_) | Target::BestComp(..) | Target::Takes(_, None) | Target::RowChoices(_) | Target::RowDetails(_) | Target::RemoveTracks(_) | Target::Control(..) | Target::Automation(_)) => row_w,
                        _ => row_w - across as f32,
                    };
                    let top = match menu().map(|menu| menu.target) {
                        Some(Target::Track(_) | Target::Promote(_) | Target::BestComp(..) | Target::Takes(..) | Target::RowChoices(_) | Target::RowDetails(_) | Target::RemoveTracks(_) | Target::Control(..) | Target::Automation(_) | Target::Point(..) | Target::Curve(..) | Target::Slice{..} | Target::Clip(..) | Target::Lane(..)) => -down as f32,
                        _ => 0.0,
                    } + header_tall;
                    (
                        (layer.0 + left, layer.1 + top),
                        window_room.map_or((w, h - header_h), |(w, h)| (w as f32, h as f32)),
                        window_room.is_some(),
                    )
                }, run)}
                if let Some((open, field)) = choosing_input() {
                    if let Some(strip) = tracks.iter().find(|strip| strip.id == mixer::StripId::Track(open)) {
                        crate::tcp::InputList {
                            track: strip.clone(),
                            left: layer.0 + (field.x + f64::from(row_w)) as f32,
                            top: layer.1 + (field.y + field.h - scrolled.get().1) as f32 + header_tall,
                            width: field.w as f32,
                            window: window_room,
                            onchosen: move |()| {
                                let mut choosing = choosing_input;
                                choosing.set(None);
                            },
                        }
                    } }
                if let Some((to, button)) = adding_effect() && let Some(list) = add_effect {
                    div { style: if window_room.is_some() { "position:fixed; inset:0; z-index:200;" } else { "display:contents;" },
                        {list.call(AddEffect {
                            track: to,
                            at: (
                                f64::from(layer.0) + button.x + f64::from(row_w),
                                f64::from(layer.1) + button.y + button.h - scrolled.get().1 + f64::from(header_tall),
                            ),
                            room: window_room.unwrap_or((f64::from(w), f64::from(h - header_h))),
                            shut: EventHandler::new(move |()| {
                                let mut adding = adding_effect;
                                adding.set(None);
                            }),
                        })}
                    }
                }
                if let Some(host) = riding {
                    RideFeed { riding: host.0, rows: ride_rows, overlay: overlay.clone() }
                }
                if let Some(rides) = try_use_context::<PanelRides>() {
                    KnobFeed { rides: rides.0, levels: levels.clone() }
                }
                MeterCopy { levels: levels.clone(), strips: tracks.iter().map(|track| track.guid.clone()).collect::<Vec<_>>() }
                arrangement_canvas::Canvas {
                    lanes: lanes_signal,
                    aim: aim.clone(),
                    play: Some(play.clone()),
                    levels: Some(levels.clone()),
                    overlay: Some(overlay.clone()),
                    selected: Some(selected_items.clone()),
                    edits: Some(edits.clone()),
                    edits_changed: edits.changes(),
                    play_jumps: Some(play_jumps.into()),
                    meter: meter.as_ref().map(|meter| meter.canvas.clone()),
                    moved: Some(moved.into()),
                    // Its box is the window's: a resize reaches the view through it.
                    onsize: move |(width, height): (f64, f64)| {
                        let now = (width as f32, height as f32 + header_h);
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
                    // Every finger on it is its own (`touch-action`).
                    style: "position:relative; z-index:1; flex:1 1 0; min-width:0; \
                            overflow:hidden; cursor:default; touch-action:none;",
                    // A press here holds the pointer until it's let go: a drag
                    // goes on over the toolbars or outside the window, and its
                    // release comes here (a release outside never came, and a
                    // pan stayed held).
                    "data-pointer-capture": "lanes",
                    "data-tips": "",
                    onmounted: {
                        let (origin, surface) = (origin.clone(), surface.clone());
                        move |evt: MountedEvent| {
                            let data = evt.data();
                            *surface.borrow_mut() = Some(data.clone());
                            spawn(measure_origin(data, origin.clone()));
                        }
                    },
                    // Notices above the dock change this box after mount. Refresh
                    // the shared window-to-lanes transform at layout, before a
                    // press or drop, even if the pointer has stayed inside.
                    onresize: {
                        let (origin, surface) = (origin.clone(), surface.clone());
                        move |_| {
                            if let Some(data) = surface.borrow().clone() {
                                spawn(measure_origin(data, origin.clone()));
                            }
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
                                handler.call((at.0, view.zoom));
                            }
                        }
                    },
                    // A press takes hold of an item's body or edge, a lane
                    // to swipe, or empty space to select time; letting go
                    // is the one edit that gesture asks for.
                    // A press, a move and a release in the lanes go to the
                    // tool host (#1138), in the lanes' own coordinates: the
                    // tool the profile picks does the gesture's maths.
                    oncontextmenu:move |e|e.prevent_default(),
                    ontouchstart: {
                        let (hand, origin, surface) = (hand.clone(), origin.clone(), surface.clone());
                        move |evt: TouchEvent| {
                            // What's over the lanes may have come or gone.
                            if let Some(data) = surface.borrow().clone() {
                                spawn(measure_origin(data, origin.clone()));
                            }
                            hand.down(&evt);
                        }
                    },
                    ontouchmove: {
                        let hand = hand.clone();
                        move |evt: TouchEvent| hand.moved(&evt)
                    },
                    ontouchend: {
                        let hand = hand.clone();
                        move |evt: TouchEvent| hand.up(&evt)
                    },
                    ontouchcancel: {
                        let hand = hand.clone();
                        move |_| hand.cancelled()
                    },
                    onmousedown: {
                        let (press, hand) = (pointing.press.clone(), hand.clone());
                        move |evt: MouseEvent| {
                            hand.stops();
                            let (at, button) = (evt.client_coordinates(), button_of(&evt));
                            row_tip.set(None);
                            // A menu opens where the tip is.
                            if button == ::tool::Button::Right {
                                lane_tip.set(None);
                            }
                            press((at.x, at.y), tool_held_of(&evt), button);
                        }
                    },
                    // A double-click: a press of two in a row, and its release
                    // (after the first press and release, as their own).
                    ondoubleclick: {
                        let double = pointing.double.clone();
                        move |evt: MouseEvent| {
                            let at = evt.client_coordinates();
                            double((at.x, at.y), tool_held_of(&evt), button_of(&evt));
                        }
                    },
                    onmouseup: {
                        let release = pointing.release.clone();
                        move |evt: MouseEvent| {
                            let at = evt.client_coordinates();
                            release((at.x, at.y), tool_held_of(&evt));
                        }
                    },
                    // The pointer, as time and track: from the window's
                    // coordinates, less where this surface is, plus its scroll.
                    onmousemove: {
                        let (origin, surface, moves, motion) = (origin.clone(), surface.clone(), moves.clone(), pointing.motion.clone());
                        move |evt: MouseEvent| {
                            // Measured again now and then: what's above the
                            // lanes can change with the pointer inside them.
                            moves.set(moves.get().wrapping_add(1));
                            if moves.get() % 32 == 0
                                && let Some(data) = surface.borrow().clone()
                            {
                                spawn(measure_origin(data, origin.clone()));
                            }
                            let at = evt.client_coordinates();
                            motion((at.x, at.y), tool_held_of(&evt), !evt.held_buttons().is_empty());
                        }
                    },
                    onmouseleave: move |_| {
                        lane_tip.set(None);
                        row_tip.set(None);
                        row_on.replace(None);
                        if let Some(handler) = on_pointer {
                            handler.call(None);
                        }
                    },
                    // The wheel goes to the tool host: the arrangement's own
                    // tool zooms (Ctrl), scrolls (plain, Shift the time) and
                    // sets the rows' height (Alt), as the view's own state
                    // (`zoom.styx`'s scheme).
                    onwheel: {
                        let (wheel, hand) = (pointing.wheel.clone(), hand.clone());
                        move |evt: WheelEvent| {
                            evt.prevent_default();
                            hand.stops();
                            row_tip.set(None);
                            // The DOM's convention, as a tool's: positive is down
                            // and right.
                            let (lines, across) = match evt.delta() {
                                dioxus::html::geometry::WheelDelta::Lines(lines) => (lines.y, lines.x),
                                dioxus::html::geometry::WheelDelta::Pixels(px) => (px.y / gesture::WHEEL_NOTCH_PX, px.x / gesture::WHEEL_NOTCH_PX),
                                dioxus::html::geometry::WheelDelta::Pages(pages) => (pages.y * f64::from(h) / gesture::WHEEL_NOTCH_PX, pages.x * f64::from(w) / gesture::WHEEL_NOTCH_PX),
                            };
                            let m = evt.modifiers();
                            let client = evt.client_coordinates();
                            wheel((client.x, client.y), (lines, across), ::tool::Held { ctrl: m.ctrl(), shift: m.shift(), alt: m.alt(), meta: m.meta() });
                        }
                    },
                    components::Told { words: row_tip }
                    // Where the lanes' box is, unmoved by any scroll: what
                    // the published geometry (lanes' coordinates, its
                    // `visible` the scroll) is placed against in the window.
                    div {
                        "data-lanes": "origin",
                        "data-geometry": "arrangement",
                        style: "position:absolute; left:{row_w}px; top:{header_tall}px; width:{arrange_w}px; height:{lanes_h}px; pointer-events:none;",
                    }
                    // Everyone's presence, this person's own included:
                    // selections, razor areas, edit cursors, what each is in
                    // the middle of; the pointers in their own leaf. The
                    // look's presence pages, drawn by the canvas over the
                    // lanes; these leaves only hand them over.
                    crate::presence::Selections {
                        people: still,
                        me: me_now.clone(),
                        mine,
                        landings,
                        along: along.clone(),
                        lanes: crate::presence::Lanes { width: content_w, height: content_h / view.rows.max(f64::EPSILON) as f32, ..presence_lanes.clone() },
                        overlay: overlay.clone(),
                        selected: selected_items.clone(),
                    }
                    if let Some(found) = found {
                        crate::found::FoundPlaces {
                            found,
                            // No items, as the pointers: rows place them.
                            lanes: crate::presence::Lanes { width: content_w, height: content_h / view.rows.max(f64::EPSILON) as f32, items: crate::presence::Shared::default(), ..presence_lanes.clone() },
                            overlay: overlay.clone(),
                        }
                    }
                    if let Some((inside, on)) = inside_on {
                        crate::inside::InsideItem {
                            inside,
                            on,
                            moved,
                            live: LiveView { scrolled: scrolled.clone(), rows_laid: rows_laid.clone(), rows_moved: rows_moved.clone() },
                            scene: crate::fingers::SceneProp(scene.clone()),
                            lanes: (f64::from(row_w), f64::from(header_tall), f64::from(arrange_w), f64::from(lanes_h)),
                            ground: look.arrange.ground.css(),
                        }
                    }
                    {name_field}
                    HitGuide { x:hit_guide, left:row_w }
                    LaneTip { tip:lane_tip, drafting }
                    if let Some((at,text))=tempo_draft() {
                        LaneTip {tip: Some(((at.x+f64::from(row_w)+12.).clamp(0.,f64::from((w-100.).max(0.))), (at.y+f64::from(header_tall)+14.).max(0.),text)), drafting}
                    }
                    // Over the layers after it (the lanes' cursor covers them
                    // all), and its presses its own: they went to the hits
                    // under it, and no button here could be pressed.
                    if let Some(mut settings)=hit_quantize && settings.read().open && !selection.read().ids.is_empty() {
                        div { "data-quantise-bar": "",
                            style:"position:absolute; z-index:5; top:32px; left:{row_w}px; display:flex; flex-wrap:wrap; align-items:center; gap:6px; padding:6px; background:#191d25; color:white; cursor:default;",
                            onmousedown:move |evt:MouseEvent| evt.stop_propagation(),
                            ondoubleclick:move |evt:MouseEvent| evt.stop_propagation(),
                            "Quantize"
                            for grid in [4u32,8,12,16,24,32] {
                                button { "data-quantise-grid":"{grid}", style: if settings.read().grid==grid {"background:#2563eb;color:white"} else {""},
                                    onclick:move |_| settings.write().grid=grid, "1/{grid}" }
                            }
                            for percent in [50,75,90,100] {
                                button { "data-quantise-strength":"{percent}", style: if (settings.read().strength*100.).round() as i32==percent {"background:#2563eb;color:white"} else {""},
                                    onclick:move |_| settings.write().strength=f64::from(percent)/100., "{percent}%" }
                            }
                            "Crossfade"
                            button { "data-quantise-crossfade":"group", title:"Use the edit group’s crossfade",
                                style: if settings.read().xfade_ms.is_none() {"background:#2563eb;color:white"} else {""},
                                onclick:move |_| settings.write().xfade_ms=None, "Group" }
                            for ms in [2,5,10] {
                                button { "data-quantise-crossfade":"{ms}",
                                    style: if settings.read().xfade_ms==Some(f64::from(ms)) {"background:#2563eb;color:white"} else {""},
                                    onclick:move |_| settings.write().xfade_ms=Some(f64::from(ms)),
                                    ondoubleclick:move |_| settings.write().xfade_ms=None, "{ms} ms" }
                            }
                            button { "data-quantise-apply":"", title:"Quantize from the first selected hit to the last across the group",
                                onclick:move |_| {
                                    let mut selection = selection;
                                    let edit = selection.write().timing(&quantize_scene.borrow().project, Some(*settings.peek()), false);
                                    run(edit);
                                }, "Apply" }
                            "Strength"
                            for percent in [25u8,50,100] {
                                button { "data-even-strength":"{percent}", title:"Bring the selected hits {percent}% closer to their drum's middle strength",
                                    onclick:move |_| run(selection.peek().evened(f64::from(percent))), "Even {percent}%" }
                            }
                            button { "data-measured-strength":"", title:"As strong as they were played",
                                onclick:move |_| run(selection.peek().as_played()), "As played" }
                            button { "data-quantise-close":"", onclick:move |_| settings.write().open=false, "×" }
                        }
                    }
                    crate::drop_preview::DropPreview {
                        dropping: held_here,
                        outside: dropping,
                        moved,
                        place: crate::drop_preview::Place {
                            project: ProjectProp(project.clone()),
                            locate: crate::drop_preview::Locates(locate_for_drop.clone()),
                            rows: presence_lanes.rows.clone(),
                            scrolled: scrolled.clone(),
                            pixels_per_second: f64::from(pixels_per_second),
                            left: f64::from(row_w),
                            top: f64::from(header_tall),
                            new_row: f64::from(row_h),
                        },
                    }
                    if let Some(rows) = drop_rows.clone() {
                        DropLine {
                            mine,
                            moved,
                            live: LiveView { scrolled: scrolled.clone(), rows_laid: rows_laid.clone(), rows_moved: rows_moved.clone() },
                            me: me_now.clone(),
                            lanes: rows,
                            width: row_w,
                        }
                    }
                    // The cursor the tool under the pointer shows, over the lanes.
                    LanesCursor { cursor: cursor_now, left: row_w, top: header_tall, width: arrange_w, height: lanes_h }
                    crate::presence::Pointers {
                        people: everyone,
                        // No items: a pointer is placed by rows alone,
                        // so an edit doesn't redraw the pointers.
                        lanes: crate::presence::Lanes { width: content_w, height: content_h / view.rows.max(f64::EPSILON) as f32, items: crate::presence::Shared::default(), ..presence_lanes.clone() },
                        overlay: overlay.clone(),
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

/// A moved item's ghost after it's let go: gone, waiting for the build its
/// move asks for, or until build `n` is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ghost {
    Gone,
    Asked,
    Until(u64),
}

/// The cursor a tool shows over the lanes (the platform's own shapes: a
/// razor's is the crosshair), and a held one's.
fn cursor_of(tool: timeline::Tool, holding: bool) -> &'static str {
    use timeline::Tool;
    match tool {
        Tool::Razor => "crosshair",
        Tool::Trim | Tool::Fade | Tool::Slip => "ew-resize",
        Tool::Move if holding => "grabbing",
        Tool::Move => "grab",
        Tool::Time => "text",
        Tool::Swipe => "cell",
        Tool::Pointer | Tool::Marquee => "default",
    }
}

#[component]
fn LaneTip(tip: ReadSignal<Option<(f64, f64, String)>>, drafting: ReadSignal<Option<timeline_view_model::envelope::Draft>>) -> Element {
    let Some((x, y, hover)) = tip() else { return rsx! {} };
    // The pointer can be far from the point during a fine drag.
    let draft = drafting.read();
    let text = draft.as_ref().map_or(hover.as_str(), |draft| draft.readout.as_str());
    rsx! {
        div {style:"position:absolute;left:{x}px;top:{y}px;pointer-events:none;overflow-wrap:anywhere;padding:4px 8px;border-radius:6px;border:1px solid #34363c;background:#1d1e22;color:#e8e9ec;font-size:12px;line-height:16px;box-shadow:0 4px 14px rgba(0,0,0,0.45);","{text}"}
    }
}

#[component]
fn HitGuide(x: ReadSignal<Option<f64>>, left: f32) -> Element {
    rsx! {
        if let Some(x) = x().filter(|x| *x>=f64::from(left)) {
            div { style: "position:absolute; left:{x}px; top:0; bottom:0; width:1px; background:#60a5fa; pointer-events:none;" }
        }
    }
}

/// Over the lanes, the cursor the tool under the pointer shows: a leaf of
/// its own, so a new cursor renders only this. Pointer events pass up to
/// the lanes' own handlers.
#[component]
fn LanesCursor(cursor: ReadSignal<&'static str>, left: f32, top: f32, width: f32, height: f32) -> Element {
    rsx! {
        div { "data-cursor": "{cursor}", style: "position:absolute; left:{left}px; top:{top}px; width:{width}px; height:{height}px; cursor:{cursor};" }
    }
}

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
    ::tool::Held {
        ctrl: held.ctrl(),
        shift: held.shift(),
        alt: held.alt(),
        meta: held.meta(),
    }
}

/// The modifier keys an event was sent with, as the bindings read them:
/// Cmd counts as Ctrl (macOS), Option is Alt.
fn held_of(evt: &MouseEvent) -> timeline_view_model::bindings::Held {
    let held = evt.modifiers();
    timeline_view_model::bindings::Held {
        ctrl: held.ctrl() || held.meta(),
        shift: held.shift(),
        alt: held.alt(),
    }
}

/// How wide a chip is for its text: about 6 px a character at the pages'
/// 9 px semibold, and its padding.
fn chip_width(text: &str) -> f32 {
    text.chars().count() as f32 * 6.0 + 10.0
}

#[component]
fn BrowserHead(label: &'static str) -> Element {
    let look = use_look();
    let width = chip_width(label) + 4.0;
    let drawn = painted::draw(
        &look,
        "browser.head",
        (width, 20.0),
        &Values::new().text("band.label", label),
        &format!("head-{label}"),
    );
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
    let drawn = painted::draw(
        &look,
        "browser.chip",
        (width, 18.0),
        &Values::new().text("chip.label", &label),
        &format!("chip-{label}"),
    );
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

/// A track's take lanes drawn: its key, how many, and what its comp plays
/// (the lane, from, to, the fades in and out).
pub(crate) type LaneBand = (String, Vec<comping::LaneId>, Vec<(usize, f64, f64, (f64, f64))>);

/// A track whose lanes show, its lanes, and each lane's band.
type ShownLanes = (track::TrackId, Vec<comping::LaneId>, Vec<(usize, f64, f64, (f64, f64))>);

/// Where a point of the canvas is: the time and track under it, and the
/// take lane, if one.
pub(crate) type Locate = std::rc::Rc<dyn Fn(f64, f64) -> Option<(gesture::PointerAt, Option<comping::LaneId>)>>;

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

/// A point in the window, as a mouse event's client coordinates.
type At = (f64, f64);

/// How often a drag held at the lanes' edge moves the view, ms (a frame).
const EDGE_STEP_MS: u64 = 16;
/// The most frames' worth one step at the edge moves the view after a slow frame.
const EDGE_MOST_FRAMES: f64 = 8.0;

/// Where a drag is held, with the keys, and how hard it pushes at the
/// lanes' edge; `ticking` while the view follows it.
#[derive(Debug, Clone, Copy, Default)]
struct EdgeHeld {
    at: At,
    keys: ::tool::Held,
    push: edge::Push,
    ticking: bool,
}

/// Whether the drag a tool holds follows the view to the lanes' edge:
/// what's dragged along the lanes, not a click or a fade's handle.
fn follows_edge(holding: Option<timeline::Tool>) -> bool {
    use timeline::Tool;
    matches!(
        holding,
        Some(Tool::Move | Tool::Trim | Tool::Slip | Tool::Marquee | Tool::Time | Tool::Swipe | Tool::Razor)
    )
}

/// What the tools committed for one input.
type Acts = Vec<timeline_view_model::tools::Act>;

/// A press (and a double-click), where, with the keys and the button held.
type PressFn = std::rc::Rc<dyn Fn(At, ::tool::Held, ::tool::Button) -> Acts>;
/// A release.
type ReleaseFn = std::rc::Rc<dyn Fn(At, ::tool::Held) -> Acts>;
/// A move, and whether a button is held.
type MoveFn = std::rc::Rc<dyn Fn(At, ::tool::Held, bool) -> Acts>;
/// The wheel: lines down and across.
type WheelFn = std::rc::Rc<dyn Fn(At, (f64, f64), ::tool::Held) -> Acts>;

/// The pointer's input, one function a kind: what the mouse's handlers
/// call, and an agent's pointer ([`crate::AgentPointer`]).
#[derive(Clone)]
pub(crate) struct Pointing {
    pub(crate) press: PressFn,
    pub(crate) double: PressFn,
    pub(crate) release: ReleaseFn,
    pub(crate) motion: MoveFn,
    wheel: WheelFn,
}

#[derive(Default)]
struct RulerPreview(Option<[Edit; 3]>);

impl RulerPreview {
    fn replace(&mut self, acts: &[timeline_view_model::tools::Act]) -> bool {
        use timeline_view_model::tools::Act;
        match acts {
            [
                Act::View(selection @ Edit::Timeline(timeline::TimelineAction::SetTimeSelection { .. })),
                Act::View(range @ Edit::Transport(_)),
                Act::View(on @ Edit::Transport(_)),
            ] => {
                self.0 = Some([selection.clone(), range.clone(), on.clone()]);
                true
            }
            _ => {
                if acts.iter().any(|act| matches!(act, Act::Edit(Edit::Transport(_)))) {
                    self.0 = None;
                }
                false
            }
        }
    }
}

#[test]
fn ruler_motion_keeps_only_the_newest_range_and_never_runs_after_release() {
    use timeline_view_model::tools::Act;
    let mut pending = RulerPreview::default();
    let drag = |x| timeline_view_model::gesture::loop_drag(100., x, 100., None);
    for x in 200..=300 {
        assert!(pending.replace(&drag(f64::from(x)).into_iter().map(Act::View).collect::<Vec<_>>()));
    }
    assert_eq!(pending.0.take().unwrap().to_vec(), drag(300.));
    assert!(pending.replace(&drag(350.).into_iter().map(Act::View).collect::<Vec<_>>()));
    assert!(!pending.replace(&drag(400.).into_iter().map(Act::Edit).collect::<Vec<_>>()));
    assert!(pending.0.is_none());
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

/// The published geometry read as drawn now ([`as_drawn`]).
type DrawnGeometry = std::rc::Rc<dyn Fn() -> Option<std::sync::Arc<::tool::Geometry>>>;

/// What a geometry as drawn was made for: the published one's revision,
/// and the zoom and rows it was moved to (a scroll moves nothing in it: the
/// tools take the scroll from the scene).
type GeometryAt = (u64, u64, u64);

/// `published` (laid out at the last render's zoom and rows, `rows_laid`)
/// as the view is drawn now (`scene`'s zoom, rows and scroll, which a
/// scroll or a zoom moves before the next render publishes): what's in the
/// lanes stretched across by the zoom moved and down by the rows moved;
/// the track panel (left of 0) and the ruler and bands (above 0) as they
/// were. Made once for each zoom and rows the view is moved to (never for a
/// scroll: a pan's every move cloned tens of thousands of anchors), kept in
/// `kept`.
fn as_drawn(
    published: &std::sync::Arc<::tool::Geometry>,
    scene: &timeline_view_model::tools::Scene,
    rows_laid: f64,
    kept: &std::cell::RefCell<Option<(GeometryAt, std::sync::Arc<::tool::Geometry>)>>,
) -> Option<std::sync::Arc<::tool::Geometry>> {
    let laid_pps = published
        .axes
        .first()
        .and_then(|axis| axis.points.get(1))
        .map_or(1.0, |(px, _)| *px);
    let (zoom, rows) = (scene.timeline.view.zoom.max(f64::EPSILON), f64::from(scene.rows).max(f64::EPSILON));
    let (kx, ky) = (zoom / laid_pps.max(f64::EPSILON), rows / rows_laid.max(f64::EPSILON));
    if (kx - 1.0).abs() < 1e-9 && (ky - 1.0).abs() < 1e-9 {
        return Some(published.clone());
    }
    let at = (published.revision, zoom.to_bits(), rows.to_bits());
    if let Some((was, geometry)) = kept.borrow().as_ref()
        && *was == at
    {
        return Some(geometry.clone());
    }
    let mut geometry = (**published).clone();
    for anchor in &mut geometry.anchors {
        let rect = &mut anchor.rect;
        if rect.x >= 0.0 {
            (rect.x, rect.w) = (rect.x * kx, rect.w * kx);
        }
        if rect.y >= 0.0 {
            (rect.y, rect.h) = (rect.y * ky, rect.h * ky);
        }
    }
    geometry.size = (geometry.size.0 * kx, geometry.size.1 * ky);
    (geometry.visible.x, geometry.visible.y) = (scene.across, scene.down);
    if let Some(axis) = geometry.axes.first_mut() {
        axis.points = vec![(0.0, 0.0), (zoom, 1.0)];
    }
    let geometry = std::sync::Arc::new(geometry);
    *kept.borrow_mut() = Some((at, geometry.clone()));
    Some(geometry)
}

/// How long the view rests before what's drawn is published again, ms
/// (a wheel's notches come a tenth of a second or so apart).
const PUBLISH_REST_MS: u64 = 300;

/// How often, and how many times, it's looked whether a staff on screen
/// has been engraved, to publish its notes.
const STAVES_LOOK_MS: u64 = 250;
const STAVES_LOOKS: u32 = 20;

/// A panel row's hit areas, with what they were laid out from: its strip,
/// index, whose rows they are with its width and height, depth, whether it's
/// folded, and the look.
type RowTargets = (
    (Track, u32, (RowsFor, u32, u32), u32, bool, usize),
    std::sync::Arc<Vec<(String, kurbo::Rect)>>,
);

/// A number for `parts`.
fn key_of_parts(parts: impl std::hash::Hash) -> u64 {
    use std::hash::Hasher as _;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// The lanes the arrangement draws for `project`, as a new window's view
/// shows them (nothing selected, nothing folded), each item's waveform from
/// `peaks`: what a host that draws the arrangement by itself hands the
/// canvas (`arrangement-raw`: a window, vello and the canvas's painter, no
/// Dioxus or page). With the key and chord bands when `key_and_chords`.
#[must_use]
pub fn lanes_for(
    project: &ProjectState,
    look: &Look,
    peaks: &media::PeakStoreRef,
    key_and_chords: bool,
    (shut, with_lanes): (&[track::TrackId], &[track::TrackId]),
) -> arrangement_canvas::Lanes {
    let mut timeline = Timeline::default();
    timeline.view.folded = shut.to_vec();
    timeline.view.lanes_shown = with_lanes.to_vec();
    let view = timeline.view.clone();
    let strips = mixer_view_model::strips(project, Some(&timeline));
    let (tracks, depths) = mixer_view_model::visible(&strips, &view.folded);
    let derived = Derived::of(
        project,
        &timeline,
        look,
        &tracks,
        shut,
        1,
        &mut timeline_view_model::ItemsMemo::default(),
    );
    let env_lanes = timeline_view_model::envelope_lanes(project, None);
    let base_plan = plan_rows(
        &tracks,
        &env_lanes,
        (crate::tcp::row_height(look), 1.0),
        &take_lane_counts(project, &view),
    );
    let lane_bands: Vec<LaneBand> = timeline_view_model::lanes_shown(project, &view)
        .iter()
        .filter_map(|track| {
            let comping = timeline_view_model::folds::stack(project, &view.folded, *track);
            let lanes: Vec<comping::LaneId> = comping.lanes().iter().map(|lane| lane.id).collect();
            if lanes.is_empty() {
                return None;
            }
            let areas = comping
                .comp_to_edit()
                .map(|comp| {
                    comp.areas
                        .iter()
                        .filter_map(|area| {
                            Some((
                                lanes.iter().position(|lane| *lane == area.lane)?,
                                area.start,
                                area.end,
                                (area.fade_in, area.fade_out),
                            ))
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some((mixer_view_model::guid_of(mixer::StripId::Track(*track)), lanes, areas))
        })
        .collect();
    let row_w = panel_width(look);
    let band_count = bands(key_and_chords);
    let ruler = timeline_view_model::ruler(project);
    let bars_to = (derived.end * 2.0).max(600.0);
    // The tempo map's own bars: every tempo and meter change taken.
    let bar_starts: Vec<f64> = song_lanes::bar_starts(&project.tempo, bars_to);
    let heads = crate::canvas::Heads {
        rows: RowsFor::Mouse,
        depths: &depths,
        folded: &view.folded,
        renaming: None,
        width: row_w,
    };
    let below = crate::canvas::Below {
        folders: None,
        takes: &lane_bands,
        kinds: &kinds_by_guid(project, &view),
        envelopes: &env_lanes,
        lanes: &derived.lanes,
        roles: &derived.roles,
        hits: &derived.hits,
        strips: &derived.strips,
        selected_hits: None,
        fields: &derived.fields,
        tempo: derived.tempo,
        faces: &derived.faces,
        pictures: None,
        concert: view.concert,
    };
    let kept = std::cell::RefCell::new(None);
    let mut lanes = crate::canvas::lanes(
        look,
        &tracks,
        &heads,
        &base_plan,
        &derived.items,
        &derived.spans,
        &derived.previews,
        &below,
        Some((
            crate::canvas::Stores {
                store: peaks,
                media: None,
                scale: 1.0,
            },
            1,
        )),
        None,
        (
            derived.revision,
            &kept,
            &std::cell::RefCell::new(crate::canvas::ShownMemo::default()),
        ),
        None,
    );
    lanes.panel = f64::from(row_w);
    lanes.bar_beats = song_lanes::bar_beats(&project.tempo, &bar_starts);
    lanes.bars = bar_starts;
    (lanes.ruler, lanes.top) = (f64::from(RULER_H), f64::from(RULER_H + band_count * MARKER_BAND_H));
    let (regions, markers) = (
        timeline_view_model::regions(project, Some(&timeline)),
        timeline_view_model::markers(project, Some(&timeline)),
    );
    let song = (
        song_lanes::tempo_marks(project),
        song_lanes::key_marks(project),
        song_lanes::chord_marks(project),
    );
    let shown = crate::song_bands::song_bands(
        &regions,
        &markers,
        (&song.0, &song.1, &song.2),
        None,
        (key_and_chords, key_and_chords),
        &lanes.bars,
    );
    (lanes.bands, lanes.marks, lanes.drops) =
        timeline_lanes::bands::bands(look, &shown.shown(false), f64::from(RULER_H), f64::from(MARKER_BAND_H));
    let colour = |c: ::theme::look::Color| ::theme::pages::paint_of(c);
    lanes.colours = arrangement_canvas::Colours {
        play: colour(look.arrange.playhead),
        edit: colour(look.arrange.edit_cursor),
        selection: colour(look.arrange.selection),
    };
    lanes
}

/// What a host moves the view through ([`ArrangementView`]'s `driver`): a
/// view action, made as a scroll or a zoom makes it, and the view as drawn
/// now. Set once the view has rendered.
#[derive(Clone, Default)]
pub struct Driver(Rc<std::cell::RefCell<Option<DriverHands>>>, Rc<std::cell::RefCell<Option<Locate>>>);

/// The overview strip on this view: a leaf of its own, so the view moving
/// renders only its stretch.
#[component]
fn OverviewHere(
    project: ProjectProp,
    aim: arrangement_canvas::Aim,
    moved: ReadSignal<u64>,
    at: (f64, f64, f64),
    people: ReadSignal<Vec<timeline_view_model::people::Someone>>,
    playhead: ReadSignal<f32>,
    onask: EventHandler<arrangement_overview::Ask>,
) -> Element {
    // Where the canvas looks: moved with every scroll, before the document
    // hears; `at` is the view as last rendered (scroll, zoom, width).
    let shown = use_memo(use_reactive!(|at| {
        let _ = moved();
        let (scroll, zoom) = aim.get().map_or((at.0, at.1), |camera| (camera.scroll, camera.zoom));
        arrangement_overview::Stretch {
            from: scroll,
            to: scroll + at.2 / zoom.max(f64::EPSILON),
        }
    }));
    let drawn = use_memo(use_reactive!(|project| arrangement_overview::Drawn::of(&project.0)));
    let others = use_memo(move || {
        let elsewhere = |someone: &timeline_view_model::people::Someone| {
            let timeline::Range { start: from, end: to } = someone.looking?;
            Some(arrangement_overview::Elsewhere {
                key: someone.key.clone(),
                name: someone.name.clone(),
                initials: someone.initials.clone(),
                colour: ::theme::pages::person_color(someone.hue).css(),
                shown: arrangement_overview::Stretch { from, to },
            })
        };
        people
            .read()
            .iter()
            .filter(|someone| !someone.is_me)
            .filter_map(elsewhere)
            .collect::<Vec<_>>()
    });
    rsx! { arrangement_overview::Overview { drawn, shown, others, playhead, onask } }
}

/// What a [`Driver`] moves the view with, and reads it from.
type DriverHands = (Rc<dyn Fn(timeline::TimelineAction)>, Rc<dyn Fn() -> timeline::View>);

impl PartialEq for Driver {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Driver {
    #[must_use]
    pub fn new() -> Driver {
        Driver::default()
    }

    /// A file released in window coordinates, using the drawn scroll and lane bands.
    pub fn media_at(&self, x: f64, y: f64) -> Option<(gesture::PointerAt, Option<comping::LaneId>)> {
        self.1.borrow().as_ref()?(x, y)
    }

    /// Move the view by `action` (a scroll or a zoom); false before the view has rendered.
    pub fn moves(&self, action: timeline::TimelineAction) -> bool {
        let mover = self.0.borrow().as_ref().map(|(mover, _)| mover.clone());
        mover.is_some_and(|mover| {
            mover(action);
            true
        })
    }

    /// The view as drawn now.
    #[must_use]
    pub fn view(&self) -> Option<timeline::View> {
        let viewer = self.0.borrow().as_ref().map(|(_, viewer)| viewer.clone());
        viewer.map(|viewer| viewer())
    }
}

/// What [`Derived`] is made from (its project by [`ProjectState::same_as`]:
/// its items by whether they're the same list).
#[derive(Clone, Default)]
pub(crate) struct DerivedFrom {
    kinds: Vec<(track::TrackId, bool)>,
    open_takes: Vec<track::TrackId>,
    muted_folders: Vec<track::TrackId>,
    /// The project's parts it's made from, the rest as a new project's (a
    /// solo, a fader, a send: none of them).
    pub(crate) project: ProjectState,
    /// Each track's colour (presence's items are drawn in it).
    colours: Vec<(mixer::StripId, Option<u32>)>,
    shut: Vec<track::TrackId>,
    look: usize,
}

impl PartialEq for DerivedFrom {
    fn eq(&self, other: &DerivedFrom) -> bool {
        self.kinds == other.kinds
            && self.open_takes == other.open_takes
            && self.muted_folders == other.muted_folders
            && self.project.same_as(&other.project)
            && self.colours == other.colours
            && self.shut == other.shut
            && self.look == other.look
    }
}

/// What the arrangement makes of the project's items: every row of the
/// lanes, the previews drawn in them, where each is for presence, and where
/// the song ends. Shared by reference; made again only when what it's made
/// from changes (an edit, a fold, the look; never the selection).
#[derive(Clone)]
pub(crate) struct Derived {
    pub(crate) revision: u64,
    pub(crate) items: std::sync::Arc<Vec<Item>>,
    pub(crate) spans: crate::presence::Shared<Vec<timeline_view_model::folds::Span>>,
    pub(crate) previews: std::sync::Arc<HashMap<std::sync::Arc<str>, ItemPreview>>,
    pub(crate) placed: crate::presence::Shared<Vec<crate::presence::Placed>>,
    pub(crate) end: f64,
    /// Each track's take lanes, by its guid.
    pub(crate) lanes: std::sync::Arc<HashMap<String, crate::canvas::TrackLanes>>,
    /// Each track's drum, by its guid ([`crate::canvas::roles`]): every
    /// track's, those inside a shut folder too.
    pub(crate) roles: std::sync::Arc<HashMap<String, crate::canvas::FolderRole>>,
    /// Every edit group's hits where they play now, on their rows.
    pub(crate) strips: std::sync::Arc<Vec<timeline_view_model::hits::Strip>>,
    pub(crate) hits: std::sync::Arc<Vec<timeline_view_model::hits::HitMark>>,
    /// Each item's fields' serial, by its guid, and the tempo map's key:
    /// what the lanes keep each item's drawing by.
    pub(crate) fields: std::sync::Arc<HashMap<std::sync::Arc<str>, u64>>,
    pub(crate) tempo: u64,
    /// Each shut folder's serial ([`timeline_view_model::ItemsMemo::folder_serials`]).
    pub(crate) folders: std::sync::Arc<rustc_hash::FxHashMap<track::TrackId, u64>>,
    /// Each lighting item's face's key, by its guid ([`crate::canvas::Below::faces`]).
    pub(crate) faces: std::sync::Arc<HashMap<std::sync::Arc<str>, u64>>,
    /// The show lighting items' pictures are drawn from, and its key: the
    /// project's lighting parts. None without lighting items.
    pub(crate) show: Option<(std::sync::Arc<ProjectState>, u64)>,
    /// The song's chart's item (the MIDI item whose role is the chart).
    pub(crate) chart: Option<item::Item>,
}

impl Derived {
    pub(crate) fn of(
        project: &ProjectState,
        timeline: &Timeline,
        look: &Look,
        tracks: &[Track],
        shut: &[track::TrackId],
        revision: u64,
        memo: &mut timeline_view_model::ItemsMemo,
    ) -> Derived {
        let _span = tracing::info_span!("arrangement.derive", items = project.items.all().len()).entered();
        // Not what's selected: that's drawn over them (presence's
        // `selection.item`, this person's too), so picking an item never
        // makes 25,000 items again.
        let mut items = tracing::info_span!("arrangement.derive.rows").in_scope(|| memo.items(project, None));
        let (spans, folded) = tracing::info_span!("arrangement.derive.folds").in_scope(|| memo.folded(project, shut));
        items.extend(folded);
        let mut previews = tracing::info_span!("arrangement.derive.notes").in_scope(|| memo.note_previews(project));
        let lights = tracing::info_span!("arrangement.derive.lights").in_scope(|| memo.light_previews(project));
        // A lighting item's face draws from the show as well as its own
        // fields: keyed by what it shows, so a scene renamed or recoloured
        // in the library is drawn again.
        let faces: HashMap<std::sync::Arc<str>, u64> = lights
            .iter()
            .map(|(key, preview)| (key.as_str().into(), key_of_parts(format!("{preview:?}"))))
            .collect();
        previews.extend(lights.into_iter().map(|(key, preview)| (key.into(), preview)));
        let colours: HashMap<track::TrackId, ::theme::look::Color> = tracks
            .iter()
            .filter_map(|strip| match strip.id {
                mixer::StripId::Track(id) => Some((id, strip.color.map_or(look.tracks.none, |c| look.track(Some(painted::rgb(c)))))),
                mixer::StripId::Master(_) => None,
            })
            .collect();
        let kinds = timeline_view_model::kind_lanes::of(project, &timeline.view);
        let placing = tracing::info_span!("arrangement.derive.placed").entered();
        let mut placed: Vec<crate::presence::Placed> = project
            .items
            .all()
            .iter()
            .zip(&items)
            .zip(memo.gains_db())
            .map(|((item, row), gain)| crate::presence::Placed {
                id: item.id,
                track: item.track,
                start: item.position,
                end: item.end(),
                name: row.name.clone(),
                colour: colours.get(&item.track).copied().unwrap_or(look.tracks.none),
                gain: *gain,
                band: kinds
                    .get(&item.track)
                    .and_then(|kinds| timeline_view_model::kind_lanes::place(kinds, item)),
            })
            .collect();
        // By id: what presence finds a selected item by (`Lanes::item`).
        placed.sort_unstable_by_key(|placed| placed.id);
        drop(placing);
        let end = items
            .iter()
            .map(|it| it.position.as_seconds() + it.length.as_seconds())
            .fold(0.0, f64::max);
        let lanes = tracing::info_span!("arrangement.derive.lanes")
            .in_scope(|| std::sync::Arc::new(crate::canvas::track_lanes(project, shut, &timeline.view.lanes_shown, memo)));
        let roles = tracing::info_span!("arrangement.derive.roles").in_scope(|| std::sync::Arc::new(crate::canvas::roles(project)));
        let hits =
            tracing::info_span!("arrangement.derive.hits").in_scope(|| std::sync::Arc::new(timeline_view_model::hits::hit_marks(project)));
        let (fields, tempo) = (memo.serials(), key_of_parts(format!("{:?}", project.tempo)));
        let chart = memo.chart_item(project).cloned();
        let show = tracing::info_span!("arrangement.derive.show")
            .in_scope(|| lighting_show(project, &items, (&fields, tempo), memo.lighting_parts(project)));
        Derived {
            revision,
            items: std::sync::Arc::new(items),
            spans: crate::presence::Shared::new(spans),
            previews: std::sync::Arc::new(previews),
            placed: crate::presence::Shared::new(placed),
            end,
            lanes,
            roles,
            hits,
            strips: std::sync::Arc::new(timeline_view_model::hits::strips(project)),
            fields,
            tempo,
            folders: std::sync::Arc::new(memo.folder_serials()),
            faces: std::sync::Arc::new(faces),
            show,
            chart,
        }
    }
}

/// The parts of `project` a lighting item's picture is drawn from (every
/// lighting item, as they stack; the tracks they're on; the tempo map; the
/// fixtures, the patch, the show), the rest left out, and their key: each
/// lighting item's place and fields' serial (`rows`, `fields`), the tempo
/// map's key, the tracks, and `parts` (the fixtures', patch's and show's
/// key, [`timeline_view_model::ItemsMemo::lighting_parts`]). None without
/// lighting, video or image items. Tens of microseconds an edit on Out of the Black (its
/// items printed whole took 2 ms).
fn lighting_show(
    project: &ProjectState,
    rows: &[Item],
    (fields, tempo): (&HashMap<std::sync::Arc<str>, u64>, u64),
    parts: u64,
) -> Option<(std::sync::Arc<ProjectState>, u64)> {
    let lighting: Vec<_> = rows
        .iter()
        .filter(|row| &*row.kind == "lighting")
        .map(|row| {
            (
                &row.guid,
                &row.track_guid,
                row.position.as_seconds().to_bits(),
                row.length.as_seconds().to_bits(),
                row.offset.as_seconds().to_bits(),
                row.muted,
                fields.get(&*row.guid),
            )
        })
        .collect();
    let key = if lighting.is_empty() {
        // A video or an image is drawn from its own fields and its file.
        if !rows.iter().any(|row| matches!(&*row.kind, "video" | "image")) {
            return None;
        }
        0
    } else {
        let order: Vec<_> = project.tracks.all().iter().map(|track| track.id).collect();
        key_of_parts((lighting, format!("{order:?}"), tempo, parts))
    };
    let show = ProjectState {
        tracks: project.tracks.clone(),
        items: project.items.clone(),
        tempo: project.tempo.clone(),
        fixtures: project.fixtures.clone(),
        patch: project.patch.clone(),
        show: project.show.clone(),
        safety: project.safety.clone(),
        ..ProjectState::default()
    };
    Some((std::sync::Arc::new(show), key))
}

/// What the lanes' canvas was built from: built again when any of it changes.
#[derive(PartialEq)]
struct CanvasFrom {
    selected_hits: timeline_view_model::hits::Selection,
    regions: Vec<timeline_view_model::RegionRow>,
    markers: Vec<timeline_view_model::MarkerRow>,
    song: (Vec<song_lanes::TempoMark>, Vec<song_lanes::KeyMark>, Vec<song_lanes::ChordMark>),
    retyping: Option<song_lanes::Retyping>,
    key_and_chords: bool,
    spans: crate::presence::Shared<Vec<timeline_view_model::folds::Span>>,
    depths: Vec<u32>,
    folded: Vec<track::TrackId>,
    renaming: Option<(track::TrackId, String)>,
    panel: f32,
    rows: RowsFor,
    tracks: Vec<Track>,
    plan: Vec<(ArrangeRowKind, f32, f32)>,
    /// Which [`Derived`] the items and previews came from.
    derived: u64,
    look: usize,
    waves: u64,
    bars: Vec<f64>,
    beats: u32,
    rulers: timeline::Rulers,
    sample_rate: u32,
    top: f32,
    /// The take lanes shown and the envelope lanes: drawn on the rows.
    takes: Vec<LaneBand>,
    kinds: HashMap<String, Vec<String>>,
    envelopes: HashMap<String, Vec<EnvelopeLaneView>>,
    /// Transposing parts at concert pitch.
    concert: bool,
}

/// Where the view has moved to since the arrangement last rendered (a
/// scroll or a rows' zoom in progress moves the canvas first): read by the
/// leaves that must move with it on the same frame.
#[derive(Clone)]
pub(crate) struct LiveView {
    pub(crate) scrolled: std::rc::Rc<std::cell::Cell<(f64, f64)>>,
    pub(crate) rows_laid: std::rc::Rc<std::cell::Cell<f64>>,
    pub(crate) rows_moved: std::rc::Rc<std::cell::Cell<f64>>,
}

impl LiveView {
    /// Across and down, pixels.
    pub(crate) fn scrolled(&self) -> (f64, f64) {
        self.scrolled.get()
    }

    /// The rows' zoom they're laid out at.
    pub(crate) fn rows_laid(&self) -> f64 {
        self.rows_laid.get()
    }

    /// The rows' zoom shown now.
    pub(crate) fn rows_moved(&self) -> f64 {
        self.rows_moved.get()
    }
}

impl PartialEq for LiveView {
    fn eq(&self, other: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.scrolled, &other.scrolled)
            && std::rc::Rc::ptr_eq(&self.rows_laid, &other.rows_laid)
            && std::rc::Rc::ptr_eq(&self.rows_moved, &other.rows_moved)
    }
}

/// The track toolbar under the last track (its +): a leaf of its own that
/// renders again with every move of the view (`moved`), so it moves with
/// the rows on the same frame, never lagging over them until the view
/// rests. `rows_end` is where the rows end as laid out; out of sight once
/// scrolled up under the ruler (`header`) or past the bottom.
#[component]
fn BelowTracks(moved: ReadSignal<u64>, live: LiveView, header: f32, rows_end: f32, height: f32, width: f32, children: Element) -> Element {
    let _ = moved();
    let scale = (live.rows_moved.get() / live.rows_laid.get().max(f64::EPSILON)) as f32;
    let top = header + rows_end * scale - live.scrolled.get().1 as f32;
    let display = if top >= header && top < height { "flex" } else { "none" };
    rsx! {
        div {
            "data-tcp-toolbar": "",
            style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{BELOW_TRACKS_H}px; z-index:5; box-sizing:border-box; \
                    display:{display}; align-items:center; justify-content:center; gap:6px; padding:0 8px;",
            {children}
        }
    }
}

/// The look's tool profile over the window's own bindings: what the theme
/// ships, once its owner has said yes to it. A context the app provides.
#[derive(Clone, Copy, PartialEq)]
pub struct LookProfile(pub Signal<Option<::tool::Profile>>);

/// The geometry as drawn, made again each render, so never the same: what
/// it's drawn from is the scene's as much as its own.
#[derive(Clone)]
struct Drawn(DrawnGeometry);

impl PartialEq for Drawn {
    fn eq(&self, _: &Self) -> bool {
        false
    }
}

/// The multi-tool's zones over the envelope lanes, clipped to them: a leaf
/// of its own, moving with the lanes on the same frame (`moved`). Drawn
/// only: the lanes' surface takes every press.
#[component]
fn ZoneMarks(
    moved: ReadSignal<u64>,
    live: LiveView,
    tools: tool_host::Shared<timeline_view_model::tools::Act>,
    geometry: Drawn,
    left: f32,
    top: f32,
) -> Element {
    let _ = moved();
    let (across, down) = live.scrolled.get();
    let mut marks = geometry.0().map_or_else(Vec::new, |geometry| tools.0.borrow().marks(&geometry));
    for (_, mark) in &mut marks {
        mark.hit = None;
        (mark.rect.x, mark.rect.y) = (mark.rect.x - across, mark.rect.y - down);
    }
    rsx! {
        div {
            style: "position:absolute; left:{left}px; top:{top}px; right:0; bottom:0; overflow:hidden; pointer-events:none; z-index:5;",
            tool_host::Marks { marks }
        }
    }
}

/// Where the tracks held would land, drawn over a panel with no lanes: the
/// canvas's own line (`crate::presence`), in the panel. A leaf of its own,
/// as the finger moves; it goes with the rows as they scroll (`moved`).
#[component]
fn DropLine(
    mine: ReadSignal<Option<timeline::Gesture>>,
    moved: ReadSignal<u64>,
    live: LiveView,
    me: timeline_view_model::people::Someone,
    lanes: crate::presence::Lanes,
    width: f32,
) -> Element {
    let look = use_look();
    let _ = moved();
    let gesture = mine().filter(|gesture| matches!(gesture, timeline::Gesture::Tracks { .. }));
    if gesture.is_none() {
        return rsx! {};
    }
    let me = timeline_view_model::people::Someone { gesture, ..me };
    let shown = crate::presence::shown(&look, &lanes, &me);
    let Some(over) = shown.into_iter().find(|shown| shown.kind == "drop").map(|shown| shown.over) else {
        return rsx! {};
    };
    let drawn = painted::draw(&look, over.page, (width, over.height as f32), &over.values, "drop");
    rsx! {
        div { "data-drop-line": "", {picture(&drawn, 0.0, (over.top - live.scrolled.get().1) as f32)} }
    }
}

/// The strips' meters, copied to the canvas's heads: a leaf of its own,
/// so a meter moving renders nothing else, and no element. Each level is
/// scaled as the mixer's meters are (`level-scale`).
#[component]
fn MeterCopy(levels: arrangement_canvas::Levels, strips: Vec<String>) -> Element {
    let meters = use_meters();
    let scaled = |level: f32| (level_scale::meter_norm(20.0 * f64::from(level.max(1e-6)).log10()) as f32).clamp(0.0, 1.0);
    for strip in &strips {
        let now = meters.signal(strip)();
        levels.set(strip, (scaled(now.peak_left), scaled(now.peak_right)));
    }
    rsx! {}
}

/// The control an envelope lane's row is of.
fn control_of(
    row: &ArrangeRowKind,
    tracks: &[Track],
    lanes: &HashMap<String, Vec<EnvelopeLaneView>>,
    song: &ProjectState,
) -> Option<parameters::Address> {
    let ArrangeRowKind::EnvelopeLane { track, lane } = row else {
        return None;
    };
    let id = lanes.get(&tracks[*track].guid)?.get(*lane)?.id;
    Some(song.automation.get(id)?.target.clone())
}

/// A control's address, and its lane's top and height on the canvas.
type RideRow = (parameters::Address, f32, f32);

/// The rides being written, copied to the canvas over their lanes: a leaf of
/// its own, so a hand moving renders nothing else.
#[component]
fn RideFeed(riding: ReadSignal<timeline_view_model::riding::Riding>, rows: Vec<RideRow>, overlay: arrangement_canvas::Overlay) -> Element {
    let lines = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(HashMap::<_, timeline_view_model::riding::Line>::new())));
    let riding = riding.read();
    let mut lines = lines.borrow_mut();
    lines.retain(|address, _| rows.iter().any(|(ridden, ..)| ridden == address));
    let rides = rows.iter().filter_map(|(address, top, height)| {
        let line = lines.entry(address.clone()).or_default();
        let held = riding.line(address, line)?;
        Some(arrangement_canvas::Ride {
            top: f64::from(*top),
            height: f64::from(*height),
            points: line.points.clone(),
            held,
        })
    });
    overlay.ride(rides.collect());
    rsx! {}
}

/// The track panel's volume and pan where their envelopes play them, copied
/// to its heads: a leaf of its own. In steps a knob can show, so a slow ride
/// draws a head again only when it looks different.
#[component]
fn KnobFeed(rides: ReadSignal<Vec<mixer_view_model::rides::Ride>>, levels: arrangement_canvas::Levels) -> Element {
    use arrangement_canvas::Knob;
    let step = |value: f64| (value * 200.0).round() / 200.0;
    let mut knobs = HashMap::<String, Vec<Knob>>::new();
    for ride in rides.read().iter() {
        let (id, drag) = ride.on;
        let knob = match drag {
            mixer_view_model::hit::Drag::Volume => {
                let fader = step(mixer_view_model::fader::fader_position(ride.value));
                let gain = mixer_view_model::fader::gain(fader);
                Knob::Volume { gain, fader }
            }
            mixer_view_model::hit::Drag::Pan => Knob::Pan(step(ride.value.clamp(-1.0, 1.0))),
            _ => continue,
        };
        knobs.entry(mixer_view_model::guid_of(id)).or_default().push(knob);
    }
    levels.play(knobs);
    rsx! {}
}

/// The transport's position, told to the canvas's play cursor: a leaf of
/// its own, so the playhead moving renders nothing else, and no element.
#[component]
fn PlayFeed(position: ReadSignal<f32>, playing: Option<ReadSignal<bool>>, play: arrangement_canvas::Play, jumps: Signal<u64>) -> Element {
    // After the render: a jump bumps `jumps`, which the canvas reads.
    use_effect(move || {
        let (at, now) = (f64::from(position()), web_time::Instant::now());
        let jumped = match playing {
            Some(playing) => play.report_playing(at, playing(), now),
            None => {
                let before = play.jumps().0;
                play.report(at, now);
                play.jumps().0 != before
            }
        };
        if jumped {
            let mut jumps = jumps;
            jumps += 1;
        }
    });
    rsx! {}
}

#[cfg(test)]
mod drawn_tests {
    use super::*;
    use ::tool::{Along, Anchor, Axis, Geometry, Rect};

    fn published() -> std::sync::Arc<Geometry> {
        let rect = |x, y, w, h| Rect { x, y, w, h };
        std::sync::Arc::new(Geometry {
            view: "arrangement".into(),
            revision: 3,
            size: (2_000.0, 600.0),
            visible: rect(0.0, 0.0, 1_000.0, 500.0),
            anchors: vec![
                Anchor::new("item:1", "item", rect(100.0, 60.0, 50.0, 57.0)),
                Anchor::new("tcp:1", "tcp-row", rect(-300.0, 60.0, 300.0, 60.0)),
                Anchor::new("bar:2", "bar", rect(200.0, -40.0, 200.0, 26.0)),
            ],
            axes: vec![Axis {
                along: Along::X,
                unit: "seconds".into(),
                points: vec![(0.0, 0.0), (100.0, 1.0)],
            }],
        })
    }

    #[test]
    fn the_geometry_is_read_at_the_zoom_and_rows_drawn_now_until_the_next_publish() {
        let kept = std::cell::RefCell::new(None);
        let mut scene = timeline_view_model::tools::Scene::default();
        scene.timeline.view.zoom = 100.0;
        scene.rows = 1.0;
        let same = as_drawn(&published(), &scene, 1.0, &kept).unwrap();
        assert_eq!(same.anchors, published().anchors, "drawn as published: as it is");
        // Zoomed in twice and the rows half again as tall, scrolled 400 px, before the render.
        scene.timeline.view.zoom = 200.0;
        scene.rows = 1.5;
        scene.across = 400.0;
        let drawn = as_drawn(&published(), &scene, 1.0, &kept).unwrap();
        let rect = |id: &str| drawn.get(id).unwrap().rect;
        assert_eq!(
            (rect("item:1").x, rect("item:1").w, rect("item:1").y, rect("item:1").h),
            (200.0, 100.0, 90.0, 85.5),
            "the item where it's drawn: 2 s at 200 px a second"
        );
        assert_eq!(
            (rect("tcp:1").x, rect("tcp:1").y),
            (-300.0, 90.0),
            "the panel row: down with its row, never across"
        );
        assert_eq!(
            (rect("bar:2").x, rect("bar:2").y),
            (400.0, -40.0),
            "the ruler's bar: across with time, never down"
        );
        assert_eq!((drawn.visible.x, drawn.axes[0].points[1].0), (400.0, 200.0));
    }
}

/// Preserve the recording order even when a folder contains several
/// disjoint clips from one pass. Ordinary track lanes keep their full stack.
fn visible_lanes(
    track: track::TrackId,
    stack: &comping::Comping,
    spans: &[timeline_view_model::folds::Span],
    window: Option<(f64, f64)>,
) -> Vec<comping::LaneId> {
    let mut order: Vec<_> = stack.lanes().iter().map(|lane| lane.id).collect();
    if let Some((left, right)) = window
        && right > left
    {
        let mut folder = false;
        let mut visible = std::collections::HashSet::new();
        for span in spans.iter().filter(|span| span.folder == track) {
            if let Some(lane) = span.lane {
                folder = true;
                if span.start < right && span.end > left {
                    visible.insert(lane);
                }
            }
        }
        if folder {
            order.retain(|lane| visible.contains(lane));
        }
    }
    order
}

#[test]
fn shut_stack_keeps_pass_ids_across_empty_rows_and_splits() {
    use comping::{CompingAction, Lane, LaneId};
    let mut stack = comping::Comping::default();
    for id in [7, 12, 21] {
        stack = stack
            .apply(&CompingAction::AddLane {
                lane: Lane::new(LaneId(id), id.to_string()),
                at: None,
            })
            .unwrap();
    }
    let folder = track::TrackId(4);
    let clip = |n, start, end| timeline_view_model::folds::Span {
        folder,
        lane: Some(LaneId(n)),
        start,
        end,
        items: Vec::new(),
    };
    let clips = [clip(7, 0., 1.), clip(12, 1., 3.), clip(21, 3., 4.), clip(7, 2., 3.)];
    let rows = |start, end| visible_lanes(folder, &stack, &clips, Some((start, end)));
    assert_eq!(rows(1., 2.), [LaneId(12)]);
    assert_eq!(rows(1., 3.), [LaneId(7), LaneId(12)]);
    assert!(rows(4., 5.).is_empty());
    assert_eq!(visible_lanes(track::TrackId(5), &stack, &clips, Some((4., 5.))).len(), 3);
}

/// Let a phone keep space below the last folder after its children go.
fn folder_scroll(phone: bool, total: f32, height: f32, top: f64, shift: f64) -> (f32, f64) {
    let wanted = (top + shift).max(0.);
    let extent = if phone {
        total.max((wanted as f32).min((total - 44.).max(0.)) + height)
    } else {
        total
    };
    (extent, wanted.min(f64::from((extent - height).max(0.))))
}

#[test]
fn finger_folder_scroll_keeps_the_held_lane_and_the_last_folder_in_place() {
    assert_eq!(folder_scroll(true, 800., 400., 170., -90.).1, 80.);
    assert_eq!(folder_scroll(true, 900., 400., 80., 90.).1, 170.);
    assert_eq!(folder_scroll(true, 300., 400., 170., 0.).1, 170.);
    assert_eq!(folder_scroll(false, 300., 400., 170., 0.).1, 0.);
}
