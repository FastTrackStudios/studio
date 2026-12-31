//! Each screenset keeps its own mixer choices for the active song.
use dioxus::prelude::*;
use mixer_view_model::views::{Layout, Width};
use track::TrackId;

pub(crate) type Layouts = std::collections::BTreeMap<Option<dock_model::screenset::ScreensetId>, Layout>;

#[component]
pub(crate) fn LayoutMenu(layout: Layout, change: Callback<Layout>, tracks: Vec<(TrackId, String)>, views: Vec<String>) -> Element {
    let mut open = use_signal(|| false);
    let edit = change;
    let update = |f: fn(&mut Layout)| {
        let mut next = layout.clone();
        f(&mut next);
        move |_: MouseEvent| edit.call(next.clone())
    };
    let button = |on| {
        let face = if on { "#245c91" } else { "#303036" };
        format!("background:{face};color:#fafafa;border:0;border-radius:5px;padding:6px 9px;text-align:left;font-size:12px;")
    };
    let mut filter = layout.clone();
    let active = layout != Layout::default();
    rsx! {
        button{"data-mixer-layout":"",title:"Mixer layout for this screenset",style:"{button(active || open())}width:64px;height:100%;text-align:center;",onclick:move |_|open.toggle(),"Layout"}
        if open(){
            div{style:"position:absolute;right:0;top:100%;display:flex;flex-direction:column;gap:6px;width:212px;padding:10px;border:1px solid #404046;border-radius:8px;background:#1c1c20;color:#d4d4d8;font-size:12px;box-shadow:0 6px 18px #0006;max-height:65vh;overflow:auto;",
                "Strip width"
                div{style:"display:flex;gap:4px;",
                    for (width,label,key) in [(Width::Auto,"Auto","auto"),(Width::Narrow,"Narrow","narrow"),(Width::Wide,"Wide","wide")]{
                        {let mut next=layout.clone();next.width=width;rsx!{
                            button{"data-strip-width":"{key}",style:button(width==layout.width),onclick:move |_:MouseEvent|edit.call(next.clone()),"{label}"}
                        }}
                    }
                }
                button{"data-toggle-rack":"",style:button(!layout.hide_rack),onclick:update(|l|l.hide_rack=!l.hide_rack),if layout.hide_rack{"Show inserts"}else{"Hide inserts"}}
                button{style:button(!layout.hide_channel),onclick:update(|l|l.hide_channel=!l.hide_channel),if layout.hide_channel{"Show channel controls"}else{"Hide channel controls"}}
                input{style:"background:#101013;border:1px solid #404046;color:white;padding:6px;",placeholder:"Filter tracks",value:"{layout.filter}",oninput:move |e|{filter.filter=e.value();edit.call(filter.clone())}}
                if !views.is_empty(){
                    "Track view"
                    button{style:button(layout.view.is_none()),onclick:update(|l|l.view=None),"Follow arrangement"}
                    for name in views {
                        {let mut next=layout.clone();next.view=Some(name.clone());rsx!{
                            button{style:button(layout.view==next.view),onclick:move |_:MouseEvent|edit.call(next.clone()),"{name}"}
                        }}
                    }
                }
                button{style:button(false),onclick:move |_|edit.call(Layout::default()),"Reset layout"}
                "Pin beside master"
                div{style:"display:flex;flex-direction:column;gap:3px;overflow:auto;max-height:180px;flex-shrink:0;",
                    for (id,name) in tracks {
                        {let mut next=layout.clone();let pinned=next.pins.contains(&id);
                        if pinned {next.pins.retain(|t|*t!=id)}else{next.pins.push(id)}
                        rsx!{
                            button{"data-pin":"{id.0}",style:button(pinned),onclick:move |_:MouseEvent|edit.call(next.clone()),if pinned{"Pinned · "}"{name}"}
                        }}
                    }
                }
            }
        }
    }
}
