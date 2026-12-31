//! The arrangement's gestures as tools on the one tool interface (`tool`,
//! #1138): each reads where the pointer is from the geometry the view
//! publishes, keeps its gesture's maths in [`crate::drag`], previews what
//! letting go would do, and commits it as one step.
//!
//! - [`Drag`] is the lanes' drag: a marquee, time, a razor area, a razor
//!   area moved or copied, an item moved, copied, trimmed, faded or
//!   slipped, a comp swiped; which one, by where it starts and the keys
//!   held, as the bindings say. A press let go where it began is a click:
//!   the item under it selected (Ctrl adds it), or nothing on empty lane.
//! - [`profile`] is the default tool profile, made from the bindings: the
//!   anchor kinds each place is (a razor area, a fade handle, a take lane,
//!   an item's edge, an item, a lane), in the bindings' priority order.
//!
//! What the tools read besides the geometry (the project, this person's
//! timeline, the zoom, the bindings) is the [`Scene`] the view keeps up to
//! date; what the one holding the pointer is in the middle of goes back
//! there, for the view to draw and send as presence.

mod marks;
pub use marks::Target;
pub(crate) use marks::next as next_mark;
use std::cell::RefCell;
use std::rc::Rc;

use project::ProjectState;
use timeline::{Gesture, Timeline};
use tool::{Along, Geometry, Input, Mark, Out, Pick, Point, Profile, Tool};
use track::TrackId;

use crate::Edit;
use crate::bindings::{Bindings, Held, Place};
use crate::drag::{self, Grab};
use crate::gesture::PointerAt;

/// What the arrangement's tools ask of it: an edit, or the rows' height
/// multiplied by a factor (the view's own, never a document's). A drag
/// that moves the view itself (a pan, a zoom) previews [`Act::View`] and
/// [`Act::RowsTo`], which the view applies as they come: the preview is
/// the view moving.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Release after any static edit has reached the engine.
    ReleaseKnob,
    Locked(mixer::StripId),
    Menu {
        target: Target,
        at: Point,
        rename: bool,
    },
    MarkDraft(marker::MarkerAction),
    TempoDraft(Point, String),
    Edit(Edit),
    Rows(f32),
    /// A change to this person's view (its zoom, its scroll), or what a
    /// ruler drag marks as it goes (the loop range, the selection), applied
    /// live.
    View(Edit),
    /// The rows' height set to this multiple of the theme's, applied live.
    RowsTo(f32),
    /// An envelope lane as the drag on it would leave it, drawn live.
    Draft(Box<crate::envelope::Draft>),
    /// A new track made in the panel: the window's, which selects it.
    NewTrack(crate::gesture::NewTrack),
    /// Start typing this track's name (the view's own, never sent).
    Rename(TrackId),
    /// Start typing on a band under the ruler (a tempo, a meter, a key, a
    /// chord: the view's own until it's done).
    Retype(crate::song_lanes::Retyping),
    /// This armed track's input list, open under its input `field` (the
    /// row's `@input`, in the tools' coordinates), or shut if it's open
    /// (the view's own).
    ChooseInput {
        track: TrackId,
        field: tool::Rect,
    },
    /// The effects this track can be given, listed under its FX button
    /// (`field`, in the tools' coordinates): it has none to open.
    AddEffect {
        track: TrackId,
        field: tool::Rect,
    },
    /// What was double-clicked, opened in its editor (the window's).
    Open(Opens),
    /// An action by name, as a tool of yours asks for it (`live`: a
    /// preview's, applied as it comes; else part of a commit).
    Call {
        call: action_call::Call,
        live: bool,
    },
}

/// What a double-click opens in an editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens {
    Effects(TrackId),
    Item(item::ItemId),
    /// A folder: what's on the tracks inside it, together.
    Folder(TrackId),
}

impl Act {
    /// Whether the view applies it from a preview, as it comes.
    #[must_use]
    pub fn is_live(&self) -> bool {
        matches!(
            self,
            Act::View(_) | Act::RowsTo(_) | Act::Draft(_) | Act::MarkDraft(_) | Act::TempoDraft(..) | Act::Call { live: true, .. }
        )
    }
}

impl From<Edit> for Act {
    fn from(edit: Edit) -> Act {
        Act::Edit(edit)
    }
}

fn acts(edits: Vec<Edit>) -> Vec<Act> {
    edits.into_iter().map(Act::Edit).collect()
}

/// What the tools read, kept up to date by the view, and what the one
/// holding the pointer is in the middle of.
/// Where a zoom of the time holds still (REAPER's "Horizontal zoom
/// center"): the time under the pointer unless chosen otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ZoomCenter {
    #[default]
    Pointer,
    EditCursor,
    ViewCenter,
}

/// Where a zoom of the rows' height holds still (REAPER's "Vertical zoom
/// center"): the row under the pointer unless chosen otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RowsCenter {
    #[default]
    UnderPointer,
    ViewCenter,
    Top,
}

impl RowsCenter {
    /// Where on the lanes (px down from their top on screen) a rows' zoom
    /// holds still: `pointer` px down for the pointer's, of `height` px.
    #[must_use]
    pub fn anchor(self, pointer: f64, height: f64) -> f64 {
        match self {
            RowsCenter::UnderPointer => pointer.max(0.0),
            RowsCenter::ViewCenter => (height / 2.0).max(0.0),
            RowsCenter::Top => 0.0,
        }
    }
}

/// How the arrangement zooms: what each zoom holds still, and whether a
/// drag held at the lanes' edge zooms out (off: it pans).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Zooming {
    pub time: ZoomCenter,
    pub rows: RowsCenter,
    pub drag: crate::edge::DragZoom,
}

/// What runs an action a tool of yours asks for by name ([`Act::Call`]):
/// the window's (`live`: a preview's). A context the app provides; none:
/// such calls go nowhere.
#[derive(Clone)]
pub struct Calls(pub std::rc::Rc<dyn Fn(action_call::Call, bool)>);

/// Makes the tools of yours the arrangement adds to its own (fresh each
/// time, `tool_script`), `.0` moving on when they change. A context the
/// app provides; none: none of yours.
#[derive(Clone)]
pub struct YourTools(pub std::rc::Rc<std::cell::RefCell<(u64, MakeTools)>>);

/// What makes a fresh set of tools of yours ([`YourTools`]).
pub type MakeTools = std::rc::Rc<dyn Fn() -> Vec<Box<dyn Tool<Action = Act>>>>;

/// The window's zooming, shared with whoever changes it (Settings): read at
/// each turn of the wheel. A context the app provides; none is the default.
#[derive(Debug, Clone, Default)]
pub struct ZoomingCell(pub std::rc::Rc<std::cell::Cell<Zooming>>);
/// A hand on track controls, independent of sends-on-faders in the mixer.
pub type HeldControls = Vec<(mixer::StripId, mixer_view_model::hit::Drag, f64)>;

#[derive(Clone)]
pub struct PanelWriter {
    pub playing: Rc<dyn Fn() -> Vec<mixer_view_model::rides::Ride>>,
    /// None releases the hand. Return the strips being automated.
    pub touch: Rc<dyn Fn(Option<HeldControls>) -> Vec<mixer::StripId>>,
}

impl std::fmt::Debug for PanelWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("PanelWriter")
    }
}

#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub writer: Option<PanelWriter>,
    /// The visible positions, independent of values sent to the writer.
    pub knobs: Rc<RefCell<Option<HeldControls>>>,
    pub project: ProjectState,
    /// Already mapped to project time by the arrangement's hit overlay.
    pub hits: std::sync::Arc<Vec<crate::hits::HitMark>>,
    pub timeline: Timeline,
    pub pixels_per_second: f64,
    pub bindings: Bindings,
    /// Where the gesture under way would land if let go now: presence.
    pub gesture: Option<Gesture>,
    /// The tool the press under way took up: presence.
    pub holding: Option<timeline::Tool>,
    /// The original press, even before the first move draws a preview.
    pub grab: Option<Grab>,
    /// The cursor it shows, when its tool's own isn't right.
    pub cursor: Option<&'static str>,
    /// Every item the drag under way takes along, the one held first, as
    /// letting go would leave them: this window's own, drawn as they go.
    pub landings: Vec<drag::land::Landing>,
    /// How far the lanes are scrolled across, pixels (the surface's own,
    /// which can be ahead of the view's state), and the view's height.
    pub across: f64,
    pub page_px: f64,
    /// How far the lanes are scrolled down, pixels (as `across`), the
    /// lanes' width, and the rows' height as a multiple of the theme's (0
    /// is 1).
    pub down: f64,
    pub lanes_px: f64,
    pub rows: f32,
    /// What a zoom holds still.
    pub zooming: Zooming,
    /// The items in someone else's hand, and this person's key among them.
    pub in_hand: Vec<crate::people::InHand>,
    pub me: String,
    /// Whose hand the item just dragged was in: not dragged here, and said
    /// once.
    pub refused: Option<crate::people::InHand>,
    /// Whether the multi-tool's zones are on ([`crate::multi`]).
    pub multi_tool: bool,
}

impl Scene {
    /// Where a point in the lanes is on the screen, from the lanes' left
    /// and the first lane's top: what doesn't move as the view scrolls.
    /// The track panel (x negative) and the ruler and bands above the lanes
    /// (y negative) are placed unscrolled in the geometry, so a point there
    /// is already on the screen: a drag that crosses into them carries on
    /// smoothly rather than jumping by the scroll.
    fn on_screen(&self, at: Point) -> Point {
        Point {
            x: if at.x < 0.0 { at.x } else { at.x - self.across },
            y: if at.y < 0.0 { at.y } else { at.y - self.down },
        }
    }

    fn rows(&self) -> f32 {
        if self.rows > 0.0 { self.rows } else { 1.0 }
    }
}

/// The scene, shared by the view and its tools.
pub type SceneRef = Rc<RefCell<Scene>>;

/// A press's keys, as the bindings read them: Cmd is Ctrl (macOS).
#[must_use]
pub fn held(held: tool::Held) -> Held {
    Held {
        ctrl: held.ctrl || held.meta,
        shift: held.shift,
        alt: held.alt,
    }
}

/// Where `at` is in the lanes: its time, the track whose lane it's over and
/// how far down it; and the take lane it's over, when its track's show.
#[must_use]
pub fn pointer_at(geometry: &Geometry, at: Point) -> (PointerAt, Option<comping::LaneId>) {
    let seconds = geometry.to_unit(Along::X, "seconds", at.x).unwrap_or(0.0).max(0.0);
    let under = geometry.at(at);
    let lane = under.iter().find(|anchor| anchor.kind == "lane");
    let track = lane.map(|lane| TrackId(lane.num("track") as u64));
    let across = lane.map_or(0.0, |lane| ((at.y - lane.rect.y) / lane.rect.h.max(f64::EPSILON)).clamp(0.0, 1.0));
    let take = under
        .iter()
        .find(|anchor| anchor.kind == "take-lane")
        .map(|anchor| comping::LaneId(anchor.num("lane") as u64));
    (PointerAt { seconds, track, across }, take)
}

/// The kinds of anchor a place is, in the published geometry.
#[must_use]
pub fn kinds(place: Place) -> &'static [&'static str] {
    match place {
        Place::RazorArea => &["razor"],
        Place::FadeHandle => &["item@fade-in", "item@fade-out"],
        Place::TakeLane => &["take-lane"],
        Place::ItemEdge => &["item@start", "item@end"],
        Place::Item => &["item"],
        Place::EmptyLane => &["lane"],
        Place::Fade => &["item@fade-in-area", "item@fade-out-area"],
        Place::GainLine => &["item@gain"],
        Place::Crossfade => &["item@crossfade"],
        Place::Boundary => &["item@boundary"],
    }
}

/// The places, most particular first: the priority a drag's start is
/// judged in ([`drag::press`]'s).
const PRIORITY: [Place; 10] = [
    Place::RazorArea,
    Place::FadeHandle,
    Place::Crossfade,
    Place::Boundary,
    Place::GainLine,
    Place::TakeLane,
    Place::ItemEdge,
    Place::Fade,
    Place::Item,
    Place::EmptyLane,
];

/// The lanes' drag's id.
pub const DRAG: &str = "fts.drag";

/// The default profile, from `bindings`: each binding's place as the
/// anchor kinds it is, the drag tool, in priority order.
#[must_use]
pub fn profile(bindings: &Bindings) -> Profile {
    let tool_held = |held: Held| tool::Held {
        ctrl: held.ctrl,
        shift: held.shift,
        alt: held.alt,
        meta: false,
    };
    let drag_from = |place: Place, held: Held, tool: String| {
        kinds(place).iter().map(move |kind| Pick {
            over: (*kind).to_owned(),
            held: Some(tool_held(held)),
            on: tool::Trigger::press(tool::Button::Left, 1),
            tool: tool.clone(),
        })
    };
    let mut picks: Vec<_> = PRIORITY
        .iter()
        .flat_map(|place| {
            // A tool of yours on a place's keys, then the drag's.
            let yours = bindings
                .yours
                .iter()
                .filter(move |(at, ..)| at == place)
                .flat_map(move |(at, held, tool)| drag_from(*at, *held, tool.clone()));
            let drags = bindings
                .drags
                .iter()
                .filter(move |binding| binding.place == *place)
                .flat_map(move |binding| {
                    drag_from(
                        binding.place,
                        binding.held,
                        if binding.place == Place::EmptyLane && bindings.gesture("empty_lane", binding.held) == Some("drag.zoom") {
                            ZOOM.to_owned()
                        } else {
                            DRAG.to_owned()
                        },
                    )
                });
            // A click may have no drag for the same modifiers.
            let clicks = bindings
                .gestures
                .iter()
                .filter(move |b| {
                    matches!(
                        (place, b.place.as_str()),
                        (Place::EmptyLane, "empty_lane.click") | (Place::Item, "item.click")
                    )
                })
                .flat_map(move |b| drag_from(*place, Held::of(b.held), DRAG.to_owned()));
            yours.chain(drags).chain(clicks)
        })
        // The ruler, an envelope lane's foot and the lane, whatever keys are held.
        .chain([
            Pick {
                over: "ruler".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 1),
                tool: RULER.to_owned(),
            },
            Pick {
                over: "tcp-row@number".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 1),
                tool: REORDER.to_owned(),
            },
            // The track panel's controls, then its rows; the panel under them.
            Pick {
                over: "tcp-row@name".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: PANEL.to_owned(),
            },
        ])
        .chain(PANEL_CONTROLS.iter().map(|control| Pick {
            over: format!("tcp-row@{control}"),
            held: None,
            on: tool::Trigger::press(tool::Button::Left, 1),
            tool: PANEL.to_owned(),
        }))
        // A knob double-clicked: reset (as every value control).
        .chain(["volume", "pan"].iter().map(|knob| Pick {
            over: format!("tcp-row@{knob}"),
            held: None,
            on: tool::Trigger::press(tool::Button::Left, 2),
            tool: PANEL.to_owned(),
        }))
        .chain([
            Pick {
                over: "tcp-row".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 1),
                tool: PANEL.to_owned(),
            },
            // Double-clicked, a folder or an item opens in its editor.
            Pick {
                over: "tcp-row".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: PANEL.to_owned(),
            },
            // The gain line double-clicked: 0 dB, before the item opens.
            Pick {
                over: "item@gain".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: DRAG.to_owned(),
            },
            Pick {
                over: "item".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: OPEN.to_owned(),
            },
            Pick {
                over: "lane".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: OPEN.to_owned(),
            },
            Pick {
                over: "tcp-empty".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: PANEL.to_owned(),
            },
            Pick {
                over: "tcp-row".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Right, 1),
                tool: PANEL.to_owned(),
            },
            Pick {
                over: "band".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Right, 1),
                tool: BANDS.to_owned(),
            },
            // The bands under the ruler, a click or a double-click.
            Pick {
                over: "band".into(),
                held: None,
                on: tool::Trigger::Press {
                    button: tool::Button::Left,
                    clicks: None,
                },
                tool: BANDS.to_owned(),
            },
            Pick {
                over: "envelope-lane@foot".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 1),
                tool: LANE_HEIGHT.to_owned(),
            },
            Pick {
                over: "envelope-head".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 1),
                tool: ENVELOPE.to_owned(),
            },
            Pick {
                over: "envelope-lane".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 1),
                tool: ENVELOPE.to_owned(),
            },
            Pick {
                over: "envelope-lane".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Left, 2),
                tool: ENVELOPE.to_owned(),
            },
            Pick {
                over: "envelope-lane".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Right, 1),
                tool: ENVELOPE.to_owned(),
            },
            // The right button on a clip, or on a lane with none under it.
            Pick {
                over: "item".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Right, 1),
                tool: CLIPS.to_owned(),
            },
            Pick {
                over: "lane".into(),
                held: None,
                on: tool::Trigger::press(tool::Button::Right, 1),
                tool: CLIPS.to_owned(),
            },
            // The middle button pans, wherever in the lanes it's pressed.
            Pick {
                over: "lane".into(),
                held: None,
                on: tool::Trigger::Press {
                    button: tool::Button::Middle,
                    clicks: None,
                },
                tool: PAN.to_owned(),
            },
            Pick {
                over: "envelope-lane".into(),
                held: None,
                on: tool::Trigger::Press {
                    button: tool::Button::Middle,
                    clicks: None,
                },
                tool: PAN.to_owned(),
            },
        ])
        .collect();
    // A Shift-drag on a dot wins over the gain line and clip body.
    // Keep razor areas, fades and shared edges ahead of both.
    let before_clip = picks
        .iter()
        .position(|p| matches!(p.over.as_str(), "item@gain" | "item"))
        .unwrap_or(picks.len());
    picks.insert(
        before_clip,
        Pick {
            over: "media-envelope@point".into(),
            held: Some(tool::Held {
                shift: true,
                ..Default::default()
            }),
            on: tool::Trigger::Press {
                button: tool::Button::Left,
                clicks: None,
            },
            tool: ENVELOPE.to_owned(),
        },
    );
    Profile {
        name: "default".into(),
        picks,
    }
}

