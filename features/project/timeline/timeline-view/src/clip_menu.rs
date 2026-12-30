//! A clip's menu, and an empty lane's, drawn: what
//! [`timeline_view_model::clip_menu`] offers there, each row with its key.
use crate::arrangement_menu::{BUTTON, Menu};
use crate::prelude::*;
use project::ProjectState;
use timeline_view_model::{Edit, clip_menu, tools::Target};

/// How tall a row of the menu is, about: for where it opens.
const ROW: f32 = 26.;

/// What the menu for `target` holds now; none for another's, or a clip gone.
pub fn of(target: Target, song: &ProjectState, presence: &timeline::Presence) -> Option<clip_menu::ClipMenu> {
    match target {
        Target::Clip(item, seconds) => clip_menu::of_clip(song, presence, item, seconds),
        Target::Lane(track, seconds) => {
            let holds = try_consume_context::<crate::MenuCommands>().map_or(0, |commands| commands.holds.call(()));
            clip_menu::of_lane(song, track, seconds, holds)
        }
        _ => None,
    }
}

/// How tall it is, about: its heading, its rows, a line between groups and
/// its colours.
pub fn height(menu: &clip_menu::ClipMenu) -> f32 {
    let rows = menu.groups.iter().map(Vec::len).sum::<usize>() + 1;
    let colours = if menu.coloured.is_empty() { 0. } else { 44. };
    rows as f32 * ROW + menu.groups.len() as f32 * 9. + colours + 20.
}

/// Its rows. A pick shuts the menu, then runs.
pub fn show(
    menu: clip_menu::ClipMenu,
    slides: Vec<(&'static str, Edit)>,
    mut open: Signal<Option<Menu>>,
    run: impl Fn(Option<Edit>) + Copy + 'static,
) -> Element {
    let commands = try_consume_context::<crate::MenuCommands>();
    let line = "flex:none;height:1px;margin:4px 6px;background:#34363c;";
    let coloured = menu.coloured;
    let mut paint = move |items: &[item::ItemId], colour| {
        open.set(None);
        run(Some(clip_menu::colour(items, colour)));
    };
    rsx! {
        div {"data-clip-menu":"heading",style:"flex:none;padding:4px 10px;color:#969eab;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;","{menu.heading}"}
        for (n,group) in menu.groups.into_iter().enumerate() {
            if n>0 {div {style:line}}
            for row in group {
                {
                    let key=commands.and_then(|commands|commands.keys.call(row.command));
                    let faint=if row.on{""}else{"opacity:0.4;"};
                    rsx!{
                        button {
                            "data-clip-command":row.command.name(),
                            class:if row.on{"fts-track-menu-item"}else{"fts-track-menu-off"},
                            disabled:!row.on,
                            style:"{BUTTON}display:flex;justify-content:space-between;gap:18px;{faint}",
                            onclick:move |_|{
                                if !row.on{return}
                                open.set(None);
                                if let Some(commands)=commands{commands.run.call((row.command,row.here));}
                            },
                            span {"{row.label}"}
                            if let Some(key)=key {span {"data-clip-key":row.command.name(),style:"opacity:0.6;white-space:nowrap;","{key}"}}
                        }
                    }
                }
            }
        }
        for (label,edit) in slides {
            button {
                class:"fts-track-menu-item", style:BUTTON,
                onclick:move |_| { open.set(None); run(Some(edit.clone())); },
                "{label}"
            }
        }
        if !coloured.is_empty() {
            div {style:line}
            div {style:"flex:none;display:flex;align-items:center;gap:5px;padding:5px 9px;",
                for rgb in clip_menu::COLOURS {
                    button {
                        "data-clip-colour":format!("{rgb:06x}"),
                        style:format!("width:21px;height:21px;border:0;border-radius:4px;background:#{rgb:06x};"),
                        title:format!("Colour #{rgb:06x}"),
                        onclick:{let items=coloured.clone();move |_|paint(&items,Some(rgb))}
                    }
                }
                button {
                    "data-clip-colour":"track",
                    class:"fts-track-menu-item",
                    style:BUTTON,
                    title:"The track's own colour",
                    onclick:{let items=coloured.clone();move |_|paint(&items,None)},
                    "Track's"
                }
            }
        }
    }
}
