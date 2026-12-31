//! The same view picker on the phone and the desktop.
use dioxus::prelude::*;
use mixer_view_model::{Edit, views};
use project::ProjectState;
use timeline::{Timeline, TimelineAction};
use track::TrackView;

#[derive(Clone, Copy, PartialEq)]
enum Editing {
    New,
    Saved(usize),
}

#[component]
pub fn TrackViews(
    project: ReadSignal<ProjectState>,
    timeline: ReadSignal<Timeline>,
    run: Callback<Edit>,
    #[props(default)] phone: bool,
) -> Element {
    let mut open = use_signal(|| false);
    let mut editing = use_signal(|| None::<Editing>);
    let mut name = use_signal(String::new);
    let mut original = use_signal(|| None::<TrackView>);
    let hidden = use_memo(move || {
        let song = project.read();
        let here = timeline.read();
        let mut solo = 0;
        let mut mute = 0;
        for (id, strip) in song.mixer.strips() {
            if !strip.soloed && !strip.muted {
                continue;
            }
            let look = song.mixer.look(id);
            let absent = here
                .view
                .visibility
                .as_ref()
                .filter(|v| v.tracks.contains(&id))
                .map_or(look.hidden_in_arrangement || look.hidden_in_mixer, |v| {
                    !v.arrangement.contains(&id) || !v.mixer.contains(&id)
                });
            if absent
                || here
                    .view
                    .folded
                    .iter()
                    .any(|folder| id != *folder && song.tracks.is_within(id, *folder))
            {
                solo += usize::from(strip.soloed);
                mute += usize::from(strip.muted);
            }
        }
        (solo, mute)
    });
    let (solo, mute) = hidden();
    let size = if phone { 44 } else { 32 };
    let store = move |views| run.call(mixer::MixerAction::SetTrackViews { views }.into());
    let mut recall = move |layout| {
        run.call(TimelineAction::ApplyTrackView { layout }.into());
        open.set(false);
    };
    rsx! {
        button { "data-track-views": "open", aria_label: "Track views", aria_expanded: "{open}",
            title: "Track views · hidden solo {solo} · hidden mute {mute}",
            style: "position:relative;flex:none;width:{size}px;height:{size}px;display:grid;place-items:center;background:transparent;border:none;color:inherit;padding:0;",
            onclick: move |_| { editing.set(None); open.toggle(); },
            svg { width:"22",height:"22",view_box:"0 0 24 24",fill:"none",stroke:"currentColor",stroke_width:"1.7",
                rect { x: "3", y:"4",width:"18",height:"16",rx:"3" }
                path { d:"M7 9h10M7 12h6M7 15h8" }
            }
            if solo + mute > 0 {
                span { style:"position:absolute;right:0;top:0;background:#ffbd54;color:#161616;font:bold 11px sans-serif;border-radius:6px;padding:1px 3px;",
                    if solo > 0 { "S{solo}" } else { "M{mute}" }
                }
            }
        }
        if open() {
            components::OnTop { on_close: move |()| open.set(false) }
            div { style:"position:fixed;inset:0;background:#0006;z-index:1000;", onclick:move |_| open.set(false) }
            div { role:"dialog",aria_label:"Track views",class:"track-views",
                style:"position:fixed;top:calc(44px + env(safe-area-inset-top,0px));right:12px;width:min(360px, calc(100% - 24px));max-height:75vh;overflow:auto;z-index:1001;background:#222226;color:white;padding:14px;box-sizing:border-box;border-radius:18px;box-shadow:0 10px 32px #0009;font:15px system-ui;text-align:left;",
                style { ".track-views button {{color:inherit;min-height:44px;padding:6px;border:0;background:transparent;text-align:left;cursor:pointer;font:inherit}} .track-views button:hover {{background:#ffffff12}} .track-views button:disabled {{opacity:.4}}" }
                if solo + mute > 0 { div { style:"color:#ffbd54;", "Hidden · {solo} soloed · {mute} muted" } }
                if let Some(mode) = editing() {
                    {
                        let mut saved = project.read().mixer.track_views.clone();
                        let typed = name.read().trim().to_owned();
                        let changed = matches!(mode, Editing::Saved(i) if saved.get(i) != original.read().as_ref());
                        let invalid = changed || typed.is_empty() || saved.iter().enumerate().any(|(index,v)| mode != Editing::Saved(index) && v.name.eq_ignore_ascii_case(&typed));
                        rsx! {
                            if changed { div { "This view changed on another device. Reopen it to edit." } }
                            input { aria_label:"View name", placeholder:"View name",autofocus:true,value:"{name}",style:"width:100%;box-sizing:border-box;padding:12px;font-size:16px;background:#151518;border:0;color:white;border-radius:8px;",oninput:move |e| name.set(e.value()) }
                            button { disabled:invalid, onclick:move |_| {
                                match mode {
                                    Editing::New => saved.push(views::capture(&project.peek(),&timeline.peek(),typed.clone())),
                                    Editing::Saved(index) => {
                                        let Some(view) = saved.get_mut(index) else { return };
                                        view.name.clone_from(&typed);
                                    }
                                }
                                store(saved.clone());
                                editing.set(None);
                            }, if mode == Editing::New { "Save" } else { "Rename" } }
                            if let Editing::Saved(index) = mode {
                                button { disabled:changed, onclick:move |_| {
                                    let mut list = project.peek().mixer.track_views.clone();
                                    let Some(view) = list.get_mut(index) else { return };
                                    *view = views::capture(&project.peek(),&timeline.peek(),view.name.clone());
                                    store(list);
                                    editing.set(None);
                                }, "Update" }
                                button { disabled:changed, style:"color:#ff9286;", onclick:move |_| {
                                    let mut list = project.peek().mixer.track_views.clone();
                                    if index < list.len() { list.remove(index); store(list); }
                                    editing.set(None);
                                }, "Delete" }
                            }
                            button { onclick:move |_| editing.set(None), "Cancel" }
                        }
                    }
                } else {
                    div { style:"display:flex;align-items:center;justify-content:space-between;",
                        strong { "Views" }
                        button { style:"font-weight:600;",onclick:move |_| { name.set(String::new()); editing.set(Some(Editing::New)); }, "＋ Save current" }
                    }
                    div { style:"display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:8px;",
                        for (layout, index) in views::presets(&project.read()).into_iter().map(|v| (v,None)).chain(project.read().mixer.track_views.iter().cloned().enumerate().map(|(i,v)| (v,Some(i)))) {
                            {
                                let title = layout.name.clone();
                                let label = title.clone();
                                let bars = picture(&project.read(), &layout);
                                rsx! {
                                    div {style:"position:relative;min-width:0;",
                                        button {"data-track-view":"{title}",style:"width:100%;", onclick:move |_| recall(Some(layout.clone())),
                                            {bars}
                                            div { style:"overflow:hidden;text-overflow:ellipsis;white-space:nowrap;padding:8px 32px 4px 0;", "{title}" }
                                        }
                                        if let Some(i) = index {
                                            button {aria_label:"Edit {title}",style:"position:absolute;bottom:0;right:0;width:44px;text-align:center;",onclick:move |_| {original.set(project.peek().mixer.track_views.get(i).cloned());name.set(label.clone());editing.set(Some(Editing::Saved(i)));},"•••"}
                                        }
                                    }
                                }
                            }
                        }
                    }
                    button { onclick:move |_| recall(None), "Show song defaults" }
                }
            }
        }
    }
}

fn picture(song: &ProjectState, view: &TrackView) -> Element {
    let rows = song.tracks.all().iter().filter(|t| t.parent.is_none()).take(7).map(|t| {
        let shown = view.arrangement.contains(&t.id) || view.mixer.contains(&t.id);
        let width = if view.folded.contains(&t.id) { 65 } else { 95 };
        let color = if shown {
            song.mixer.look(t.id).color.unwrap_or(0x89bdf1)
        } else {
            0x3c3c42
        };
        format!("height:5px;border-radius:3px;margin:2px;width:{width}%;background:#{color:06x};")
    });
    rsx! { div { style:"padding:5px;background:#141416;border-radius:7px;height:62px;box-sizing:border-box;", for bar in rows { div {style:"{bar}"} } } }
}
