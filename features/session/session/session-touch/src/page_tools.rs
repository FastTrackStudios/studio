//! Tools in the space to the left of position and connection.
use dioxus::prelude::*;

#[component]
pub fn PageTools(page: crate::Page) -> Element {
    let frame = use_context::<crate::Frame>();
    let selected = frame.fx.read().strip;
    rsx! {
        if page==crate::Page::Fx {
            if let Some(id)=selected {crate::stack::TrackTools {id}}
        }

        if page == crate::Page::Mix { MixerTools {} }
        if page == crate::Page::Inspector {
            if let Some(id)=selected { crate::inspector::Tools {id} }
        }
    }
}

#[component]
fn MixerTools() -> Element {
    let mut rack = use_context::<crate::stack::Rack>();
    let mut frame = use_context::<crate::Frame>();
    let bus = use_context::<crate::mix::Into>().0;
    let touch = use_context::<crate::Touch>();
    let name = bus()
        .and_then(|id| touch.project.read().tracks.get(id).map(|t| t.name.clone()))
        .unwrap_or_else(|| "Mix".into());
    rsx! {
        div { class:"rack-mode",
            for (effects,label) in [(false,"Faders"),(true,"Effects")] {
                button {key:"{label}",aria_pressed:"{(rack.effects)()==effects}","data-bank-mode":"{label}",onclick:move |_| {rack.effects.set(effects);rack.keep();},"{label}"}
            }
        }
        button {class:"rack-bus",aria_label:"Levels into {name}",onclick:move |_|frame.shows.set(Some(crate::sheet::Showing::Buses)),
            span {"{name}"} crate::icon::Icon{name:crate::icon::I::Down,size:11}
        }
        crate::bars::ClearSolo {}
    }
}
