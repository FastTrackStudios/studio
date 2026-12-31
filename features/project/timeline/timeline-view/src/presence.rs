//! Everyone's presence over the lanes, this person's own included: time
//! selections, razor areas, selected tracks and items, edit cursors,
//! marquees and items on their way, and (in their own leaf, since they move
//! most) other people's pointers. Each is a page of the look that carries
//! the person (`person.*`, the spec's `PERSON`), so a theme decides how
//! collaboration looks; this module only places them, from presence in the
//! document's units (`timeline_view_model::people`), never from pixels
//! someone else's window had.
//!
//! The arrangement's canvas draws them ([`arrangement_canvas::Overlay`]):
//! [`shown`] says, as a plain function, each page, its fields and where it
//! goes in time and rows; [`Selections`] and [`Pointers`] are leaves that
//! hand the canvas what [`shown`] says, and draw no element. This person's
//! selection, razor areas and time selection are published with the lanes'
//! geometry too (`selection`, `razor:<n>`, `time-selection`).

use ::theme::current::use_look;
use ::theme::look::{Color, Look};
use ::theme::pages::Values;
use arrangement_canvas::Over;
use std::collections::HashMap;

use item::ItemId;
use timeline::{Gesture, Range, Reshape};
use timeline_view_model::people::{self, Someone};
use track::TrackId;

use crate::prelude::*;
use timeline_lanes::painted;
use timeline_view_model::drag::{gain, land::Landing};

/// Where things are in the lanes, as this window draws them: what presence
/// is placed against. Changes when the lanes do, not when anyone moves.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Lanes {
    /// Each row's track (none for an envelope lane), top and height.
    pub rows: Vec<(Option<TrackId>, f32, f32)>,
    /// The tracks, top to bottom, and their names.
    pub tracks: Vec<(TrackId, String)>,
    /// Each track's folder, if it's in one.
    pub folders: Vec<(TrackId, TrackId)>,
    /// Every item: where it is and what it's called, in its colour; by id.
    pub items: Shared<Vec<Placed>>,
    /// Each shut folder's spans: the items each was made from.
    pub spans: Shared<Vec<timeline_view_model::folds::Span>>,
    /// The tracks whose take lanes show: an item there is on its lane.
    pub banded: Vec<TrackId>,
    pub pixels_per_second: f32,
    /// The lanes' full size.
    pub width: f32,
    pub height: f32,
}

/// A value shared by reference: equal at once to another sharing it (a
/// leaf's props compared each render without walking 25,000 items).
#[derive(Debug, Default)]
pub(crate) struct Shared<T>(std::sync::Arc<T>);

impl<T> Shared<T> {
    pub fn new(value: T) -> Shared<T> {
        Shared(std::sync::Arc::new(value))
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Shared<T> {
        Shared(self.0.clone())
    }
}

impl<T: PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Shared<T>) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl<T> std::ops::Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

/// An item, as presence needs it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    pub id: ItemId,
    pub track: TrackId,
    pub start: f64,
    pub end: f64,
    pub name: std::sync::Arc<str>,
    pub colour: Color,
    /// An audio item's own gain, dB.
    pub gain: Option<f64>,
    /// Its kind's lane down its track's row (top and height, of 1), where
    /// the track has one for each.
    pub band: Option<(f64, f64)>,
}

impl Placed {
    /// Where it is down its track's row, `top` and `height`.
    pub(crate) fn within(&self, (top, height): (f32, f32)) -> (f32, f32) {
        self.band
            .map_or((top, height), |(down, share)| (top + height * down as f32, height * share as f32))
    }

    /// Its span, at least wide enough to see.
    fn span(&self) -> Place {
        Place::Span {
            start: self.start,
            end: self.end,
            min: 2.0,
        }
    }
}

impl Lanes {
    /// The item `id`, where it's placed (the items are kept by id).
    pub(crate) fn item(&self, id: ItemId) -> Option<&Placed> {
        let items = &self.items.0;
        items.binary_search_by_key(&id, |placed| placed.id).ok().map(|at| &items[at])
    }

    pub(crate) fn row(&self, track: TrackId) -> Option<(f32, f32)> {
        self.rows
            .iter()
            .find(|(t, _, _)| *t == Some(track))
            .map(|(_, top, height)| (*top, *height))
    }

    fn x(&self, seconds: f64) -> f32 {
        seconds as f32 * self.pixels_per_second
    }

    fn span(&self, range: Range) -> (f32, f32) {
        (
            self.x(range.start),
            ((range.end - range.start) as f32 * self.pixels_per_second).max(1.0),
        )
    }

    fn folder_of(&self, track: TrackId) -> Option<TrackId> {
        self.folders.iter().find(|(inside, _)| *inside == track).map(|(_, folder)| *folder)
    }

    /// How deep `track` is in folders (0: at the top).
    fn depth_of(&self, track: TrackId) -> u32 {
        let (mut depth, mut at) = (0, self.folder_of(track));
        while let Some(folder) = at {
            depth += 1;
            at = self.folder_of(folder);
        }
        depth
    }

