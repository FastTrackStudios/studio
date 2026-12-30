//! The insert rack shared by the FX page, Inspector and mixer.
use std::collections::BTreeSet;

use dioxus::prelude::*;
use effect_chains::BlockId;
use mixer::StripId;
use mixer_view_model::{FxRow, fx_rows, inserts};
use project::ProjectState;

use crate::Touch;
use crate::effect::Shown;
use crate::frame::{Frame, FxDepth, beside};
use crate::icon::{I, Icon};
use crate::macros::Side;
use crate::sheet::Showing;
use crate::strip::{Fx, owner, whole};

#[derive(Clone, Copy)]
pub(crate) struct Rack {
    pub shut: Signal<BTreeSet<String>>,
    pub effects: Signal<bool>,
    pub pair: Signal<bool>,
    pub pin: Signal<Option<StripId>>,
    save: Callback<String>,
}

pub(crate) fn use_rack(text: String, save: Callback<String>) {
    let mut lines = text.lines();
    let flags = lines.next().unwrap_or_default();
    let effects = use_signal(|| flags.contains("effects"));
    let pin = use_signal(|| None);
    let pair = use_signal(|| flags.contains("pair"));
    let shut = use_signal(|| lines.map(String::from).collect());
    use_context_provider(|| Rack {
        shut,
        effects,
        pair,
        pin,
        save,
    });
}

impl Rack {
    pub fn keep(self) {
        let effects = if *self.effects.peek() { "effects" } else { "faders" };
        let pair = if *self.pair.peek() { "pair" } else { "single" };
        let mut text = format!("{effects} {pair}");
        for name in self.shut.peek().iter() {
            text.push('\n');
            text.push_str(name);
        }
        self.save.call(text);
    }

    fn fold(mut self, name: &str) {
        let mut shut = self.shut.write();
        if !shut.remove(name) {
            shut.insert(name.into());
        }
        drop(shut);
        self.keep();
    }

