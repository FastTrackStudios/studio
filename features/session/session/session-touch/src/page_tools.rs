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

        if page == crate::Page::Mix { crate::bars::ClearSolo {} }
    }
}