    /// Whether `track` is `folder` or in it, however deep.
    fn within(&self, track: TrackId, folder: TrackId) -> bool {
        let mut at = Some(track);
        while let Some(here) = at {
            if here == folder {
                return true;
            }
            at = self.folder_of(here);
        }
        false
    }

    /// Where tracks dropped after `after` land, down the rows: under its
    /// row when they go into it, else under the last row of what's in it.
    fn row_through(&self, after: TrackId, into: bool) -> Option<f32> {
        self.rows
            .iter()
            .filter(|(track, _, _)| track.is_some_and(|track| if into { track == after } else { self.within(track, after) }))
            .map(|(_, top, height)| top + height)
            .reduce(f32::max)
    }

    fn name_of(&self, track: TrackId) -> &str {
        self.tracks.iter().find(|(t, _)| *t == track).map_or("", |(_, name)| name.as_str())
    }

    fn order(&self) -> Vec<TrackId> {
        self.tracks.iter().map(|(t, _)| *t).collect()
    }

    /// Where a spot is: its time across, its track's row and how far down it.
    fn at(&self, spot: timeline::Spot) -> (f32, f32) {
        let y = spot
            .track
            .and_then(|track| self.row(track))
            .map_or(0.0, |(top, height)| top + height * spot.down as f32);
        (self.x(spot.seconds), y)
    }
}

/// The fields every presence page binds: who it's about.
pub(crate) fn person_values(someone: &Someone) -> Values {
    Values::new()
        .text("person.name", &someone.name)
        .color("person.color", painted::person(someone.hue))
        .text("person.initials", &someone.initials)
        .text("person.role", &someone.role)
        .text("person.seat", &someone.seat)
        .flag("person.is_me", someone.is_me)
        .flag("person.active", someone.active())
        .num("person.idle", someone.idle_seconds)
        .text("person.following", &someone.following)
}

/// The size a page was drawn at in its pack: what a page placed at a point
/// (a pointer, a cursor's flag) is drawn at.
pub(crate) fn authored(look: &Look, role: &str, or: (f32, f32)) -> (f32, f32) {
    look.pages
        .theme_of(role)
        .and_then(|theme| theme.authored_size(role))
        .map_or(or, |(w, h)| (w as f32, h as f32))
}

/// One presence page placed in the lanes: what it is (`item`, `razor`,
/// `pointer`…), whose, and the page over the lanes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub kind: &'static str,
    pub person: std::sync::Arc<str>,
    pub over: Over,
}

/// A number for what a page's drawing depends on.
fn key_of(role: &str, values: &Values) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    role.hash(&mut hasher);
    values.key().hash(&mut hasher);
    hasher.finish()
}

/// Where a presence page goes: across a time span (at least `min` pixels
/// wide), at a time (`width` pixels wide), or across the whole view; between
/// `top` and `top + height` in the rows.
pub(crate) enum Place {
    Span { start: f64, end: f64, min: f64 },
    At { at: f64, width: f64 },
    Row,
}

pub(crate) fn over(role: &'static str, values: Values, place: Place, (top, height): (f32, f32), layer: u8) -> Over {
    let key = key_of(role, &values);
    over_of(role, (values, key), place, (top, height), layer)
}

/// [`over`], its fields' key already worked out.
fn over_of(role: &'static str, (values, key): (Values, u64), place: Place, (top, height): (f32, f32), layer: u8) -> Over {
    let (start, end, width, full_width) = match place {
        Place::Span { start, end, min } => (start, Some(end.max(start)), min, false),
        Place::At { at, width } => (at, None, width, false),
        Place::Row => (0.0, None, 0.0, true),
    };
    Over {
        page: role,
        values,
        key,
        start,
        end,
        width,
        top: f64::from(top),
        height: f64::from(height),
        full_width,
        layer,
        glide: None,
    }
}

/// The items that go along with this person's selection (its groups, the
/// kit's other mics) and aren't selected themselves: each its own box, in
/// the look's `selection.along`.
fn alongside(lanes: &Lanes, me: &Someone, along: &[ItemId]) -> Vec<Shown> {
    let values = person_values(me);
    let person: std::sync::Arc<str> = me.name.as_str().into();
    along
        .iter()
        .filter_map(|id| lanes.item(*id))
        .filter_map(|item| {
            let (top, height) = item.within(lanes.row(item.track)?);
            let values = values.clone().text("item.name", &item.name).color("item.color", item.colour);
            Some(Shown {
                kind: "along",
                person: person.clone(),
                over: over("selection.along", values, item.span(), (top + 1.0, height - 3.0), 7),
            })
        })
        .collect()
}

