//! The drums that have samples, and other sounds for each: a press puts one
//! in while the song plays. The same on a phone and a desktop.
use super::{suggest, swap, *};
use crate::screen::Screen;
use dioxus::prelude::*;
use serde_json::{Value, json};
use std::{path::PathBuf, sync::mpsc};

/// The sounds offered for a drum: the closest.
const OFFERED: usize = 12;

/// A sound to put in, as listed.
#[derive(Clone, PartialEq)]
struct Offer {
    name: String,
    beside: String,
    asked: Value,
}

/// Whether the samples on `song`'s hits can be swapped.
pub(crate) fn has_samples(song: &ProjectState) -> bool {
    group(song, None).is_ok_and(|group| swap::now_playing(song, group).is_some())
}

/// Each drum with a sample: its name, and the sound it has.
fn rows(song: &ProjectState) -> Vec<(String, String)> {
    let Ok(group) = group(song, None) else { return vec![] };
    let kits: Vec<_> = swap::samplers(song, group)
        .into_iter()
        .filter_map(|(.., block)| swap::Read::from(Path::new(block.state.as_deref()?)).ok())
        .collect();
    let drums = swap::drums(group, None).unwrap_or_default();
    let sound = |note| kits.iter().find_map(|kit| kit.sound_name(note));
    drums.into_iter().filter_map(|(name, note)| Some((name, sound(note)?))).collect()
}

/// The closest sounds for `drum`; every kit of the library for none.
fn offers(song: &ProjectState, drum: Option<&str>, folder: &Path) -> Result<Vec<Offer>, String> {
    let Some(drum) = drum else {
        let library = suggest::library_of(song, group(song, None)?).ok_or("No folder of kits to choose from")?;
        let kit = |file: PathBuf| Offer {
            name: file.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            beside: String::new(),
            asked: json!({"preset": file}),
        };
        return Ok(suggest::kits(&library).into_iter().map(kit).collect());
    };
    let (found, _) = suggest::closest(song, &json!({"drum": drum, "limit": OFFERED}), folder)?;
    Ok(found
        .into_iter()
        .map(|found| Offer {
            name: found.sound,
            beside: found.kit,
            asked: json!({"preset": found.preset, "drum": drum}),
        })
        .collect())
}

/// `work` on a thread of its own, awaited between frames.
async fn apart<T: std::marker::Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + std::marker::Send + 'static,
) -> Result<T, String> {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || drop(tell.send(work())));
    loop {
        match told.try_recv() {
            Ok(done) => return done,
            Err(mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(16)).await,
            Err(mpsc::TryRecvError::Disconnected) => return Err("It stopped before it was done".into()),
        }
    }
}

