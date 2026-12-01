//! Everyone's presence over the lanes, this person's own included: time
//! selections, razor areas, selected tracks and items, edit cursors,
//! marquees and items on their way, and (in their own leaf, since they move
//! most) other people's pointers. Each is a page of the look that carries
//! the person (`person.*`, the spec's `PERSON`), so a theme decides how
//! collaboration looks; this module only places them, from presence in the
//! document's units (`timeline_view_model::people`), never from pixels
//! someone else's window had.
//!
//! What a script finds them by: every one carries `data-presence` (its
//! kind) and `data-person` (the name); this person's razor areas and time
//! selection keep `data-razor` and `data-time-selection`, as before.

use std::rc::Rc;

use ::theme::current::use_look;
use ::theme::look::{Color, Look};
use ::theme::pages::{Drawn, Values};
use item::ItemId;
use timeline::{Gesture, Range, Reshape};
use timeline_view_model::people::{self, Someone};
use track::TrackId;

use crate::painted;
use crate::prelude::*;

/// Where things are in the lanes, as this window draws them: what presence
/// is placed against. Changes when the lanes do, not when anyone moves.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Lanes {
    /// Each row's track (none for an envelope lane), top and height.
    pub rows: Vec<(Option<TrackId>, f32, f32)>,
    /// The tracks, top to bottom, and their names.
    pub tracks: Vec<(TrackId, String)>,
    /// Every item: where it is and what it's called, in its colour.
    pub items: Vec<Placed>,
    pub pixels_per_second: f32,
    /// The lanes' full size.
    pub width: f32,
    pub height: f32,
}

/// An item, as presence needs it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Placed {
    pub id: ItemId,
    pub track: TrackId,
    pub start: f64,
    pub end: f64,
    pub name: String,
    pub colour: Color,
}

impl Lanes {
    fn row(&self, track: TrackId) -> Option<(f32, f32)> {
        self.rows.iter().find(|(t, _, _)| *t == Some(track)).map(|(_, top, height)| (*top, *height))
    }

    fn x(&self, seconds: f64) -> f32 {
        seconds as f32 * self.pixels_per_second
    }

    fn span(&self, range: Range) -> (f32, f32) {
        (self.x(range.start), ((range.end - range.start) as f32 * self.pixels_per_second).max(1.0))
    }

    fn name_of(&self, track: TrackId) -> &str {
        self.tracks.iter().find(|(t, _)| *t == track).map_or("", |(_, name)| name.as_str())
    }

    fn order(&self) -> Vec<TrackId> {
        self.tracks.iter().map(|(t, _)| *t).collect()
    }

    /// Where a spot is: its time across, its track's row and how far down it.
    fn at(&self, spot: timeline::Spot) -> (f32, f32) {
        let y = spot.track.and_then(|track| self.row(track)).map_or(0.0, |(top, height)| top + height * spot.down as f32);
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
    look.pages.theme_of(role).and_then(|theme| theme.authored_size(role)).map_or(or, |(w, h)| (w as f32, h as f32))
}

/// One presence page placed in the lanes.
struct Shown {
    key: String,
    kind: &'static str,
    person: String,
    /// `data-` names this one keeps from before (this person's razor
    /// areas and time selection), or the track it's on.
    extra: Vec<(&'static str, String)>,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    layer: u8,
    drawn: Rc<Drawn>,
}

/// Everything presence draws for `someone` but their pointer.
fn shown(look: &Look, lanes: &Lanes, someone: &Someone) -> Vec<Shown> {
    let me = person_values(someone);
    let mut out = Vec::new();
    let mut put = |kind: &'static str, role: &str, n: usize, (left, top, width, height): (f32, f32, f32, f32), values: Values, layer: u8, extra: Vec<(&'static str, String)>| {
        let key = format!("{}-{kind}{n}", someone.key);
        let drawn = painted::draw(look, role, (width, height), &values, &key);
        out.push(Shown { key, kind, person: someone.name.clone(), extra, left, top, width, height, layer, drawn });
    };
    // Selected tracks, along their rows.
    for (n, track) in someone.presence.tracks.iter().enumerate() {
        if let Some((top, height)) = lanes.row(*track) {
            let values = me.clone().text("track.name", lanes.name_of(*track));
            put("track", "selection.track", n, (0.0, top, lanes.width, height), values, 4, vec![("data-track-name", lanes.name_of(*track).to_owned())]);
        }
    }
    // The time selection, over every lane: being dragged, or held.
    if let Some((range, drawing)) = people::time_selection(someone) {
        let (left, width) = lanes.span(range);
        let extra = if someone.is_me { vec![("data-time-selection", format!("{:.3}-{:.3}", range.start, range.end))] } else { Vec::new() };
        put("time", "selection.time", 0, (left, 0.0, width, lanes.height), me.clone().flag("gesture.drawing", drawing), 5, extra);
    }
    // Razor areas: held, moved along, or being drawn.
    for (n, area) in people::razors(&lanes.order(), someone).into_iter().enumerate() {
        if let Some((top, height)) = lanes.row(area.track) {
            let (left, width) = lanes.span(area.range);
            let mut extra = Vec::new();
            if someone.is_me {
                extra.push(("data-razor", n.to_string()));
            }
            extra.push(("data-track-name", lanes.name_of(area.track).to_owned()));
            put("razor", "razor", n, (left, top, width, height), me.clone().flag("gesture.drawing", area.drawing), 6, extra);
        }
    }
    // Edit cursors: someone else's (this person's is its own leaf, as the
    // playhead's is).
    if !someone.is_me {
        let (w, _) = authored(look, "cursor.edit", (1.0, 1.0));
        put("cursor", "cursor.edit", 0, (lanes.x(someone.presence.edit_cursor), 0.0, w, lanes.height), me.clone(), 7, Vec::new());
    }
    // Selected items: their own box, the item's.
    for (n, id) in people::selected_items(someone).iter().enumerate() {
        if let Some(item) = lanes.items.iter().find(|item| item.id == *id)
            && let Some((top, height)) = lanes.row(item.track)
        {
            let (left, width) = lanes.span(Range { start: item.start, end: item.end });
            let values = me.clone().text("item.name", &item.name).color("item.color", item.colour);
            put("item", "selection.item", n, (left, top + 1.0, width.max(2.0), height - 3.0), values, 8, vec![("data-item-name", item.name.clone())]);
        }
    }
    // What they're in the middle of.
    match &someone.gesture {
        Some(Gesture::Marquee { from, to }) => {
            let ((x0, y0), (x1, y1)) = (lanes.at(*from), lanes.at(*to));
            put("marquee", "marquee", 0, (x0.min(x1), y0.min(y1), (x1 - x0).abs().max(1.0), (y1 - y0).abs().max(1.0)), me.clone(), 10, Vec::new());
        }
        Some(Gesture::Item { item, how, track, start, end, fade_in, fade_out }) => {
            if let Some((top, height)) = lanes.row(*track) {
                let placed = lanes.items.iter().find(|placed| placed.id == *item);
                let (left, width) = lanes.span(Range { start: *start, end: *end });
                let values = me
                    .clone()
                    .text("gesture.how", how_name(*how))
                    .text("item.name", placed.map_or("", |placed| placed.name.as_str()))
                    .color("item.color", placed.map_or(Color::rgb(128, 128, 128), |placed| placed.colour))
                    .num("item.fade_in", *fade_in * f64::from(lanes.pixels_per_second))
                    .num("item.fade_out", *fade_out * f64::from(lanes.pixels_per_second));
                put("ghost", "drag.ghost", 0, (left, top + 1.0, width.max(2.0), height - 3.0), values, 9, vec![("data-track-name", lanes.name_of(*track).to_owned())]);
            }
        }
        Some(Gesture::Swipe { track, range }) => {
            if let Some((top, height)) = lanes.row(*track) {
                let (left, width) = lanes.span(*range);
                put("ghost", "drag.ghost", 0, (left, top + 1.0, width, height - 3.0), me.clone().text("gesture.how", "swipe"), 9, vec![("data-track-name", lanes.name_of(*track).to_owned())]);
            }
        }
        // Drawn above: razor areas being drawn or moved, time being selected.
        Some(Gesture::Razor { .. } | Gesture::MoveRazor { .. } | Gesture::Time { .. }) | None => {}
    }
    out
}

fn how_name(how: Reshape) -> &'static str {
    match how {
        Reshape::Move => "move",
        Reshape::Copy => "copy",
        Reshape::Trim => "trim",
        Reshape::Fade => "fade",
        Reshape::Slip => "slip",
    }
}

