//! The inserts over the strips: every track's effects in chain order, and an
//! empty slot to add one. One surface over the rows takes every press, as the
//! strips' does; which row it lands on, and what it asks for, is
//! `mixer_view_model::rack`'s. The rows are the look's pages (`rack.row`,
//! `rack.add`…): how tall they are and where they're pressed is read from
//! those, so a theme moves both together.

use super::strip_list::AskList;
use crate::controls::{EmbeddedFx, run, use_embedded_fx_guis, use_execute};
use crate::prelude::*;
use ::theme::pages::{Pages, Places, Values};
use effect_chains::{BlockId, Owner};
use mixer_view_model::inserts::{self, Ask};
use mixer_view_model::list::Row;
use mixer_view_model::placement::Place;
use mixer_view_model::rack::{self, Column, Does, Held, Part, Rack, Shape, Spot};
use project::ProjectState;
use std::collections::HashMap;
use std::rc::Rc;
use track::TrackId;

/// The host supplies the response calculation used by its own effect faces.
#[derive(Clone, Copy)]
pub struct Preview(pub fn(&signal::Block) -> Option<String>);

/// The box a [`Preview`]'s path is drawn in.
const CURVE: (f64, f64) = (36.0, 16.0);

/// An insert's curve in a list of the window's (the comparison of two
/// strips' inserts); the rack's rows draw theirs in their page.
#[component]
pub fn Thumbnail(path: String, width: f64, enabled: bool) -> Element {
    let chrome = &::theme::current::use_look().chrome;
    let ink = if enabled { chrome.accent } else { chrome.text_faint };
    rsx! {svg {
        "data-insert-curve":"",
        width:"{width}",height:"16",view_box:"0 0 {CURVE.0} {CURVE.1}",preserve_aspect_ratio:"none",
        style:"flex:none;pointer-events:none;",
        path{d:"M0 8 H36",stroke:chrome.text.alpha(0.15).css(),stroke_width:"1"}
        path{d:path,fill:"none",stroke:ink.css(),stroke_width:"1.6",stroke_linejoin:"round"}
    }}
}

/// What the inserts reach outside the mixer: the presets kept, and an
/// insert's own window. Without it (a test, a web page) there are no presets
/// and a press on a name does nothing.
#[derive(Clone, Copy)]
pub struct InsertsHost {
    pub refused: Signal<Option<String>>,
    pub unavailable: ReadSignal<Vec<u64>>,
    /// Why one of those isn't running, in words.
    pub why_not: Option<Callback<BlockId, Option<String>>>,
    pub song: ReadSignal<ProjectState>,
    pub timeline: ReadSignal<timeline::Timeline>,
    pub replace: Callback<Option<BlockId>>,
    pub compare: Option<Callback<Owner>>,
    /// A track's way to the master, shown.
    pub trace: Option<Callback<TrackId>>,
    pub scope: Option<ReadSignal<Option<(TrackId, bool)>>>,
    pub show_only: Option<Callback<(TrackId, bool)>>,
    pub previews: Option<Callback<mixer::StripId, Vec<Row<Ask>>>>,
    pub punch: Option<Callback<Ask>>,
    pub versions: Option<Callback<()>>,
    pub transfer: Callback<()>,
    pub render_stems: Option<Callback<Vec<TrackId>>>,
    pub print_path: Option<Callback<TrackId>>,
    pub freeze: Callback<TrackId>,
    pub presets: ReadSignal<signal::Presets>,
    pub open: Callback<BlockId>,
    /// The pointer let go over a place in a chain, nothing of the rack's
    /// own held: something dragged from the browser goes there.
    pub let_go: Option<Callback<Place>>,
    /// The browser, for something to go there; none where there is no
    /// browser, and no row offers it.
    pub browse: Option<Callback<Place>>,
    /// Tracks to bring to a loudness: measured and moved by the engine.
    pub stage: Callback<gain_staging::MatchLoudness>,
}

/// The presets kept, and none with no host.
pub(super) fn presets() -> signal::Presets {
    try_use_context::<InsertsHost>()
        .map(|host| host.presets.read().clone())
        .unwrap_or_default()
}

/// A preset's name being typed: whose chain, which of its blocks (none: the
/// chain itself), and what's typed so far.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Naming {
    pub owner: Owner,
    pub block: Option<BlockId>,
    pub text: String,
}

/// What a list over a chain asks for, done.
pub(super) fn done(
    project: &ProjectState,
    ask: Ask,
    owner: Owner,
    execute: crate::controls::Execute,
    host: Option<InsertsHost>,
    mut open: Signal<Vec<BlockId>>,
    mut naming: Signal<Option<Naming>>,
) {
    match ask {
        Ask::Replace(id) => {
            if let Some(host) = host {
                host.replace.call(id);
            }
        }
        Ask::Freeze(track) => {
            if let Some(host) = host {
                host.freeze.call(track);
            }
        }
        Ask::CompareInserts(owner) => {
            if let Some(show) = host.and_then(|h| h.compare) {
                show.call(owner)
            }
        }
        Ask::TraceSound(track) => {
            if let Some(show) = host.and_then(|h| h.trace) {
                show.call(track)
            }
        }
        Ask::ShowOnly(track, vca) => {
            if let Some(show) = host.and_then(|h| h.show_only) {
                show.call((track, vca))
            }
        }
        punch @ Ask::PunchPreview(_) => {
            if let Some(send) = host.and_then(|h| h.punch) {
                send.call(punch)
            }
        }
        Ask::MixVersions => {
            if let Some(open) = host.and_then(|h| h.versions) {
                open.call(())
            }
        }
        Ask::RenderStems(tracks) => {
            if let Some(open) = host.and_then(|h| h.render_stems) {
                open.call(tracks);
            }
        }
        Ask::PrintPath(id) => {
            if let Some(open) = host.and_then(|h| h.print_path) {
                open.call(id)
            }
        }
        Ask::TransferMix => {
            if let Some(host) = host {
                host.transfer.call(());
            }
        }
        Ask::Edit(edit) => run(execute, "inserts", edit),
        Ask::Copy { blocks, onto } => run(execute, "inserts", inserts::copied(project, &blocks, &onto)),
        Ask::Added(block, edit) => {
            run(execute, "inserts", edit);
            if let Some(host) = host {
                host.open.call(block);
            }
        }
        // The mixer's own (`super::mixer`).
        Ask::Faders(_) | Ask::GroupMatrix | Ask::Meter(_) => {}
        Ask::Learn(id, control, what) => super::learn::ask(id, control, what),
        Ask::Stage(wanted) => {
            if let Some(host) = host {
                host.stage.call(wanted);
            }
        }
        Ask::Open(block) => {
            if let Some(host) = host {
                host.open.call(block);
            }
        }
        Ask::Controls(block) => open.with_mut(|open| {
            if open.contains(&block) {
                open.retain(|each| *each != block);
            } else {
                open.push(block);
            }
        }),
        Ask::Browse(place) => {
            if let Some(browse) = host.and_then(|host| host.browse) {
                browse.call(place);
            }
        }
        Ask::NamePreset(block) => naming.set(Some(Naming {
            owner,
            block,
            text: String::new(),
        })),
    }
}