/// Everything presence draws for `someone` but their pointer.
pub(crate) fn shown(look: &Look, lanes: &Lanes, someone: &Someone) -> Vec<Shown> {
    let me = person_values(someone);
    let person: std::sync::Arc<str> = someone.name.as_str().into();
    let mut out = Vec::new();
    // `out` handed in: what a big song's selection adds is added apart.
    let put_in =
        |out: &mut Vec<Shown>, kind: &'static str, role: &'static str, place: Place, rows: (f32, f32), values: Values, layer: u8| {
            out.push(Shown {
                kind,
                person: person.clone(),
                over: over(role, values, place, rows, layer),
            });
        };
    // Selected tracks, along their rows.
    for track in &someone.presence.tracks {
        if let Some((top, height)) = lanes.row(*track) {
            let values = me.clone().text("track.name", lanes.name_of(*track));
            put_in(&mut out, "track", "selection.track", Place::Row, (top, height), values, 4);
        }
    }
    // The time selection, over every lane: being dragged, or held.
    if let Some((range, drawing)) = people::time_selection(someone) {
        put_in(
            &mut out,
            "time",
            "selection.time",
            Place::Span {
                start: range.start,
                end: range.end,
                min: 1.0,
            },
            (0.0, lanes.height),
            me.clone().flag("gesture.drawing", drawing),
            5,
        );
    }
    // Razor areas: held, moved along, or being drawn.
    for area in people::razors(&lanes.order(), someone) {
        if let Some((top, height)) = lanes.row(area.track) {
            put_in(
                &mut out,
                "razor",
                "razor",
                Place::Span {
                    start: area.range.start,
                    end: area.range.end,
                    min: 1.0,
                },
                (top, height),
                me.clone().flag("gesture.drawing", area.drawing),
                6,
            );
        }
    }
    // Edit cursors: someone else's (this person's is the canvas's own).
    if !someone.is_me {
        let (w, _) = authored(look, "cursor.edit", (1.0, 1.0));
        put_in(
            &mut out,
            "cursor",
            "cursor.edit",
            Place::At {
                at: someone.presence.edit_cursor,
                width: f64::from(w),
            },
            (0.0, lanes.height),
            me.clone(),
            7,
        );
    }
    // Selected items: their own box, the item's, along each row in turn. A
    // cut take's slices share a name and a colour: their fields are filled
    // in once.
    let mut items: Vec<(&Placed, (f32, f32))> = people::selected_items(someone)
        .iter()
        .filter_map(|id| lanes.item(*id))
        .filter_map(|item| Some((item, item.within(lanes.row(item.track)?))))
        .collect();
    items.sort_by(|(a, (a_top, _)), (b, (b_top, _))| a_top.total_cmp(b_top).then(a.start.total_cmp(&b.start)));
    let mut filled: HashMap<(&str, Color), (Values, u64)> = HashMap::new();
    for (item, (top, height)) in &items {
        let (values, key) = filled
            .entry((&item.name, item.colour))
            .or_insert_with(|| {
                let values = me.clone().text("item.name", &item.name).color("item.color", item.colour);
                let key = key_of("selection.item", &values);
                (values, key)
            })
            .clone();
        out.push(Shown {
            kind: "item",
            person: person.clone(),
            over: over_of("selection.item", (values, key), item.span(), (top + 1.0, height - 3.0), 8),
        });
    }
    // Their gain lines, to take hold of.
    if someone.is_me {
        let key = key_of("marquee", &me);
        for (item, (top, height)) in &items {
            let wide = (item.end - item.start) * f64::from(lanes.pixels_per_second) >= gain::LEAST_PX.0;
            if let Some(db) = item.gain.filter(|_| wide && !lanes.banded.contains(&item.track)) {
                out.push(Shown {
                    kind: "gain",
                    person: person.clone(),
                    over: over_of("marquee", (me.clone(), key), item.span(), gain_line(db, (*top, *height)), 8),
                });
            }
        }
    }
    // A shut folder's span, when all it was made from is selected (old
    // Studio's): its own items are hidden in the fold.
    let selected: std::collections::HashSet<ItemId> = people::selected_items(someone).iter().copied().collect();
    for span in lanes
        .spans
        .iter()
        .filter(|span| !span.items.is_empty() && span.items.iter().all(|id| selected.contains(id)))
    {
        if let Some((top, height)) = lanes.row(span.folder) {
            if someone.is_me
                && !lanes.banded.contains(&span.folder)
                && (span.end - span.start) * f64::from(lanes.pixels_per_second) >= gain::LEAST_PX.0
                && let Some(db) = span.items.first().and_then(|id| lanes.item(*id)).and_then(|item| item.gain)
            {
                put_in(
                    &mut out,
                    "gain",
                    "marquee",
                    Place::Span {
                        start: span.start,
                        end: span.end,
                        min: 2.0,
                    },
                    gain_line(db, (top, height)),
                    me.clone(),
                    8,
                );
            }
            let values = me.clone().text("item.name", lanes.name_of(span.folder));
            put_in(
                &mut out,
                "item",
                "selection.item",
                Place::Span {
                    start: span.start,
                    end: span.end,
                    min: 2.0,
                },
                (top + 1.0, height - 3.0),
                values,
                8,
            );
        }
    }
    // What they're in the middle of.
    match &someone.gesture {
        Some(Gesture::Marquee { from, to }) => {
            let (from_y, to_y) = (lanes.at(*from).1, lanes.at(*to).1);
            let (start, end) = (from.seconds.min(to.seconds), from.seconds.max(to.seconds));
            put_in(
                &mut out,
                "marquee",
                "marquee",
                Place::Span { start, end, min: 1.0 },
                (from_y.min(to_y), (to_y - from_y).abs().max(1.0)),
                me.clone(),
                10,
            );
        }
        Some(Gesture::Item {
            item,
            how,
            track,
            start,
            end,
            fade_in,
            fade_out,
        }) => {
            if let Some((top, height)) = lanes.row(*track) {
                let placed = lanes.item(*item);
                let values = me
                    .clone()
                    .text("gesture.how", how_name(*how))
                    .text("item.name", placed.map_or("", |placed| &*placed.name))
                    .color("item.color", placed.map_or(Color::rgb(128, 128, 128), |placed| placed.colour))
                    .num("item.fade_in", *fade_in * f64::from(lanes.pixels_per_second))
                    .num("item.fade_out", *fade_out * f64::from(lanes.pixels_per_second));
                put_in(
                    &mut out,
                    "ghost",
                    "drag.ghost",
                    Place::Span {
                        start: *start,
                        end: *end,
                        min: 2.0,
                    },
                    (top + 1.0, height - 3.0),
                    values,
                    9,
                );
            }
        }
        Some(Gesture::Swipe { track, range }) => {
            if let Some((top, height)) = lanes.row(*track) {
                put_in(
                    &mut out,
                    "ghost",
                    "drag.ghost",
                    Place::Span {
                        start: range.start,
                        end: range.end,
                        min: 1.0,
                    },
                    (top + 1.0, height - 3.0),
                    me.clone().text("gesture.how", "swipe"),
                    9,
                );
            }
        }
        // Tracks dragged in the panel: a line where they'd land, as deep as
        // their folder, its name when it's one.
        Some(Gesture::Tracks { tracks, after, parent }) => {
            let gap = match after {
                Some(after) => lanes.row_through(*after, *parent == Some(*after)),
                None => lanes.rows.iter().find_map(|(track, top, _)| track.map(|_| *top)),
            };
            if let Some(y) = gap {
                let depth = parent.map_or(0, |parent| lanes.depth_of(parent) + 1);
                let first = tracks.first().map_or("", |track| lanes.name_of(*track));
                let values = me
                    .clone()
                    .num("drop.depth", f64::from(depth))
                    .text("drop.into", parent.map_or("", |parent| lanes.name_of(parent)))
                    .flag("drop.inside", parent.is_some() && parent == after)
                    .text("drop.name", first)
                    .num("drop.count", tracks.len() as f64);
                put_in(&mut out, "drop", "drag.tracks", Place::Row, (y - 9.0, 18.0), values, 11);
            }
        }
        // Drawn above: razor areas being drawn or moved, time being selected.
        Some(Gesture::Razor { .. } | Gesture::MoveRazor { .. } | Gesture::Time { .. }) | None => {}
    }
    out
}

