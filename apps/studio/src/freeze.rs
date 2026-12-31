//! The same one-item change in the window and over the control socket.
use dioxus::prelude::*;
use item::ItemAction;
use project::ProjectAction;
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

/// What the dialog asks of the engine.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asked {
    Freeze {
        tail: f64,
    },
    Unfreeze,
    /// Onto a new track, the original muted or the print.
    Print {
        tail: f64,
        mute_original: bool,
    },
}

fn edits(engine: &studio_engine::Engine, before: &ProjectState, track: TrackId, asked: Asked) -> Result<Vec<ProjectAction>, String> {
    let tail = match asked {
        Asked::Print { tail, mute_original } => {
            if &engine.project.state() != before {
                return Err("Wait for the engine to catch up with the open song".into());
            }
            return engine.print_track(track, tail, mute_original);
        }
        Asked::Freeze { tail } => Some(tail),
        Asked::Unfreeze => None,
    };
    edit(engine, before, track, tail).map(|action| vec![action.into()])
}

#[component]
pub(crate) fn Dialog(track: TrackId, mut open: Signal<Option<TrackId>>) -> Element {
    let screen: crate::screen::Screen = use_context();
    crate::screen::use_dialog_keys();
    let mut tail = use_signal(|| "0".to_string());
    let mut error = use_signal(String::new);
    let working = use_signal(|| false);
    let mut new_track = use_signal(|| false);
    let mut mute_original = use_signal(|| true);
    let song = screen.project.read();
    let name = song.tracks.get(track).map(|t| t.name.clone()).unwrap_or_default();
    let thaw = frozen(&song, track).is_some();
    drop(song);
    let label = match (thaw, new_track()) {
        (true, _) => "Unfreeze",
        (false, false) => "Freeze",
        (false, true) => "Print",
    };
    let go = move |_| {
        if working() {
            return;
        }
        let asked = if thaw {
            Asked::Unfreeze
        } else {
            let Ok(value) = tail.peek().parse::<f64>() else {
                error.set("Enter a tail in seconds".into());
                return;
            };
            if new_track() {
                Asked::Print {
                    tail: value,
                    mute_original: mute_original(),
                }
            } else {
                Asked::Freeze { tail: value }
            }
        };
        begin(&screen, track, asked, working, error, move || open.set(None));
    };
    rsx! {
        div {style:"position:fixed;inset:0;background:#0009;z-index:9999;display:flex;align-items:center;justify-content:center;color:#eee;font-size:13px;",
            onkeydown:move |e|{e.stop_propagation();if e.key().to_string()=="Escape"&&!working(){open.set(None);}},
            components::OnTop {on_close:move |()|if !working(){open.set(None);}}
            div {style:"background:#181a20;border:1px solid #414651;border-radius:10px;padding:20px;width:370px;display:flex;flex-direction:column;gap:16px;",
                strong {style:"font-size:16px;","{label} · {name}"}
                if !thaw {
                    window_parts::Choices {names:vec!["On this track".to_string(),"To a new track".to_string()],lit:vec![usize::from(new_track())],mark:"freeze-to",disabled:working(),onpick:move |n:usize|new_track.set(n==1)}
                    div {style:"color:#a2b3ca;",if new_track(){"Post-FX · Post-fader · Stereo float"}else{"Post-FX · Pre-fader · Stereo float"}}
                    label {"Tail (s)  " input {style:"width:84px;padding:6px;background:#282c34;color:#eee;",value:"{tail}",disabled:working(),oninput:move |e|tail.set(e.value())}}
                }
                if !thaw && new_track() {
                    window_parts::Tick {on:mute_original(),label:"Mute the original",ontick:move |on|mute_original.set(on)}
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

fn begin(
    screen: &crate::screen::Screen,
    track: TrackId,
    asked: Asked,
    mut working: Signal<bool>,
    mut error: Signal<String>,
    done: impl FnOnce() + 'static,
) {
    error.set(String::new());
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
    let work = std::thread::spawn(move || edits(&engine, &original, track, asked));
    spawn(async move {
        while !work.is_finished() {
            futures_timer::Delay::new(std::time::Duration::from_millis(60)).await;
        }
        working.set(false);
        let result = work.join().unwrap_or_else(|_| Err("Could not finish the freeze".into()));
        match result {
            Ok(edits)
                if *screen.project.peek() == before
                    && screen.platform.hub.as_ref().and_then(|h| h.borrow().engine().session_folder()) == folder =>
            {
                screen.run(timeline_view_model::Edit::Together(edits));
                done();
            }
            Ok(_) => error.set("Song changed during freeze. Original kept".into()),
            Err(why) => error.set(why),
        }
    });
}

/// Read the keeper's most recent interval with the screen report. Keep
/// the offer up when playback stops so the track can be frozen in peace.
#[component]
pub(crate) fn LoadWarning() -> Element {
    let screen: crate::screen::Screen = use_context();
    // The button goes away on completion. Give shortcuts back to the
    // work area before removing the focused element.
    let keys = try_use_context::<components::WindowKeys>();
    let close = move || {
        if let Some(keys) = keys {
            keys.0.call(());
        }
    };
    let mut warning = screen.status.overload;
    let working = use_signal(|| false);
    let mut error = use_signal(String::new);
    let mut dismissed = use_signal(|| None);
    let watch = screen.clone();
    use_effect(move || {
        let _ = watch.perf.read();
        if working() || !watch.transport.peek().playing {
            return;
        }
        let current = watch.platform.hub.as_ref().and_then(|hub| hub.borrow().engine().overloaded_track());
        if let Some(track) = *dismissed.peek()
            && current.is_some_and(|(id, _)| id == track)
        {
            return;
        }
        if dismissed.peek().is_some() {
            dismissed.set(None);
        }
        if (*warning.peek()).map(|(id, _)| id) != current.map(|(id, _)| id) {
            error.set(String::new());
        }
        if *warning.peek() != current {
            warning.set(current);
        }
    });
    let Some((track, percent)) = warning() else { return rsx! {} };
    let song = screen.project.read();
    let Some(strip) = song.tracks.get(track) else { return rsx! {} };
    if frozen(&song, track).is_some() {
        return rsx! {};
    }
    let name = strip.name.clone();
    drop(song);
    rsx! {
        div {style:"flex:none;color:inherit;padding:6px 10px;border-radius:5px;font-size:13px;",
            "{name} · FX used {percent}% of the audio block  "
            button {style:"background:#2668d5;color:white;padding:4px 10px;",disabled:working(),onclick:move |_|{
                if !working(){begin(&screen,track,Asked::Freeze {tail:0.},working,error,move || {close();warning.set(None)});}
            },if working(){"Freezing…"}else{"Freeze"}}
            if !error().is_empty(){" {error}"}
            button {title:"Dismiss",disabled:working(),onclick:move |_|{close();dismissed.set(Some(track));warning.set(None);error.set(String::new());},"×"}
        }
    }
}