/// The inserts with their controls shown, kept by a host that shows more
/// than one mixer (the tracks' and the master's), so their racks agree.
#[derive(Clone, Copy, PartialEq)]
pub struct InsertsShown(pub Signal<Vec<BlockId>>);

/// What the faders are ([`mixer_view_model::faders`]): the sends to a track,
/// or none, the tracks' own levels. Kept by a host whose hand on a fader is
/// written ([`super::touch::TouchHost`]); without one the mixer keeps its own.
#[derive(Clone, Copy, PartialEq)]
pub struct FadersShown(pub Signal<Option<TrackId>>);

/// What a strip needs under the rack for a fader a hand can ride.
const STRIP: f64 = 292.0;

/// The pages the rack is drawn by.
const COLUMN: &str = "rack.column";
const ADD: &str = "rack.add";
const ROW: &str = "rack.row";
const ORIGINALS: &str = "rack.originals";
const LANDING: &str = "rack.landing";

/// How tall page `role` was drawn: how tall its row is.
fn tall_of(pages: &Pages, role: &str) -> f64 {
    pages
        .theme_of(role)
        .and_then(|theme| theme.authored_size(role))
        .map_or(0.0, |(_, tall)| tall)
}

/// The rack `width` wide as the look draws it: what's pressed, and how much
/// room an insert's name has, without a curve beside it and with one.
#[derive(Debug, Clone, PartialEq)]
struct Drawn {
    shape: Shape,
    rooms: [f64; 2],
}

impl Drawn {
    fn of(pages: &Pages, width: f64) -> Drawn {
        let row = tall_of(pages, ROW);
        let at = |curve: bool| {
            pages.places(
                ROW,
                (width, row),
                &RowSays {
                    curve,
                    ..RowSays::default()
                }
                .values(),
            )
        };
        let room = |places: Places| {
            places
                .slots
                .iter()
                .find(|(name, ..)| name == "label")
                .map_or(width, |(_, at, _)| at.width())
        };
        let parts = at(false).targets;
        let parts = parts
            .iter()
            .filter_map(|(name, at)| Some((Part::named(name)?, [at.x0, at.y0, at.x1, at.y1])));
        Drawn {
            shape: Shape {
                row,
                originals: tall_of(pages, ORIGINALS),
                add: tall_of(pages, ADD),
                parts: parts.collect(),
            },
            rooms: [false, true].map(|curve| room(at(curve))),
        }
    }

    fn room(&self, curve: bool) -> f64 {
        self.rooms[usize::from(curve)]
    }
}

/// What an insert's row says (`rack.row`'s fields).
#[derive(Debug, Clone, Default, PartialEq)]
struct RowSays {
    name: String,
    size: f64,
    bypassed: bool,
    unloaded: bool,
    missing: bool,
    held: bool,
    curve: bool,
}

impl RowSays {
    fn values(&self) -> Values {
        Values::new()
            .text("unit.name", &self.name)
            .num("unit.label_size", self.size)
            .flag("unit.bypassed", self.bypassed)
            .flag("unit.unloaded", self.unloaded)
            .flag("unit.missing", self.missing)
            .flag("unit.held", self.held)
            .flag("unit.curve", self.curve)
    }
}

/// `path`, a [`Preview`]'s, painted into a row's `%curve`.
fn curve_slot(path: &str) -> theme_widget::Slots {
    let Ok(curve) = kurbo::BezPath::from_svg(path) else {
        return theme_widget::Slots::none();
    };
    theme_widget::Slots {
        name: path.to_owned(),
        paint: Rc::new(move |canvas, slot| {
            if slot.name.trim_start_matches('%') == "curve" {
                let fit = kurbo::Affine::translate(slot.rect.origin().to_vec2())
                    * kurbo::Affine::scale_non_uniform(slot.rect.width() / CURVE.0, slot.rect.height() / CURVE.1);
                canvas.stroke(slot.at, &kurbo::Stroke::new(1.6), &slot.ink.into(), &(fit * curve.clone()));
            }
        }),
    }
}

/// An effect's name as its row has `room` for it, and at what size: whole, or
/// smaller, or with its middle left out. Never cut through a letter.
fn row_name(name: &str, room: f64) -> (std::borrow::Cow<'_, str>, f64) {
    let name = match name {
        "Microphone" => "Mic",
        "Compressor" => "Comp",
        name => name,
    };
    ::theme::pages::fit_label(name, room, 11.0, 9.5, 0.0)
}