/// Where an item's gain line is drawn, in its track's row.
fn gain_line(db: f64, (top, height): (f32, f32)) -> (f32, f32) {
    (top + (height - 3.0) * gain::line(db) as f32, 2.0)
}

/// Everything this person's drag takes along, as letting go would leave it:
/// each item's ghost, saying what its box doesn't show (its gain, its rate),
/// and its gain line where it's dragged to.
pub(crate) fn landing(look_at: &Lanes, me: &Someone, landings: &[Landing]) -> Vec<Shown> {
    let person = person_values(me);
    let mut out = Vec::new();
    for landing in landings {
        let (Some((top, height)), placed) = (look_at.row(landing.track), look_at.item(landing.item)) else {
            continue;
        };
        let (top, height) = placed
            .filter(|placed| placed.track == landing.track)
            .map_or((top, height), |placed| placed.within((top, height)));
        let name = landing
            .readout()
            .unwrap_or_else(|| placed.map_or(String::new(), |placed| placed.name.to_string()));
        let values = person
            .clone()
            .text("gesture.how", how_name(landing.how))
            .text("item.name", &name)
            .color("item.color", placed.map_or(Color::rgb(128, 128, 128), |placed| placed.colour))
            .num("item.fade_in", landing.fade_in * f64::from(look_at.pixels_per_second))
            .num("item.fade_out", landing.fade_out * f64::from(look_at.pixels_per_second));
        let span = || Place::Span {
            start: landing.start,
            end: landing.end,
            min: 2.0,
        };
        out.push(Shown {
            kind: "ghost",
            person: me.name.as_str().into(),
            over: over("drag.ghost", values, span(), (top + 1.0, height - 3.0), 9),
        });
        if let Some(db) = landing.gain.filter(|_| !look_at.banded.contains(&landing.track)) {
            out.push(Shown {
                kind: "gain",
                person: me.name.as_str().into(),
                over: over("marquee", person.clone(), span(), gain_line(db, (top, height)), 10),
            });
        }
    }
    out
}

