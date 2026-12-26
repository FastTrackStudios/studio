//! The same one-item change in the window and over the control socket.
use dioxus::prelude::*;
use item::ItemAction;
use project::{Project, ProjectState};
use studio_engine::freeze::frozen;
use track::TrackId;

pub(crate) fn edit(engine: &studio_engine::Engine, before: &ProjectState, track: TrackId, tail: Option<f64>) -> Result<ItemAction, String> {
    if &engine.project.state() != before {
        return Err("Wait for the engine to catch up with the open song".into());
    }
    let action = match tail {
        Some(seconds) => engine.freeze_track(track, seconds)?,
        None => ItemAction::RemoveItem {
            id: frozen(before, track).ok_or("Track is not frozen")?,
        },
    };
    if &engine.project.state() != before {
        return Err("Song changed during freeze. Original kept".into());
    }
    Ok(action)
}

#[component]
pub(crate) fn Dialog(track: TrackId, mut open: Signal<Option<TrackId>>) -> Element {
    let screen: crate::screen::Screen = use_context();
    let mut tail = use_signal(|| "0".to_string());
    let mut error = use_signal(String::new);
    let mut working = use_signal(|| false);
    let song = screen.project.read();
    let name = song.tracks.get(track).map(|t| t.name.clone()).unwrap_or_default();
    let thaw = frozen(&song, track).is_some();
    drop(song);
    let label = if thaw { "Unfreeze" } else { "Freeze" };
    let go = move |_| {
        if working() {
            return;
        }
        let seconds = if thaw {
            None
        } else {
            let Ok(value) = tail.peek().parse::<f64>() else {
                error.set("Enter a tail in seconds".into());
                return;
            };
            Some(value)
        };
        let Some(hub) = &screen.platform.hub else {
            error.set("No local engine".into());
            return;
        };
        let engine = hub.borrow().engine().clone();
        let before = screen.project.peek().clone();
        let original = before.clone();
        let folder = engine.session_folder();
        let screen = screen.clone();
        working.set(true);
        let work = std::thread::spawn(move || edit(&engine, &original, track, seconds));
        spawn(async move {
            while !work.is_finished() {
                futures_timer::Delay::new(std::time::Duration::from_millis(60)).await;
            }
            working.set(false);
            let result = work.join().unwrap_or_else(|_| Err("Could not finish the freeze".into()));
            match result {
                Ok(action)
                    if *screen.project.peek() == before
                        && screen.platform.hub.as_ref().and_then(|h| h.borrow().engine().session_folder()) == folder =>
                {
                    screen.run_action(action.into());
                    open.set(None);
                }
                Ok(_) => error.set("Song changed during freeze. Original kept".into()),
                Err(why) => error.set(why),
            }
        });
    };
    rsx! {
        div {style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center;color:#eee;font-size:13px;",
            onkeydown:move |e|{e.stop_propagation();if e.key().to_string()=="Escape"&&!working(){open.set(None);}},
            div {style:"background:#181a20;border:1px solid #414651;border-radius:10px;padding:20px;width:370px;display:flex;flex-direction:column;gap:16px;",
                strong {style:"font-size:16px;","{label} · {name}"}
                if !thaw {
                    div {style:"color:#a2b3ca;","Post-FX · Pre-fader · Stereo float"}
                    label {"Tail (s)  " input {style:"width:84px;padding:6px;background:#282c34;color:#eee;",value:"{tail}",disabled:working(),oninput:move |e|tail.set(e.value())}}
                }
                if !error.read().is_empty(){span {style:"color:#ffbf88;","{error}"}}
                div {style:"display:flex;gap:10px;justify-content:flex-end;",
                    button {style:"color:#eee;background:#333945;padding:8px 16px;border-radius:5px;",onclick:move |_|open.set(None),"Cancel"}
                    button {style:"color:white;background:#2668d5;padding:8px 16px;border-radius:5px;",disabled:working(),onclick:go,if working(){"Working…"}else{"{label}"}}
                }
            }
        }
    }
}
