//! Track panel and ruler menus. Only the committed choice edits the song.
use crate::prelude::*;
use key_bindings::Command;
use marker::MarkerAction as M;
use project::ProjectState;
use timeline_view_model::{Edit, tools::Target, track_edits};

#[derive(Clone, Copy, PartialEq)]
pub struct Menu {
    pub target: Target,
    pub at: tool::Point,
    pub rename: bool,
}

pub fn show(
    mut open: Signal<Option<Menu>>,
    song: &ProjectState,
    selection: &[track::TrackId],
    origin: (f32, f32),
    size: (f32, f32),
    run: impl Fn(Option<Edit>) + Copy + 'static,
) -> Element {
    let Some(menu) = open() else { return rsx! {} };
    let target = menu.target;
    let left = (origin.0 + menu.at.x as f32).clamp(0., (size.0 - 194.).max(0.));
    let top = (origin.1 + menu.at.y as f32).clamp(0., (size.1 - 134.).max(0.));
    let mut finish = move |edit| {
        open.set(None);
        run(Some(edit))
    };
    let button = "background:transparent;border:0;color:inherit;text-align:left;padding:6px 10px;cursor:pointer;";
    let contents = match target {
        Target::Track(id) => {
            let selected = if selection.contains(&id) { selection.to_vec() } else { vec![id] };
            let folder = song.tracks.all().iter().any(|t| t.parent.is_some_and(|p| selected.contains(&p)));
            let song = song.clone();
            let choose = move |command| finish(Edit::Together(track_edits::plan(&song, &selected, command)));
            rsx! {
                for (label,command) in [("Duplicate tracks",Command::DuplicateTracks),("Wrap in folder",Command::WrapTracks),("Dissolve folder",Command::DissolveFolders)] {
                    if folder || command!=Command::DissolveFolders {
                        button {"data-track-command":command.name(),style:button,onclick:{let mut choose=choose.clone();move |_|choose(command)},"{label}"}
                    }
                }
            }
        }
        Target::Marker(id) | Target::Region(id) => {
            let region = matches!(target, Target::Region(_));
            let name = if region {
                song.marks.region(id).map(|r| &r.name)
            } else {
                song.marks.marker(id).map(|m| &m.name)
            };
            let Some(name) = name else { return rsx! {} };
            let mut change = move |action: M| finish(Edit::Project(action.into()));
            let colour = move |color| {
                if region {
                    M::SetRegionColor { id, color }
                } else {
                    M::SetMarkerColor { id, color }
                }
            };
            if menu.rename {
                rsx! {Name {initial:name.clone(),onfinish:move |typed:Option<String>|{
                    if let Some(name)=typed{
                        change(if region{M::RenameRegion{id,name}}else{M::RenameMarker{id,name}})
                    }else{open.set(None)}
                }}}
            } else {
                rsx! {
                    button {style:button,onclick:move |_|open.set(Some(Menu{rename:true,..menu})),"Rename…"}
                    div {style:"display:flex;gap:5px;padding:5px 9px;",
                        for rgb in [0xd66666,0xe1a753,0x76bf85,0x559bea,0x9875dc,0xcd77aa] {
                            button {"data-mark-colour":format!("{rgb:06x}"),style:format!("width:21px;height:21px;border:0;background:#{rgb:06x};"), title:format!("Colour #{rgb:06x}"),onclick:move |_|change(colour(Some(rgb)))}
                        }
                    }
                    button {style:button,onclick:move |_|change(colour(None)),"Default colour"}
                    button {"data-mark-delete":"yes",style:button,onclick:move |_|change(if region{M::RemoveRegion{id}}else{M::RemoveMarker{id}}),"Delete"}
                }
            }
        }
    };
    rsx! {
        div {style:"position:absolute;left:0;top:0;width:100%;height:100%;z-index:200;",
            onmousedown:move |_|open.set(None),
            onkeydown:move |e|{e.stop_propagation();if e.key().to_string()=="Escape"{open.set(None)}},
            div {style:"position:absolute;left:{left}px;top:{top}px;width:184px;display:flex;flex-direction:column;padding:3px;background:#25282d;color:#ebedf0;border:1px solid #474c54;font-size:13px;",
                onmousedown:move |e|e.stop_propagation(),
                {contents}
            }
        }
    }
}

#[component]
fn Name(initial: String, onfinish: EventHandler<Option<String>>) -> Element {
    let mut name = use_signal(|| initial);
    rsx! {
        input {"data-mark-name":"yes",autofocus:true, value:name(),oninput:move |e|name.set(e.value()),
            onkeydown:move |e|{e.stop_propagation();match e.key().to_string().as_str(){
                "Enter"=>onfinish.call(Some(name())),
                "Escape"=>onfinish.call(None),
                _=>{}
            }}
        }
        button {onclick:move |_|onfinish.call(Some(name())),"Rename"}
    }
}
