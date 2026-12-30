//! One console strip and its inserts, beside its destination or a pinned strip.
use crate::icon::{I, Icon};
use crate::stack::{Rack, Stack, groups};
use crate::strip::{owner, whole};
use crate::{Frame, FxDepth, Touch};
use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::{input, output, strips};
use project::ProjectState;

fn destination(project: &ProjectState, id: StripId) -> Option<StripId> {
    let StripId::Track(track) = id else { return None };
    match output::output(project, track) {
        output::Output::Parent => Some(project.tracks.get(track)?.parent.map_or(StripId::MASTER, StripId::Track)),
        output::Output::Bus { track, .. } => Some(StripId::Track(track)),
        output::Output::Nowhere | output::Output::Card { .. } => None,
    }
}

#[component]
pub(crate) fn Inspector(width: f64) -> Element {
    let frame = use_context::<Frame>();
    let touch = use_context::<Touch>();
    let rack = use_context::<Rack>();
    let other = use_memo(move || {
        let id = frame.fx.read().strip?;
        if !(rack.pair)() {
            return None;
        }
        let project = touch.project.read();
        (rack.pin)()
            .filter(|pin| *pin != id && whole(&project, *pin).is_some())
            .or_else(|| destination(&project, id))
    });
    let Some(id) = frame.fx.read().strip else {
        return rsx! {div {class:"rack-empty","No track selected"}};
    };
    let across = if other().is_some() { width / 2. } else { width };
    rsx! {
        div {class:"rack-inspector",
            // The shorter plots need a fresh reading even when the engine is paused.
            for strip in std::iter::once(id).chain(other()) {
                Channel { key:"{strip:?}-{across}", id: strip, width:across }
            }
        }
    }
}

#[component]
fn Channel(id: StripId, width: f64) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let run = use_callback(move |action: project::ProjectAction| touch.run.call(action.into()));
    let title = use_callback(|block: signal::Block| mixer_view_model::inserts::block_name(&block));
    use_context_provider(|| macro_page::Host {
        project: touch.project,
        run,
        held: touch.held,
        picture: None,
        title,
        works: None,
        on_type: None,
    });
    let sets = macro_page::use_sets();
    let project = (touch.project)();

    let execute = use_callback(move |edit: mixer_view_model::Edit| {
        touch.run.call(edit.into());
        Ok(())
    });
    let fingers = mixer_view::Fingers {
        bank: use_signal(|| 0.),
        folded: use_signal(Vec::new),
        hold: touch.held,
        now: use_callback(move |()| (touch.now_ms)()),
        buses: None,
        fx: use_callback(move |selected| frame.open_fx(selected)),
    };
    let Some(strip) = whole(&project, id) else { return rsx! {} };
    let chain = groups(&project, &sets, id);
    let count = macro_sets::Place::of(&project, owner(id)).map_or(0, |place| sets.page(&place).cells.len());
    let (from, to) = match id {
        StripId::Track(track) => {
            let from = strips(&project, None)
                .into_iter()
                .find(|s| s.id == id)
                .map(|s| input::input_text(&s))
                .unwrap_or_default();
            (from, output::label(&project, track))
        }
        StripId::Master(_) => ("Mix".into(), "Hardware".into()),
    };
    rsx! {
        div {class:"rack-channel","data-inspector":"{strip.name}",
            div {style:"width:56px;flex:none;height:100%;",
                mixer_view::MixerPanel {project,execute,fingers,levels:Some(touch.levels),only:id,master:id==StripId::MASTER}
            }
            Stack { id, width:width-56., groups:chain, count,
                on_macro:move |name|{frame.open_fx(id);let mut fx=frame.fx;fx.write().at=FxDepth::Macro(name);},

                div {class:"rack-route","In　{from}"}
                for send in strip.sends {
                    div {class:"rack-route", "Send　{send.name}　{mixer_view_model::db_label(send.gain)} dB"}
                }
                div {class:"rack-route","Out　{to}"}
            }
        }
    }
}

#[component]
pub(crate) fn Tools(id: StripId) -> Element {
    let touch = use_context::<Touch>();
    let mut frame = use_context::<Frame>();
    let fx = use_context::<crate::strip::Fx>();
    let mut rack = use_context::<Rack>();
    let pair = (rack.pair)();
    let Some(strip) = whole(&touch.project.read(), id) else {
        return rsx! {};
    };
    let step = move |by| fx.show(Some(crate::frame::beside(&touch.project.peek(), id, by)));
    rsx! {
        div {class:"rack-tools",
            button {aria_label:"Previous track","data-touch":"strip-before",onclick:move |_|step(-1),Icon{name:I::Out,size:16}}
            button {class:"rack-name","data-touch":"strips",onclick:move |_|frame.shows.set(Some(crate::sheet::Showing::Strips)),span{"{strip.name}"}Icon{name:I::Down,size:10}}
            button {aria_label:"Next track","data-touch":"strip-after",onclick:move |_|step(1),Icon{name:I::Into,size:16}}
            button {aria_pressed:"{pair}","data-inspector-mode":"",onclick:move |_|{rack.pair.set(!pair);rack.keep();}, if pair {"Pair"} else {"Single"}}
            if pair {button {"data-inspector-pin":"",aria_label:"Pin another strip",aria_pressed:"{(rack.pin)().is_some()}",onclick:move |_|frame.shows.set(Some(crate::sheet::Showing::Pin)),
                svg {width:"16",height:"16",view_box:"0 0 16 16",fill:"none",stroke:"currentColor",stroke_width:"1.5",path{d:"M6 1h7m-6 0v6l-3 3h11l-3-3V1M9.5 10v6"}}
            }}
        }
    }
}