/// The item an item anchor (or one of its hit areas) is of.
fn item_of_anchor(anchor: &tool::Anchor) -> Option<item::ItemId> {
    let id = if anchor.kind.contains('@') {
        anchor.parent.as_deref()?
    } else {
        anchor.id.as_str()
    };
    id.strip_prefix("item:").and_then(crate::item_of)
}

/// A target can straddle the edge or lie entirely inside the item.
pub fn edge_margin(item: &tool::Anchor, target: &tool::Anchor) -> f64 {
    let x = item.rect.x + if target.kind == "item@end" { item.rect.w } else { 0. };
    (x - target.rect.x).abs().max((target.rect.x + target.rect.w - x).abs())
}

fn press_margin(geometry: &Geometry, under: &[&tool::Anchor], matches: impl Fn(&tool::Anchor) -> bool) -> f64 {
    under
        .iter()
        .find_map(|target| {
            if !matches!(target.kind.as_str(), "item@start" | "item@end") {
                return None;
            }
            let id = target.parent.as_deref()?;
            if !matches(target) {
                return None;
            }
            Some(edge_margin(geometry.get(id)?, target))
        })
        .unwrap_or(drag::EDGE_PX)
}

/// What a press at `at` with `keys` takes hold of, by where the pack's hit
/// areas say it is (an item's edge, its fade handle, as wide as the pack
/// declares them, a margin outside the item included), the bindings
/// choosing what a drag from there does; [`drag::grab`] builds it.
fn taken(scene: &Scene, geometry: &Geometry, at: Point, keys: Held) -> Option<Grab> {
    let (pointer, take) = pointer_at(geometry, at);
    let track = pointer.track?;
    let under = geometry.at(at);
    let lanes = drag::lanes::TakeLanes::of(&scene.project, &scene.timeline);
    let near_for = |item: item::ItemId| {
        press_margin(geometry, &under, |target| item_of_anchor(target) == Some(item)) / scene.pixels_per_second.max(f64::EPSILON)
    };
    let here = |item: item::ItemId| {
        let near = near_for(item);
        scene.project.items.get(item).is_some_and(|item| {
            lanes.under(
                item,
                take,
                timeline::Range {
                    start: pointer.seconds - near,
                    end: pointer.seconds + near,
                },
            )
        })
    };
    let body = item_under(scene, geometry, at).and_then(item_of_anchor);
    // A muted print under the clip pressed has no edges there to take.
    let muted = |item: item::ItemId| scene.project.items.get(item).is_some_and(|item| item.muted);
    let buried = |item: item::ItemId| muted(item) && body.is_some_and(|body| !muted(body));
    let wide = |id: item::ItemId| scene.project.items.get(id).is_some_and(|item| drag::has_edges(item, near_for(id)));
    let first = |kinds: &[(&str, drag::ItemEdge)]| {
        under.iter().find_map(|anchor| {
            let edge = kinds.iter().find(|(kind, _)| anchor.kind == *kind)?.1;
            item_of_anchor(anchor)
                .filter(|item| here(*item) && !buried(*item) && wide(*item))
                .map(|item| (item, edge))
        })
    };
    let fade = first(&[("item@fade-in", drag::ItemEdge::Start), ("item@fade-out", drag::ItemEdge::End)]);
    let edge = first(&[("item@start", drag::ItemEdge::Start), ("item@end", drag::ItemEdge::End)]);
    let hit = fade.map(|(item, _)| item).or(edge.map(|(item, _)| item)).or(body);
    let on_hit = |kind: &str| under.iter().any(|anchor| anchor.kind == kind && item_of_anchor(anchor) == hit);
    let near = hit.map_or(0., near_for);
    let item = hit.and_then(|item| scene.project.items.get(item));
    let here = drag::Under {
        item,
        edge: edge.map(|(_, edge)| edge),
        fade: fade.map(|(_, edge)| edge),
        faded: item.and_then(|item| drag::fade_over(item, pointer.seconds)),
        join: item.and_then(|item| drag::joins::at(&scene.project, item, pointer.seconds, near)),
        gain: edge.is_none() && on_hit("item@gain"),
        across: hit.and_then(|item| down_box(geometry, item, at)).unwrap_or(pointer.across),
        swipe: take.map(|lane| (track, drag::swipe_comp(&scene.project, track), lane)),
        razor: under.iter().any(|anchor| anchor.kind == "razor"),
    };
    drag::grab(here.does(keys, &scene.bindings)?, &here, pointer).map(|grab| drag::on_seam(&scene.project, grab, near))
}

/// The item's box under `at`, topmost first: of a track's take lanes put
/// away, only what plays there. (A shut folder's span is no item's.)
fn item_under<'a>(scene: &Scene, geometry: &'a Geometry, at: Point) -> Option<&'a tool::Anchor> {
    let (pointer, take) = pointer_at(geometry, at);
    let lanes = drag::lanes::TakeLanes::of(&scene.project, &scene.timeline);
    let here = timeline::Range {
        start: pointer.seconds - 1e-6,
        end: pointer.seconds + 1e-6,
    };
    let under = |anchor: &&tool::Anchor| {
        item_of_anchor(anchor)
            .and_then(|item| scene.project.items.get(item))
            .is_none_or(|item| lanes.under(item, take, here))
    };
    geometry.at(at).into_iter().filter(|anchor| anchor.kind == "item").find(under)
}

/// How far down `item`'s box `at` is (0 its top, 1 its foot, past them too).
fn down_box(geometry: &Geometry, item: item::ItemId, at: Point) -> Option<f64> {
    let rect = geometry.get(&format!("item:{}", crate::item_guid(item)))?.rect;
    Some((at.y - rect.y) / rect.h.max(f64::EPSILON))
}

/// A comp head can show the same recording more than once. Use the
/// clipped anchor under the pointer, never the source recording's extent.
fn comp_passage(scene: &Scene, anchor: &tool::Anchor) -> Option<Vec<timeline::RazorArea>> {
    let (guid, _) = anchor.id.strip_prefix("item:")?.split_once(":passage:")?;
    let folder = TrackId(guid.strip_prefix("folded:")?.split_once(':')?.0.parse().ok()?);
    let start = anchor.num("start");
    let range = timeline::Range {
        start,
        end: anchor.num("end"),
    };
    let mut areas = vec![timeline::RazorArea { track: folder, range }];
    for id in crate::folds::items_of(&scene.project, &scene.timeline.view.folded, guid)? {
        let item = scene.project.items.get(id)?;
        if item.position < range.end && item.end() > range.start && !areas.iter().any(|area| area.track == item.track) {
            areas.push(timeline::RazorArea { track: item.track, range });
        }
    }
    (areas.len() > 1).then_some(areas)
}

/// Resolve a synthetic row once on press. Use the ordinary drag planner with
/// a private selection, so a cancelled gesture never changes presence.
fn folded_grab(scene: &Scene, geometry: &Geometry, at: Point, keys: Held) -> Option<(Grab, Timeline)> {
    if pointer_at(geometry, at).1.is_some() {
        return None;
    }
    let under = geometry.at(at);
    let id = under.iter().find_map(|anchor| {
        let id = anchor
            .parent
            .as_deref()
            .filter(|_| anchor.kind.starts_with("item@"))
            .unwrap_or(&anchor.id);
        id.starts_with("item:folded:").then_some(id)
    })?;
    if let Some(areas) = under.iter().find_map(|anchor| comp_passage(scene, anchor)) {
        let mut timeline = scene.timeline.clone();
        timeline.presence.razor = areas;
        let (pointer, _) = pointer_at(geometry, at);
        if keys.ctrl && !keys.alt {
            return Some((
                Grab::Razor {
                    from: pointer,
                    add: keys.shift,
                },
                timeline,
            ));
        }
        return Some((Grab::MoveRazor { from: pointer.seconds }, timeline));
    }
    let items = crate::folds::items_of(&scene.project, &scene.timeline.view.folded, id.strip_prefix("item:")?)?;
    let on = |kind| {
        under
            .iter()
            .any(|anchor| anchor.kind == kind && anchor.parent.as_deref() == Some(id))
    };
    let side = |start, end| {
        if on(start) {
            Some(drag::ItemEdge::Start)
        } else if on(end) {
            Some(drag::ItemEdge::End)
        } else {
            None
        }
    };
    let fade = side("item@fade-in", "item@fade-out");
    let edge = side("item@start", "item@end");
    let members = || items.iter().filter_map(|id| scene.project.items.get(*id));
    if members().any(|item| item.locked) {
        return None;
    }
    let item = if fade.or(edge) == Some(drag::ItemEdge::End) {
        members().max_by(|a, b| a.end().total_cmp(&b.end()))
    } else {
        members().next()
    }?;
    let (pointer, _) = pointer_at(geometry, at);
    let here = drag::Under {
        item: Some(item),
        edge,
        fade,
        faded: drag::fade_over(item, pointer.seconds),
        join: members().find_map(|member| {
            drag::joins::at(
                &scene.project,
                member,
                pointer.seconds,
                press_margin(geometry, &under, |target| target.parent.as_deref() == Some(id)) / scene.pixels_per_second.max(f64::EPSILON),
            )
        }),
        gain: edge.is_none() && on("item@gain"),
        across: pointer.across,
        swipe: None,
        razor: under.iter().any(|anchor| anchor.kind == "razor"),
    };
    let grab = drag::grab(here.does(keys, &scene.bindings)?, &here, pointer)?;
    let mut timeline = scene.timeline.clone();
    if !items.iter().all(|id| timeline.presence.items.contains(id)) {
        timeline.presence.items = items;
    }
    Some((grab, timeline))
}

/// The lanes' drag: what [`taken`] takes hold of, previewed as it
/// goes ([`drag::progress`], [`drag::release`]) and let go as one step.
pub struct Drag {
    ranges: drag::Ranges,
    hits: Vec<f64>,
    motion: drag::land::Motion,
    scene: SceneRef,
    grab: Option<Grab>,
    folded: Option<Timeline>,
    drawing_on: Option<TrackId>,
    /// Where it was pressed, until the pointer has moved off it: a click.
    still: Option<Point>,
    /// The last pointer, for a release the window gives no place for.
    last: Option<(PointerAt, Held)>,
}

/// How far a pressed pointer wanders and is still a click, pixels.
const CLICK_PX: f64 = 2.0;

impl Drag {
    #[must_use]
    pub fn new(scene: SceneRef) -> Drag {
        Drag {
            ranges: Default::default(),
            hits: Vec::new(),
            motion: Default::default(),
            scene,
            grab: None,
            folded: None,
            drawing_on: None,
            still: None,
            last: None,
        }
    }

    fn release_at(&mut self, at: PointerAt, held: Held) -> Vec<Edit> {
        let Some(grab) = self.grab else { return Vec::new() };
        let snapped = self.snapped(grab, at, held);
        let scene = self.scene.borrow();
        drag::release_indexed(
            &scene.project,
            self.folded.as_ref().unwrap_or(&scene.timeline),
            grab,
            snapped,
            held,
            &scene.bindings,
            &mut self.ranges,
        )
    }