/// What the pointer resting on `spot` is told: the whole name where the row
/// had to cut it, why an effect isn't running or its key does nothing, and
/// what a sign does.
fn spot_says(
    column: &Column,
    spot: Spot,
    room: impl Fn(BlockId) -> f64,
    not_running: impl Fn(BlockId) -> Option<String>,
) -> Option<String> {
    let row = |insert: BlockId| column.rows.iter().find(|row| row.slot == insert);
    match spot {
        Spot::Lamp(insert) | Spot::Name(insert) if let Some(why) = not_running(insert) => Some(format!("{}: {why}", row(insert)?.name)),
        Spot::Lamp(insert) | Spot::Name(insert) if let Some(why) = row(insert).and_then(|row| row.key_problem.as_ref()) => {
            Some(format!("{}: {why}", row(insert)?.name))
        }
        Spot::Lamp(insert) => {
            let row = row(insert)?;
            Some(format!("Turn {} {}", row.name, if row.enabled { "off" } else { "on" }))
        }
        Spot::Name(insert) => {
            let name = &row(insert)?.name;
            (row_name(name, room(insert)).0 != name.as_str()).then(|| name.clone())
        }
        Spot::More(insert) => Some(format!("{}: presets, replace, delete…", row(insert)?.name)),
        Spot::Originals(_) => Some("The plug-ins ours took the place of: bring them back, or delete them".into()),
        Spot::Add(_) => None,
    }
}

/// How tall the rack is in a mixer `room` tall, its rows `height`: under half
/// of it, and in a low mixer what the strips leave (it scrolls).
fn rack_height(height: f64, room: f64, shape: &Shape) -> f64 {
    let available = (room * 0.45).min(room - STRIP) - shape.add;
    height.min(shape.add + (available / shape.row.max(1.0)).floor().max(1.0) * shape.row)
}

// A finger can scroll the rack. Only a tap activates a row, never a drag.
fn touch_tap(from: (f64, f64), to: (f64, f64)) -> bool {
    (from.0 - to.0).hypot(from.1 - to.1) < 8.0
}