/// Someone else's pointer: the page drawn at its authored size with its tip
/// at the pointer, the tool it holds and the track it's over its fields.
pub(crate) fn pointer(look: &Look, lanes: &Lanes, someone: &Someone) -> Option<Shown> {
    if someone.is_me {
        return None;
    }
    let (spot, tool) = someone.pointer?;
    let size = authored(look, "cursor.other", (80.0, 24.0));
    let track = spot.track.map_or("", |track| lanes.name_of(track));
    let values = person_values(someone)
        .text("pointer.tool", people::tool_name(tool))
        .text("pointer.track", track);
    let top = lanes.at(spot).1;
    // Gliding from where it was drawn: heard a few dozen times a second.
    let glide = Some({
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        someone.key.hash(&mut hasher);
        hasher.finish()
    });
    Some(Shown {
        kind: "pointer",
        person: someone.name.as_str().into(),
        over: Over {
            glide,
            ..over(
                "cursor.other",
                values,
                Place::At {
                    at: spot.seconds,
                    width: f64::from(size.0),
                },
                (top, size.1),
                30,
            )
        },
    })
}

fn how_name(how: Reshape) -> &'static str {
    match how {
        Reshape::Move => "move",
        Reshape::Copy => "copy",
        Reshape::Trim => "trim",
        Reshape::Fade => "fade",
        Reshape::Slip => "slip",
        Reshape::Stretch => "stretch",
        Reshape::Gain => "gain",
        Reshape::Roll => "roll",
    }
}

/// Everyone's selections, razor areas, edit cursors and what they're in
/// the middle of: `people` (pointers left out, so a pointer moving doesn't
/// redraw this), and this person, `me`, with `mine`, the gesture this
/// window is in the middle of (a leaf of its own: dragging redraws this,
/// not the arrangement), handed to the canvas as its overlay's first part.
/// The guids of the items `items` are, and of each shut folder's span all
/// of whose items are among them: what the canvas says is selected.
fn selected_guids(lanes: &Lanes, items: &[ItemId]) -> std::collections::HashSet<std::sync::Arc<str>> {
    let picked: std::collections::HashSet<ItemId> = items.iter().copied().collect();
    let mut numbered: HashMap<TrackId, usize> = HashMap::new();
    let spans = lanes.spans.iter().filter_map(|span| {
        let n = numbered.entry(span.folder).or_default();
        *n += 1;
        (!span.items.is_empty() && span.items.iter().all(|id| picked.contains(id))).then(|| timeline_view_model::folds::span_guid(span, *n))
    });
    items
        .iter()
        .map(|id| timeline_view_model::item_guid(*id))
        .chain(spans.collect::<Vec<_>>())
        .map(std::sync::Arc::from)
        .collect()
}

#[component]
pub(crate) fn Selections(
    people: Memo<Vec<Someone>>,
    me: Someone,
    mine: Signal<Option<Gesture>>,
    landings: Signal<Vec<Landing>>,
    along: Shared<Vec<ItemId>>,
    lanes: Lanes,
    overlay: arrangement_canvas::Overlay,
    selected: arrangement_canvas::Selected,
) -> Element {
    crate::Renders::count(|renders| &renders.selections);
    let look = use_look();
    let mine = mine();
    // An item dragged is drawn from the landings, with all that goes along.
    let dragged = matches!(mine, Some(Gesture::Item { .. })) && !landings.read().is_empty();
    let me = Someone {
        gesture: mine.filter(|_| !dragged),
        is_me: true,
        ..me
    };
    // Each person's drawn as last time unless they, the lanes or the look
    // changed: one person's selection moving draws only theirs again.
    let kept = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(Kept::default())));
    let mut kept = kept.borrow_mut();
    let look_key = std::sync::Arc::as_ptr(&look) as usize;
    // Said again only when it's others: a drag draws this every frame.
    let picked = people::selected_items(&me);
    if kept.picked != picked || kept.lanes.as_ref().is_none_or(|was| was.spans != lanes.spans) {
        kept.picked = picked.to_vec();
        selected.set(selected_guids(&lanes, picked));
    }
    if kept.lanes.as_ref() != Some(&lanes) || kept.look != look_key {
        (kept.lanes, kept.look) = (Some(lanes.clone()), look_key);
        kept.people.clear();
        kept.along = None;
    }
    let mut now: HashMap<String, (Someone, Vec<Over>)> = HashMap::new();
    let mut everyone: Vec<Over> = Vec::new();
    for someone in people.read().iter().chain(std::iter::once(&me)) {
        let drawn = match kept.people.remove(&someone.key) {
            Some((was, drawn)) if was == *someone => drawn,
            _ => shown(&look, &lanes, someone).into_iter().map(|shown| shown.over).collect(),
        };
        everyone.extend(drawn.iter().cloned());
        now.insert(someone.key.clone(), (someone.clone(), drawn));
    }
    kept.people = now;
    if kept.along.as_ref().is_none_or(|(was, _)| *was != along) {
        let drawn = alongside(&lanes, &me, &along).into_iter().map(|shown| shown.over).collect();
        kept.along = Some((along, drawn));
    }
    everyone.extend(kept.along.iter().flat_map(|(_, drawn)| drawn.iter().cloned()));
    if dragged {
        everyone.extend(landing(&lanes, &me, &landings.read()).into_iter().map(|shown| shown.over));
    }
    overlay.set(0, everyone);
    rsx! {}
}