fn place(shown: &Shown) -> Element {
    let extra: Vec<Attribute> = shown.extra.iter().map(|(name, value)| Attribute::new(*name, value.clone(), None, false)).collect();
    rsx! {
        div {
            key: "{shown.key}",
            "data-presence": "{shown.kind}",
            "data-person": "{shown.person}",
            style: "position:absolute; left:{shown.left}px; top:{shown.top}px; width:{shown.width}px; height:{shown.height}px; \
                    line-height:0; pointer-events:none; z-index:{shown.layer};",
            dangerous_inner_html: "{shown.drawn.svg}",
            ..extra,
        }
    }
}

/// Everyone's selections, razor areas, edit cursors and what they're in
/// the middle of: `people` (pointers left out, so a pointer moving doesn't
/// redraw this), and this person, `me`, with `mine`, the gesture this
/// window is in the middle of (a leaf of its own: dragging redraws this,
/// not the arrangement).
#[component]
pub(crate) fn Selections(people: Memo<Vec<Someone>>, me: Someone, mine: Signal<Option<Gesture>>, lanes: Lanes) -> Element {
    crate::Renders::count(|renders| &renders.selections);
    let look = use_look();
    let me = Someone { gesture: mine(), is_me: true, ..me };
    let everyone: Vec<Shown> = people.read().iter().chain(std::iter::once(&me)).flat_map(|someone| shown(&look, &lanes, someone)).collect();
    rsx! {
        for shown in everyone.iter() {
            {place(shown)}
        }
    }
}

/// Other people's pointers: the page drawn at its own size with its tip at
/// the pointer, the tool it holds and the track it's over its fields.
#[component]
pub(crate) fn Pointers(people: Memo<Vec<Someone>>, lanes: Lanes) -> Element {
    crate::Renders::count(|renders| &renders.pointers);
    let look = use_look();
    let size = authored(&look, "cursor.other", (80.0, 24.0));
    let shown: Vec<Shown> = people
        .read()
        .iter()
        .filter(|someone| !someone.is_me)
        .filter_map(|someone| {
            let (spot, tool) = someone.pointer?;
            let (left, top) = lanes.at(spot);
            let track = spot.track.map_or("", |track| lanes.name_of(track));
            let values = person_values(someone).text("pointer.tool", people::tool_name(tool)).text("pointer.track", track);
            let key = format!("{}-pointer", someone.key);
            let drawn = painted::draw(&look, "cursor.other", size, &values, &key);
            Some(Shown { key, kind: "pointer", person: someone.name.clone(), extra: vec![("data-track-name", track.to_owned())], left, top, width: size.0, height: size.1, layer: 30, drawn })
        })
        .collect();
    rsx! {
        for shown in shown.iter() {
            {place(shown)}
        }
    }
}