    fn all(mut self, names: &[String], except: Option<&str>) {
        let open = except.is_none() && names.iter().any(|name| self.shut.peek().contains(name));
        for name in names {
            if open || Some(name.as_str()) == except {
                self.shut.write().remove(name);
            } else {
                self.shut.write().insert(name.clone());
            }
        }
        self.keep();
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct Group {
    pub name: String,
    pub rows: Vec<FxRow>,
}

/// A phase can occur again after another one. Never sort the audio chain.
pub(crate) fn groups(project: &ProjectState, sets: &macro_sets::Sets, id: StripId) -> Vec<Group> {
    let mut result: Vec<Group> = Vec::new();
    for mut row in fx_rows(project, owner(id)) {
        let Some((_, layer, block)) = project.effects.block(row.slot.0) else {
            continue;
        };
        row.enabled = !block.bypass;
        let phase = sets.phase_of(block);
        let name = if phase.is_none() && !layer.is_empty() && layer != "Main" {
            layer.to_string()
        } else {
            macro_page::phase_name(phase).into()
        };
        if let Some(group) = result.last_mut().filter(|group| group.name == name) {
            group.rows.push(row);
        } else {
            result.push(Group { name, rows: vec![row] });
        }
    }
    result
}

fn names(groups: &[Group]) -> Vec<String> {
    std::iter::once("Macros".into())
        .chain(groups.iter().map(|group| group.name.clone()))
        .collect()
}

#[component]
pub(crate) fn TrackTools(id: StripId) -> Element {
    let touch = use_context::<Touch>();
    let mut frame = use_context::<Frame>();
    let fx = use_context::<Fx>();
    let rack = use_context::<Rack>();
    let sets = macro_page::use_sets();
    let Some(strip) = whole(&touch.project.read(), id) else {
        return rsx! {};
    };
    let colour = strip.colour.unwrap_or_else(|| "inherit".into());
    let step = move |by| fx.show(Some(beside(&touch.project.peek(), id, by)));
    rsx! {
        div { class: "rack-tools",
            if frame.fx.read().at != FxDepth::All {
                button { aria_label:"Back", onclick:move |_| { frame.out(); }, Icon {name:I::Out,size:18} }
            } else {
                button { "data-touch":"strip-before", aria_label:"Previous track", onclick:move |_| step(-1), Icon {name:I::Out,size:18} }
            }
            button { class:"rack-name", style:"color:{colour};", "data-touch":"strips", onclick:move |_| frame.shows.set(Some(Showing::Strips)), span { "{strip.name}" } Icon {name:I::Down,size:11} }
            button { "data-touch":"strip-after", aria_label:"Next track", onclick:move |_| step(1), Icon {name:I::Into,size:18} }
            button { aria_label:"Open or close all phases", onclick:move |_| rack.all(&names(&groups(&touch.project.peek(), &sets,id)),None), svg {width:"16",height:"16",view_box:"0 0 16 16",fill:"none",stroke:"currentColor",stroke_width:"1.5",path {d:"M3 6L8 1L13 6 M3 10L8 15L13 10"}} }
        }
    }
}

#[component]
pub(crate) fn Effects(id: StripId, width: f64, side: Signal<Side>, on_macro: EventHandler<String>) -> Element {
    let touch = use_context::<Touch>();
    let sets = macro_page::use_sets();
    let state = use_memo(use_reactive!(|id| {
        let project = touch.project.read();
        let count = macro_sets::Place::of(&project, owner(id)).map_or(0, |place| sets.page(&place).cells.len());
        (count, groups(&project, &sets, id))
    }));
    let (count, groups) = state();
    rsx! {

        Stack { id, width, groups, count, on_macro,
            button { class:"rack-strip", "data-touch-side":"Effects", onclick: move |_| side.set(Side::Effects), "Level, pan, sends and insert switches" }
        }
    }
}

const HEAD: f64 = 22.;
const CLOSED: f64 = 40.;
const FACE: f64 = 74.;

/// Ready on either side of a rack while the next scroll event is pending.
pub(crate) const MARGIN: f64 = 120.;

#[component]
pub(crate) fn Stack(
    id: StripId,
    width: f64,
    groups: Vec<Group>,
    count: usize,
    on_macro: EventHandler<String>,
    children: Element,
) -> Element {
    let rack = use_context::<Rack>();
    let mut bounds = use_signal(|| (0., 0.));
    let selected = use_signal(|| None::<BlockId>);
    let shut = rack.shut.read();
    let folds = names(&groups);
    let macros = shut.contains("Macros");
    let tiles = count.div_ceil(macro_page::tile_columns(width)) as f64 * 60.;
    let mut y = if count == 0 {
        0.
    } else if macros {
        CLOSED
    } else {
        HEAD + tiles
    };
    let positions = groups
        .iter()
        .map(|group| {
            let closed = shut.contains(&group.name);
            y += if closed { CLOSED } else { HEAD };
            group
                .rows
                .iter()
                .map(|row| {
                    let top = y;
                    if !closed {
                        y += FACE + if selected() == Some(row.slot) { 26. } else { 0. };
                    }
                    top
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    rsx! {
        div { class:"st-scroll rack-scroll", "data-rack":"{id:?}",
            onresize: move |evt| if let Ok(size)=evt.get_content_box_size() { bounds.write().1=size.height; },
            onscroll: move |evt| bounds.write().0=evt.scroll_top(),
            if count>0 {
                div { class:"rack-group",
                    Header { name:"Macros", count, folds:folds.clone(), rows:vec![] }
                    if !macros {
                        div { class:"rack-tiles", style:"height:{tiles}px;",
                            macro_page::MacroTiles { whose:owner(id), width, on_macro }
                        }
                    }
                }
            }
            for (group,tops) in groups.iter().zip(positions) {
                div { key:"{group.rows[0].guid}", class:"rack-group",
                    Header { name:group.name.clone(), count:group.rows.len(), folds:folds.clone(), rows:group.rows.clone(), bounds, top:tops[0]-CLOSED }
                    if !shut.contains(&group.name) {
                        for (row,top) in group.rows.iter().zip(tops) {
                            Visible { key:"{row.guid}", row:row.clone(), top, height:FACE, bounds, width, selected }
                        }
                    }
                }
            }
            {children}
        }
    }
}

#[component]
pub(crate) fn Header(
    name: String,
    count: usize,
    folds: Vec<String>,
    rows: Vec<FxRow>,
    bounds: Option<Signal<(f64, f64)>>,
    #[props(default)] top: f64,
    #[props(default)] bank: bool,
) -> Element {
    let seen = use_memo(use_reactive!(|(top, bounds)| bounds.is_some_and(|bounds| {
        let (at, height) = bounds();
        top + CLOSED > at && top < at + height
    })));
    let selected = use_signal(|| None);
    let rack = use_context::<Rack>();
    let touch = use_context::<Touch>();
    let closed = rack.shut.read().contains(&name);
    let active = rows.is_empty() || rows.iter().any(|row| row.enabled);
    let mut press = use_signal(|| None::<f64>);
    let label = name.clone();
    let mut menu = use_signal(|| false);
    let chosen = name.clone();
    let mut changed = use_signal(|| 0usize);
    rsx! {
        div { class:"rack-head", class:if closed {"closed"}, class:if !active {"bypassed"}, "data-touch-folder":"{name}",
            button { class:"rack-fold", "data-rack-fold":"{name}", aria_expanded:"{!closed}",
                onpointerdown:move |_| press.set(Some((touch.now_ms)())),
                onclick:move |_| {
                    if press.write().take().is_some_and(|start| (touch.now_ms)()-start>450.) {menu.set(true)} else {rack.fold(&label)}
                },
                Icon {name:if closed {I::Into} else {I::Down},size:12}
                "{name}" small { "{count}" } if bank && changed()>0 {small {role:"status","data-bank-changed":"{changed}","{changed} tracks changed"}}
                if closed && seen() && try_consume_context::<effect_panel::window::Faces>().is_some() {
                    for row in rows.iter().take(5) {
                        span { class:"rack-mark",crate::face::StripPicture {id:row.slot,selected} }
                    }
                }
            }
            if !rows.is_empty() {
                button { class:"rack-power","data-rack-power":"{name}", role:"switch", aria_label:"{name} enabled", aria_checked:"{active}", onclick:move |_| {
                    if bank {
                        let project=touch.project.peek();
                        let mut owners=Vec::new();
                        for row in rows.iter().filter(|row|row.enabled==active) {
                            if let Some((owner,_,_))=project.effects.block(row.slot.0) && !owners.contains(&owner) {owners.push(owner);}
                        }
                        changed.set(owners.len());
                    }
                    bypass(touch,&rows)
                },
                    if active { Icon {name:I::Power,size:14} } else {"Off"}
                }
            }
            if menu() {
                div { class:"rack-options",
                    button { onclick:move |_| {rack.all(&folds,Some(&chosen));menu.set(false)}, "Close others" }
                    button { onclick:move |_| {let mut shut=rack.shut;shut.write().clear();rack.keep();menu.set(false)}, "Open all" }
                    button { onclick:move |_| menu.set(false), "Cancel" }
                }
            }
        }
    }
}

pub(crate) fn bypass(touch: Touch, rows: &[FxRow]) {
    let active = rows.iter().any(|row| row.enabled);
    let edits = rows
        .iter()
        .filter(|row| row.enabled == active)
        .filter_map(|row| inserts::toggle_bypass(&touch.project.peek(), row.slot))
        .collect::<Vec<_>>();
    if edits.is_empty() {
        return;
    }
    touch.held.call(true);
    for edit in edits {
        touch.run.call(edit.into());
    }
    touch.held.call(false);
}

/// Keep a short margin of already-laid-out bank cells during a fling.
/// Only the intersecting cells subscribe to the analysis clock.
#[derive(Clone, Copy)]
pub(crate) struct InView(pub Memo<bool>);

#[component]
pub(crate) fn Visible(
    row: FxRow,
    top: f64,
    height: f64,
    bounds: Signal<(f64, f64)>,
    width: f64,
    selected: Signal<Option<BlockId>>,
    #[props(default)] outside: bool,
) -> Element {
    let visible = use_memo(use_reactive!(|(top, height, outside)| {
        let (at, room) = bounds();
        !outside && room > 0. && top + height > at && top < at + room
    }));
    use_context_provider(|| InView(visible));
    let near = use_memo(use_reactive!(|(top, height)| {
        let (at, room) = bounds();
        // Keep the next pictures mounted during a fling. Only visible meters run.
        room > 0. && top + height > at - MARGIN && top < at + room + MARGIN
    }));
    let block = row.slot;
    let enabled = row.enabled;
    let picked = use_memo(use_reactive!(|block| selected() == Some(block)));
    rsx! {
        div { "data-rack-live":"{visible()}", class:"rack-slot", style:"height:{height}px;", class:if !enabled {"bypassed"},
            if near() { Picture { row, width, selected } }
        }
        if width>100. && picked() { Values {block} }
    }
}

#[component]
fn Picture(row: FxRow, width: f64, mut selected: Signal<Option<BlockId>>) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let block = row.slot;
    let shown = use_memo(use_reactive!(|block| Shown::of(
        &touch.project.read(),
        block,
        touch.effects.parameters
    )));
    let phone = crate::face::use_has_face(shown.read().as_ref());
    let faces = try_use_context::<effect_panel::window::Faces>();
    let own = faces.is_some() && row.plugin_name.starts_with("fts:");

    let frame = use_context::<Frame>();
    let open = move |_| {
        if frame.page() != crate::Page::Fx {
            let id = touch.project.peek().effects.block(block.0).map(|(owner, _, _)| match owner {
                effect_chains::Owner::Track(id) => StripId::Track(id),
                effect_chains::Owner::Master => StripId::MASTER,
                _ => StripId::MASTER,
            });
            if let Some(id) = id {
                frame.open_fx(id);
            }
        }
        fx.go(FxDepth::Effect { block, from: None });
    };
    let decay = own && row.plugin_name == "fts:reverb";
    let title = if width <= 100. {
        match row.plugin_name.as_str() {
            "fts:comp" => "Comp",
            "fts:saturation" => "Sat",
            "fts:limiter" => "Lim",
            "fts:transient" => "Trans",
            "fts:reverb" => "Room",
            _ => &row.name,
        }
    } else {
        &row.name
    };
    let value = shown.read().as_ref().and_then(|effect| {
        let (keys, _) = effect.keys(None);
        let key = match row.plugin_name.as_str() {
            "fts:delay" => keys.iter().find(|key| matches!(key.as_str(), "time_l" | "div_l")),
            "fts:reverb" => keys.iter().find(|key| key.starts_with("decay")),
            "fts:limiter" => keys.iter().find(|key| key.as_str() == "ceiling"),
            _ => None,
        }
        .or_else(|| keys.first())?;
        if key == "div_l"
            && let Some(faces) = &faces
            && let Ok(library) = faces.library.read()
            && let Some(delay) = library.pro("delay")
        {
            return delay.face.text("delay/div_l", &effect.held());
        }
        let parameter = effect.control(key)?;
        Some(parameter.text(effect.value(key, parameter.default)))
    });
    rsx! {
        if !decay && phone!=Some(false) && width>110. {
            crate::face::BlockPicture {id:block,fill_graph:true,on_press:move |_| selected.set(Some(block)),on_take:move |_|selected.set(Some(block))}
        } else if own {
            crate::face::StripPicture {id:block,selected}
        } else if let Some(effect)=shown() {
            div { class:"rack-fallback", {crate::effect::picture_of(touch,effect,block,None,width).unwrap_or_else(||rsx!{})} }
        }
        button {class:"rack-title","data-touch-effect":"{row.name}",aria_label:"{row.name}",onclick:open,"{title}"}
        if !decay { if let Some(value)=value {span {class:"rack-reading","data-rack-reading":"{value}","{value}"}} }
    }
}

#[component]
fn Values(block: BlockId) -> Element {
    let touch = use_context::<Touch>();
    let Some(effect) = Shown::of(&touch.project.read(), block, touch.effects.parameters) else {
        return rsx! {};
    };
    let (keys, _) = effect.keys(None);
    rsx! {div { class:"rack-values",
        for key in keys.iter().take(3) {
            if let Some(p)=effect.control(key) { span { "{p.name} ", {p.text(effect.value(key,p.default))} } }
        }
    }}
}
