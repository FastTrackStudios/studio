//! Folder visibility shared by track panels, the arrange canvas, and mixer.
//! Which folders are shut is the timeline's View state (`timeline::View`'s
//! `folded`); which strips that leaves is the view model's
//! (`mixer_view_model::visible`).
use dioxus::prelude::*;


#[component]
pub fn FolderButton(name: String, collapsed: bool, ontoggle: EventHandler<()>) -> Element {
    let action = if collapsed { "Expand" } else { "Collapse" };
    rsx! {
        button {
            r#type: "button",
            title: "{action} {name}",
            "data-testid": "folder-{name}",
            aria_label: "{action} {name}",
            aria_expanded: "{!collapsed}",
            style: "width:20px;height:20px;padding:0;border:0;background:transparent;color:inherit;cursor:pointer;",
            onclick: move |event| { event.stop_propagation(); ontoggle.call(()); },
            {if collapsed { "▸" } else { "▾" }}
        }
    }
}