#[component]
pub(crate) fn Panel() -> Element {
    crate::screen::use_dialog_keys();
    let screen: Screen = use_context();
    let mut open = screen.align;
    let project = screen.project;
    let drums = use_memo(move || rows(&project.read()));
    let mut chosen = use_signal(|| None::<Option<String>>);
    let mut list = use_signal(Vec::<Offer>::new);
    let mut playing = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let mut message = use_signal(String::new);
    let saved = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().session_folder());
    let folder = saved.clone().unwrap_or_default();
    let choose = {
        let folder = folder.clone();
        use_callback(move |drum: Option<String>| {
            if busy() {
                return;
            }
            list.set(vec![]);
            message.set(String::new());
            playing.set(None);
            if chosen.peek().as_ref() == Some(&drum) {
                return chosen.set(None);
            }
            chosen.set(Some(drum.clone()));
            busy.set(true);
            let (song, folder) = (project.peek().clone(), folder.clone());
            spawn(async move {
                let found = apart(move || offers(&song, drum.as_deref(), &folder)).await;
                busy.set(false);
                match found {
                    Ok(found) => list.set(found),
                    Err(why) => message.set(why),
                }
            });
        })
    };
    let put = {
        let screen = screen.clone();
        use_callback(move |offer: Offer| {
            if busy() {
                return;
            }
            busy.set(true);
            message.set(String::new());
            let (before, folder, is_saved, screen) = (project.peek().clone(), folder.clone(), saved.is_some(), screen.clone());
            spawn(async move {
                let song = before.clone();
                let planned = apart(move || swap::plan(&song, &offer.asked, &folder, is_saved)).await;
                busy.set(false);
                match planned {
                    Err(why) => message.set(why),
                    Ok(_) if *project.peek() != before => message.set("The song changed meanwhile. Press it again".into()),
                    Ok((plan, _)) => {
                        let mut refused = screen.refused;
                        refused.set(None);
                        screen.run_actions(plan.actions);
                        match refused.peek().clone() {
                            Some(why) => message.set(why),
                            None => playing.set(Some(format!("{}{}", offer.name, offer.beside))),
                        }
                    }
                }
            });
        })
    };
    let chrome = theme::current::use_look().chrome;
    let (text, dim, accent) = (chrome.text.css(), chrome.text_dim.css(), chrome.accent.css());
    let press = "display:flex; align-items:center; width:100%; min-height:44px; padding:0 18px; gap:12px; font-size:14px; text-align:left; background:transparent; cursor:pointer;";
    let cut = "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;";
    let sounds = rsx! {
        for (n, offer) in list().into_iter().enumerate() {
            button {
                key: "{n}",
                "data-testid": "swap-to-{n}",
                style: "{press} padding-left:34px; color:{text};",
                onclick: {
                    let offer = offer.clone();
                    move |_| put.call(offer.clone())
                },
                span {
                    style: if playing() == Some(format!("{}{}", offer.name, offer.beside)) { "{cut} color:{accent};" } else { "{cut}" },
                    "{offer.name}"
                }
                span { style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; color:{dim}; font-size:13px;", "{offer.beside}" }
            }
        }
    };
    rsx! {
        div {
            "data-testid": "swap-drums",
            style: "display:flex; flex-direction:column; width:480px; max-width:96%; max-height:94%; box-sizing:border-box; padding:8px 0; border-radius:14px; background:{chrome.surface_raised.css()}; color:{text};",
            div { style: "flex:none; display:flex; align-items:center; min-height:44px; padding-left:18px;",
                span { style: "{cut} font-size:16px;", "Drum samples" }
                button {
                    style: "min-height:44px; padding:0 18px; font-size:14px; color:{accent}; background:transparent; cursor:pointer;",
                    onclick: move |_| open.set(false),
                    "Done"
                }
            }
            div { style: "flex:1 1 auto; min-height:0; overflow-y:auto;",
                button {
                    "data-testid": "swap-kit",
                    style: "{press} color:{text};",
                    onclick: move |_| choose.call(None),
                    "The whole kit"
                }
                if chosen() == Some(None) { {sounds.clone()} }
                for (n, (drum, sound)) in drums().into_iter().enumerate() {
                    button {
                        key: "{drum}",
                        "data-testid": "swap-drum-{n}",
                        style: "{press} color:{text};",
                        onclick: {
                            let drum = drum.clone();
                            move |_| choose.call(Some(drum.clone()))
                        },
                        span { style: "flex:none; width:96px;", "{drum}" }
                        span { style: "{cut} color:{dim};", "{sound}" }
                    }
                    if chosen() == Some(Some(drum.clone())) { {sounds.clone()} }
                }
            }
            div { style: "flex:none; min-height:32px; padding:6px 18px 0; font-size:13px; color:{dim};",
                if !message().is_empty() { "{message}" }
                else if busy() { "Listening\u{2026}" }
                else if chosen() == Some(None) { "Your tracks, effects and gates stay. Undo takes it back." }
                else if chosen().is_some() { "The closest to the recorded drum first, as loud as the one before." }
                else { "Press a drum to hear others in its place." }
            }
        }
    }
}