/// A face needs a live feed only while some of its pixels are on screen.
/// Coordinates are relative to the scrolling part, below any fixed header.
#[derive(Clone, Copy, PartialEq)]
pub struct RackViewport {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl RackViewport {
    pub fn shows(self, x: f64, y: f64, width: f64, height: f64) -> bool {
        x.max(self.left) < (x + width).min(self.left + self.width) && y.max(self.top) < (y + height).min(self.top + self.height)
    }
}

/// Keep the slot in the layout while its provider is unmounted. Scrolling
/// within a face does not rebuild it or the rows above the strips.
#[component]
fn RackFace(viewport: Memo<RackViewport>, x: f64, y: f64, slot: EmbeddedFx) -> Element {
    let guis = use_embedded_fx_guis();
    let (width, height) = (f64::from(slot.width), f64::from(slot.height));
    let visible = use_memo(use_reactive!(|(x, y, width, height)| viewport().shows(x, y, width, height)));
    if visible()
        && let Some(draw) = guis.provider_for(&slot.fx.plugin_name)
    {
        return draw(slot);
    }
    rsx! {}
}

/// The effects other people have open, and who: tagged on their rows.
#[derive(Clone, Copy)]
pub struct EffectsOpen(pub ReadSignal<Vec<(BlockId, theme_widget::Here)>>);

/// The rack over the strips shown (`owners`, in order), scrolled with them
/// (`scroll`), in a mixer `room` wide and tall.
#[component]
pub(super) fn InsertRack(
    project: ProjectState,
    owners: Vec<Owner>,
    /// The owners of the inserts in the rack next to it, as tall as this one.
    beside: Vec<Owner>,
    picked: Vec<TrackId>,
    width: f64,
    scroll: ReadSignal<f64>,
    room: (f64, f64),
    /// How far left of the rack its lists may open.
    aside: f64,
    /// The inserts with their controls shown in the strip.
    open: Signal<Vec<BlockId>>,
    naming: Signal<Option<Naming>>,
) -> Element {
    let look = ::theme::current::use_look();
    let execute = use_execute();
    let host = try_use_context::<InsertsHost>();
    let preview = try_use_context::<Preview>();
    let mastering = try_use_context::<AlbumRack>().is_some();
    let kept = presets();
    let pages = look.pages.clone();
    let drawn = use_memo(use_reactive!(|(pages, width)| Drawn::of(&pages, width)));
    let mut copy_on_press = use_signal(|| false);
    let mut held = use_signal(|| None::<Held>);
    // A press that began here: let go here, it brings nothing in.
    let mut from_here = use_signal(|| false);
    let mut list = use_signal(|| None::<(Listed, f64, f64)>);
    // How far down the rack is scrolled: its lists open outside what scrolls.
    let mut down = use_signal(|| 0.0f64);
    // The strips near the view: a song's hundred others cost nothing here.
    let at = scroll();
    let near = |index: usize| {
        let x = index as f64 * width - at;
        x + width >= -room.0 && x <= 2.0 * room.0.max(width)
    };
    let of = |owners: Vec<Owner>| Rack {
        columns: owners.into_iter().map(|owner| Column::of(&project, owner)).collect(),
        width,
        open: open(),
        shape: drawn.read().shape.clone(),
    };
    let rack = Rc::new(of(owners));
    let (row_tall, add_tall) = (rack.shape.row, rack.shape.add);
    let height = rack.height().max(of(beside).height());
    let total = rack.columns.len() as f64 * width;
    // The add target stays outside the scroll area. Adding a processor
    // cannot put its name under the next press on +.
    let tall = rack_height(height, room.1, &rack.shape);
    let viewport = use_memo(use_reactive!(|(room, tall)| RackViewport {
        left: scroll(),
        top: down(),
        width: room.0,
        height: tall - add_tall
    }));
    let ground = look.mixer.strip.css();
    let ink = look.chrome.text.css();
    let rule = look.chrome.text.alpha(0.06).css();
    let here = try_use_context::<EffectsOpen>().map(|open| (open.0)()).unwrap_or_default();
    let open_to = |slot: BlockId| here.iter().filter(move |(block, _)| *block == slot).map(|(_, who)| who);
    // The inserts whose curve their row has room for: who has one open is
    // said in the curve's place.
    let curves: Rc<HashMap<BlockId, String>> = Rc::new(
        rack.columns
            .iter()
            .enumerate()
            .filter(|(index, _)| near(*index))
            .flat_map(|(_, column)| &column.rows)
            .filter(|row| matches!(row.plugin_name.as_str(), "fts:eq" | "fts:comp") && open_to(row.slot).next().is_none())
            .filter_map(|row| Some((row.slot, (preview?.0)(project.effects.block(row.slot.0)?.2)?)))
            .collect(),
    );
    let missing = host.map(|h| h.unavailable.read().clone()).unwrap_or_default();
    // What the row under the pointer says ([`spot_says`]), and its box;
    // nothing once it's pressed, until the pointer has left it.
    let mut tip = use_signal(|| None::<components::ToldWords>);
    let mut pressed = use_signal(|| None::<Spot>);
    let (rack_tip, curves_tip) = (rack.clone(), curves.clone());
    let mut say = move |x: f64, y: f64| {
        let why = |insert: BlockId| {
            let host = host.filter(|host| host.unavailable.peek().contains(&insert.0))?;
            Some(
                host.why_not
                    .and_then(|why| why.call(insert))
                    .unwrap_or_else(|| "it's missing".into()),
            )
        };
        let under = rack_tip.at(x, y);
        if pressed.peek().is_some_and(|pressed| under != Some(pressed)) {
            pressed.set(None);
        }
        let quiet = pressed.peek().is_some();
        let now = under.filter(|_| !quiet).zip(rack_tip.row_at(x, y)).and_then(|(spot, on)| {
            let column = rack_tip.columns.get((on[0] / rack_tip.width).round() as usize)?;
            Some((
                spot_says(column, spot, |insert| drawn.peek().room(curves_tip.contains_key(&insert)), why)?,
                on,
            ))
        });
        if *tip.peek() != now {
            tip.set(now);
        }
    };

    // Where a dragged row would land: a line in the gap.
    let landing = held().filter(|held| held.dragging).and_then(|held| {
        let (column, place) = rack.gap(held.at.0, held.at.1)?;
        Some((column as f64 * width, rack.tops(&rack.columns[column]).get(place).copied()?))
    });
    let dragged = held().filter(|held| held.dragging).and_then(|held| match held.spot {
        Spot::Name(insert) => Some(insert),
        _ => None,
    });
    let release = {
        let (rack, project) = (rack.clone(), project.clone());
        move |copy: bool, left: f64| {
            let Some(was) = held.write().take() else { return };
            match rack::released(&rack, &project, &was, copy) {
                Some(Does::Edit(edit)) => run(execute, "inserts", edit),
                Some(Does::Open(insert)) => {
                    if let Some(host) = host {
                        host.open.call(insert);
                    }
                }
                Some(Does::List(insert)) => list.set(Some((Listed::Insert(insert), was.at.0 - left, was.at.1 + add_tall - down()))),
                Some(Does::Add(owner)) => list.set(Some((Listed::Add(owner), was.at.0 - left, was.at.1 + add_tall - down()))),
                Some(Does::Originals(owner)) => list.set(Some((Listed::Originals(owner), was.at.0 - left, was.at.1 + add_tall - down()))),
                None => {}
            }
        }
    };
    let (rack_down, rack_menu) = (rack.clone(), rack.clone());
    let cursor = if dragged.is_some() { "grabbing" } else { "pointer" };

    rsx! {
        div { "data-inserts": "", style: "position:relative; z-index:4; flex:0 0 {tall}px; height:{tall}px; background:{ground}; border-bottom:1px solid {rule};",
            div {style:"position:absolute; left:0; right:0; top:0; height:{add_tall}px; overflow:hidden;",
                for (index,column) in rack.columns.iter().enumerate().filter(|(index,_)|near(*index)){
                    {
                        let owner=column.owner;
                        let left=index as f64*width-at;
                        let count=column.rows.len();
                        let overflow=count as f64*row_tall+add_tall>tall;
                        let print = inserts::Print::of(&project, owner);
                        // Beside the "+": how many there are when they don't
                        // all show, or that the track plays its print.
                        let side = match print {
                            Some(print) if print != inserts::Print::Off => Some(print.says().to_owned()),
                            _ => (overflow && !mastering).then(|| format!("{count} FX ▾")),
                        };
                        let names = column.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>().join(" · ");
                        let values = Values::new().text("rack.side", side.as_deref().unwrap_or(""));
                        let places = look.pages.places(ADD, (width, add_tall), &values);
                        let button = |area: &str| {
                            let at = places.target(area).unwrap_or_default();
                            format!("position:absolute; left:{}px; top:{}px; width:{}px; height:{}px; padding:0; background:transparent; border:0; color:{ink}; font-size:12px; white-space:nowrap;", at.x0, at.y0, at.width(), at.height())
                        };
                        rsx! {
                            div { key: "{owner:?}", style: "position:absolute; left:{left}px; top:0; width:{width}px; height:{add_tall}px;",
                                // The album page has a button of its own there.
                                if !mastering {
                                    theme_widget::Page { pages: look.pages.clone(), role: ADD, values, style: "position:absolute; inset:0;" }
                                }
                                button { "data-fx-add": "{owner:?}", title: "Add an effect", aria_label: "Add an effect", style: button("add"),
                                    onclick: move |_| list.set(Some((Listed::Add(owner), left, add_tall))),
                                    onpointerdown: move |_| from_here.set(true),
                                    onpointerup: move |_| {
                                        if !from_here.replace(false)
                                            && let Some(let_go) = host.and_then(|host| host.let_go) {
                                            let_go.call(Place::On(owner));
                                        }
                                    },
                                    if mastering { "+  Add effect" }
                                }
                                if let Some(side) = side {
                                    button { "data-fx-all": "{owner:?}", title: "{names}", aria_label: "{side}", style: button("all"),
                                        onclick: move |_| list.set(Some((Listed::Chain(owner), left, add_tall))),
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div {
                style: "position:absolute; inset:{add_tall}px 0 0; overflow-x:hidden; overflow-y:auto;",
                onscroll: move |evt| down.set(evt.scroll_top()),
                div { style: "position:relative; width:{total}px; height:{height - add_tall}px; margin-left:-{at}px;",
                    for (index, column) in rack.columns.iter().enumerate().filter(|(index, _)| near(*index)) {
                        {
                            let tops = rack.tops(column);
                            let left = index as f64 * width;
                            let all = height - add_tall;
                            let says = |row: &mixer_view_model::FxRow| {
                                let curve = curves.contains_key(&row.slot);
                                let (name, size) = row_name(&row.name, drawn.read().room(curve) - open_to(row.slot).count() as f64 * theme_widget::HERE_W);
                                RowSays {
                                    name: name.into_owned(),
                                    size,
                                    bypassed: !row.enabled,
                                    unloaded: project.effects.block(row.slot.0).is_some_and(|(_, _, block)| block.unloaded),
                                    // Not as it's meant either way: what, the row
                                    // says under the pointer.
                                    missing: missing.contains(&row.slot.0) || row.key_problem.is_some(),
                                    held: dragged == Some(row.slot),
                                    curve,
                                }
                            };
                            let placed = |role: &str, top: f64, tall: f64, values: Values, slots: theme_widget::Slots| theme_widget::Placed {
                                role: role.to_owned(),
                                at: (0.0, top),
                                size: (width, tall),
                                values,
                                slots,
                            };
                            let none = theme_widget::Slots::none;
                            let mut pages = vec![placed(COLUMN, 0.0, all, Values::new(), none())];
                            pages.extend(column.rows.iter().zip(&tops).map(|(row, top)| {
                                let curve = curves.get(&row.slot).map_or_else(none, |path| curve_slot(path));
                                placed(ROW, *top, row_tall, says(row).values(), curve)
                            }));
                            let kept = (column.originals > 0).then(|| tops[column.rows.len()]);
                            if let Some(top) = kept {
                                let values = Values::new().text("rack.kept", &format!("{} replaced", column.originals));
                                pages.push(placed(ORIGINALS, top, rack.shape.originals, values, none()));
                            }
                            let more = rack.shape.parts.iter().find(|(part, _)| *part == Part::More).map_or([0.0; 4], |(_, at)| *at);

                            rsx! {
                                // The boxes are what scripts and readers find
                                // the rows by; the pages are what's seen.
                                div { key: "{column.owner:?}", style: "position:absolute; left:{left}px; top:0; width:{width}px; height:{all}px; pointer-events:none;",
                                    theme_widget::Stack { pages: look.pages.clone(), placed: pages, style: "width:{width}px; height:{all}px;" }
                                    for (row, top) in column.rows.iter().zip(&tops) {
                                        div {
                                            key: "{row.guid}",
                                            "data-fx-slot": "{row.guid}",
                                            "data-fx-slot-named": "{row.name}",
                                            "data-bypassed": "{!row.enabled}",
                                            "data-key-problem": row.key_problem.clone(),
                                            "data-unavailable": missing.contains(&row.slot.0).then(|| row.guid.clone()),
                                            "data-insert-curve": curves.contains_key(&row.slot).then_some(""),
                                            aria_label: "{row.name}",
                                            style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{row_tall}px;",
                                            div { "data-fx-slot-list": "{row.name}", style: "position:absolute; left:{more[0]}px; top:{more[1]}px; width:{more[2] - more[0]}px; height:{more[3] - more[1]}px;" }
                                            div { style: "position:absolute; right:{width - more[0]}px; top:0; height:{row_tall}px; display:flex; align-items:center;",
                                                for who in open_to(row.slot) { theme_widget::HereTag { key: "{who.name}", who: who.clone() } }
                                            }
                                        }
                                    }
                                    if let Some(top) = kept {
                                        div {
                                            "data-fx-originals": "{column.originals}",
                                            style: "position:absolute; left:0; top:{top}px; width:{width}px; height:{rack.shape.originals}px;",
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some((left, top)) = landing {
                        {
                            let thick = tall_of(&look.pages, LANDING);
                            rsx! {
                                div { "data-landing": "", style: "position:absolute; left:{left}px; top:{top - thick / 2.0}px; width:{width}px; height:{thick}px; pointer-events:none;",
                                    theme_widget::Page { pages: look.pages.clone(), role: LANDING, values: Values::new(), style: "width:100%; height:100%;" }
                                }
                            }
                        }
                    }
                    // The surface: every press on a row lands here.
                    div {
                        "data-insert-surface": "",
                        "data-tips": "",
                        style: "position:absolute; inset:0; cursor:{cursor};",
                        onpointerdown: move |evt: PointerEvent| {
                            if !evt.is_primary() { return; }
                            evt.stop_propagation();
                            from_here.set(true);
                            let on = evt.element_coordinates();
                            let Some(spot) = rack_down.at(on.x, on.y) else { return };
                            pressed.set(Some(spot));
                            tip.set(None);
                            if evt.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary) {
                                return;
                            }
                            copy_on_press.set(evt.modifiers().alt());
                            held.set(Some(Held::new(spot, (on.x, on.y))));
                        },
                        oncontextmenu: move |evt: MouseEvent| {
                            evt.prevent_default();
                            evt.stop_propagation();
                            held.set(None);
                            let on = evt.element_coordinates();
                            match rack_menu.at(on.x, on.y) {
                                Some(Spot::Lamp(insert) | Spot::Name(insert) | Spot::More(insert)) => list.set(Some((Listed::Insert(insert), on.x - at, on.y + add_tall - down()))),
                                Some(Spot::Add(owner)) => list.set(Some((Listed::Add(owner), on.x - at, on.y + add_tall - down()))),
                                Some(Spot::Originals(owner)) => list.set(Some((Listed::Originals(owner), on.x - at, on.y + add_tall - down()))),
                                None => {}
                            }
                        },
                        onpointermove: move |evt: PointerEvent| {
                            if !evt.is_primary() || evt.pointer_type() == "touch" { return; }
                            let on = evt.element_coordinates();
                            let Some(now) = *held.peek() else {
                                say(on.x, on.y);
                                return;
                            };
                            evt.stop_propagation();
                            let moved = now.moved((on.x, on.y));
                            if moved != now {
                                held.set(Some(moved));
                            }
                        },
                        onpointerup: {
                            let mut release = release.clone();
                            let rack_up = rack.clone();
                            move |evt: PointerEvent| {
                                if !evt.is_primary() { return; }
                                evt.stop_propagation();
                                if evt.pointer_type() == "touch" {
                                    let on = evt.element_coordinates();
                                    if !held.peek().is_some_and(|press| touch_tap(press.from, (on.x, on.y))) {
                                        held.set(None);
                                        return;
                                    }
                                }
                                let ours = from_here.replace(false);
                                if held.peek().is_none() {
                                    if ours { return; }
                                    let on = evt.element_coordinates();
                                    if let Some((let_go, place)) = host.and_then(|host| host.let_go).zip(rack_up.place(on.x, on.y)) {
                                        let_go.call(place);
                                    }
                                    return;
                                }
                                let keys = evt.modifiers();
                                release(copy_on_press() || keys.ctrl() || keys.alt() || keys.meta(), at);
                            }
                        },
                        onpointercancel: move |_| {
                            held.set(None);
                            from_here.set(false);
                        },
                        onpointerleave: move |evt: PointerEvent| {
                            if !evt.is_primary() { return; }
                            from_here.set(false);
                            if held.peek().is_some() {
                                held.set(None);
                            }
                        },
                        components::Told { words: tip }
                    }
                    // An insert's own controls, under its row: over the
                    // surface, since their presses are theirs.
                    for (index, column) in rack.columns.iter().enumerate().filter(|(index, _)| near(*index)) {
                        for (row, top) in column.rows.iter().zip(rack.tops(column)).filter(|(row, _)| rack.open.contains(&row.slot)) {
                            div { key: "controls{row.guid}", "data-fx-controls": "{row.guid}", style: "position:absolute; left:{index as f64 * width}px; top:{top + row_tall}px; width:{width}px; height:{rack.controls_height()}px; overflow:hidden;",
                                RackFace { viewport, x: index as f64 * width, y: top + row_tall,
                                    slot: EmbeddedFx { fx: row.clone(), width: width as f32, height: rack.controls_height() as f32 }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((which, left, top)) = list() {
                {
                    let owner = which.owner(&project);
                    let asked_of = project.clone();
                    let mut rows: Vec<Row<Ask>> = match which {
                        Listed::Insert(insert) => inserts::menu(&project, insert, open.read().contains(&insert), &picked, &kept),
                        Listed::Add(owner) if mastering=>inserts::OFFERED.iter().filter(|(id,_)|matches!(*id,"fts:eq"|"fts:comp"|"fts:saturation"|"fts:limiter"|"fts:master-limiter"))
                        .filter(|(id,_)|*id!="fts:master-limiter" || !project.effects.chain(owner).is_some_and(|c|c.lanes.iter().flat_map(|l|&l.blocks).any(|b|b.kind.processor().id=="master-limiter")))
                        .filter_map(|(kind,label)|inserts::add(&project,owner,kind).map(|(block,edit)|Row::Pick{label:(*label).into(),checked:false,edit:Ask::Added(block,edit)})).collect(),
                        Listed::Add(owner) => inserts::add_menu(&project, owner, &kept),
                        Listed::Chain(owner) => inserts::effects_menu(&project, owner),
                        Listed::Originals(owner) => mixer_view_model::originals::menu(&project, owner),
                    };
                    if host.is_none_or(|host| host.browse.is_none()) {
                        rows.retain(|row| !matches!(row, Row::Pick { edit: Ask::Browse(_), .. }));
                    }
                    rsx! {
                        AskList {
                            named: "inserts",
                            rows,
                            left,
                            top,
                            room,
                            aside,
                            onpick: move |ask: Ask| {
                                if let Some(owner) = owner {
                                    done(&asked_of, ask, owner, execute, host, open, naming);
                                }
                            },
                            onchosen: move |()| list.set(None),
                        }
                    }
                }
            }
            if let Some(now) = naming() {
                PresetName { project: project.clone(), now, naming }
            }
        }
    }
}

/// Which of the rack's lists is open.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Listed {
    Insert(BlockId),
    Add(Owner),
    /// Every effect of the chain.
    Chain(Owner),
    /// What ours took the place of.
    Originals(Owner),
}

impl Listed {
    fn owner(self, project: &ProjectState) -> Option<Owner> {
        match self {
            Listed::Insert(insert) => project.effects.block(insert.0).map(|(owner, ..)| owner),
            Listed::Add(owner) | Listed::Chain(owner) | Listed::Originals(owner) => Some(owner),
        }
    }
}

/// The field a preset's name is typed in: Enter saves it, Escape leaves it.
#[component]
fn PresetName(project: ProjectState, now: Naming, naming: Signal<Option<Naming>>) -> Element {
    let execute = use_execute();
    let kept = presets();
    let chrome = &::theme::current::use_look().chrome;
    let (ground, ink, edge) = (chrome.field.css(), chrome.text_bright.css(), chrome.accent.css());
    rsx! {
        input {
            "data-preset-name": "",
            r#type: "text",
            value: "{now.text}",
            placeholder: "Preset name",
            style: "position:absolute; z-index:5; left:8px; top:4px; width:220px; height:28px; box-sizing:border-box; padding:0 8px; font-size:13px; background:{ground}; color:{ink}; border:1px solid {edge}; border-radius:6px; outline:none;",
            onmounted: move |evt: MountedEvent| async move {
                let _ = evt.set_focus(true).await;
            },
            onmousedown: move |evt: MouseEvent| evt.stop_propagation(),
            oninput: move |evt: FormEvent| naming.with_mut(|now| {
                if let Some(now) = now {
                    now.text = evt.value();
                }
            }),
            onkeydown: move |evt: KeyboardEvent| {
                evt.stop_propagation();
                match evt.key().to_string().as_str() {
                    "Escape" => naming.set(None),
                    "Enter" => {
                        let Some(now) = naming.peek().clone() else { return };
                        run(execute, "presets", inserts::save(&project, now.owner, now.block, &now.text, &kept));
                        naming.set(None);
                    }
                    _ => {}
                }
            },
            onblur: move |_| naming.set(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rack_touch_distinguishes_taps_from_scrolling() {
        assert!(touch_tap((15., 40.), (17., 43.)));
        assert!(!touch_tap((15., 40.), (9., 46.)));
        assert!(!touch_tap((15., 40.), (15., 32.)));
    }

    #[test]
    fn rack_only_mounts_faces_inside_both_scroll_axes() {
        let view = RackViewport {
            left: 64.,
            top: 100.,
            width: 512.,
            height: 240.,
        };
        let visible = |x, y| view.shows(x, y, 64., 80.);
        assert_eq!((0..100).filter(|i| visible(f64::from(*i) * 64., 100.)).count(), 8);
        assert!(visible(0.5, 20.5));
        assert!(visible(575.5, 339.5));
        assert!(!visible(64., 20.));
        assert!(!visible(64., 340.));
        assert!(!RackViewport { width: 0., ..view }.shows(32., 100., 64., 80.));
    }

    #[test]
    fn rack_scrolling_mounts_and_drops_the_live_provider() {
        use std::cell::Cell;
        thread_local! {
            static TOP: Cell<Option<Signal<f64>>> = const { Cell::new(None) };
            static DRAWS: Cell<usize> = const { Cell::new(0) };
        }
        fn app() -> Element {
            let top = use_signal(|| 0.);
            TOP.set(Some(top));
            let viewport = use_memo(move || RackViewport {
                left: 0.,
                top: top(),
                width: 64.,
                height: 80.,
            });
            let mut guis = use_embedded_fx_guis();
            use_hook(move || {
                guis.register("probe", |_| {
                    DRAWS.set(DRAWS.get() + 1);
                    rsx! { "live probe" }
                })
            });
            let fx = mixer_view_model::FxRow {
                guid: "1".into(),
                slot: BlockId(1),
                plugin_name: "probe".into(),
                name: "Probe".into(),
                enabled: true,
                key_problem: None,
            };
            rsx! { RackFace { viewport, x: 0., y: 80., slot: EmbeddedFx { fx, width: 64., height: 80. } } }
        }
        let mut dom = VirtualDom::new(app);
        dom.rebuild_in_place();
        assert_eq!(DRAWS.get(), 0);
        let mut top = TOP.take().expect("the rack mounted");
        for (offset, visible, draws) in [(1., true, 1), (80., true, 1), (160., false, 1), (159., true, 2)] {
            dom.in_runtime(|| top.set(offset));
            dom.render_immediate(&mut dioxus::core::NoOpMutations);
            assert_eq!(dioxus_ssr::render(&dom).contains("live probe"), visible);
            assert_eq!(DRAWS.get(), draws);
        }
    }

    /// The mixer docked low shows its faders: the rack gives way first.
    #[test]
    fn a_low_mixer_keeps_room_for_its_faders() {
        let shape = Drawn::of(&Pages::fts(), 86.0).shape;
        let tall = |height, room| rack_height(height, room, &shape);
        assert_eq!(tall(180.0, 340.0), 40.0);
        assert_eq!(tall(180.0, 280.0), shape.add + shape.row, "add and one insert at least");
        assert_eq!(tall(180.0, 600.0), 180.0, "all of it where there's room");
        assert_eq!(tall(900.0, 1000.0), 440.0);
    }

    /// A cut name is said whole, an effect that isn't running says why, and
    /// a name that shows whole says nothing more.
    #[test]
    fn a_row_says_what_it_has_no_room_for() {
        let on = Owner::Track(TrackId(1));
        let mut song = ProjectState::from_parts([track::Track::new(TrackId(1), "Bass")], []);
        for effect in ["fts:eq", "fts:master-limiter"] {
            let Some((_, mixer_view_model::Edit::Project(add))) = inserts::add(&song, on, effect) else {
                panic!("added")
            };
            song = song.apply(&add).expect("allowed");
        }
        let column = Column::of(&song, on);
        let [eq, limiter] = [0, 1].map(|row| column.rows[row].slot);
        let says = |spot, why: Option<&str>| spot_says(&column, spot, |_| ROOM, |_| why.map(str::to_owned));
        assert_eq!(says(Spot::Name(eq), None), None);
        assert_eq!(says(Spot::Name(limiter), None).as_deref(), Some("True peak limiter"));
        assert_eq!(says(Spot::Lamp(eq), None).as_deref(), Some("Turn EQ off"));
        let missing = Some("EQ: not on this computer");
        assert_eq!(says(Spot::Lamp(eq), Some("not on this computer")).as_deref(), missing);
        assert_eq!(says(Spot::Name(eq), Some("not on this computer")).as_deref(), missing);
    }

    /// An effect listening to a key nothing feeds says so on its row.
    #[test]
    fn a_row_says_its_key_does_nothing() {
        let on = Owner::Track(TrackId(1));
        let song = ProjectState::from_parts([track::Track::new(TrackId(1), "Bass")], []);
        let Some((gate, mixer_view_model::Edit::Project(add))) = inserts::add(&song, on, "fts:gate") else {
            panic!("added")
        };
        let listen = signal::ChainAction::SetBlockParameter {
            layer: "Main".into(),
            block: gate.0.to_string(),
            parameter: "key".into(),
            value: 1.0,
        };
        let listen = effect_chains::EffectsAction { owner: on, action: listen }.into();
        let song = song.apply_all(&[add, listen]).expect("allowed");
        let column = Column::of(&song, on);
        let says = spot_says(&column, Spot::Lamp(gate), |_| ROOM, |_| None);
        assert_eq!(
            says.as_deref(),
            Some("Gate: listens to a key from another track, and nothing is sent to it")
        );
    }

    /// The room for a name in a strip 86 px wide.
    const ROOM: f64 = 57.0;

    /// Three rows, the list's button on the left and the lamp on the right.
    const OTHER: &str = r##"<Document>
      <Page name="rack.row"><Frame name="Row" w=86 h=30>
        <Text name="Name" x=30 y=8 w=400 h=14 size=11 bind:text="unit.name" fill="#ffffff">EQ</Text>
        <Rectangle name="%label" x=30 w=30 h=30 bind:w="w - 56" />
        <Frame name="@more" w=26 h=30 />
        <Frame name="@name" x=26 w=34 h=30 bind:w="w - 52" />
        <Frame name="@lamp" x=60 w=26 h=30 bind:x="w - 26" />
      </Frame></Page>
      <Page name="rack.add"><Frame name="Add" w=86 h=24><Frame name="@add" w=86 h=24 bind:w="w" /></Frame></Page>
    </Document>"##;

    /// The same point of the rack in FTS's look and in another: each presses
    /// what its own page draws there, at any strip's width.
    #[test]
    fn a_theme_swap_moves_what_the_rack_is_pressed_on() {
        let on = Owner::Track(TrackId(1));
        let song = ProjectState::from_parts([track::Track::new(TrackId(1), "Bass")], []);
        let Some((_, mixer_view_model::Edit::Project(add))) = inserts::add(&song, on, "fts:eq") else {
            panic!("added")
        };
        let song = song.apply(&add).expect("allowed");
        let other = Pages::compile(&[("other.frame", OTHER)], None).expect("it layers over FTS");
        for width in [86.0, 120.0, 236.0] {
            let rack = |pages: &Pages| Rack {
                columns: vec![Column::of(&song, on)],
                width,
                open: Vec::new(),
                shape: Drawn::of(pages, width).shape,
            };
            let (fts, other) = (rack(&Pages::fts()), rack(&other));
            let insert = fts.columns[0].rows[0].slot;
            let at = |rack: &Rack| [5.0, width / 2.0, width - 5.0].map(|x| rack.at(x, 10.0));
            assert_eq!(at(&fts), [Spot::Lamp(insert), Spot::Name(insert), Spot::More(insert)].map(Some));
            assert_eq!(at(&other), [Spot::More(insert), Spot::Name(insert), Spot::Lamp(insert)].map(Some));
            assert_eq!(
                (fts.at(5.0, 25.0), other.at(5.0, 25.0)),
                (Some(Spot::Add(on)), Some(Spot::More(insert)))
            );
            assert_eq!((fts.height(), other.height()), (40.0, 54.0));
        }
    }

    /// Everything a row is handed is in the spec, and its page draws it.
    #[test]
    fn an_inserts_row_is_drawn_by_its_page() {
        let part = ::theme::spec::part(ROW).expect("in the spec");
        let says = RowSays {
            name: "Comp".into(),
            size: 11.0,
            curve: true,
            ..RowSays::default()
        };
        let mut handed = says.values().named().iter().map(ToString::to_string).collect::<Vec<_>>();
        let mut listed = part.fields.iter().map(ToString::to_string).collect::<Vec<_>>();
        handed.sort();
        listed.sort();
        assert_eq!(handed, listed);
        let slots = curve_slot("M0 8 L36 2");
        let paint = slots.paint.clone();
        let ink = ::theme::look::Color::rgb(1, 2, 3);
        let draw = |says: &RowSays| {
            Pages::fts()
                .draw(ROW, (120.0, 20.0), &says.values(), "k", ink, &mut |canvas, slot| {
                    paint(canvas, slot)
                })
                .expect("drawn")
                .svg
        };
        let plain = draw(&says);
        assert!(plain.contains(">Comp</text>"), "{plain}");
        for (what, other) in [
            (
                "bypassed",
                RowSays {
                    bypassed: true,
                    ..says.clone()
                },
            ),
            (
                "unloaded",
                RowSays {
                    unloaded: true,
                    ..says.clone()
                },
            ),
            (
                "missing",
                RowSays {
                    missing: true,
                    ..says.clone()
                },
            ),
            (
                "held",
                RowSays {
                    held: true,
                    ..says.clone()
                },
            ),
            (
                "no curve",
                RowSays {
                    curve: false,
                    ..says.clone()
                },
            ),
        ] {
            assert_ne!(draw(&other), plain, "{what} is seen");
        }
        let drawn = Drawn::of(&Pages::fts(), 86.0);
        assert_eq!(drawn.room(false), ROOM);
        assert!(drawn.room(true) < ROOM);
    }

    #[test]
    fn an_effects_name_is_whole_or_says_something_is_left_out() {
        assert_eq!(row_name("Reverb", ROOM), ("Reverb".into(), 11.0));
        assert_eq!(row_name("Compressor", ROOM).0, "Comp");
        assert_eq!(row_name("Microphone", ROOM).0, "Mic");
        let (long, size) = row_name("Hall for the lead vocal", ROOM);
        assert!(long.contains('…') && size < 11.0, "{long} at {size}");
        assert_eq!(
            row_name("Hall for the lead vocal", 207.0).0,
            "Hall for the lead vocal",
            "the master's wide row"
        );
    }
}

#[derive(Clone, Copy)]
struct AlbumRack;

/// The master column without the mixer around it (album mastering).
#[component]
pub fn MasterRack(project: ProjectState, execute: Callback<mixer_view_model::Edit, Result<(), mixer_view_model::Refusal>>) -> Element {
    use_context_provider(|| AlbumRack);
    use_context_provider(|| crate::controls::Execute(execute));
    let scroll = use_signal(|| 0.);
    let open = use_signal(Vec::new);
    let naming = use_signal(|| None);
    rsx! {InsertRack{project,owners:vec![Owner::Master],beside:vec![],picked:vec![],width:236.,scroll,room:(236.,530.),aside:510.,open,naming}}
}

/// The mastering section's effects, by themselves: added, dragged and opened
/// as any strip's.
#[component]
pub fn MasteringRack(project: ProjectState, execute: Callback<mixer_view_model::Edit, Result<(), mixer_view_model::Refusal>>) -> Element {
    use_context_provider(|| crate::controls::Execute(execute));
    let scroll = use_signal(|| 0.);
    let open = use_signal(Vec::new);
    let naming = use_signal(|| None);
    rsx! {InsertRack{project,owners:vec![Owner::Mastering],beside:vec![],picked:vec![],width:236.,scroll,room:(236.,280.),aside:0.,open,naming}}
}
