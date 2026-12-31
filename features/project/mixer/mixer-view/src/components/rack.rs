//! The inserts over the strips: every track's effects in chain order, and an
//! empty slot to add one. One surface over the rows takes every press, as the
//! strips' does; which row it lands on, and what it asks for, is
//! `mixer_view_model::rack`'s.

use super::strip_list::AskList;
use crate::controls::{EmbeddedFx, run, use_embedded_fx_guis, use_execute};
use crate::prelude::*;
use effect_chains::{BlockId, Owner};
use mixer_view_model::inserts::{self, Ask};
use mixer_view_model::list::Row;
use mixer_view_model::rack::{self, Column, Does, Held, ROW, Rack, Spot};
use project::ProjectState;
use track::TrackId;

/// The host supplies the response calculation used by its own effect faces.
#[derive(Clone, Copy)]
pub struct Preview(pub fn(&signal::Block) -> Option<String>);

/// One thumbnail shared by the narrow rack and its comparison window.
#[component]
pub fn Thumbnail(path: String, width: f64, enabled: bool) -> Element {
    let ink = if enabled { "#75c8fa" } else { "#787982" };
    rsx! {svg {
        "data-insert-curve":"",
        width:"{width}",height:"16",view_box:"0 0 36 16",preserve_aspect_ratio:"none",
        style:"flex:none;pointer-events:none;",
        path{d:"M0 8 H36",stroke:"#ffffff25",stroke_width:"1"}
        path{d:path,fill:"none",stroke:ink,stroke_width:"1.6",stroke_linejoin:"round"}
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

/// An effect row's ends, px: its lamp, and its list's dots. (The press zones
/// under them are the view model's, a little wider.)
const LAMP_W: f64 = 15.0;
const MORE_W: f64 = 12.0;
/// The "+" over a strip when something stands beside it, px.
const ADD_W: f64 = 26.0;

/// An effect's name as its row has room for it, and at what size: whole, or
/// smaller, or with its middle left out. Never cut through a letter.
fn row_name(name: &str, width: f64) -> (std::borrow::Cow<'_, str>, f64) {
    let name = match name {
        "Microphone" => "Mic",
        "Compressor" => "Comp",
        name => name,
    };
    ::theme::pages::fit_label(name, width - LAMP_W - MORE_W - 2.0, 11.0, 9.5, 0.0)
}

/// What the pointer resting on `spot` is told: the whole name where the row
/// had to cut it, why an effect isn't running, and what a sign does.
fn spot_says(column: &Column, spot: Spot, width: f64, not_running: impl Fn(BlockId) -> Option<String>) -> Option<String> {
    let row = |insert: BlockId| column.rows.iter().find(|row| row.slot == insert);
    match spot {
        Spot::Lamp(insert) | Spot::Name(insert) if let Some(why) = not_running(insert) => Some(format!("{}: {why}", row(insert)?.name)),
        Spot::Lamp(insert) => {
            let row = row(insert)?;
            Some(format!("Turn {} {}", row.name, if row.enabled { "off" } else { "on" }))
        }
        Spot::Name(insert) => {
            let name = &row(insert)?.name;
            (row_name(name, width).0 != name.as_str()).then(|| name.clone())
        }
        Spot::More(insert) => Some(format!("{}: presets, replace, delete…", row(insert)?.name)),
        Spot::Originals(_) => Some("The plug-ins ours took the place of: bring them back, or delete them".into()),
        Spot::Add(_) => None,
    }
}

/// How tall the rack is in a mixer `room` tall, its rows `height`: under half
/// of it, and in a low mixer what the strips leave (it scrolls).
fn rack_height(height: f64, room: f64) -> f64 {
    let available = (room * 0.45).min(room - STRIP);
    height.min((available / ROW).floor().max(2.0) * ROW)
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
    let mut copy_on_press = use_signal(|| false);
    let mut held = use_signal(|| None::<Held>);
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
    };
    let rack = std::rc::Rc::new(of(owners));
    let height = rack.height().max(of(beside).height());
    let total = rack.columns.len() as f64 * width;
    // The add target stays outside the scroll area. Adding a processor
    // cannot put its name under the next press on +.
    let tall = rack_height(height, room.1);
    let viewport = use_memo(use_reactive!(|(room, tall)| RackViewport {
        left: scroll(),
        top: down(),
        width: room.0,
        height: tall - ROW
    }));
    let ground = look.mixer.strip.css();
    let (ink, faint, accent) = (look.chrome.text.css(), look.chrome.text_faint.css(), look.chrome.accent.css());
    let rule = "rgba(255,255,255,0.06)";
    let here = try_use_context::<EffectsOpen>().map(|open| (open.0)()).unwrap_or_default();
    let missing = host.map(|h| h.unavailable.read().clone()).unwrap_or_default();
    // What the row under the pointer says ([`spot_says`]), and its box;
    // nothing once it's pressed, until the pointer has left it.
    let mut tip = use_signal(|| None::<components::ToldWords>);
    let mut pressed = use_signal(|| None::<Spot>);
    let rack_tip = rack.clone();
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
            Some((spot_says(column, spot, rack_tip.width, why)?, on))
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
                Some(Does::List(insert)) => list.set(Some((Listed::Insert(insert), was.at.0 - left, was.at.1 + ROW - down()))),
                Some(Does::Add(owner)) => list.set(Some((Listed::Add(owner), was.at.0 - left, was.at.1 + ROW - down()))),
                Some(Does::Originals(owner)) => list.set(Some((Listed::Originals(owner), was.at.0 - left, was.at.1 + ROW - down()))),
                None => {}
            }
        }
    };
    let (rack_down, rack_menu) = (rack.clone(), rack.clone());
    let cursor = if dragged.is_some() { "grabbing" } else { "pointer" };

    rsx! {
        div { "data-inserts": "", style: "position:relative; z-index:4; flex:0 0 {tall}px; height:{tall}px; background:{ground}; border-bottom:1px solid {rule};",
            div {style:"position:absolute; left:0; right:0; top:0; height:{ROW}px; overflow:hidden;",
                for (index,column) in rack.columns.iter().enumerate().filter(|(index,_)|near(*index)){
                    {
                        let owner=column.owner;
                        let left=index as f64*width-at;
                        let count=column.rows.len();
                        let overflow=(count+1) as f64*ROW>tall;
                        let print = inserts::Print::of(&project, owner);
                        // Beside the "+": how many there are when they don't
                        // all show, or that the track plays its print.
                        let side = match print {
                            Some(print) if print != inserts::Print::Off => Some(print.says().to_owned()),
                            _ => (overflow && !mastering).then(|| format!("{count} FX ▾")),
                        };
                        let names = column.rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>().join(" · ");
                        let add = if side.is_some() { ADD_W } else { width };
                        let button = format!("position:absolute; top:0; height:{ROW}px; background:transparent; border:0; color:{ink}; font-size:12px; white-space:nowrap;");
                        rsx! {
                            button { key: "{owner:?}", "data-fx-add": "{owner:?}", title: "Add an effect", style: "{button} left:{left}px; width:{add}px; border-right:1px solid {rule};",
                                onclick: move |_| list.set(Some((Listed::Add(owner), left, ROW))),
                                if mastering { "+  Add effect" } else { "+" }
                            }
                            if let Some(side) = side {
                                button { key: "side{owner:?}", "data-fx-all": "{owner:?}", title: "{names}", style: "{button} left:{left + ADD_W}px; width:{width - ADD_W}px; border-right:1px solid {rule};",
                                    onclick: move |_| list.set(Some((Listed::Chain(owner), left, ROW))),
                                    "{side}"
                                }
                            }
                        }
                    }
                }
            }
            div {
                style: "position:absolute; inset:{ROW}px 0 0; overflow-x:hidden; overflow-y:auto;",
                onscroll: move |evt| down.set(evt.scroll_top()),
                div { style: "position:relative; width:{total}px; height:{height - ROW}px; margin-left:-{at}px;",
                    for (index, column) in rack.columns.iter().enumerate().filter(|(index, _)| near(*index)) {
                        {
                            let tops = rack.tops(column);
                            let left = index as f64 * width;

                            rsx! {
                                div { key: "{column.owner:?}", style: "position:absolute; left:{left}px; top:0; width:{width}px; height:{height - ROW}px; box-sizing:border-box; border-right:1px solid {rule}; pointer-events:none;",
                                    for (row, top, (lamp, fill, text), opacity) in column.rows.iter().zip(&tops).map(|(row, top)| (row, top, if row.enabled { (&accent, accent.as_str(), &ink) } else { (&faint, "transparent", &faint) }, if dragged == Some(row.slot) { 0.4 } else { 1.0 })) {
                                        div {
                                            key: "{row.guid}",
                                            "data-fx-slot": "{row.guid}",
                                            "data-fx-slot-named": "{row.name}",
                                            "data-bypassed": "{!row.enabled}",
                                            style: "position:absolute; left:0; right:0; top:{top}px; height:{ROW}px; display:flex; align-items:center; border-bottom:1px solid {rule}; font-size:11px; color:{text}; opacity:{opacity};",
                                            div { style: "flex:0 0 {LAMP_W}px; display:flex; justify-content:center;",
                                                if project.effects.block(row.slot.0).is_some_and(|(_,_,block)|block.unloaded){
                                                    span{style:"color:{faint};","–"}
                                                }else if missing.contains(&row.slot.0) {
                                                    span{"data-unavailable":"{row.guid}",style:"color:#ffbc71;font-weight:800;font-size:14px;","!"}
                                                }else{ div { style: "width:7px; height:7px; border-radius:50%; box-sizing:border-box; border:1px solid {lamp}; background:{fill};" }}
                                            }
                                            {
                                                let path=preview.filter(|_|width>=78. && matches!(row.plugin_name.as_str(),"fts:eq"|"fts:comp"))
                                                    .and_then(|preview|project.effects.block(row.slot.0).and_then(|(_,_,b)|(preview.0)(b)));
                                                let wide=if path.is_some(){(width-56.).clamp(20.,42.)}else{0.};
                                                let tags: Vec<_> = here.iter().filter(|(block, _)| *block == row.slot).map(|(_, who)| who.clone()).collect();
                                                let (name, size) = row_name(&row.name, width - wide - tags.len() as f64 * theme_widget::HERE_W);
                                                rsx! {
                                                    div { style: "flex:1 1 0; min-width:0; overflow:hidden; white-space:nowrap; font-size:{size}px;", "{name}" }
                                                    for who in tags { theme_widget::HereTag { key: "{who.name}", who } }
                                                    if let Some(path)=path {Thumbnail {path,width:wide,enabled:row.enabled}}
                                                }
                                            }
                                            div { "data-fx-slot-list": "{row.name}", style: "flex:0 0 {MORE_W}px; text-align:center; color:{faint};", "⋮" }
                                        }
                                    }
                                    if column.originals > 0 {
                                        div {
                                            "data-fx-originals": "{column.originals}",
                                            style: "position:absolute; left:0; right:0; top:{tops[column.rows.len()]}px; height:{ROW}px; padding-left:18px; box-sizing:border-box; line-height:{ROW}px; border-bottom:1px solid {rule}; font-size:11px; color:{faint}; overflow:hidden; white-space:nowrap;",
                                            "{column.originals} replaced"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some((left, top)) = landing {
                        div { "data-landing": "", style: "position:absolute; left:{left}px; top:{top - 1.0}px; width:{width}px; height:2px; background:{accent}; pointer-events:none;" }
                    }
                    // The surface: every press on a row lands here.
                    div {
                        "data-insert-surface": "",
                        "data-tips": "",
                        style: "position:absolute; inset:0; cursor:{cursor};",
                        onpointerdown: move |evt: PointerEvent| {
                            if !evt.is_primary() { return; }
                            evt.stop_propagation();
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
                                Some(Spot::Lamp(insert) | Spot::Name(insert) | Spot::More(insert)) => list.set(Some((Listed::Insert(insert), on.x - at, on.y + ROW - down()))),
                                Some(Spot::Add(owner)) => list.set(Some((Listed::Add(owner), on.x - at, on.y + ROW - down()))),
                                Some(Spot::Originals(owner)) => list.set(Some((Listed::Originals(owner), on.x - at, on.y + ROW - down()))),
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
                                let keys = evt.modifiers();
                                release(copy_on_press() || keys.ctrl() || keys.alt() || keys.meta(), at);
                            }
                        },
                        onpointercancel: move |_| held.set(None),
                        onpointerleave: move |evt: PointerEvent| {
                            if !evt.is_primary() { return; }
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
                            div { key: "controls{row.guid}", "data-fx-controls": "{row.guid}", style: "position:absolute; left:{index as f64 * width}px; top:{top + ROW}px; width:{width}px; height:{rack.controls_height()}px; overflow:hidden;",
                                RackFace { viewport, x: index as f64 * width, y: top + ROW,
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
                    let rows: Vec<Row<Ask>> = match which {
                        Listed::Insert(insert) => inserts::menu(&project, insert, open.read().contains(&insert), &picked, &kept),
                        Listed::Add(owner) if mastering=>inserts::OFFERED.iter().filter(|(id,_)|matches!(*id,"fts:eq"|"fts:comp"|"fts:saturation"|"fts:limiter"|"fts:master-limiter"))
                        .filter(|(id,_)|*id!="fts:master-limiter" || !project.effects.chain(owner).is_some_and(|c|c.lanes.iter().flat_map(|l|&l.blocks).any(|b|b.kind.processor().id=="master-limiter")))
                        .filter_map(|(kind,label)|inserts::add(&project,owner,kind).map(|(block,edit)|Row::Pick{label:(*label).into(),checked:false,edit:Ask::Added(block,edit)})).collect(),
                        Listed::Add(owner) => inserts::add_menu(&project, owner, &kept),
                        Listed::Chain(owner) => inserts::effects_menu(&project, owner),
                        Listed::Originals(owner) => mixer_view_model::originals::menu(&project, owner),
                    };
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
    rsx! {
        input {
            "data-preset-name": "",
            r#type: "text",
            value: "{now.text}",
            placeholder: "Preset name",
            style: "position:absolute; z-index:5; left:8px; top:4px; width:220px; height:28px; box-sizing:border-box; padding:0 8px; font-size:13px; background:#0b0b0d; color:#f4f4f5; border:1px solid #3b82f6; border-radius:6px; outline:none;",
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
        assert_eq!(rack_height(180.0, 340.0), 40.0);
        assert_eq!(rack_height(180.0, 280.0), 2.0 * ROW, "add and one insert at least");
        assert_eq!(rack_height(180.0, 600.0), 180.0, "all of it where there's room");
        assert_eq!(rack_height(900.0, 1000.0), 440.0);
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
        let says = |spot, why: Option<&str>| spot_says(&column, spot, 86.0, |_| why.map(str::to_owned));
        assert_eq!(says(Spot::Name(eq), None), None);
        assert_eq!(says(Spot::Name(limiter), None).as_deref(), Some("True peak limiter"));
        assert_eq!(says(Spot::Lamp(eq), None).as_deref(), Some("Turn EQ off"));
        let missing = Some("EQ: not on this computer");
        assert_eq!(says(Spot::Lamp(eq), Some("not on this computer")).as_deref(), missing);
        assert_eq!(says(Spot::Name(eq), Some("not on this computer")).as_deref(), missing);
    }

    #[test]
    fn an_effects_name_is_whole_or_says_something_is_left_out() {
        assert_eq!(row_name("Reverb", 86.0), ("Reverb".into(), 11.0));
        assert_eq!(row_name("Compressor", 86.0).0, "Comp");
        assert_eq!(row_name("Microphone", 86.0).0, "Mic");
        let (long, size) = row_name("Hall for the lead vocal", 86.0);
        assert!(long.contains('…') && size < 11.0, "{long} at {size}");
        assert_eq!(
            row_name("Hall for the lead vocal", 236.0).0,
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