    /// The pointer for `grab` on the grid or a neighbour's edge, as the view
    /// snaps now: Ctrl held drags free (a razor's own key, and an edit
    /// point's, is Ctrl: they snap), and so does Shift an item or an edge.
    fn snapped(&self, grab: Grab, at: PointerAt, held: Held) -> PointerAt {
        let scene = self.scene.borrow();
        let ctrl_is_its_own = matches!(grab, Grab::Razor { .. } | Grab::MoveRazor { .. } | Grab::Roll { .. });
        let on_items = matches!(
            grab,
            Grab::Move { .. } | Grab::Trim { .. } | Grab::Stretch { .. } | Grab::Roll { .. }
        );
        let reaper = !scene.bindings.wheel.is_empty();
        let bypass = (held.ctrl && !ctrl_is_its_own && !reaper) || (held.shift && (on_items || reaper));
        let snapping = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), bypass);
        let mut gridded = crate::snapping::pointer(grab, at, snapping);
        if let Grab::Move {
            item, offset, position, ..
        } = grab
            && let Some(clip) = scene.project.items.get(item)
            && clip.snap_offset > 0.0
            && snapping.step.is_some()
        {
            let point = clip.snap_offset;
            gridded.seconds = (snapping.place(position + point, at.seconds - offset + point) - point).max(0.0) + offset;
        }
        if snapping.step.is_none() {
            return gridded;
        }
        // Alt on an edge stretches it: only a move copies.
        let copy = matches!(grab, Grab::Move { copy, .. } if copy || scene.bindings.copies(held));
        drag::neighbours::pointer(
            &scene.project,
            self.folded.as_ref().unwrap_or(&scene.timeline),
            grab,
            (at, gridded),
            &self.hits,
            scene.pixels_per_second,
            copy,
        )
    }

    /// The pointer at `at`: down the box of the item held when that's what
    /// its drag is measured on, wherever it's gone.
    fn pointer(&self, geometry: &Geometry, at: Point) -> PointerAt {
        let (mut pointer, _) = pointer_at(geometry, at);
        if self.folded.is_some() {
            // The folder is never a destination for its own recordings.
            if let Some(Grab::Move { track, .. }) = self.grab {
                pointer.track = Some(track);
            }
            return pointer;
        }
        let Some(item) = self.grab.and_then(|grab| grab.boxed()) else {
            return pointer;
        };
        let across = down_box(geometry, item, at)
            .or(self.last.map(|(last, _)| last.across))
            .unwrap_or(pointer.across);
        PointerAt { across, ..pointer }
    }

    fn press(&mut self, geometry: &Geometry, at: Point, keys: Held) {
        let grab = if let Some((grab, timeline)) = folded_grab(&self.scene.borrow(), geometry, at, keys) {
            self.folded = Some(timeline);
            Some(grab)
        } else {
            taken(&self.scene.borrow(), geometry, at, keys)
        };
        self.hits.clear();
        {
            let scene = self.scene.borrow();
            if scene.timeline.view.snap
                && scene.timeline.view.targets.hits
                && matches!(
                    grab,
                    Some(Grab::Move { .. } | Grab::Trim { .. } | Grab::Stretch { .. } | Grab::Roll { .. })
                )
            {
                // Index once per gesture, including hits shown on multiple rows.
                self.hits.extend(scene.hits.iter().map(|hit| hit.at));
                self.hits.sort_unstable_by(f64::total_cmp);
                self.hits.dedup();
            }
        }
        self.grab = grab;
        self.still = Some(at);
        self.last = Some((self.pointer(geometry, at), keys));
        let mut scene = self.scene.borrow_mut();
        self.drawing_on = self.last.and_then(|(point, held)| {
            point
                .track
                .filter(|_| scene.bindings.gesture("empty_lane", held) == Some("drag.draw_midi"))
        });
        scene.grab = grab;
        scene.holding = grab.as_ref().map(drag::tool_of);
        scene.cursor = grab.and_then(|grab| grab.cursor());
    }

    /// A double-click on a gain line: 0 dB.
    fn doubled(&self, geometry: &Geometry, at: Point) -> Out<Act> {
        let scene = self.scene.borrow();
        let folded = folded_grab(&scene, geometry, at, Held::NONE);
        let grab = folded
            .as_ref()
            .map(|(grab, _)| *grab)
            .or_else(|| taken(&scene, geometry, at, Held::NONE));
        let Some(Grab::Gain { item, .. }) = grab else {
            return Out::Nothing;
        };
        let edits = drag::land::unity(&scene.project, self.folded.as_ref().unwrap_or(&scene.timeline), item);
        if edits.is_empty() { Out::Nothing } else { Out::Commit(acts(edits)) }
    }

    /// Whose hand what's held here is in too, when it's theirs: they had it
    /// first (`starting`), or both took hold before hearing of the other,
    /// where every window gives it to the same one of the two.
    fn theirs(&self, starting: bool) -> Option<crate::people::InHand> {
        let grab = self.grab?;
        let scene = self.scene.borrow();
        if scene.in_hand.is_empty() {
            return None;
        }
        let selected = &self.folded.as_ref().unwrap_or(&scene.timeline).presence.items;
        let along = grab.items().any(|item| selected.contains(&item)).then_some(selected);
        let mine = |item| grab.items().any(|held| held == item) || along.is_some_and(|along| along.contains(&item));
        scene
            .in_hand
            .iter()
            .find(|held| (starting || held.key < scene.me) && mine(held.item))
            .cloned()
    }

    /// Let go of what someone else holds; the window says whose it is.
    fn give_way(&mut self, to: crate::people::InHand) -> Out<Act> {
        self.done();
        self.scene.borrow_mut().refused = Some(to);
        Out::Cancel
    }

    fn drag_to(&mut self, geometry: &Geometry, at: Point, keys: Held) -> Out<Act> {
        let Some(grab) = self.grab else { return Out::Nothing };
        if self
            .still
            .is_some_and(|from| (at.x - from.x).abs() <= CLICK_PX && (at.y - from.y).abs() <= CLICK_PX)
        {
            return Out::Nothing;
        }
        if let Some(held) = self.theirs(self.still.is_some()) {
            return self.give_way(held);
        }
        self.still = None;
        let pointer = self.pointer(geometry, at);
        // Shift pressed or let go on the way: the gain goes on from here.
        let grab = match self.last {
            Some((last, was)) if was.shift != keys.shift => grab.held_again(last.across, was),
            _ => grab,
        };
        self.grab = Some(grab);
        self.last = Some((pointer, keys));
        let snapped = self.snapped(grab, pointer, keys);
        let (going, landings) = {
            let scene = self.scene.borrow();
            let landings = match grab {
                Grab::NextFadeShape { .. } => Vec::new(),
                _ => self.motion.preview(
                    &scene.project,
                    self.folded.as_ref().unwrap_or(&scene.timeline),
                    grab,
                    snapped,
                    keys,
                    &scene.bindings,
                ),
            };
            let going = match grab {
                // As far as all the areas go, before the start none of them.
                Grab::MoveRazor { from } => {
                    let timeline = self.folded.as_ref().unwrap_or(&scene.timeline);
                    let by = drag::razor_by(&timeline.presence.razor, snapped.seconds - from);
                    let copy = scene.bindings.copies(keys);
                    (by != 0.0).then_some(Gesture::MoveRazor { by, copy })
                }
                _ => landings
                    .first()
                    .map(drag::land::Landing::gesture)
                    .or_else(|| drag::progress(&scene.project, grab, snapped, keys, &scene.bindings)),
            };
            (going, landings)
        };
        let readout = landings.first().and_then(drag::land::Landing::readout);
        // A preview already has each item's destination.
        // Retiming a kit is a commit operation: applying the release to a
        // throwaway project here copies the entire song on every motion.
        let actions = if matches!(grab, Grab::Swipe { .. }) {
            // The gesture paints the selected range. Constructing a comp
            // across all the grouped tracks is only needed at release.
            Vec::new()
        } else if landings.is_empty() {
            acts(self.release_at(pointer, keys))
        } else {
            acts(drag::land::edit(landings.clone()))
        };
        let mut scene = self.scene.borrow_mut();
        (scene.gesture, scene.landings) = (going, landings);
        Out::Preview { actions, readout }
    }

    fn let_go(&mut self, geometry: &Geometry, at: Point, keys: Held) -> Out<Act> {
        let pressed = self.last;
        // Pressed and let go in one place, it's a click, whatever was held.
        let clicked_only = self
            .still
            .is_some_and(|from| (at.x - from.x).abs() <= CLICK_PX && (at.y - from.y).abs() <= CLICK_PX);
        if !clicked_only && let Some(held) = self.theirs(self.still.is_some()) {
            return self.give_way(held);
        }
        let mut edits = match self.grab {
            Some(Grab::Range { from }) if !clicked_only && self.drawing_on.is_some() => {
                let scene = self.scene.borrow();
                let pointer = self.pointer(geometry, at);
                let snap = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), keys.shift);
                let (a, b) = (snap.time(from), snap.time(pointer.seconds));
                if let Some(track) = self.drawing_on
                    && a != b
                {
                    let id = item::ItemId(crate::commands::fresh_ids(scene.project.items.all().iter().map(|i| i.id.0))());
                    let item = midi_item::MidiItem::new().item(id, track, a.min(b), (a - b).abs());
                    vec![Edit::Project(item::ItemAction::AddItem { item }.into())]
                } else {
                    Vec::new()
                }
            }
            // A click on a take chooses it, where it was pressed (off the grid).
            Some(grab @ Grab::Swipe { from, .. }) if clicked_only => {
                let scene = self.scene.borrow();
                drag::release(
                    &scene.project,
                    &scene.timeline,
                    grab,
                    PointerAt {
                        seconds: from,
                        ..self.pointer(geometry, at)
                    },
                    keys,
                    &scene.bindings,
                )
            }
            Some(Grab::NextFadeShape { .. }) => self.release_at(self.pointer(geometry, at), keys),
            _ if clicked_only => Vec::new(),
            _ => self.release_at(self.pointer(geometry, at), keys),
        };
        // The item under a click is selected (the add-to-selection keys add
        // it), empty lane selects nothing (REAPER's `MM_CTX_TRACK_CLK`
        // default). (Only after a press: a cancelled one is nothing.)
        // A razor area dragged to where it can't go, or not at all, stays.
        let razor_held = !clicked_only && matches!(self.grab, Some(Grab::MoveRazor { .. }));
        if edits.is_empty() && pressed.is_some() && !razor_held {
            let scene = self.scene.borrow();
            let add = keys == scene.bindings.add_to_selection;
            let anchor = item_under(&scene, geometry, at);
            let under = anchor.and_then(|anchor| anchor.id.strip_prefix("item:"));
            let click = scene
                .bindings
                .gesture(if under.is_some() { "item.click" } else { "empty_lane.click" }, keys);
            let pointer = self.pointer(geometry, at);
            if let Some(areas) = anchor.and_then(|anchor| comp_passage(&scene, anchor)) {
                edits.push(clicked(&scene, None, false));
                edits.push(
                    timeline::TimelineAction::SetRazor {
                        areas,
                        how: if add { timeline::Pick::Add } else { timeline::Pick::Only },
                    }
                    .into(),
                );
            } else if clicked_only && let Some(changes) = folder_command(&scene, under, click) {
                edits.extend(changes);
            } else if click == Some("click.extend_razor")
                && let Some(track) = pointer.track
            {
                let anchor = scene
                    .timeline
                    .presence
                    .razor
                    .last()
                    .map_or(scene.timeline.presence.edit_cursor, |r| r.range.start);
                let range = timeline::Range {
                    start: anchor.min(pointer.seconds),
                    end: anchor.max(pointer.seconds),
                };
                if range.start < range.end {
                    edits.push(
                        timeline::TimelineAction::SetRazor {
                            areas: vec![timeline::RazorArea { track, range }],
                            how: timeline::Pick::Add,
                        }
                        .into(),
                    );
                }
            } else {
                if matches!(click, Some("click.cursor" | "click.cursor_free")) {
                    let snap = crate::snapping::Snapping::of(
                        &scene.timeline.view,
                        crate::ruler(&scene.project),
                        click == Some("click.cursor_free"),
                    );
                    edits.push(
                        timeline::TimelineAction::SetEditCursor {
                            at: snap.time(pointer.seconds),
                        }
                        .into(),
                    );
                }
                edits.push(clicked(&scene, under, add));
                edits.extend(drag::razor_gone(&scene.timeline, add));
            }
        }
        self.done();
        if edits.is_empty() { Out::Nothing } else { Out::Commit(acts(edits)) }
    }

    /// Nothing held any more.
    fn done(&mut self) {
        self.folded = None;
        self.drawing_on = None;
        self.motion = Default::default();
        (self.grab, self.still, self.last) = (None, None, None);
        let mut scene = self.scene.borrow_mut();
        (scene.gesture, scene.holding, scene.cursor) = (None, None, None);
        scene.grab = None;
        scene.landings.clear();
    }
}

impl Tool for Drag {
    type Action = Act;

    fn id(&self) -> &str {
        DRAG
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press { at, clicks, .. } if *clicks >= 2 => self.doubled(geometry, *at),
            Input::Press { at, held: keys, .. } => {
                self.press(geometry, *at, held(*keys));
                Out::Nothing
            }
            // Over the ruler, the bands or the track panel the lanes'
            // gesture waits, and let go there it's dropped.
            Input::Move { at, .. } if at.y < 0.0 || at.x < 0.0 => Out::Nothing,
            Input::Move { at, held: keys } => self.drag_to(geometry, *at, held(*keys)),
            Input::Release { at, .. } if at.y < 0.0 || at.x < 0.0 => {
                self.done();
                Out::Nothing
            }
            Input::Release { at, held: keys } => self.let_go(geometry, *at, held(*keys)),
            Input::Cancel => {
                self.done();
                Out::Cancel
            }
            Input::Hover { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// Explicit click bindings use the same commands as the keyboard, with
/// the clicked span as their only target. Never fall back to deleting a track.
fn folder_command(scene: &Scene, guid: Option<&str>, click: Option<&str>) -> Option<Vec<Edit>> {
    use crate::commands::{Asked, Now, resolve};
    use key_bindings::Command;
    let command = match click? {
        "command.mute_selected_items" => Command::MuteSelectedItems,
        "command.delete_selected_items" => Command::DeleteSelectedItems,
        _ => return None,
    };
    let items = crate::folds::items_of(&scene.project, &scene.timeline.view.folded, guid?)?;
    if items.is_empty() || items.iter().any(|id| scene.project.items.get(*id).is_none_or(|item| item.locked)) {
        return Some(Vec::new());
    }
    let mut timeline = scene.timeline.clone();
    timeline.presence.items = items;
    timeline.presence.tracks.clear();
    timeline.presence.razor.clear();
    timeline.presence.time_selection = None;
    let now = Now {
        project: &scene.project,
        timeline: &timeline,
        playing: false,
        looping: false,
        metronome: false,
        playhead: 0.,
        loop_range: None,
        held: &[],
        held_from: None,
    };
    Some(
        resolve(command, &now)
            .into_iter()
            .filter_map(|asked| match asked {
                Asked::Edit(edit) => Some(edit),
                _ => None,
            })
            .collect(),
    )
}

/// A click on the item whose guid is `guid` (none: empty lane): it alone
/// selected, or toggled with `add`; a shut folder's span selects the items
/// it was made from (old Studio's); empty lane selects nothing.
fn clicked(scene: &Scene, guid: Option<&str>, add: bool) -> Edit {
    if let Some(items) = guid.and_then(|guid| crate::folds::items_of(&scene.project, &scene.timeline.view.folded, guid)) {
        return timeline::TimelineAction::SelectItems {
            items,
            how: if add { timeline::Pick::Toggle } else { timeline::Pick::Only },
        }
        .into();
    }
    let item = guid.and_then(crate::item_of);
    // The rest of its group with it: all in, or all out.
    let items = item
        .filter(|_| !scene.timeline.view.independent)
        .map(|item| drag::along::with_groups(&scene.project, &[item]))
        .unwrap_or_default();
    if let (Some(item), true) = (item, items.len() > 1) {
        let how = match (add, scene.timeline.presence.items.contains(&item)) {
            (false, _) => timeline::Pick::Only,
            (true, false) => timeline::Pick::Add,
            (true, true) => timeline::Pick::Remove,
        };
        return timeline::TimelineAction::SelectItems { items, how }.into();
    }
    crate::gesture::select_item(item, add && item.is_some())
}

/// Where a click at `x` on the ruler goes: the comment on the mix whose pin
/// is under it, else where it is.
fn pin_under(scene: &Scene, x: f64) -> f64 {
    /// As near a pin's middle as this is on it, px.
    const ON: f64 = 6.0;
    let pins = scene
        .project
        .comments
        .threads()
        .map(|thread| thread.comment.at.seconds * scene.pixels_per_second);
    let near = pins.filter(|pin| (pin - x).abs() <= ON);
    near.min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs())).unwrap_or(x)
}

/// The ruler's id.
pub const RULER: &str = "fts.ruler";

/// The ruler: a click seeks there (REAPER's `MM_CTX_RULER_CLK` default), or
/// exactly to the comment whose pin it's on,
/// a drag across it marks the loop range and selects that time with it,
/// snapped to the beats when snapping's on (Logic's bar ruler,
/// [`crate::gesture::loop_drag`]): shown as it's dragged, and never a seek.
pub struct Ruler {
    scene: SceneRef,
    from: Option<f64>,
    free: bool,
}

impl Ruler {
    #[must_use]
    pub fn new(scene: SceneRef) -> Ruler {
        Ruler {
            scene,
            from: None,
            free: false,
        }
    }

