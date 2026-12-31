//! Print the selected spans to new take lanes. Keep the playing choice:
//! a print after an insert must not immediately run through it a second time.
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use comping::{CompingAction, Lane, LaneId};
use dioxus::prelude::*;
use item::{Item, ItemAction, ItemId, Take};
use project::{
    Project, ProjectAction, ProjectState,
    lanes::{LaneAction, Owner},
};
use render::{Listening as _, Tap};
use studio_engine::Engine;

use crate::screen::Screen;

struct Prints {
    folder: tempfile::TempDir,
    edits: Vec<ProjectAction>,
}

impl Prints {
    fn publish(self) -> Vec<ProjectAction> {
        let _ = self.folder.keep();
        self.edits
    }
}

fn append(song: &ProjectState, item: &Item, file: &Path, name: &str) -> Result<Vec<ProjectAction>, String> {
    let owner = Owner::Item(item.id);
    let lanes = song.comping(owner);
    let mut last = lanes
        .lanes()
        .iter()
        .map(|lane| lane.id.0)
        .chain(item.takes.iter().map(|take| take.lane.0))
        .max()
        .unwrap_or(0);
    let mut edits = Vec::new();
    let lane = |action| ProjectAction::Lanes(LaneAction { owner, action });
    let mut add = |name: &str| -> Result<LaneId, String> {
        last = last.checked_add(1).ok_or("No free take number")?;
        let id = LaneId(last);
        edits.push(lane(CompingAction::AddLane {
            lane: Lane::new(id, name),
            at: None,
        }));
        Ok(id)
    };
    // A lane without explicit take data plays the item's own source and offset.
    let original = if lanes.lanes().is_empty() { Some(add("Original")?) } else { None };
    let printed = add(name)?;
    if let Some(lane_id) = original {
        edits.push(lane(CompingAction::PlayLane { lane: lane_id }));
    }
    let data = audio_item::AudioItem::new(file.to_string_lossy()).to_data();
    edits.push(ProjectAction::Item(ItemAction::SetTake {
        id: item.id,
        take: Take::new(printed, 0., data),
    }));
    Ok(edits)
}

fn selected(song: &ProjectState, id: ItemId) -> Result<&Item, String> {
    let item = song.items.get(id).ok_or("Selection changed")?;
    if item.kind != audio_item::KIND
        || item.locked
        || item.muted
        || item.lane.is_some()
        || studio_engine::freeze::frozen(song, item.track).is_some()
    {
        return Err("Select unlocked, unmuted audio outside track lanes on an unfrozen track".into());
    }
    if item.rate != 1. || item.pitch != 0. || item.reversed || !item.stretch_markers.is_empty() {
        return Err("A rendered take would inherit the item's speed, pitch or warp. Glue those edits first.".into());
    }
    if song
        .items
        .on(item.track)
        .any(|other| other.id != id && !other.muted && other.position < item.end() && other.end() > item.position)
    {
        return Err("Separate overlapping items before rendering a take".into());
    }
    Ok(item)
}

fn render(
    engine: &Engine,
    song: &ProjectState,
    ids: &[ItemId],
    tap: &Tap,
    name: &str,
    cancelled: impl Fn() -> bool,
) -> Result<Prints, String> {
    let folder = engine.session_folder().ok_or("Save the session before rendering takes")?;
    let document = engine.session_document();
    let check = || {
        if cancelled() {
            return Err("Render cancelled".to_string());
        }
        if engine.session_document() != document || engine.session_folder().as_ref() != Some(&folder) || &engine.project.state() != song {
            return Err("Song changed during render. Original takes kept.".into());
        }
        Ok(())
    };
    check()?;
    if ids.is_empty() {
        return Err("Select an audio item".into());
    }
    let items = ids.iter().map(|&id| selected(song, id)).collect::<Result<Vec<_>, _>>()?;
    engine.check_media_folder(&folder)?;
    let media = folder.join("Media");
    std::fs::create_dir_all(&media).map_err(|e| e.to_string())?;
    let staging = tempfile::Builder::new()
        .prefix("Takes-")
        .tempdir_in(media)
        .map_err(|e| e.to_string())?;
    let mut edits = Vec::new();
    for item in items {
        check()?;
        let destination = staging.path().join(item.id.0.to_string());
        std::fs::create_dir(&destination).map_err(|e| e.to_string())?;
        let files = engine
            .listening
            .render_points(render::RenderPoints {
                points: vec![render::Point {
                    track: item.track,
                    at: tap.clone(),
                }],
                span: render::Span::new(item.position, item.end()),
                folder: Some(destination.display().to_string()),
                exact: true,
                master: None,
            })
            .map_err(|e| e.to_string())?;
        check()?;
        let [file] = files.as_slice() else {
            return Err("No complete take was rendered".into());
        };
        let wav = hound::WavReader::open(&file.path).map_err(|e| e.to_string())?;
        if wav.duration() == 0 || u64::from(wav.duration()) != (item.length * f64::from(wav.spec().sample_rate)).round() as u64 {
            return Err("Incomplete render. Original takes kept.".into());
        }
        edits.extend(append(song, item, Path::new(&file.path), name)?);
    }
    song.apply_all(&edits).map_err(|e| e.to_string())?;
    Ok(Prints { folder: staging, edits })
}