/// What the selections leaf drew last: each person's, and the lanes and
/// look they were drawn against.
#[derive(Default)]
struct Kept {
    lanes: Option<Lanes>,
    /// The items the canvas was last told are selected.
    picked: Vec<ItemId>,
    look: usize,
    people: HashMap<String, (Someone, Vec<Over>)>,
    /// What went along with this person's selection, as drawn.
    along: Option<(Shared<Vec<ItemId>>, Vec<Over>)>,
}

/// Other people's pointers, handed to the canvas as its overlay's second part.
#[component]
pub(crate) fn Pointers(people: Memo<Vec<Someone>>, lanes: Lanes, overlay: arrangement_canvas::Overlay) -> Element {
    crate::Renders::count(|renders| &renders.pointers);
    let look = use_look();
    let pointers: Vec<Over> = people
        .read()
        .iter()
        .filter_map(|someone| pointer(&look, &lanes, someone))
        .map(|shown| shown.over)
        .collect();
    overlay.set(1, pointers);
    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use timeline_view_model::people::Someone;

    const DRUMS: TrackId = TrackId(1);
    const KICK: TrackId = TrackId(2);
    const BASS: TrackId = TrackId(3);

    /// Three rows of 60 pixels at 100 pixels a second, a kick item and a
    /// bass item.
    fn lanes() -> Lanes {
        let item = |id, track, start, end, name: &str| Placed {
            id: ItemId(id),
            track,
            start,
            end,
            name: name.into(),
            colour: Color::rgb(90, 90, 90),
            gain: None,
            band: None,
        };
        Lanes {
            rows: vec![(Some(DRUMS), 0.0, 60.0), (Some(KICK), 60.0, 60.0), (Some(BASS), 120.0, 60.0)],
            tracks: vec![(DRUMS, "Drums".into()), (KICK, "Kick".into()), (BASS, "Bass".into())],
            folders: vec![(KICK, DRUMS)],
            items: Shared::new(vec![item(10, KICK, 0.0, 4.0, "Kick In"), item(11, BASS, 2.0, 8.0, "Bass DI")]),
            spans: Shared::default(),
            banded: Vec::new(),
            pixels_per_second: 100.0,
            width: 2_000.0,
            height: 180.0,
        }
    }

    /// Someone else, doing a bit of everything.
    fn sam() -> Someone {
        let mut sam = Someone {
            key: "2-2".into(),
            name: "Sam Lee".into(),
            initials: "SL".into(),
            hue: 200,
            ..Someone::default()
        };
        sam.presence.edit_cursor = 3.0;
        sam.presence.time_selection = Some(Range { start: 1.0, end: 2.0 });
        sam.presence.razor = vec![timeline::RazorArea {
            track: DRUMS,
            range: Range { start: 4.0, end: 5.0 },
        }];
        sam.presence.items = vec![ItemId(10)];
        sam.presence.tracks = vec![KICK];
        sam.pointer = Some((
            timeline::Spot {
                seconds: 2.5,
                track: Some(BASS),
                down: 0.5,
            },
            timeline::Tool::Razor,
        ));
        sam.gesture = Some(Gesture::Item {
            item: ItemId(11),
            how: Reshape::Copy,
            track: DRUMS,
            start: 6.0,
            end: 12.0,
            fade_in: 0.0,
            fade_out: 0.0,
        });
        sam
    }

    fn absurd() -> Arc<Look> {
        let pack = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/packs/absurd");
        Arc::new(Look::open(&pack, None, Some(&Look::fts())).expect("the test pack reads"))
    }

    /// A record's page drawn at the size the canvas gives it.
    fn svg(look: &Look, lanes: &Lanes, shown: &Shown) -> String {
        let over = &shown.over;
        let width = match over.end {
            _ if over.full_width => f64::from(lanes.width),
            Some(end) => ((end - over.start) * f64::from(lanes.pixels_per_second)).max(over.width),
            None => over.width,
        };
        painted::draw_with(
            look,
            over.page,
            (width as f32, over.height as f32),
            &over.values,
            "",
            None,
            &mut |_, _| {},
        )
        .svg
        .clone()
    }

    fn of<'a>(all: &'a [Shown], kind: &str) -> Vec<&'a Shown> {
        all.iter().filter(|shown| shown.kind == kind).collect()
    }

    #[test]
    fn a_shut_folders_span_is_outlined_when_all_it_holds_is_selected() {
        let look = Look::fts();
        // Drums shut: its row draws one span, made of the kick item and one
        // more.
        let mut lanes = lanes();
        lanes.rows = vec![(Some(DRUMS), 0.0, 60.0), (Some(BASS), 60.0, 60.0)];
        lanes.spans = Shared::new(vec![timeline_view_model::folds::Span {
            lane: None,
            folder: DRUMS,
            start: 0.0,
            end: 6.0,
            items: vec![ItemId(10), ItemId(12)],
        }]);
        let mut sam = Someone {
            name: "Sam".into(),
            initials: "SA".into(),
            hue: 200,
            ..Someone::default()
        };
        sam.presence.items = vec![ItemId(10)];
        assert!(
            of(&shown(&look, &lanes, &sam), "item").is_empty(),
            "half of it: not outlined, and the kick's own row isn't drawn"
        );
        sam.presence.items = vec![ItemId(10), ItemId(12)];
        let all = shown(&look, &lanes, &sam);
        let items = of(&all, "item");
        assert_eq!(items.len(), 1);
        assert_eq!(
            (items[0].over.start, items[0].over.end, items[0].over.top, items[0].over.height),
            (0.0, Some(6.0), 1.0, 57.0),
            "over the span, on the folder's row"
        );
    }

    #[test]
    fn the_canvas_is_told_each_item_selected_and_each_span_all_of_whose_items_are() {
        let mut lanes = lanes();
        let span = |start, items: Vec<u64>| timeline_view_model::folds::Span {
            lane: None,
            folder: DRUMS,
            start,
            end: start + 1.0,
            items: items.into_iter().map(ItemId).collect(),
        };
        lanes.spans = Shared::new(vec![span(0.0, vec![10, 12]), span(4.0, vec![13])]);
        let guids = selected_guids(&lanes, &[ItemId(10), ItemId(12), ItemId(11)]);
        let mut guids: Vec<&str> = guids.iter().map(|guid| &**guid).collect();
        guids.sort_unstable();
        assert_eq!(guids, ["10", "11", "12", "folded:1:1"], "the second span's item isn't selected");
    }

    #[test]
    fn an_item_someone_else_has_selected_is_outlined_in_their_colour() {
        let look = Look::fts();
        let mut sam = Someone {
            name: "Sam".into(),
            initials: "SA".into(),
            hue: 200,
            ..Someone::default()
        };
        sam.presence.items = vec![ItemId(11)];
        let all = shown(&look, &lanes(), &sam);
        let items = of(&all, "item");
        assert_eq!(items.len(), 1, "one selected item, someone else's");
        assert_eq!(&*items[0].person, "Sam");
        // Over the bass item, in its row less its edges.
        assert_eq!(
            (items[0].over.start, items[0].over.end, items[0].over.top, items[0].over.height),
            (2.0, Some(8.0), 121.0, 57.0)
        );
        // Their hue as the page is handed it, hsl(200 70% 60%).
        assert!(svg(&look, &lanes(), items[0]).contains("rgb(82,177,224)"), "in their colour");
    }

    #[test]
    fn every_kind_of_someone_elses_presence_is_drawn_by_its_page_as_theirs() {
        let look = Look::fts();
        let lanes = lanes();
        let mut ana = Someone {
            key: "3-3".into(),
            name: "Ana".into(),
            initials: "AN".into(),
            hue: 84,
            ..Someone::default()
        };
        ana.gesture = Some(Gesture::Marquee {
            from: timeline::Spot {
                seconds: 1.0,
                track: Some(DRUMS),
                down: 0.2,
            },
            to: timeline::Spot {
                seconds: 3.0,
                track: Some(BASS),
                down: 0.8,
            },
        });
        let mut all = shown(&look, &lanes, &sam());
        all.extend(pointer(&look, &lanes, &sam()));
        for kind in ["time", "razor", "cursor", "item", "track", "ghost", "pointer"] {
            let found = of(&all, kind);
            assert_eq!(found.len(), 1, "Sam's {kind}");
            assert_eq!(&*found[0].person, "Sam Lee");
        }
        let anas = shown(&look, &lanes, &ana);
        assert_eq!(of(&anas, "marquee").len(), 1, "Ana's marquee");
        assert!(pointer(&look, &lanes, &ana).is_none(), "Ana has no pointer here");
        // Drawn: their colours as the pages are handed them, hsl(200 70% 60%)
        // and hsl(84 70% 60%); their initials on what has room for a tag.
        let sams: String = all.iter().map(|shown| svg(&look, &lanes, shown)).collect();
        assert!(sams.contains("rgb(82,177,224)"), "Sam's colour");
        assert!(
            svg(&look, &lanes, of(&anas, "marquee")[0]).contains("rgb(167,224,82)"),
            "Ana's colour"
        );
        assert!(sams.contains(">SL<"), "Sam's initials");
        assert!(sams.contains("Sam Lee · razor · Bass"), "Sam's pointer says the tool and the track");
        assert!(sams.contains("+ Bass DI"), "the copy on its way names the item");
        // Placed in the document's units: the razor on the drums' row, the
        // pointer's tip at the middle of the bass row, above everything.
        let razor = of(&all, "razor")[0];
        assert_eq!((razor.over.start, razor.over.end, razor.over.top), (4.0, Some(5.0), 0.0));
        let pointing = of(&all, "pointer")[0];
        assert_eq!((pointing.over.start, pointing.over.top), (2.5, 150.0));
        assert!(all.iter().all(|shown| shown.over.layer <= pointing.over.layer));
    }

    /// What an edit takes along is outlined where it is, by a page of its
    /// own, in the selected colour; one whose row is folded away isn't.
    #[test]
    fn what_goes_along_with_the_selection_is_outlined_apart_from_it() {
        let look = Look::fts();
        let mut lanes = lanes();
        let me = Someone {
            is_me: true,
            ..Someone::default()
        };
        let all = alongside(&lanes, &me, &[ItemId(11), ItemId(99)]);
        assert_eq!(all.len(), 1, "one that's gone isn't drawn");
        assert_eq!(
            (all[0].over.page, all[0].over.start, all[0].over.end, all[0].over.top),
            ("selection.along", 2.0, Some(8.0), 121.0)
        );
        let drawn = svg(&look, &lanes, &all[0]);
        assert!(drawn.contains("stroke"), "{drawn}");
        lanes.rows.pop();
        assert!(alongside(&lanes, &me, &[ItemId(11)]).is_empty());
    }

    #[test]
    fn your_own_selection_is_the_same_page_with_no_tag() {
        let look = Look::fts();
        let lanes = lanes();
        let mut me = Someone {
            key: "1-1".into(),
            name: "Cody".into(),
            initials: "CO".into(),
            hue: 0,
            is_me: true,
            ..Someone::default()
        };
        me.presence.time_selection = Some(Range { start: 5.0, end: 6.0 });
        let all = shown(&look, &lanes, &me);
        let time = of(&all, "time");
        assert_eq!(time.len(), 1, "your own time selection, by the same page");
        assert_eq!(
            (time[0].over.page, time[0].over.start, time[0].over.end),
            ("selection.time", 5.0, Some(6.0))
        );
        assert!(of(&all, "cursor").is_empty(), "your edit cursor is the canvas's own");
        assert!(pointer(&look, &lanes, &me).is_none(), "and so is your pointer");
        assert!(!svg(&look, &lanes, time[0]).contains(">CO<"), "no tag on your own");
    }

    /// A pack decides how someone else looks: the test pack
    /// (`tests/packs/absurd`) draws another person's selected item as a
    /// giant orange X with their name shouted over it, and their pointer as
    /// a square. The placing is the same code.
    #[test]
    fn a_pack_draws_someone_elses_selection_and_pointer_its_own_way_with_no_code_change() {
        let look = absurd();
        let lanes = lanes();
        let all = shown(&look, &lanes, &sam());
        let item = svg(&look, &lanes, of(&all, "item")[0]);
        assert!(item.contains("MINE: Sam Lee"), "the pack's shout over Sam's item");
        assert!(item.contains("stroke=\"rgb(255,136,0)\" stroke-width=\"4\""), "the pack's orange X");
        let pointing = pointer(&look, &lanes, &sam()).expect("Sam's pointer");
        assert_eq!(
            (pointing.over.width, pointing.over.height),
            (40.0, 40.0),
            "drawn at the pack's size"
        );
        assert!(!svg(&look, &lanes, &pointing).contains("<path"), "a square, not FTS's arrow");
    }

    #[test]
    fn a_drag_draws_every_item_it_takes_along_and_a_gain_says_its_decibels() {
        let (lanes, me) = (
            lanes(),
            Someone {
                is_me: true,
                ..Someone::default()
            },
        );
        let going = |item, track, gain| Landing {
            item: ItemId(item),
            how: Reshape::Gain,
            track,
            start: 1.0,
            end: 5.0,
            fade_in: 0.0,
            fade_out: 0.0,
            gain,
            rate: None,
            actions: Vec::new(),
        };
        let all = landing(&lanes, &me, &[going(10, KICK, Some(-6.0)), going(11, BASS, None)]);
        assert_eq!((of(&all, "ghost").len(), of(&all, "gain").len()), (2, 1));
        assert!(svg(&Look::fts(), &lanes, of(&all, "ghost")[0]).contains("-6.0 dB"));
    }

    /// Someone idle is drawn faded: the data says idle, FTS's pages fade it.
    #[test]
    fn someone_idle_is_drawn_faded() {
        let look = Look::fts();
        let lanes = lanes();
        let mut idle = sam();
        idle.idle_seconds = 120.0;
        let all = shown(&look, &lanes, &idle);
        let time = svg(&look, &lanes, of(&all, "time")[0]);
        assert!(time.contains("opacity=\"0.45\""), "faded: {time}");
    }
}