    fn selects(&self, to: f64) -> Vec<Edit> {
        let scene = self.scene.borrow();
        // The view's grid, as every gesture snaps (`snapping`).
        let grid = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), self.free).step;
        self.from
            .map_or_else(Vec::new, |from| crate::gesture::loop_drag(from, to, scene.pixels_per_second, grid))
    }
}

impl Tool for Ruler {
    type Action = Act;

    fn id(&self) -> &str {
        RULER
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press { at, held: keys, .. } => {
                let scene = self.scene.borrow();
                let action = scene.bindings.gesture("ruler", held(*keys));
                self.free = action == Some("drag.loop_free");
                self.from = (action != Some("drag.ignore")).then_some(at.x);
                Out::Nothing
            }
            // The loop range and the selection follow the drag, applied as
            // they come (live, as a view's move is).
            Input::Move { at, .. } if self.from.is_some() => Out::Preview {
                actions: self.selects(at.x).into_iter().map(Act::View).collect(),
                readout: None,
            },
            Input::Release { at, .. } if self.from.is_some() => {
                // Let go off the ruler: nothing (its own release, as before).
                if !geometry.at(*at).iter().any(|anchor| anchor.kind == "ruler") {
                    self.from = None;
                    return Out::Nothing;
                }
                // A drag selects that time; a click (no drag) seeks.
                let mut edits: Vec<Edit> = self.selects(at.x);
                if edits.is_empty() {
                    let scene = self.scene.borrow();
                    edits = crate::gesture::seek(pin_under(&scene, at.x), scene.pixels_per_second);
                }
                self.from = None;
                if edits.is_empty() { Out::Nothing } else { Out::Commit(acts(edits)) }
            }
            Input::Cancel => {
                self.from = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Move { .. } | Input::Release { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// The arrangement's own tool, armed while the arrangement is: its
/// wheel (Ctrl: the timeline zooms about the time under the pointer;
/// plain: the tracks scroll, Shift the time; Alt: the rows' height, Ctrl
/// with it the timeline's zoom too, Shift with it the timeline's alone).
/// A press, a hover or a key isn't its: it passes (keys are the keymap's).
pub struct Arrange {
    scene: SceneRef,
}

/// The arrangement's own tool's id.
pub const ARRANGE: &str = "fts.arrange";

impl Arrange {
    #[must_use]
    pub fn new(scene: SceneRef) -> Arrange {
        Arrange { scene }
    }
}

impl Tool for Arrange {
    type Action = Act;

    fn id(&self) -> &str {
        ARRANGE
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, _: &Geometry, input: &Input) -> Out<Act> {
        let scene = self.scene.borrow();
        match input {
            Input::Wheel {
                at,
                lines,
                across,
                held: keys,
            } => {
                let view = &scene.timeline.view;
                use key_bindings::WheelMotion::*;
                let held = key_bindings::Modifiers {
                    ctrl: keys.ctrl || keys.meta,
                    alt: keys.alt,
                    shift: keys.shift,
                    meta: false,
                };
                let horizontal = across.abs() > lines.abs();
                let motion = scene
                    .bindings
                    .wheel
                    .iter()
                    .find(|b| b.held == held && b.horizontal == horizontal)
                    .map(|b| b.motion);
                let delta = if horizontal { *across } else { *lines };
                let over_time = at.x >= 0. && at.y < 0. && !horizontal && !held.shift && !held.alt;
                let time = motion.map_or(over_time || (held.ctrl && !held.alt), |m| m == ZoomTime);
                let ctrl = held.ctrl;
                // (Over the track panel there's no time under the pointer.)
                if time && at.x < 0.0 && scene.zooming.time == ZoomCenter::Pointer {
                    return Out::Nothing;
                }
                // The view's scroll as the surface has it (a trackpad's
                // swipe moves it between edits).
                let from = scene.across / view.zoom.max(f64::EPSILON);
                let scrolled = timeline::View {
                    scroll: from,
                    ..view.clone()
                };
                if time {
                    // About the view's own scroll, not the surface's: a zoom's
                    // scroll reaches the surface a frame later, and a
                    // trackpad's turns come faster than that (taken from the
                    // surface, each put the view back and the zoom slid off
                    // the pointer).
                    let held_still = match scene.zooming.time {
                        // The pointer includes the live scroll. Published geometry
                        // can still have the scale from several wheel turns ago.
                        ZoomCenter::Pointer => at.x / view.zoom.max(f64::EPSILON),
                        ZoomCenter::EditCursor => scene.timeline.presence.edit_cursor,
                        ZoomCenter::ViewCenter => view.scroll + scene.lanes_px / 2.0 / view.zoom.max(f64::EPSILON),
                    };
                    // As far as it turned: a mouse's notch 1.25 times, a
                    // trackpad's many small turns (and a pinch, which comes
                    // as one with Ctrl held, as in a browser) a little each.
                    return Out::Commit(acts(vec![drag::zoom_around(
                        view,
                        zoom_factor(1.25, if motion.is_some() { delta } else { *lines }),
                        held_still.max(0.0),
                    )]));
                }
                match motion {
                    Some(Down) => return Out::Commit(acts(scrolled_by(&scrolled, (delta, 0.0), scene.page_px, false))),
                    Some(Across | AcrossReversed) => {
                        return Out::Commit(acts(scrolled_by(
                            &scrolled,
                            (if motion == Some(AcrossReversed) { -delta } else { delta }, 0.0),
                            scene.page_px,
                            true,
                        )));
                    }
                    Some(ZoomTracks) => return Out::Commit(vec![Act::Rows(zoom_factor(1.1, delta) as f32)]),
                    _ => {}
                }
                if !keys.alt {
                    return Out::Commit(acts(scrolled_by(&scrolled, (*lines, *across), scene.page_px, keys.shift)));
                }
                let factor = zoom_factor(1.1, *lines) as f32;
                let zoom = Act::Edit(crate::gesture::zoom_by(view, f64::from(factor)));
                Out::Commit(match (ctrl, keys.shift) {
                    (true, _) => vec![zoom, Act::Rows(factor)],
                    (false, true) => vec![zoom],
                    (false, false) => vec![Act::Rows(factor)],
                })
            }
            Input::Press { .. } | Input::Hover { .. } | Input::Key { .. } => Out::Pass,
            Input::Move { .. } | Input::Release { .. } | Input::Cancel => Out::Nothing,
        }
    }
}

/// How much a wheel's turn of `lines` notches zooms (in: below 0): `step`
/// a notch, a fraction of one a fraction of the step.
fn zoom_factor(step: f64, lines: f64) -> f64 {
    step.powf(-lines)
}

/// A wheel's turn of `lines` down and `across` right (a trackpad's swipe
/// moves both at once): the tracks scroll down and the time on, or with
/// `shift` both scroll the time (a mouse's wheel has only down).
fn scrolled_by(view: &timeline::View, (lines, across): (f64, f64), page_px: f64, shift: bool) -> Vec<crate::Edit> {
    let (down, on) = if shift { (0.0, lines + across) } else { (lines, across) };
    [(down, false), (on, true)]
        .into_iter()
        .filter(|(by, _)| *by != 0.0)
        .map(|(by, time)| crate::gesture::wheel(view, crate::gesture::WheelBy::Notches(by), page_px, time))
        .collect()
}

/// The pan (old Studio's hand on the middle button): the lanes follow the
/// pointer, across and down, as it drags.
pub struct Pan {
    scene: SceneRef,
    /// Where it was pressed, on the screen, and the scroll then (pixels).
    from: Option<(Point, f64, f64)>,
}

/// The pan's id.
pub const PAN: &str = "fts.pan";

impl Pan {
    #[must_use]
    pub fn new(scene: SceneRef) -> Pan {
        Pan { scene, from: None }
    }

    /// The scroll that keeps what was under the press under the pointer.
    fn panned(scene: &Scene, (from, across, down): (Point, f64, f64), at: Point) -> Vec<Act> {
        let now = scene.on_screen(at);
        let left = (across - (now.x - from.x)).max(0.0);
        let top = (down - (now.y - from.y)).max(0.0);
        let zoom = scene.timeline.view.zoom.max(f64::EPSILON);
        vec![
            Act::View(timeline::TimelineAction::ScrollTo { at: left / zoom }.into()),
            Act::View(timeline::TimelineAction::ScrollTracks { top }.into()),
        ]
    }
}

impl Tool for Pan {
    type Action = Act;

    fn id(&self) -> &str {
        PAN
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, _: &Geometry, input: &Input) -> Out<Act> {
        let scene = self.scene.borrow();
        match input {
            Input::Press { at, .. } => {
                self.from = Some((scene.on_screen(*at), scene.across, scene.down));
                Out::Cursor("grabbing".into())
            }
            Input::Move { at, .. } => match self.from {
                Some(from) => Out::Preview {
                    actions: Pan::panned(&scene, from, *at),
                    readout: None,
                },
                None => Out::Nothing,
            },
            // Let go: the view where it was let go.
            Input::Release { at, .. } => match self.from.take() {
                Some(from) => Out::Commit(Pan::panned(&scene, from, *at)),
                None => Out::Nothing,
            },
            Input::Cancel => {
                self.from = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// Old Studio's zoom drag: pixels for a factor of e (`ZOOM_GAIN`), four
/// times as many with Shift held, for fine work.
pub const ZOOM_GAIN: f64 = 200.0;
pub const ZOOM_GAIN_FINE: f64 = 800.0;
/// A sweep shorter than this either way is a click, and frames nothing.
const SLOP: f64 = 3.0;
/// The rows' height, as a multiple of the theme's, the view allows.
pub const ROWS_RANGE: (f32, f32) = (timeline::MIN_ROWS as f32, timeline::MAX_ROWS as f32);

/// The zoom (old Studio's, armed while `z` is held): a drag right zooms
/// time in and down zooms the rows in, both about where it was pressed; with
/// Alt, a sweep framed on release; the wheel zooms time, Shift the rows.
/// Any other button's press passes (the middle still pans).
pub struct Zoom {
    scene: SceneRef,
    from: Option<ZoomFrom>,
}

/// The view when the zoom was pressed.
#[derive(Debug, Clone)]
struct ZoomFrom {
    at: Point,
    screen: Point,
    view: timeline::View,
    rows: f32,
    sweep: bool,
}

/// The zoom's id.
pub const ZOOM: &str = "fts.zoom";

impl Zoom {
    #[must_use]
    pub fn new(scene: SceneRef) -> Zoom {
        Zoom { scene, from: None }
    }

    /// The view dragged from `from` to `at`: e times in for each gain's
    /// width right (time) and height down (rows).
    fn dragged(scene: &Scene, from: &ZoomFrom, at: Point, fine: bool) -> Vec<Act> {
        let now = scene.on_screen(at);
        let gain = if fine { ZOOM_GAIN_FINE } else { ZOOM_GAIN };
        Zoom::zoomed(
            from,
            (((now.x - from.screen.x) / gain).exp(), ((now.y - from.screen.y) / gain).exp()),
        )
    }

    /// The view `factors` (time, rows) away from `from`, about where it was
    /// pressed.
    fn zoomed(from: &ZoomFrom, factors: (f64, f64)) -> Vec<Act> {
        let zoom = (from.view.zoom * factors.0)
            .clamp(crate::gesture::ZOOM_RANGE.0, crate::gesture::ZOOM_RANGE.1)
            .clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM);
        let mut acts = vec![Act::View(timeline::TimelineAction::SetZoom { zoom }.into())];
        if from.at.x >= 0.0 {
            let seconds = from.at.x / from.view.zoom.max(f64::EPSILON);
            acts.push(Act::View(
                timeline::TimelineAction::ScrollTo {
                    at: (seconds - from.screen.x / zoom).max(0.0),
                }
                .into(),
            ));
        }
        let rows = (from.rows * factors.1 as f32).clamp(ROWS_RANGE.0, ROWS_RANGE.1);
        acts.push(Act::RowsTo(rows));
        if from.at.y >= 0.0 {
            let grown = f64::from(rows / from.rows);
            acts.push(Act::View(
                timeline::TimelineAction::ScrollTracks {
                    top: (from.at.y * grown - from.screen.y).max(0.0),
                }
                .into(),
            ));
        }
        acts
    }

    /// The box swept from `from` to `at`, framed: its time across the lanes'
    /// width, its rows down their height. None for a click.
    fn framed(scene: &Scene, from: &ZoomFrom, at: Point) -> Option<Vec<Act>> {
        let (w, h) = ((at.x - from.at.x).abs(), (at.y - from.at.y).abs());
        if w < SLOP || h < SLOP {
            return None;
        }
        let (fx, fy) = (scene.lanes_px.max(1.0) / w, scene.page_px.max(1.0) / h);
        let zoom = (from.view.zoom * fx)
            .clamp(crate::gesture::ZOOM_RANGE.0, crate::gesture::ZOOM_RANGE.1)
            .clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM);
        let left = from.at.x.min(at.x).max(0.0) / from.view.zoom.max(f64::EPSILON);
        let rows = (from.rows * fy as f32).clamp(ROWS_RANGE.0, ROWS_RANGE.1);
        let top = from.at.y.min(at.y).max(0.0) * f64::from(rows / from.rows);
        Some(vec![
            Act::View(timeline::TimelineAction::SetZoom { zoom }.into()),
            Act::View(timeline::TimelineAction::ScrollTo { at: left }.into()),
            Act::RowsTo(rows),
            Act::View(timeline::TimelineAction::ScrollTracks { top }.into()),
        ])
    }
}

impl Tool for Zoom {
    type Action = Act;

    fn id(&self) -> &str {
        ZOOM
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        let scene = self.scene.borrow();
        match input {
            Input::Press {
                at,
                button: tool::Button::Left,
                held,
                ..
            } => {
                let view = timeline::View {
                    scroll: scene.across / scene.timeline.view.zoom.max(f64::EPSILON),
                    top: scene.down,
                    ..scene.timeline.view.clone()
                };
                self.from = Some(ZoomFrom {
                    at: *at,
                    screen: scene.on_screen(*at),
                    view,
                    rows: scene.rows(),
                    sweep: held.alt,
                });
                Out::Cursor("zoom-in".into())
            }
            Input::Press { .. } => Out::Pass,
            Input::Hover { .. } => Out::Cursor("zoom-in".into()),
            Input::Move { at, held } => match &self.from {
                Some(from) if from.sweep => {
                    let (w, h) = ((at.x - from.at.x).abs(), (at.y - from.at.y).abs());
                    Out::Preview {
                        actions: Vec::new(),
                        readout: Some(format!("{w:.0} \u{d7} {h:.0}")),
                    }
                }
                Some(from) => Out::Preview {
                    actions: Zoom::dragged(&scene, from, *at, held.shift),
                    readout: None,
                },
                None => Out::Nothing,
            },
            // A sweep frames its box (a click, nothing); a drag leaves the
            // view where it was let go.
            Input::Release { at, held } => match self.from.take() {
                Some(from) if from.sweep => Zoom::framed(&scene, &from, *at).map_or(Out::Nothing, Out::Commit),
                Some(from) => Out::Commit(Zoom::dragged(&scene, &from, *at, held.shift)),
                None => Out::Nothing,
            },
            Input::Wheel { at, lines, across, held } => {
                let factor = 1.25f64.powf(-(lines + across));
                if held.shift {
                    return Out::Commit(vec![Act::RowsTo((scene.rows() * factor as f32).clamp(ROWS_RANGE.0, ROWS_RANGE.1))]);
                }
                if at.x < 0.0 {
                    return Out::Nothing;
                }
                let view = timeline::View {
                    scroll: scene.across / scene.timeline.view.zoom.max(f64::EPSILON),
                    ..scene.timeline.view.clone()
                };
                let seconds = geometry.to_unit(Along::X, "seconds", at.x).unwrap_or(0.0).max(0.0);
                let mut acts = Vec::new();
                if (view.scroll - scene.timeline.view.scroll).abs() * view.zoom > 0.5 {
                    acts.push(Act::View(timeline::TimelineAction::ScrollTo { at: view.scroll }.into()));
                }
                acts.push(Act::View(drag::zoom_around(&view, factor, seconds)));
                Out::Commit(acts)
            }
            Input::Key { .. } => Out::Pass,
            Input::Cancel => {
                self.from = None;
                Out::Cancel
            }
        }
    }
}

/// The full name under the pointer, outside inline rename.
pub fn track_name_at(geometry: &Geometry, at: Point) -> Option<&str> {
    let under = geometry.at(at);
    under.iter().find(|anchor| anchor.kind == "tcp-row@name")?;
    let row = under.iter().find(|anchor| anchor.kind == "tcp-row")?;
    let name = row.text("name");
    (!row.flag("renaming") && !name.is_empty()).then_some(name)
}

/// The control of a track's row under `at`, and its row.
#[must_use]
pub fn row_control_at(geometry: &Geometry, at: Point) -> Option<(&tool::Anchor, &tool::Anchor)> {
    let under = geometry.at(at);
    let find = |is: fn(&str) -> bool| under.iter().copied().find(|anchor| is(&anchor.kind));
    find(|kind| kind.starts_with("tcp-row@")).zip(find(|kind| kind == "tcp-row"))
}

/// What a pointer resting on `control` of `row` ([`row_control_at`]) is told.
#[must_use]
pub fn row_says(scene: &Scene, (control, row): (&tool::Anchor, &tool::Anchor)) -> Option<String> {
    let control = control.kind.strip_prefix("tcp-row@")?;
    if row.flag("master") {
        return mixer_view_model::tip::row_tip(control, &mixer_view_model::master(&scene.project));
    }
    let id = mixer::StripId::Track(TrackId(row.num("track") as u64));
    let strips = mixer_view_model::strips(&scene.project, Some(&scene.timeline));
    mixer_view_model::tip::row_tip(control, strips.iter().find(|strip| strip.id == id)?)
}

/// The envelope lane under `at`: its id, the box it's drawn in, and where
/// the point is on it (0 at the foot, 1 at the top, inside its 2 px pads).
pub fn on_lane(geometry: &Geometry, at: Point) -> Option<(automation::EnvelopeId, tool::Rect, f64)> {
    let lane = geometry.at(at).into_iter().find_map(|anchor| match anchor.kind.as_str() {
        "envelope-lane" => Some(anchor),
        "media-envelope@point" => geometry.get(anchor.parent.as_deref()?),
        _ => None,
    })?;
    let value = 1.0 - ((at.y - lane.rect.y - 2.0) / (lane.rect.h - 4.0).max(1.0)).clamp(0.0, 1.0);
    Some((automation::EnvelopeId(lane.num("envelope") as u64), lane.rect, value))
}

/// What a press on an envelope lane took hold of.
#[derive(Debug, Clone, Copy)]
enum Holding {
    /// Alt-drag a segment vertically to bend it, keeping both ends.
    Bend(automation::PointId),
    Segment(automation::PointId, automation::PointId),
    Item(automation::AutomationItemId, crate::automation_items::Grip),
    /// A point there, by its id: another person's edit moves it in the list.
    Point(automation::PointId),
    /// A horizontal slice spans the whole height of just this lane.
    Slice,
    Marquee,
    /// A point the press on the curve made.
    New,
    /// The curve inside the time selection: all of it goes up or down with
    /// the hand, or (Ctrl+Shift) its moves get bigger or smaller.
    Stretch(automation::Span),
    Pencil,
    /// A straight line between the press and release.
    Line,
}

/// A press on an envelope lane: whose, what it holds, where it was pressed
/// (on the lanes, and as seconds and lane value) and the lane's height.
#[derive(Debug, Clone, Copy)]
struct Pressed {
    id: automation::EnvelopeId,
    holds: Holding,
    pick: timeline::Pick,
    scale: bool,
    at: Point,
    from: (f64, f64),
    height: f64,
    free: bool,
    /// The point under the press, though it holds the stretch it's in.
    under: Option<automation::PointId>,
}

impl Pressed {
    // Shift-click still extends a selection. Shift-drag makes fine moves.
    fn fine(&self) -> bool {
        self.pick == timeline::Pick::Add && matches!(self.holds, Holding::Point(_))
    }
}

/// The envelope lane's id.
pub const ENVELOPE: &str = "fts.envelope";

/// An envelope lane: a press on a point drags it, a press on the curve
/// makes one and drags that, each drawn as it goes; Alt+Shift on a point deletes
/// it, a double-click resets it to the parameter's default; inside the time
/// selection a drag of the curve, or of one point among many, takes all of
/// it there up or down ([`crate::stretch`]); Shift or a double-click off the curve adds one
/// there. Ctrl+Alt selects all the points between two times on this lane.
/// Ctrl draws a stroke. Ctrl+Shift draws a straight line outside a selection
/// ([`crate::envelope`]'s maths). Times land on the grid, as items do.
/// With the multi-tool on, its zones take a press first ([`crate::multi`]).
pub struct Envelope {
    stroke: crate::envelope::Stroke,
    lock: Option<Along>,
    scene: SceneRef,
    holding: Option<Pressed>,
    multi: multi_tool::Gesture,
    /// The envelope whose curve the last press made a point on: the second
    /// press of a double-click there leaves it.
    made: Option<automation::EnvelopeId>,
}

impl Envelope {
    #[must_use]
    pub fn new(scene: SceneRef) -> Envelope {
        Envelope {
            stroke: Default::default(),
            lock: None,
            scene,
            holding: None,
            multi: multi_tool::Gesture::default(),
            made: None,
        }
    }

    /// What letting go of `held` at `at` does, and the lane height there.
    fn landing(
        scene: &Scene,
        held: &Pressed,
        mut at: Point,
        lock: &mut Option<Along>,
        stroke: &mut crate::envelope::Stroke,
    ) -> (Option<Edit>, f64) {
        if matches!(held.holds, Holding::Point(_)) && held.pick == timeline::Pick::Toggle {
            let (dx, dy) = ((at.x - held.at.x).abs(), (at.y - held.at.y).abs());
            if lock.is_none() && dx.max(dy) >= 3. {
                *lock = Some(if dx >= dy { Along::X } else { Along::Y });
            }
            match lock {
                Some(Along::X) => at.y = held.at.y,
                Some(Along::Y) => at.x = held.at.x,
                None => at = held.at,
            }
        }
        let pps = scene.pixels_per_second.max(f64::EPSILON);
        let snapping = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), held.free);
        let speed = if held.fine() { 0.1 } else { 1.0 };
        let seconds = held.from.0 + (at.x - held.at.x) * speed / pps;
        // As far up as the hand went, from where it took hold: a press a
        // little off a point moves it nowhere.
        let up = -(at.y - held.at.y) * speed / (held.height - 4.0).max(1.0);
        let mut lane = (held.from.1 + up).clamp(0.0, 1.0);
        let edit = match held.holds {
            Holding::Segment(left, right) => scene.project.automation.get(held.id).and_then(|env| {
                // Never move a different pair after a concurrent edit.
                if env.index_of(left)? + 1 != env.index_of(right)? || up == 0. {
                    return None;
                }
                let by_value = crate::stretch::raised(env, held.from.1, lane)?;
                let set = automation::PointSet {
                    envelope: held.id,
                    ids: vec![left, right],
                };
                Some(Edit::Project(
                    automation::AutomationAction::MovePoints {
                        set,
                        by_time: 0.,
                        by_value,
                    }
                    .into(),
                ))
            }),
            Holding::Bend(point) => scene.project.automation.get(held.id).and_then(|env| {
                let i = env.index_of(point)?;
                let start = env.points.get(i)?;
                let end = env.points.get(i + 1)?;
                if up == 0. || start.value == end.value {
                    return None;
                }
                let tension = if start.shape == curve::Shape::Bezier { start.tension } else { 0. };
                let tension = (tension - (end.value - start.value).signum() * up * 2.).clamp(-1., 1.);
                Some(Edit::Project(
                    automation::AutomationAction::SetShapes {
                        set: automation::PointSet {
                            envelope: held.id,
                            ids: vec![point],
                        },
                        shape: curve::Shape::Bezier,
                        tension: Some(tension),
                    }
                    .into(),
                ))
            }),
            Holding::Item(id, grip) => crate::automation_items::drag(&scene.project, id, grip, held.from.0, seconds, lane, snapping),
            Holding::Point(id) => {
                let point = scene.project.automation.get(held.id).and_then(|envelope| {
                    let index = envelope.index_of(id)?;
                    Some((index, envelope.points.get(index)?))
                });
                point.and_then(|(index, point)| {
                    let envelope = scene.project.automation.get(held.id)?;
                    let own = crate::lane_value(&envelope.target, point.value);
                    // Up and down alone, it stays at its own time; across
                    // alone, at its own value.
                    let own_time = crate::envelope::seconds_of(&scene.project, envelope, point.at);
                    let to = ((at.x - held.at.x).abs() >= 1.0).then(|| snapping.place(own_time, own_time + seconds - held.from.0));
                    lane = (own + up).clamp(0.0, 1.0);
                    let value = ((at.y - held.at.y).abs() >= 1.0).then_some(lane);
                    if let Some(set) = scene
                        .timeline
                        .presence
                        .envelope_points
                        .as_ref()
                        .filter(|set| set.envelope == held.id && set.ids.len() > 1 && set.ids.contains(&id))
                    {
                        let set = set.clone();
                        if held.scale {
                            return (up != 0.).then(|| {
                                Edit::Project(
                                    automation::AutomationAction::ScalePoints {
                                        set,
                                        factor: (1. + up * 2.).max(0.),
                                        pivot: automation::Pivot::Centre,
                                    }
                                    .into(),
                                )
                            });
                        }
                        let by_time = to.map_or(0., |seconds| crate::envelope::time_of(&scene.project, envelope, seconds) - point.at);
                        let space = |value| automation::edits::to_space(&envelope.target, value);
                        let by_value = value.map_or(0., |lane| space(crate::value_at_lane(&envelope.target, lane)) - space(point.value));
                        return (by_time != 0. || by_value != 0.)
                            .then(|| Edit::Project(automation::AutomationAction::MovePoints { set, by_time, by_value }.into()));
                    }
                    crate::envelope::move_point(&scene.project, held.id, index, to, value)
                })
            }
            Holding::New => {
                let to = if (at.x - held.at.x).abs() < 1.0 {
                    held.from.0
                } else {
                    snapping.time(seconds)
                };
                crate::envelope::add_point(&scene.project, held.id, to, lane)
            }
            Holding::Stretch(span) => scene.project.automation.get(held.id).and_then(|envelope| {
                let repair = if held.scale {
                    automation::stretch::Repair::Scale((1. + up * 2.).max(0.))
                } else {
                    automation::stretch::Repair::Raise(crate::stretch::raised(envelope, held.from.1, lane)?)
                };
                crate::stretch::repaired(&scene.project, held.id, span, repair)
            }),
            Holding::Marquee | Holding::Slice => {
                let env = scene.project.automation.get(held.id);
                let within = |x: f64, a: f64, b: f64| (a.min(b)..=a.max(b)).contains(&x);
                let ids = env
                    .into_iter()
                    .flat_map(|env| {
                        env.identified().filter_map(move |(id, p)| {
                            (within(crate::envelope::seconds_of(&scene.project, env, p.at), held.from.0, seconds)
                                && (matches!(held.holds, Holding::Slice)
                                    || within(crate::lane_value(&env.target, p.value), held.from.1, lane)))
                            .then_some(id)
                        })
                    })
                    .collect();
                Some(Edit::Timeline(timeline::TimelineAction::SelectEnvelopePoints {
                    set: automation::PointSet { envelope: held.id, ids },
                    how: held.pick,
                }))
            }
            Holding::Pencil => stroke.draw(&scene.project, held.id, held.from, (seconds, lane), snapping),
            Holding::Line => crate::envelope::draw_line(&scene.project, held.id, held.from, (seconds, lane)),
        };
        (edit, lane)
    }
}

impl Tool for Envelope {
    type Action = Act;

    fn id(&self) -> &str {
        ENVELOPE
    }

    fn marks(&self, geometry: &Geometry) -> Vec<Mark> {
        crate::multi::marks(&self.scene.borrow(), geometry)
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        let scene = self.scene.borrow();
        let owner = self.multi.owner();
        match self.multi.input(input, |id| crate::multi::selection(&scene, geometry, id)) {
            Some(multi_tool::Step::Held) => {
                return Out::Preview {
                    actions: Vec::new(),
                    readout: None,
                };
            }
            Some(multi_tool::Step::Cancel) => return Out::Cancel,
            Some(multi_tool::Step::Shape { points, readout, done, .. }) => {
                let Some(id) = owner else { return Out::Cancel };
                let edit = crate::multi::edit(&scene, geometry, id, &points);
                return match edit {
                    None if done => Out::Cancel,
                    Some(edit) if done => Out::Commit(vec![Act::Edit(edit)]),
                    edit => Out::Preview {
                        actions: edit
                            .and_then(|edit| crate::envelope::draft(&scene.project, automation::EnvelopeId(id), &edit, 0.0))
                            .map(|draft| {
                                Act::Draft(Box::new(crate::envelope::Draft {
                                    readout: readout.clone(),
                                    ..draft
                                }))
                            })
                            .into_iter()
                            .collect(),
                        readout: Some(readout),
                    },
                };
            }
            None => {}
        }
        let commit = |edit: Option<Edit>| match edit {
            Some(edit) => Out::Commit(vec![Act::Edit(edit)]),
            None => Out::Nothing,
        };
        match input {
            Input::Press {
                at,
                held: keys,
                clicks,
                button,
                ..
            } => {
                let under = geometry.at(*at);
                if let Some(head) = under.iter().find(|anchor| anchor.kind == "envelope-head") {
                    use automation::AutomationAction as A;
                    let id = automation::EnvelopeId(head.num("envelope") as u64);
                    let Some(env) = scene.project.automation.get(id) else {
                        return Out::Nothing;
                    };
                    let action = match under.iter().find_map(|anchor| anchor.kind.strip_prefix("envelope-head@")) {
                        Some("arm") => A::SetEnvelopeArmed { id, armed: !env.armed },
                        Some("bypass") => A::SetEnvelopeBypassed {
                            id,
                            bypassed: !env.bypassed,
                        },
                        Some("hide") => A::ShowEnvelope { id, visible: false },
                        _ => {
                            return crate::envelope::lane_track(&scene.project, env).map_or(Out::Nothing, |strip| {
                                Out::Commit(vec![Act::Menu {
                                    target: Target::Automation(strip),
                                    at: *at,
                                    rename: false,
                                }])
                            });
                        }
                    };
                    return commit(Some(Edit::Project(action.into())));
                }
                self.lock = None;
                self.stroke = Default::default();
                let made = self.made.take();
                let Some((id, lane, value)) = on_lane(geometry, *at) else {
                    return Out::Nothing;
                };
                let seconds = geometry.to_unit(Along::X, "seconds", at.x).unwrap_or(0.0);
                let double = *clicks > 1;
                use crate::automation_items as items;
                let item = items::at(&scene.project, id, seconds);
                if let Some(item) = item
                    && *button != tool::Button::Right
                {
                    let grip = items::grip(&scene.project, item, seconds, value, scene.pixels_per_second, lane.h, keys.alt);
                    if let items::Grip::Point(index) = grip
                        && keys.alt
                        && keys.shift
                        && let Some(pool) = scene.project.automation_items.pool(item.pool)
                    {
                        let mut points = pool.points.clone();
                        points.remove(index);
                        return commit(Some(items::single(automation::AutomationItemAction::SetPoolPoints {
                            pool: item.pool,
                            points,
                        })));
                    }
                    if double && at.y - lane.y > 12. {
                        let snap = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), keys.alt);
                        return commit(items::point(&scene.project, item.id, None, snap.time(seconds), value));
                    }
                    self.holding = Some(Pressed {
                        id,
                        holds: Holding::Item(item.id, grip),
                        pick: timeline::Pick::Only,
                        scale: false,
                        at: *at,
                        from: (seconds, value),
                        height: lane.h,
                        free: keys.shift,
                        under: None,
                    });
                    return Out::Nothing;
                }
                let point = crate::envelope::point_at(
                    &scene.project,
                    id,
                    seconds,
                    value,
                    scene.pixels_per_second.max(f64::EPSILON),
                    lane.h,
                );
                if *button == tool::Button::Right && (point.is_none() || item.is_some()) {
                    return Out::Commit(vec![Act::Menu {
                        target: Target::Curve(id, seconds),
                        at: *at,
                        rename: false,
                    }]);
                }
                let binding = scene.bindings.gesture("envelope_point", held(*keys));
                let ctrl = keys.ctrl || keys.meta;
                let scale = ctrl && keys.shift;
                let slice = ctrl && keys.alt && !keys.shift && *button == tool::Button::Left;
                let pick = if scale || slice {
                    timeline::Pick::Only
                } else if ctrl {
                    timeline::Pick::Toggle
                } else if keys.shift {
                    timeline::Pick::Add
                } else {
                    timeline::Pick::Only
                };
                let mut under = None;
                let holds = match point {
                    _ if slice => Holding::Slice,
                    Some(_) if double && made == Some(id) => return Out::Nothing,
                    Some(index) if keys.alt && keys.shift || binding == Some("drag.delete_point") && !keys.alt => {
                        return commit(crate::envelope::delete_point(&scene.project, id, index));
                    }
                    Some(index) => {
                        let Some(&point) = scene.project.automation.get(id).and_then(|env| env.point_ids.get(index)) else {
                            return Out::Nothing;
                        };
                        if *button == tool::Button::Right || double && keys.alt {
                            return Out::Commit(vec![Act::Menu {
                                target: Target::Point(id, point),
                                at: *at,
                                rename: keys.alt,
                            }]);
                        }
                        if double {
                            return commit(crate::envelope::reset_point(&scene.project, id, index));
                        }
                        under = Some(point);
                        // One of a ride's many, inside the selected time:
                        // the hand means the stretch.
                        let picked = scene.timeline.presence.envelope_points.as_ref();
                        let picked = picked.is_some_and(|set| set.envelope == id && set.ids.contains(&point));
                        let one = picked || keys.alt || !scale && pick != timeline::Pick::Only;
                        let pps = scene.pixels_per_second.max(f64::EPSILON);
                        crate::stretch::over(&scene.timeline.presence, seconds)
                            .filter(|_| !one && crate::envelope::is_crowded(&scene.project, id, index, pps))
                            .map_or(Holding::Point(point), Holding::Stretch)
                    }
                    None if *button == tool::Button::Right => return Out::Nothing,
                    None if keys.alt && crate::envelope::on_curve(&scene.project, id, seconds, value, lane.h) => {
                        let Some(env) = scene.project.automation.get(id) else {
                            return Out::Nothing;
                        };
                        let time = crate::envelope::time_of(&scene.project, env, seconds);
                        let next = env.points.partition_point(|p| p.at <= time);
                        if next == 0 || next == env.points.len() {
                            return Out::Nothing;
                        }
                        Holding::Bend(env.point_ids[next - 1])
                    }
                    None if ctrl && !keys.shift => Holding::Pencil,
                    None if !double
                        && (scale || !keys.shift)
                        && crate::envelope::on_curve(&scene.project, id, seconds, value, lane.h)
                        && let Some(span) = crate::stretch::over(&scene.timeline.presence, seconds) =>
                    {
                        Holding::Stretch(span)
                    }
                    None if scale
                        && crate::envelope::on_curve(&scene.project, id, seconds, value, lane.h)
                        && let Some(env) = scene.project.automation.get(id)
                        && automation::stretch::is_continuous(env)
                        && let Some((left, right)) = crate::envelope::segment(&scene.project, env, seconds) =>
                    {
                        Holding::Segment(left, right)
                    }
                    None if scale => Holding::Line,
                    None if double => return commit(crate::envelope::add_point(&scene.project, id, seconds, value)),
                    None if !keys.shift && crate::envelope::on_curve(&scene.project, id, seconds, value, lane.h) => Holding::New,
                    None => Holding::Marquee,
                };
                // One made on the curve is made where the curve is.
                let on_the_curve = matches!(holds, Holding::New | Holding::Stretch(_) | Holding::Segment(..))
                    .then(|| crate::envelope::curve_lane(&scene.project, id, seconds))
                    .flatten();
                self.holding = Some(Pressed {
                    id,
                    holds,
                    pick,
                    scale,
                    at: *at,
                    from: (seconds, on_the_curve.unwrap_or(value)),
                    height: lane.h,
                    free: binding == Some("drag.point_free"),
                    under,
                });
                Out::Nothing
            }
            Input::Move { at, .. } => {
                let Some(held) = &self.holding else { return Out::Nothing };
                let (edit, lane) = Envelope::landing(&scene, held, *at, &mut self.lock, &mut self.stroke);
                let draft = edit.and_then(|edit| {
                    if let Edit::Timeline(action) = edit {
                        let selection = scene
                            .timeline
                            .apply(&action)
                            .ok()?
                            .presence
                            .envelope_points
                            .unwrap_or(automation::PointSet {
                                envelope: held.id,
                                ids: Vec::new(),
                            });
                        let readout = format!("{} points", selection.ids.len());
                        return Some(crate::envelope::Draft {
                            items: None,
                            envelope: scene.project.automation.get(held.id)?.clone(),
                            selection: Some(selection),
                            readout,
                        });
                    }
                    let mut draft = crate::envelope::draft(&scene.project, held.id, &edit, lane)?;
                    if matches!(held.holds, Holding::Stretch(_)) {
                        draft.readout = match held.scale {
                            true => format!("{:.0} %", (1. + (lane - held.from.1) * 2.).max(0.) * 100.),
                            false => crate::stretch::said(&draft.envelope, crate::stretch::raised(&draft.envelope, held.from.1, lane)?),
                        };
                    }
                    if held.fine() {
                        let target = &draft.envelope.target;
                        draft.readout = crate::envelope::precise(target, crate::value_at_lane(target, lane));
                    }
                    Some(draft)
                });
                Out::Preview {
                    readout: draft.as_ref().map(|draft| draft.readout.clone()),
                    actions: draft.map(|draft| Act::Draft(Box::new(draft))).into_iter().collect(),
                }
            }
            Input::Release { at, .. } => {
                let Some(mut held) = self.holding.take() else { return Out::Nothing };
                if matches!(held.holds, Holding::Slice) {
                    let top = held.at.y.min(at.y);
                    let bottom = held.at.y.max(at.y);
                    let end = geometry.to_unit(Along::X, "seconds", at.x).unwrap_or(held.from.0).max(0.);
                    let range = timeline::Range {
                        start: held.from.0.min(end),
                        end: held.from.0.max(end),
                    };
                    let mut lanes = geometry
                        .of_kind("envelope-lane")
                        .filter(|lane| lane.rect.y < bottom && lane.rect.y + lane.rect.h > top);
                    if range.end > range.start && lanes.nth(1).is_some() {
                        return Out::Commit(vec![Act::Menu {
                            target: Target::Slice {
                                range,
                                top,
                                bottom,
                                destination: None,
                            },
                            at: *at,
                            rename: false,
                        }]);
                    }
                }
                // The curve in the time selection clicked, not dragged: the
                // point under the click, or a new one there.
                if matches!(held.holds, Holding::Stretch(_)) && !held.scale && (at.y - held.at.y).abs() < 1. {
                    held.holds = held.under.map_or(Holding::New, Holding::Point);
                }
                if matches!(held.holds, Holding::Item(..)) && held.at == *at {
                    return commit(Some(Edit::Timeline(timeline::TimelineAction::SetEditCursor { at: held.from.0 })));
                }
                if matches!(held.holds, Holding::New) {
                    self.made = Some(held.id);
                }
                let edit = Envelope::landing(&scene, &held, *at, &mut self.lock, &mut self.stroke).0;
                if let Holding::Point(point) = held.holds
                    && edit.is_none()
                    && !held.scale
                    && scene.project.automation.get(held.id).and_then(|e| e.index_of(point)).is_some()
                {
                    return commit(Some(Edit::Timeline(timeline::TimelineAction::SelectEnvelopePoints {
                        set: automation::PointSet {
                            envelope: held.id,
                            ids: vec![point],
                        },
                        how: held.pick,
                    })));
                }
                if matches!(held.holds, Holding::Marquee) && held.pick == timeline::Pick::Add && held.at == *at {
                    return commit(crate::envelope::add_point(&scene.project, held.id, held.from.0, held.from.1));
                }
                commit(edit)
            }
            Input::Cancel => {
                self.holding = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// The lane height tool's id.
pub const LANE_HEIGHT: &str = "fts.lane-height";

/// An envelope lane's foot: pressed, the lane follows the pointer's height;
/// let go, one edit sets it ([`crate::gesture::resize_lane`]).
pub struct LaneHeight {
    holding: Option<(automation::EnvelopeId, f64, f64)>,
}

impl LaneHeight {
    #[must_use]
    pub fn new() -> LaneHeight {
        LaneHeight { holding: None }
    }
}

impl Default for LaneHeight {
    fn default() -> LaneHeight {
        LaneHeight::new()
    }
}

impl Tool for LaneHeight {
    type Action = Act;

    fn id(&self) -> &str {
        LANE_HEIGHT
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press { at, .. } => {
                // The foot's lane is its parent.
                let foot = geometry.at(*at).into_iter().find(|anchor| anchor.kind == "envelope-lane@foot");
                let lane = foot.and_then(|foot| geometry.get(foot.parent.as_deref()?));
                self.holding = lane.map(|lane| (automation::EnvelopeId(lane.num("envelope") as u64), lane.rect.h, at.y));
                Out::Nothing
            }
            Input::Release { at, .. } => match self.holding.take() {
                Some((id, height, from)) if (at.y - from).abs() >= 1.0 => {
                    Out::Commit(vec![Act::Edit(crate::gesture::resize_lane(id, (height + at.y - from) as f32))])
                }
                _ => Out::Nothing,
            },
            Input::Cancel => {
                self.holding = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Move { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// How far a press on a track's row moves before it's a drag, pixels.
const DRAG_PX: f64 = 4.0;

/// Tracks dragged in the track panel by one of them: where they'd land
/// follows the pointer (between rows by its height, as deep in folders as
/// its place across the panel says: [`crate::gesture::track_drop`]), shown
/// to everyone as the gesture, moved there when let go.
#[derive(Debug, Clone)]
struct TrackDrag {
    grabbed: TrackId,
    from: Point,
    /// The tracks it takes, once it's a drag, and where they'd land.
    going: Option<(Vec<TrackId>, Option<crate::gesture::TrackDrop>)>,
}

impl TrackDrag {
    fn new(grabbed: TrackId, from: Point) -> TrackDrag {
        TrackDrag {
            grabbed,
            from,
            going: None,
        }
    }

    /// The pointer at `at`: where they'd land now, once it's moved far enough.
    fn moved(&mut self, scene: &SceneRef, geometry: &Geometry, at: Point) -> bool {
        if self.going.is_none() && (at.y - self.from.y).abs() < DRAG_PX {
            return false;
        }
        let mut scene = scene.borrow_mut();
        let moving = match &self.going {
            Some((moving, _)) => moving.clone(),
            None => crate::gesture::tracks_dragged(&scene.project, self.grabbed, &scene.timeline.presence.tracks),
        };
        let mut rows: Vec<(TrackId, f64, f64)> = geometry
            .of_kind("lane")
            .map(|lane| (TrackId(lane.num("track") as u64), lane.rect.y, lane.rect.h))
            .collect();
        rows.sort_by(|a, b| a.1.total_cmp(&b.1));
        let panel = geometry.get("tcp").map_or(1.0, |tcp| tcp.rect.w.max(1.0));
        let across = (at.x + panel) / panel;
        let drop = crate::gesture::track_drop(&scene.project, &moving, &rows, at.y, across);
        scene.gesture = drop.map(|drop| timeline::Gesture::Tracks {
            tracks: moving.clone(),
            after: drop.after,
            parent: drop.parent,
        });
        self.going = Some((moving, drop));
        true
    }

    /// Let go: when it was a drag, the moves, and what was dragged
    /// selected (one step); none when it lands where it was.
    fn release(self, scene: &SceneRef, copy: bool) -> Option<Vec<Act>> {
        let (moving, drop) = self.going?;
        let mut scene = scene.borrow_mut();
        scene.gesture = None;
        if copy && drop.is_some() {
            let actions = crate::track_edits::at_drop(&scene.project, &moving, key_bindings::Command::DuplicateTracks, drop);
            if actions.is_empty() {
                return Some(Vec::new());
            }
            let tracks = actions
                .iter()
                .filter_map(|action| match action {
                    project::ProjectAction::Track(track::TrackAction::AddTrack { track }) => Some(track.id),
                    _ => None,
                })
                .collect();
            return Some(vec![
                Act::Edit(Edit::Together(actions)),
                Act::Edit(
                    timeline::TimelineAction::SelectTracks {
                        tracks,
                        how: timeline::Pick::Only,
                    }
                    .into(),
                ),
            ]);
        }
        let moves = drop
            .map(|drop| crate::gesture::move_tracks(&scene.project, &moving, drop))
            .unwrap_or_default();
        if moves.is_empty() {
            return Some(Vec::new());
        }
        let mut acts: Vec<Act> = moves
            .into_iter()
            .map(|action| Act::Edit(Edit::Project(project::ProjectAction::Track(action))))
            .collect();
        acts.push(Act::Edit(Edit::Timeline(timeline::TimelineAction::SelectTracks {
            tracks: moving,
            how: timeline::Pick::Only,
        })));
        Some(acts)
    }
}

/// The reorder tool's id.
pub const REORDER: &str = "fts.reorder";

/// A track dragged by its number in the track panel: let go over another
/// row, it takes that row's place ([`crate::gesture::reorder`]).
pub struct Reorder {
    scene: SceneRef,
    dragged: Option<TrackDrag>,
}

impl Reorder {
    #[must_use]
    pub fn new(scene: SceneRef) -> Reorder {
        Reorder { scene, dragged: None }
    }
}

impl Tool for Reorder {
    type Action = Act;

    fn id(&self) -> &str {
        REORDER
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press { at, .. } => {
                let number = geometry.at(*at).into_iter().find(|anchor| anchor.kind == "tcp-row@number");
                let grabbed = number
                    .and_then(|number| geometry.get(number.parent.as_deref()?))
                    .map(|row| TrackId(row.num("track") as u64));
                self.dragged = grabbed.map(|grabbed| TrackDrag::new(grabbed, *at));
                Out::Nothing
            }
            Input::Move { at, .. } => {
                let scene = self.scene.clone();
                if self.dragged.as_mut().is_some_and(|dragged| dragged.moved(&scene, geometry, *at)) {
                    Out::Preview {
                        actions: Vec::new(),
                        readout: None,
                    }
                } else {
                    Out::Nothing
                }
            }
            Input::Release { at, held } => match self.dragged.take() {
                Some(mut dragged) => {
                    dragged.moved(&self.scene, geometry, *at);
                    match dragged.release(&self.scene, held.ctrl || held.meta) {
                        Some(moves) if !moves.is_empty() => Out::Commit(moves),
                        _ => Out::Nothing,
                    }
                }
                None => Out::Nothing,
            },
            Input::Cancel => {
                self.dragged = None;
                self.scene.borrow_mut().gesture = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// The panel tool's id.
pub const PANEL: &str = "fts.panel";

/// The track panel's controls the panel tool takes a press on, by the hit
/// areas the pack's `tcp.row` declares (`@number` is the reorder tool's,
/// `@name` a double-click's).
pub const PANEL_CONTROLS: &[&str] = &[
    "volume",
    "pan",
    "mute",
    "solo",
    "arm",
    "monitor",
    "input",
    "phase",
    "routing",
    "fx",
    "folder-art",
    "folder",
    "envelopes",
    "hits",
    "best-comp",
];

/// The track panel, painted with the lanes and pressed through the hit
/// areas its rows' page declares (`tcp-row@mute`…): a toggle or a button is
/// done on its press; a knob dragged is one edit when it's let go (the
/// mixer's drag rule, Shift fine) and double-clicked is reset; a double-click on a name starts typing
/// it; a press anywhere else on a row selects its track (Ctrl adds it); a
/// double-click on the panel under the last track adds one.
pub struct Panel {
    resize: Option<RowHeight>,
    scene: SceneRef,
    /// A knob held: which, whose, its value and where it was grabbed, and
    /// whether its track moves alone, as the press said (whatever keys are
    /// held when it's let go).
    knob: Option<KnobDrag>,
    /// A row pressed away from its controls: a drag of its track (and the
    /// others selected with it) once it moves.
    row: Option<TrackDrag>,
    /// A press on a row: its track selected when it's let go without a
    /// drag (Ctrl: added). A commit ends a press, so the selection waits
    /// for the release: a drag takes the selected tracks with it.
    select_on_release: Option<(TrackId, crate::gesture::TrackPress)>,
    /// Where a Shift press's range starts: the track pressed last without
    /// Shift ([`crate::gesture::press_track`]).
    anchor: Option<TrackId>,
}

struct KnobDrag {
    id: mixer::StripId,
    drag: mixer_view_model::hit::Drag,
    value: f64,
    y: f32,
    alone: bool,
    rides: Vec<mixer_view_model::rides::Ride>,
}

impl KnobDrag {
    fn turn(&self, scene: &Scene, at: Point, fine: bool, release: bool) -> Out<Act> {
        use mixer_view_model::{
            gang,
            gesture::{Feel, drag_gain, drag_pan_value},
            hit::Drag,
        };
        let turn = if self.drag == Drag::Volume { drag_gain } else { drag_pan_value };
        let value = turn(self.value, self.y, at.y as f32, fine, Feel::DEFAULT);
        let picked = &scene.timeline.presence.tracks;
        let moved = gang::held_selection(&scene.project, &self.rides, self.id, self.drag, value, self.alone, picked);
        *scene.knobs.borrow_mut() = Some(if release {
            Vec::new()
        } else {
            moved.iter().map(|m| (m.id, self.drag, m.seen)).collect()
        });
        let written = scene
            .writer
            .as_ref()
            .map(|writer| {
                let held = moved.iter().filter_map(|m| Some((m.id, self.drag, m.told?))).collect();
                (writer.touch)(Some(held))
            })
            .unwrap_or_default();
        if !release {
            return Out::Nothing;
        }
        let edit = gang::release(&scene.project, &moved, self.drag, &written, self.alone, picked);
        let mut acts: Vec<_> = edit.into_iter().map(|edit| Act::Edit(edit.into())).collect();
        if scene.writer.is_some() {
            acts.push(Act::ReleaseKnob);
        }
        Out::Commit(acts)
    }
}

struct RowHeight {
    tracks: Vec<TrackId>,
    press: f64,
    height: f64,
    scale: f64,
}

impl RowHeight {
    fn at(&self, y: f64) -> u32 {
        ((self.height + y - self.press) / self.scale)
            .round()
            .clamp(24., f64::from(track::MAX_HEIGHT)) as u32
    }

    fn change(&self, height: Option<u32>) -> Out<Act> {
        let actions = self
            .tracks
            .iter()
            .map(|&id| track::TrackAction::SetHeight { id, height }.into())
            .collect();
        Out::Commit(vec![Act::Edit(Edit::Together(actions))])
    }
}

impl Panel {
    #[must_use]
    pub fn new(scene: SceneRef) -> Panel {
        Panel {
            scene,
            knob: None,
            resize: None,
            row: None,
            select_on_release: None,
            anchor: None,
        }
    }

    /// What a press at `at` does, `clicks` in a row, with `keys` held.
    fn pressed(&mut self, geometry: &Geometry, at: Point, keys: tool::Held, clicks: u8) -> Out<Act> {
        let under = geometry.at(at);
        if under.iter().any(|anchor| anchor.kind == "tcp-empty") {
            return if clicks >= 2 {
                Out::Commit(vec![Act::NewTrack(crate::gesture::add_track(&self.scene.borrow().project))])
            } else {
                Out::Nothing
            };
        }
        let Some(row) = under.iter().find(|anchor| anchor.kind == "tcp-row") else {
            return Out::Nothing;
        };
        let track = TrackId(row.num("track") as u64);
        if !row.flag("master") && row.rect.y + row.rect.h - at.y <= 4. {
            let scene = self.scene.borrow();
            let view = &scene.timeline.view;
            let lanes = if view.lanes_shown.contains(&track) {
                crate::folds::stack(&scene.project, &view.folded, track).lanes().len()
            } else {
                crate::kind_lanes::on(&scene.project, view, track).map_or(0, |kinds| kinds.len())
            };
            let selected = &scene.timeline.presence.tracks;
            let resize = RowHeight {
                tracks: if selected.contains(&track) && !keys.alt {
                    selected.clone()
                } else {
                    vec![track]
                },
                press: at.y,
                height: row.rect.h,
                scale: view.rows * (1. + lanes as f64 * drag::TAKE_LANE_SHARE),
            };
            if clicks >= 2 {
                return resize.change(None);
            }
            self.resize = Some(resize);
            return Out::Nothing;
        }
        let control = under.iter().find_map(|anchor| anchor.kind.strip_prefix("tcp-row@"));
        let scene = self.scene.borrow();
        let master = row.flag("master");
        let strip = if master {
            match control {
                Some("volume" | "pan" | "mute" | "phase") => {}
                Some("envelopes" | "name" | "fx") | None => {
                    return Out::Commit(vec![Act::Menu {
                        target: Target::Automation(mixer::StripId::MASTER),
                        at,
                        rename: control == Some("fx"),
                    }]);
                }
                _ => return Out::Nothing,
            }
            Some(mixer_view_model::master(&scene.project))
        } else {
            mixer_view_model::strips(&scene.project, Some(&scene.timeline))
                .into_iter()
                .find(|strip| strip.id == mixer::StripId::Track(track))
        };
        let mixed = |edit: Option<mixer_view_model::Edit>| edit.map(Edit::from);
        let alone = mixer_view_model::pointer::pressed_alone(mixer_view_model::pointer::keys(keys));
        let edit = match (control, strip.as_ref()) {
            // A track's effects: the first one's window, or the ones to add.
            (Some("fx"), _) => {
                let field = under.iter().find(|anchor| anchor.kind == "tcp-row@fx").map(|anchor| anchor.rect);
                let chain = scene.project.effects.chain(effect_chains::Owner::Track(track));
                let bare = chain.is_none_or(|chain| chain.lanes.iter().all(|lane| lane.blocks.is_empty()));
                return Out::Commit(vec![match field {
                    Some(field) if bare => Act::AddEffect { track, field },
                    _ => Act::Open(Opens::Effects(track)),
                }]);
            }
            (Some("routing"), _) if !keys.alt => {
                return Out::Commit(vec![Act::Menu {
                    target: Target::Sends(track),
                    at,
                    rename: false,
                }]);
            }
            (Some("name"), _) if clicks >= 2 => return Out::Commit(vec![Act::Rename(track)]),
            (None, _) if clicks >= 2 => return opened_folder(&scene.project, track),
            (Some("volume"), Some(strip)) if strip.volume_locked => return Out::Commit(vec![Act::Locked(strip.id)]),
            // A knob double-clicked: back to where it rests (unity, centre), as every value control.
            (Some(knob @ ("volume" | "pan")), Some(strip)) if clicks >= 2 => {
                let drag = if knob == "volume" {
                    mixer_view_model::hit::Drag::Volume
                } else {
                    mixer_view_model::hit::Drag::Pan
                };
                mixed(mixer_view_model::gesture::reset(drag, strip))
            }
            // A button's second click was a click of its own.
            (Some(_), _) if clicks >= 2 => return Out::Nothing,
            (Some(knob @ ("volume" | "pan")), _) => {
                let (strip, id) = if master {
                    (scene.project.mixer.master, mixer::StripId::MASTER)
                } else {
                    (scene.project.mixer.strip(track), track.into())
                };
                use mixer_view_model::{hit::Drag, rides};
                let (drag, own) = if knob == "volume" {
                    (Drag::Volume, strip.gain)
                } else {
                    (Drag::Pan, strip.pan)
                };
                let rides = scene.writer.as_ref().map(|writer| (writer.playing)()).unwrap_or_default();
                self.knob = Some(KnobDrag {
                    id,
                    drag,
                    value: rides::shown(&rides, id, drag, own),
                    y: at.y as f32,
                    alone,
                    rides,
                });
                return Out::Nothing;
            }
            (Some("mute"), Some(strip)) => Some(mixer_view_model::gesture::toggle_mute(strip).into()),
            (Some("solo"), Some(strip)) => mixed(mixer_view_model::gesture::toggle_solo(strip)),
            (Some("arm"), Some(strip)) => mixed(mixer_view_model::gesture::toggle_arm(strip)),
            // An armed row's monitoring: off, on, auto, off again.
            (Some("monitor"), Some(strip)) => mixed(mixer_view_model::gesture::step_monitoring(strip)),
            // An armed row's input field: its list, which the view draws.
            (Some("input"), _) => {
                let field = under.iter().find(|anchor| anchor.kind == "tcp-row@input").map(|anchor| anchor.rect);
                return field.map_or(Out::Nothing, |field| Out::Commit(vec![Act::ChooseInput { track, field }]));
            }
            (Some("phase"), Some(strip)) => Some(mixer_view_model::gesture::toggle_phase(strip).into()),
            (Some("routing"), Some(strip)) => mixed(mixer_view_model::gesture::toggle_parent_send(strip)),
            (Some("folder" | "folder-art"), Some(_)) if keys.alt || keys.ctrl || keys.meta => {
                let tracks = &scene.project.tracks;
                let depth = |id| std::iter::successors(Some(id), |id| tracks.get(*id)?.parent).count();
                let level = depth(track);
                let folded = !scene.timeline.view.is_folded(track);
                let folders: std::collections::BTreeSet<_> = tracks.all().iter().filter_map(|t| t.parent).collect();
                let edits = folders
                    .into_iter()
                    .filter(|&id| {
                        if keys.alt {
                            tracks.is_within(id, track)
                        } else {
                            depth(id) >= level
                        }
                    })
                    .filter(|&id| scene.timeline.view.is_folded(id) != folded)
                    .map(|track| Act::Edit(timeline::TimelineAction::FoldTrack { track, folded }.into()))
                    .collect();
                return Out::Commit(edits);
            }
            (Some("folder" | "folder-art"), Some(strip)) => mixer_view_model::fold(strip, &scene.timeline).map(Edit::from),
            (Some("envelopes"), _) if keys.shift => crate::envelope::show_envelopes(&scene.project, track),
            (Some("envelopes"), _) => {
                return Out::Commit(vec![Act::Menu {
                    target: Target::Automation(track.into()),
                    at,
                    rename: false,
                }]);
            }
            (Some("hits"), _) => Some(crate::editing_ui::find_hits(&scene.project, track, keys.shift)),
            (Some("best-comp"), _) => Some(crate::editing_ui::best_comp(track, comping::Listening::default())),
            // Its take lanes shown under its head, or put away (old Studio's `show_lanes`).
            (Some("lanes"), _) => Some(Edit::Timeline(timeline::TimelineAction::ShowLanes {
                track,
                shown: !scene.timeline.view.lanes_shown.contains(&track),
            })),
            // Anywhere else on the row: the track selected (one already
            // selected when it's let go undragged: a drag takes them all),
            // and a drag of it begun.
            _ if clicks == 1 => {
                self.row = Some(TrackDrag::new(track, at));
                let how = if keys.shift {
                    crate::gesture::TrackPress::Range
                } else if keys.ctrl || keys.meta {
                    crate::gesture::TrackPress::Toggle
                } else {
                    crate::gesture::TrackPress::Only
                };
                self.select_on_release = Some((track, how));
                None
            }
            _ => None,
        };
        edit.map_or(Out::Nothing, |edit| {
            Out::Commit(vec![Act::Edit(crate::gesture::with_its_group(&scene.project, edit, alone))])
        })
    }
}

impl Tool for Panel {
    type Action = Act;

    fn id(&self) -> &str {
        PANEL
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press {
                at,
                button: tool::Button::Right,
                ..
            } => {
                let Some(row) = geometry.at(*at).into_iter().find(|a| a.kind == "tcp-row") else {
                    return Out::Nothing;
                };
                Out::Commit(vec![Act::Menu {
                    target: if row.flag("master") {
                        Target::Automation(mixer::StripId::MASTER)
                    } else {
                        let id = TrackId(row.num("track") as u64);
                        use mixer_view_model::hit::Control;
                        match geometry.at(*at).iter().find_map(|a| a.kind.strip_prefix("tcp-row@")) {
                            Some("volume") => Target::Control(id, Control::Fader),
                            Some("pan") => Target::Control(id, Control::Pan),
                            Some("mute") => Target::Control(id, Control::Mute),
                            Some("envelopes") => Target::Automation(id.into()),
                            _ => Target::Track(id),
                        }
                    },
                    at: *at,
                    rename: false,
                }])
            }
            Input::Press {
                at, held: keys, clicks, ..
            } => {
                (self.row, self.select_on_release) = (None, None);
                self.pressed(geometry, *at, *keys, *clicks)
            }
            Input::Move { at, held } => {
                if let Some(resize) = &self.resize {
                    return Out::Preview {
                        actions: Vec::new(),
                        readout: Some(format!("{} px", resize.at(at.y))),
                    };
                }
                if let Some(knob) = &self.knob {
                    return knob.turn(&self.scene.borrow(), *at, held.shift, false);
                }
                let scene = self.scene.clone();
                if self.row.as_mut().is_some_and(|row| row.moved(&scene, geometry, *at)) {
                    Out::Preview {
                        actions: Vec::new(),
                        readout: None,
                    }
                } else {
                    Out::Nothing
                }
            }
            Input::Release { at, held: keys } => {
                if let Some(resize) = self.resize.take() {
                    return if (at.y - resize.press).abs() < 3. {
                        Out::Nothing
                    } else {
                        resize.change(Some(resize.at(at.y)))
                    };
                }
                if let Some(knob) = self.knob.take() {
                    return knob.turn(&self.scene.borrow(), *at, keys.shift, true);
                }
                let dragged = self.row.take().and_then(|mut row| {
                    if row.going.is_some() {
                        row.moved(&self.scene, geometry, *at);
                    }
                    row.release(&self.scene, keys.ctrl || keys.meta)
                });
                let select = self.select_on_release.take();
                match (dragged, select) {
                    // Dragged: moved, and what was dragged selected.
                    (Some(moves), _) if !moves.is_empty() => Out::Commit(moves),
                    (Some(_), _) => Out::Nothing,
                    (None, Some((track, how))) => {
                        let scene = self.scene.borrow();
                        let shown = crate::commands::shown_tracks(&scene.project, &scene.timeline);
                        let (edit, anchor) = crate::gesture::press_track(track, how, self.anchor, &shown);
                        self.anchor = Some(anchor);
                        // Tracks picked last: Delete takes them, not items picked before.
                        let no_items = Edit::Timeline(timeline::TimelineAction::SelectItems {
                            items: Vec::new(),
                            how: timeline::Pick::Only,
                        });
                        Out::Commit(vec![Act::Edit(no_items), Act::Edit(edit)])
                    }
                    (None, None) => Out::Nothing,
                }
            }
            Input::Cancel => {
                self.resize = None;
                if self.knob.take().is_some() {
                    let scene = self.scene.borrow();
                    *scene.knobs.borrow_mut() = Some(Vec::new());
                    if let Some(writer) = &scene.writer {
                        (writer.touch)(None);
                    }
                }
                (self.row, self.select_on_release) = (None, None);
                self.scene.borrow_mut().gesture = None;
                Out::Cancel
            }
            Input::Hover { .. } | Input::Wheel { .. } | Input::Key { .. } => Out::Nothing,
        }
    }
}

/// `track` opened, if it's a folder.
fn opened_folder(project: &project::ProjectState, track: TrackId) -> Out<Act> {
    if project.tracks.all().iter().any(|each| each.parent == Some(track)) {
        Out::Commit(vec![Act::Open(Opens::Folder(track))])
    } else {
        Out::Nothing
    }
}

/// The opening tool's id.
pub const OPEN: &str = "fts.open";

/// A double-click in the lanes: the item there opened in its editor; on a
/// folder's lane (its children's items drawn as one), the folder.
pub struct Open {
    scene: SceneRef,
}

impl Open {
    #[must_use]
    pub fn new(scene: SceneRef) -> Open {
        Open { scene }
    }
}

impl Tool for Open {
    type Action = Act;

    fn id(&self) -> &str {
        OPEN
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press { at, .. } => {
                let under = geometry.at(*at);
                if let Some(item) = under
                    .iter()
                    .filter(|anchor| anchor.kind == "item")
                    .find_map(|anchor| item_of_anchor(anchor))
                {
                    return Out::Commit(vec![Act::Open(Opens::Item(item))]);
                }
                pointer_at(geometry, *at)
                    .0
                    .track
                    .map_or(Out::Nothing, |track| opened_folder(&self.scene.borrow().project, track))
            }
            Input::Cancel => Out::Cancel,
            _ => Out::Nothing,
        }
    }
}

/// The right click's tool on the lanes.
pub const CLIPS: &str = "fts.clips";

/// A right click on a clip or on an empty lane: its menu
/// ([`crate::clip_menu`]). A clip that isn't selected is, first, as a click
/// on it would; the edit cursor stays where it is.
pub struct Clips {
    scene: SceneRef,
}

impl Clips {
    #[must_use]
    pub fn new(scene: SceneRef) -> Clips {
        Clips { scene }
    }

    fn menu(&self, geometry: &Geometry, at: Point) -> Out<Act> {
        let scene = self.scene.borrow();
        let (pointer, _) = pointer_at(geometry, at);
        let snapping = crate::snapping::Snapping::of(&scene.timeline.view, crate::ruler(&scene.project), false);
        let on_grid = snapping.time(pointer.seconds);
        let menu = |target| Act::Menu { target, at, rename: false };
        let Some(anchor) = item_under(&scene, geometry, at) else {
            return pointer
                .track
                .map_or(Out::Nothing, |track| Out::Commit(vec![menu(Target::Lane(track, on_grid))]));
        };
        let presence = &scene.timeline.presence;
        let guid = anchor.id.strip_prefix("item:").unwrap_or_default();
        // A stretch of a folder's comp is an area over the tracks inside it.
        let passage = comp_passage(&scene, anchor);
        let span = guid.split_once(":passage:").map_or(guid, |(span, _)| span);
        let items = crate::folds::items_of(&scene.project, &scene.timeline.view.folded, span)
            .or_else(|| item_of_anchor(anchor).map(|item| vec![item]))
            .unwrap_or_default();
        let under = |id: &&item::ItemId| {
            let item = scene.project.items.get(**id);
            item.is_some_and(|item| item.position <= pointer.seconds && pointer.seconds < item.end())
        };
        let Some(&item) = items.iter().find(under).or(items.first()) else {
            return Out::Nothing;
        };
        let in_area = geometry.at(at).iter().any(|anchor| anchor.kind == "razor");
        let picked = items.iter().all(|item| presence.items.contains(item));
        let mut edits = Vec::new();
        if let Some(areas) = passage.filter(|_| !in_area) {
            edits.push(clicked(&scene, None, false));
            edits.push(
                timeline::TimelineAction::SetRazor {
                    areas,
                    how: timeline::Pick::Only,
                }
                .into(),
            );
        } else if !in_area {
            edits.extend((!picked).then(|| clicked(&scene, Some(guid), false)));
            edits.extend(drag::razor_gone(&scene.timeline, false));
        }
        // The line nearest may be past the clip's edge: then where it is.
        let holds = |seconds: f64| {
            let item = scene.project.items.get(item);
            item.is_some_and(|item| item.position < seconds && seconds < item.end())
        };
        let seconds = if holds(on_grid) { on_grid } else { pointer.seconds };
        let mut asked = acts(edits);
        asked.push(menu(Target::Clip(item, seconds)));
        Out::Commit(asked)
    }
}

impl Tool for Clips {
    type Action = Act;

    fn id(&self) -> &str {
        CLIPS
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        match input {
            Input::Press { at, .. } => self.menu(geometry, *at),
            Input::Cancel => Out::Cancel,
            _ => Out::Nothing,
        }
    }
}

/// The bands tool's id.
pub const BANDS: &str = "fts.bands";

/// The bands under the ruler, as the view publishes them (`band`, its
/// `band` field the band's name; a tempo mark's chips `band@tempo` and
/// `band@signature`, their `index` the tempo point's, -1 the song's own): a
/// click on the regions' or the markers' band moves the playhead there
/// (the ruler's own click); a double-click on a tempo or a meter types it
/// again, elsewhere on the tempo band adds a tempo point on that bar, on
/// the key band types a key there, on the chord band types the chord there.
pub struct Bands {
    tempo: Option<crate::song_lanes::tempo_band::Drag>,
    drag: Option<marks::Drag>,
    scene: SceneRef,
}

impl Bands {
    #[must_use]
    pub fn new(scene: SceneRef) -> Bands {
        Bands {
            scene,
            drag: None,
            tempo: None,
        }
    }
}

impl Tool for Bands {
    type Action = Act;

    fn id(&self) -> &str {
        BANDS
    }

    fn marks(&self, _: &Geometry) -> Vec<Mark> {
        Vec::new()
    }

    fn input(&mut self, geometry: &Geometry, input: &Input) -> Out<Act> {
        use crate::song_lanes::tempo_band;
        let Input::Press {
            at, clicks, button, held, ..
        } = input
        else {
            if let Some(drag) = self.tempo {
                let scene = self.scene.borrow();
                let change = |at| drag.change(&scene.project.tempo, at, scene.pixels_per_second);
                return match input {
                    Input::Cancel => {
                        self.tempo = None;
                        Out::Cancel
                    }
                    Input::Move { at, .. } => {
                        let readout = change(*at).map(|(_, text)| text);
                        let actions = readout
                            .iter()
                            .map(|text| Act::TempoDraft(scene.on_screen(*at), text.clone()))
                            .collect();
                        Out::Preview { actions, readout }
                    }
                    Input::Release { at, .. } => {
                        self.tempo = None;
                        change(*at).map_or(Out::Cancel, |(edit, _)| Out::Commit(vec![Act::Edit(edit)]))
                    }
                    _ => Out::Nothing,
                };
            }
            return match input {
                Input::Cancel => {
                    self.drag = None;
                    Out::Cancel
                }
                Input::Move { at, held, .. } if self.drag.is_some() => {
                    let changes = self
                        .drag
                        .and_then(|d| d.changes(&self.scene.borrow(), at.x, *held))
                        .unwrap_or_default();
                    Out::Preview {
                        actions: changes.into_iter().map(Act::MarkDraft).collect(),
                        readout: None,
                    }
                }
                Input::Release { at, held } => {
                    let Some(d) = self.drag.take() else { return Out::Nothing };
                    let scene = self.scene.borrow();
                    if (at.x - d.press.x).abs() < 3. {
                        if held.alt
                            && let Some(range) = d.selection(&scene)
                        {
                            return Out::Commit(vec![Act::Edit(Edit::Timeline(timeline::TimelineAction::SetTimeSelection {
                                range: Some(range),
                            }))]);
                        }
                        let mut edits = crate::gesture::seek(at.x, scene.pixels_per_second);
                        if let Some(Target::Marker(id) | Target::Region(id)) = d.target() {
                            let how = if held.shift || held.ctrl || held.meta {
                                timeline::Pick::Toggle
                            } else {
                                timeline::Pick::Only
                            };
                            if how == timeline::Pick::Only {
                                edits.push(timeline::TimelineAction::ClearSelection.into());
                                edits.push(timeline::TimelineAction::ClearRazor.into());
                                edits.push(timeline::TimelineAction::SetTimeSelection { range: None }.into());
                            }
                            edits.push(timeline::TimelineAction::SelectMarks { marks: vec![id], how }.into());
                        }
                        Out::Commit(acts(edits))
                    } else if let Some(changes) = d.changes(&scene, at.x, *held) {
                        let rides = scene.project.rides_carried(&changes);
                        let mut actions: Vec<project::ProjectAction> = changes.into_iter().map(Into::into).collect();
                        actions.extend(rides.map(project::ProjectAction::from));
                        let edit = if actions.len() == 1 {
                            Edit::Project(actions.remove(0))
                        } else {
                            Edit::Together(actions)
                        };
                        Out::Commit(vec![Act::Edit(edit)])
                    } else {
                        Out::Cancel
                    }
                }
                _ => Out::Nothing,
            };
        };
        self.drag = None;
        self.tempo = None;
        let under = geometry.at(*at);
        let Some(band) = under
            .iter()
            .find(|anchor| anchor.kind == "band")
            .map(|anchor| anchor.text("band").to_owned())
        else {
            return Out::Nothing;
        };
        let scene = self.scene.borrow();
        // Condensed, the flags share the regions' band.
        let compact = band == "regions" && !geometry.anchors.iter().any(|a| a.kind == "band" && a.text("band") == "markers");
        let flag = compact.then(|| marks::Drag::hit(&scene, "markers", *at)).flatten();
        if let Some(drag) = flag.or_else(|| marks::Drag::hit(&scene, &band, *at)) {
            if (*button == tool::Button::Right || *clicks == 2 || (band == "regions" && held.ctrl))
                && let Some(target) = drag.target()
            {
                return Out::Commit(vec![Act::Menu {
                    target,
                    at: *at,
                    rename: *clicks == 2,
                }]);
            }
            self.drag = Some(drag);
            return Out::Nothing;
        }
        let seconds = geometry.to_unit(Along::X, "seconds", at.x).unwrap_or(0.0).max(0.0);
        let bar = || tempo_band::nearest_bar(&scene.project.tempo, seconds);
        let index = |kind: &str| {
            under
                .iter()
                .find(|anchor| anchor.kind == kind)
                .map(|anchor| usize::try_from(anchor.num("index") as i64).ok())
        };
        let point_id = index("band@tempo")
            .or_else(|| index("band@signature"))
            .flatten()
            .and_then(|i| scene.project.tempo.point_id(i));
        if *button == tool::Button::Right || (band == "tempo" && held.ctrl) {
            if band == "tempo" {
                return Out::Commit(vec![Act::Menu {
                    target: Target::Tempo(point_id),
                    at: *at,
                    rename: false,
                }]);
            }
            return Out::Nothing;
        }
        if band == "tempo"
            && *clicks == 1
            && let Some(id) = point_id
        {
            self.tempo = Some(tempo_band::Drag {
                id,
                press: *at,
                curve: held.alt,
            });
            return Out::Nothing;
        }
        let retype = |what: crate::song_lanes::Retype| {
            Out::Commit(vec![Act::Retype(crate::song_lanes::Retyping {
                point_id,
                what,
                typed: String::new(),
                song: crate::song_lanes::SongHead::of(&scene.project),
            })])
        };
        match (band.as_str(), *clicks) {
            ("regions" | "markers", 2) => Out::Commit(vec![Act::Edit(Edit::Project(
                marker::MarkerAction::AddMarker {
                    marker: marker::Marker::new(marks::next(&scene.project.marks), seconds, ""),
                }
                .into(),
            ))]),
            ("regions", 1) => {
                self.drag = Some(marks::Drag::draw(&scene, *at));
                Out::Nothing
            }
            ("markers", 1) => Out::Commit(acts(crate::gesture::seek(at.x, scene.pixels_per_second))),
            ("tempo", 2) => match (index("band@signature"), index("band@tempo")) {
                (Some(index), _) => retype(crate::song_lanes::Retype::Signature { index }),
                (None, Some(index)) => retype(crate::song_lanes::Retype::Tempo { index }),
                (None, None) => Out::Commit(vec![Act::Edit(crate::song_lanes::add_tempo_point(&scene.project, bar()))]),
            },
            ("key", 2) => retype(crate::song_lanes::Retype::Key { at: bar() }),
            ("chords", 2) => retype(crate::song_lanes::retype_chords_at(&scene.project, seconds)),
            _ => Out::Nothing,
        }
    }
}

/// The tool a press there with those keys takes up, as presence shows it.
#[must_use]
pub fn tool_of(scene: &Scene, geometry: &Geometry, at: Point, keys: tool::Held) -> timeline::Tool {
    over(scene, geometry, at, keys).0
}

/// The tool a press there with those keys takes up, and the cursor over it
/// when its tool's own isn't right.
#[must_use]
pub fn over(scene: &Scene, geometry: &Geometry, at: Point, keys: tool::Held) -> (timeline::Tool, Option<&'static str>) {
    if at.x < 0.
        && geometry
            .at(at)
            .iter()
            .any(|a| a.kind == "tcp-row" && !a.flag("master") && a.rect.y + a.rect.h - at.y <= 4.)
    {
        return (timeline::Tool::Pointer, Some("ns-resize"));
    }
    if scene.multi_tool
        && let Some(zone) = crate::multi::marks(scene, geometry).into_iter().find(|mark| mark.rect.contains(at))
    {
        let across = zone.hit.is_some_and(|hit| hit.cursor == "ew-resize");
        return (timeline::Tool::Pointer, Some(if across { "ew-resize" } else { "ns-resize" }));
    }
    taken(scene, geometry, at, held(keys)).map_or((timeline::Tool::Pointer, None), |grab| (drag::tool_of(&grab), grab.cursor()))
}

#[cfg(test)]
mod tests;
