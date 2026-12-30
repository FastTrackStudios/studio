//! Tools in the space to the left of position and connection.
use dioxus::prelude::*;

#[component]
pub fn PageTools(page: crate::Page) -> Element {
    rsx! {
        if page == crate::Page::Mix { crate::bars::ClearSolo {} }
    }
}