fn stages(song: &ProjectState, ids: &[ItemId]) -> Vec<(String, Tap)> {
    let mut choices = vec![("Track input".into(), Tap::Input), ("Before all inserts".into(), Tap::PreFx)];
    let common = ids
        .iter()
        .filter_map(|id| song.items.get(*id))
        .map(|item| {
            let chain = song.effects.chain(effect_chains::Owner::Track(item.track));
            match chain.map(|chain| chain.lanes.as_slice()) {
                Some([lane]) if lane.modules.is_empty() => lane.blocks.len(),
                Some([_, ..]) => 1,
                _ => 0,
            }
        })
        .min()
        .unwrap_or(0);
    for place in 1..=common as u32 {
        choices.push((format!("Before insert {place}"), Tap::FxIn { place }));
        choices.push((format!("After insert {place}"), Tap::FxOut { place }));
    }
    choices.push(("After all inserts".into(), Tap::PostFx));
    choices
}

#[component]
pub(crate) fn Window() -> Element {
    let screen: Screen = use_context();
    let ids = (screen.render_takes)();
    if ids.is_empty() {
        return rsx! {};
    }
    rsx! { Dialog {ids} }
}

#[component]
fn Dialog(ids: Vec<ItemId>) -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.render_takes;
    let mut working = use_signal(|| false);
    let mut error = use_signal(String::new);
    let cancelled = use_hook(|| Arc::new(AtomicBool::new(false)));
    let flag = cancelled.clone();
    use_drop(move || flag.store(true, Ordering::Release));
    let choices = stages(&screen.project.read(), &ids);
    let count = ids.len();
    let close = move |()| open.set(Vec::new());
    rsx! {
        crate::dialogs::Escape {close}
        Picker {choices,count,working:working(),error:error(),close,
            start:move |(name,tap):(String,Tap)| {
                if working() {return}
                let Some(hub) = &screen.platform.hub else {error.set("No local engine".into());return};
                let engine = hub.borrow().engine().clone();
                let before = screen.project.peek().clone();
                let document = engine.session_document();
                let target = engine.clone();
                let original = before.clone();
                let ids = ids.clone();
                let stop = cancelled.clone();
                let screen = screen.clone();
                error.set(String::new());
                working.set(true);
                let task = std::thread::spawn(move ||render(&target,&original,&ids,&tap,&name,||stop.load(Ordering::Acquire)));
                spawn(async move {
                    while !task.is_finished() { futures_timer::Delay::new(std::time::Duration::from_millis(30)).await; }
                    working.set(false);
                    if open.peek().is_empty() {return}
                    match task.join().unwrap_or_else(|_|Err("Render interrupted".into())) {
                        Ok(prints) if *screen.project.peek()==before && engine.session_document()==document && engine.project.state()==before => {
                            screen.run(timeline_view_model::Edit::Together(prints.publish()));
                            open.set(Vec::new());
                        }
                        Ok(_) => error.set("Song changed. Original takes kept.".into()),
                        Err(why)=>error.set(why),
                    }
                });
            }
        }
    }
}

#[component]
fn Picker(
    choices: Vec<(String, Tap)>,
    count: usize,
    working: bool,
    error: String,
    close: EventHandler<()>,
    start: EventHandler<(String, Tap)>,
) -> Element {
    let look = theme::current::use_look();
    let chrome = &look.chrome;
    let mut selected = use_signal(|| Tap::Input);
    let current = selected();
    let choice = choices.iter().find(|(_, tap)| *tap == current).cloned();
    let style = "border:0;border-radius:5px;padding:9px 12px;font:inherit;cursor:pointer;";
    rsx! {
        div { style:"position:fixed;inset:0;z-index:9999;background:#0009;display:flex;align-items:center;justify-content:center;font:13px sans-serif;color:{chrome.text_bright.css()};",
            div {style:"box-sizing:border-box;width:360px;max-width:96%;max-height:95%;overflow:auto;border:1px solid {chrome.border.css()};background:{chrome.surface.css()};border-radius:10px;padding:18px;display:flex;flex-direction:column;gap:12px;",
                strong {style:"font-size:16px;","Render as take"}
                span {style:"color:{chrome.text.css()};line-height:1.45;","One new take per selected item ({count}). The current take stays active. Choose a point on the track."}
                div {style:"display:flex;flex-direction:column;gap:4px;overflow:auto;min-height:72px;",
                    for (name,tap) in choices {
                        button { style:"{style}text-align:left;color:inherit;flex:none;",background:if current==tap {chrome.accent.css()} else {chrome.surface_deep.css()},disabled:working,
                            onclick:move |_|selected.set(tap.clone()),"{name}" }
                    }
                }
                if !error.is_empty() {span {role:"alert","{error}"}}
                div {style:"display:flex;justify-content:flex-end;gap:8px;",
                    button {style:"{style}background:{chrome.surface_deep.css()};color:inherit;",onclick:move |_|close.call(()),"Cancel"}
                    button {style:"{style}background:{chrome.accent.css()};color:inherit;",disabled:working||choice.is_none(),onclick:move |_|if let Some(value)=choice.clone(){start.call(value)},
                        if working {"Rendering…"} else {"Render"}
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
