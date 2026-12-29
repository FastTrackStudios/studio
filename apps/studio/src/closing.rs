//! Keep the window and its latest project alive until a close is safe.
use crate::{
    folder_pick::{For, Pick},
    screen::Screen,
};
use dioxus::prelude::*;
use project::ProjectState;
use std::{
    io::{self, Write as _},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// layout:allow(static) the exit hook runs outside the window, including on a signal
static LEAVE: AtomicBool = AtomicBool::new(false);
pub(crate) fn approved() -> bool {
    LEAVE.load(Ordering::Acquire)
}

#[derive(Clone)]
pub(crate) enum Prompt {
    Saving,
    Ask,
    Warning,
    Copying(Arc<()>),
    Failed(String),
    Saved(PathBuf, Arc<ProjectState>),
}

fn waiting(screen: &Screen) -> bool {
    let Some(hub) = &screen.platform.hub else { return false };
    let engine = hub.borrow().engine().clone();
    screen.history_wait(true) != Ok(false)
        || crate::screen::pending::writing()
        || !engine.safe_to_close()
        || !matches!(engine.unwritten(), std::task::Poll::Ready(None))
}

pub(crate) fn request(screen: &Screen) -> bool {
    if approved() {
        return true;
    }
    let mut prompt = screen.closing;
    // The red button's own quit can be asked once more after the window
    // closed and took its page down: a page that's gone has nothing to ask.
    let Ok(asking) = prompt.try_peek().map(|prompt| prompt.is_some()) else {
        return true;
    };
    if asking {
        return false;
    }
    if !waiting(screen) {
        return true;
    }
    prompt.set(Some(Prompt::Saving));
    let screen = screen.clone();
    spawn(async move {
        let start = std::time::Instant::now();
        loop {
            let written = !waiting(&screen) && screen.picking.peek().is_none();
            let late = screen.unwritten.peek().is_some() || start.elapsed() >= Duration::from_secs(3);
            let step = next(prompt.peek().as_ref(), written, late);
            match step {
                Next::Leave => return leave(prompt),
                Next::Ask => prompt.set(Some(Prompt::Ask)),
                Next::Wait => {}
                Next::Stop => return,
            }
            futures_timer::Delay::new(Duration::from_millis(80)).await;
        }
    });
    false
}

/// What a window that was asked to close does next.
#[derive(Debug, PartialEq)]
enum Next {
    Leave,
    Ask,
    Wait,
    Stop,
}

/// A slow drive makes it ask, and the question goes by itself once the
/// song is written: the window closes, as it was asked to.
fn next(step: Option<&Prompt>, written: bool, late: bool) -> Next {
    match step {
        Some(Prompt::Saving | Prompt::Ask | Prompt::Warning) if written => Next::Leave,
        Some(Prompt::Saving) if late => Next::Ask,
        Some(Prompt::Saving | Prompt::Ask | Prompt::Warning) => Next::Wait,
        _ => Next::Stop,
    }
}

fn leave(mut prompt: Signal<Option<Prompt>>) {
    LEAVE.store(true, Ordering::Release);
    prompt.set(None);
}

fn save(parent: &Path, original: &Path, state: &ProjectState) -> io::Result<PathBuf> {
    let original = std::path::absolute(original)?;
    let edits: Vec<_> = audio_item::sources_changed(state.items.all(), |source| {
        (!source.is_empty() && Path::new(source).is_relative()).then(|| original.join(source).to_string_lossy().into_owned())
    })
    .into_iter()
    .map(project::ProjectAction::Item)
    .collect();
    let copy = state.apply_all(&edits).map_err(io::Error::other)?;
    let text = session_text::to_text(&copy);
    let name = original.file_name().unwrap_or_default().to_string_lossy();
    let dir = tempfile::Builder::new().prefix(&format!("{name} copy ")).tempdir_in(parent)?;
    let title = dir.path().file_name().unwrap_or_default().to_string_lossy();
    let path = dir.path().join(format!("{title}.session"));
    let mut file = std::fs::File::create_new(&path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::File::open(dir.path())?.sync_all()?;
    let _ = dir.keep();
    std::fs::File::open(parent)?.sync_all()?;
    Ok(path)
}

fn copy(screen: &Screen, parent: PathBuf, original: PathBuf) {
    let mut prompt = screen.closing;
    let attempt = Arc::new(());
    prompt.set(Some(Prompt::Copying(attempt.clone())));
    let state = Arc::new(screen.project.peek().clone());
    let (send, receive) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("song copy".into()).spawn(move || {
        let result = save(&parent, &original, &state)
            .map(|path| Prompt::Saved(path, state))
            .unwrap_or_else(|why| Prompt::Failed(format!("Could not save in {}. {why}", parent.display())));
        let _ = send.send(result);
    });
    if let Err(why) = started {
        prompt.set(Some(Prompt::Failed(why.to_string())));
        return;
    }
    spawn(async move {
        // A destination can disappear too. A late result belongs only
        // to its own attempt, even after the person picks another drive.
        while matches!(&*prompt.peek(), Some(Prompt::Copying(current)) if Arc::ptr_eq(&attempt,current)) {
            match receive.try_recv() {
                Ok(result) => {
                    prompt.set(Some(result));
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    prompt.set(Some(Prompt::Failed("Copy failed.".into())));
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(Duration::from_millis(50)).await,
            }
        }
    });
}

const BUTTON: &str = "padding:8px 14px;border:1px solid #52525b;border-radius:6px;color:white;font-size:14px;background:#303036;";

#[component]
pub(crate) fn ConfirmClose() -> Element {
    let screen: Screen = use_context();
    let mut prompt = screen.closing;
    let mut picking = screen.picking;
    let Some(step) = prompt() else { return rsx! {} };
    if picking.read().is_some() {
        return rsx! {};
    }
    let original = screen
        .platform
        .hub
        .as_ref()
        .and_then(|hub| hub.borrow().session_folder())
        .unwrap_or_default();
    let where_to = original.display().to_string();
    let reason = (screen.unwritten)().unwrap_or_default();
    let project = screen.project;
    let choose = EventHandler::new(move |()| {
        let screen = screen.clone();
        let original = original.clone();
        picking.set(Some(Pick {
            at: dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")),
            what: For::Recovery(EventHandler::new(move |parent| copy(&screen, parent, original.clone()))),
        }));
    });
    rsx! {
        div {role:"dialog", "aria-modal":"true", tabindex:"0",
            style:"position:absolute;inset:0;z-index:120;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event|async move{let _=event.set_focus(true).await;},
            onkeydown:move |e:KeyboardEvent|{
                e.stop_propagation();
                match e.key(){
                    Key::Named(NamedKey::Escape) => prompt.set(None),
                    Key::Character(c) if (e.modifiers().ctrl()||e.modifiers().meta()) && c.eq_ignore_ascii_case("s")
                        && matches!(prompt(),Some(Prompt::Ask|Prompt::Failed(_)|Prompt::Saved(..)))=>choose.call(()),
                    _=>{}
                }
            },
            components::OnTop {on_close:move |()|prompt.set(None)}
            div {style:"display:flex;flex-direction:column;gap:14px;width:560px;max-width:94%;overflow-wrap:anywhere;padding:24px;background:#202024;color:#eee;border-radius:10px;font-size:15px;",
                strong { "Recent changes haven’t been saved to the original song" }
                div {style:"color:#c4c4cb;overflow-wrap:anywhere;", "{where_to}" }
                if !reason.is_empty() { div { "{reason}" } }
                match step {
                    Prompt::Saving => rsx!{ "Waiting for the drive…" },
                    Prompt::Copying(_) => rsx!{
                        div { "Saving a copy…" }
                        button {style:BUTTON,onclick:move |_|prompt.set(Some(Prompt::Ask)),"Stop waiting"}
                    },
                    Prompt::Warning => rsx!{
                        div {"Closing now may permanently lose the latest changes to this song."}
                        div {style:"display:flex;justify-content:flex-end;gap:10px;",
                            button {style:BUTTON,onclick:move |_|prompt.set(Some(Prompt::Ask)),"Go back"}
                            button {style:"{BUTTON}background:#a83737;",onclick:move |_|leave(prompt),"Close without saving"}
                        }
                    },
                    other => rsx!{
                        if let Prompt::Failed(why)=&other { div { "{why}" } }
                        if let Prompt::Saved(path,_)=&other { div { "{path.display()} was saved." } }
                        div {"A copy keeps the song edits and links to the original media. It does not copy recordings or undo history."}
                        div {style:"display:flex;flex-wrap:wrap;gap:8px;justify-content:flex-end;",
                            button {style:BUTTON,onclick:move |_|prompt.set(None),"Wait"}
                            button {style:"{BUTTON}background:#2563c4;",onclick:move |_|choose.call(()),"Save a copy elsewhere…"}
                            if let Prompt::Saved(_,state)=other {
                                button {style:BUTTON,onclick:move |_|{
                                    if *project.peek()==*state {leave(prompt)} else {prompt.set(Some(Prompt::Failed("The song changed after the copy. Save another copy to keep the latest changes.".into())));}
                                },"Close"}
                            } else {
                                button {style:BUTTON,onclick:move |_|prompt.set(Some(Prompt::Warning)),"Close anyway…"}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_goes_once_the_song_is_written() {
        assert_eq!(next(Some(&Prompt::Saving), false, false), Next::Wait);
        assert_eq!(next(Some(&Prompt::Saving), false, true), Next::Ask);
        assert_eq!(next(Some(&Prompt::Ask), false, true), Next::Wait);
        for asking in [Prompt::Saving, Prompt::Ask, Prompt::Warning] {
            assert_eq!(next(Some(&asking), true, true), Next::Leave);
        }
        // "Wait" put it away, or a copy is being made: that's the person's.
        assert_eq!(next(None, true, true), Next::Stop);
        assert_eq!(next(Some(&Prompt::Copying(Arc::new(()))), true, true), Next::Stop);
    }

    #[test]
    fn a_copy_needs_no_original_drive_and_never_replaces_another_copy() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("Disconnected");
        let state = ProjectState::default();
        let one = save(dir.path(), &song, &state).unwrap();
        let two = save(dir.path(), &song, &state).unwrap();
        assert_ne!(one, two);
        assert_eq!(session_text::from_text(&std::fs::read_to_string(&one).unwrap()).unwrap(), state);
        assert!(save(&one, &song, &state).is_err());
        assert!(!song.exists());
    }
}
