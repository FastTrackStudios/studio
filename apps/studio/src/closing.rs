//! Keep the window and its latest project alive until a close is safe.
use crate::{
    folder_pick::{For, Pick},
    screen::Screen,
};
use dioxus::prelude::*;
use project::ProjectState;
use window_parts::{Button, Dialog, Tone};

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

/// A song is mostly written before this: nothing is said till then.
const SAID_AFTER: Duration = Duration::from_secs(1);
/// A busy drive is mostly done before this: nothing is asked till then.
const ASKED_AFTER: Duration = Duration::from_secs(8);

#[derive(Clone)]
pub(crate) enum Prompt {
    /// Being written, and nothing said of it yet.
    Quiet,
    Saving,
    Editor(Arc<()>),
    EditorFailed(String),
    Ask,
    Warning,
    Copying(Arc<()>),
    Failed(String),
    Saved(PathBuf, Arc<ProjectState>),
}

fn waiting(screen: &Screen) -> bool {
    let Some(hub) = &screen.platform.hub else { return false };
    let engine = hub.borrow().engine().clone();
    screen.edits_being_made()
        || screen.history_wait(true) != Ok(false)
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
    if let Some(hub) = &screen.platform.hub {
        let engine = hub.borrow().engine().clone();
        if engine.editor_changes_pending() {
            let attempt = Arc::new(());
            prompt.set(Some(Prompt::Editor(attempt.clone())));
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            if let Err(why) = std::thread::Builder::new().name("save editors".into()).spawn(move || {
                let _ = send.send(engine.keep_editor_changes());
            }) {
                prompt.set(Some(Prompt::EditorFailed(why.to_string())));
                return false;
            }
            let screen = screen.clone();
            spawn(async move {
                while matches!(&*prompt.peek(),Some(Prompt::Editor(current)) if Arc::ptr_eq(current,&attempt)) {
                    match receive.try_recv() {
                        Ok(Ok(())) => {
                            wait_for_song(screen, prompt);
                            return;
                        }
                        Ok(Err(why)) => {
                            prompt.set(Some(Prompt::EditorFailed(why)));
                            return;
                        }
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                            prompt.set(Some(Prompt::EditorFailed("Could not read plug-in settings.".into())));
                            return;
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    }
                    futures_timer::Delay::new(Duration::from_millis(80)).await;
                }
            });
            return false;
        }
    }
    if !waiting(screen) {
        return true;
    }
    wait_for_song(screen.clone(), prompt);
    false
}

fn wait_for_song(screen: Screen, mut prompt: Signal<Option<Prompt>>) {
    prompt.set(Some(Prompt::Quiet));
    spawn(async move {
        let start = std::time::Instant::now();
        loop {
            let written = !waiting(&screen) && screen.picking.peek().is_none();
            let refused = screen.unwritten.peek().is_some();
            let step = next(prompt.peek().as_ref(), written, refused, start.elapsed());
            match step {
                Next::Leave => return leave(prompt),
                Next::Say => prompt.set(Some(Prompt::Saving)),
                Next::Ask => prompt.set(Some(Prompt::Ask)),
                Next::Wait => {}
                Next::Stop => return,
            }
            futures_timer::Delay::new(Duration::from_millis(80)).await;
        }
    });
}

/// What a window that was asked to close does next.
#[derive(Debug, PartialEq)]
enum Next {
    Leave,
    Say,
    Ask,
    Wait,
    Stop,
}

/// A drive that refuses the song, or is too long about it, makes it ask, and
/// the question goes by itself once the song is written: the window closes,
/// as it was asked to.
fn next(step: Option<&Prompt>, written: bool, refused: bool, waited: Duration) -> Next {
    match step {
        Some(Prompt::Quiet | Prompt::Saving | Prompt::Ask | Prompt::Warning) if written => Next::Leave,
        Some(Prompt::Quiet | Prompt::Saving) if refused || waited >= ASKED_AFTER => Next::Ask,
        Some(Prompt::Quiet) if waited >= SAID_AFTER => Next::Say,
        Some(Prompt::Quiet | Prompt::Saving | Prompt::Ask | Prompt::Warning) => Next::Wait,
        _ => Next::Stop,
    }
}

fn leave(mut prompt: Signal<Option<Prompt>>) {
    LEAVE.store(true, Ordering::Release);
    prompt.set(None);
}

fn save(parent: &Path, original: &Path, state: &ProjectState) -> io::Result<PathBuf> {
    let name = original.file_name().unwrap_or_default().to_string_lossy();
    let dir = tempfile::Builder::new().prefix(&format!("{name} copy ")).tempdir_in(parent)?;
    let path = save_in(dir.path(), original, state)?;
    let _ = dir.keep();
    std::fs::File::open(parent)?.sync_all()?;
    Ok(path)
}

/// `state`, a version of the song in `original`, as a song of its own beside
/// it, called `name` (numbered when that's taken).
pub(crate) fn save_beside(original: &Path, name: &str, state: &ProjectState) -> io::Result<PathBuf> {
    let parent = original.parent().unwrap_or(Path::new("."));
    for number in 1.. {
        let folder = parent.join(if number == 1 { name.to_owned() } else { format!("{name} {number}") });
        match std::fs::create_dir(&folder) {
            Err(why) if why.kind() == io::ErrorKind::AlreadyExists => continue,
            made => made?,
        }
        let saved = save_in(&folder, original, state).and_then(|path| {
            std::fs::File::open(parent)?.sync_all()?;
            Ok(path)
        });
        if saved.is_err() {
            // Made just now, with at most the text cut short in it.
            let _ = std::fs::remove_file(folder.join(format!("{}.session", folder.file_name().unwrap_or_default().to_string_lossy())));
            let _ = std::fs::remove_dir(&folder);
        }
        return saved;
    }
    unreachable!("a free name is found")
}

/// `state` written as the song in `folder`, its media where `original` has it.
fn save_in(folder: &Path, original: &Path, state: &ProjectState) -> io::Result<PathBuf> {
    let original = std::path::absolute(original)?;
    let edits: Vec<_> = audio_item::sources_changed(state.items.all(), |source| {
        (!source.is_empty() && Path::new(source).is_relative()).then(|| original.join(source).to_string_lossy().into_owned())
    })
    .into_iter()
    .map(project::ProjectAction::Item)
    .collect();
    let copy = state.apply_all(&edits).map_err(io::Error::other)?;
    let text = session_text::to_text(&copy);
    let title = folder.file_name().unwrap_or_default().to_string_lossy();
    let path = folder.join(format!("{title}.session"));
    let mut file = std::fs::File::create_new(&path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::File::open(folder)?.sync_all()?;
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

/// Over everything else in the window.
const OVER: u32 = 12_100;

/// The window while it's closing and its song isn't written yet: out of
/// reach, so nothing more is changed in it, with a small word in the middle
/// once that takes longer than a moment. Escape stops the closing.
#[component]
fn Writing(said: bool, onstop: EventHandler<()>) -> Element {
    rsx! {
        components::OnTop { on_close: move |()| onstop.call(()) }
        div {
            "data-testid": "closing-writing",
            style: "position:fixed; inset:0; z-index:{OVER}; display:flex; align-items:center; justify-content:center; outline:none;",
            tabindex: "0",
            onmounted: move |event| async move {
                let _ = event.set_focus(true).await;
            },
            onkeydown: move |event: KeyboardEvent| {
                event.stop_propagation();
                if event.key() == Key::Named(NamedKey::Escape) {
                    onstop.call(());
                }
            },
            if said {
                div { class: "fts-w-box", role: "status", style: "padding:10px 16px;", "Saving\u{2026}" }
            }
        }
    }
}

#[component]
pub(crate) fn ConfirmClose() -> Element {
    let screen: Screen = use_context();
    let mut prompt = screen.closing;
    let mut picking = screen.picking;
    let Some(step) = prompt() else { return rsx! {} };
    if picking.read().is_some() {
        return rsx! {};
    }
    if let Prompt::EditorFailed(why) = &step {
        return rsx! { Dialog { title:"Plug-in changes haven’t been saved",width:480,over:OVER,onclose:move|()|prompt.set(None),
            div {class:"fts-w-warn","{why}"}
            div {"The song is still open. Try quitting again when the plug-in responds."}
            div {class:"fts-w-foot",Button{onpress:move|()|prompt.set(None),"Stay"}}
        }};
    }
    if matches!(step, Prompt::Quiet | Prompt::Saving | Prompt::Editor(_)) {
        return rsx! { Writing { said: !matches!(step, Prompt::Quiet), onstop: move |()| prompt.set(None) } };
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
    let onkey = move |event: KeyboardEvent| {
        let saves = matches!(event.key(), Key::Character(c) if c.eq_ignore_ascii_case("s"))
            && (event.modifiers().ctrl() || event.modifiers().meta());
        if saves && matches!(prompt(), Some(Prompt::Ask | Prompt::Failed(_) | Prompt::Saved(..))) {
            choose.call(());
        }
    };
    rsx! {
        Dialog { title: "Recent changes haven\u{2019}t been saved to the original song", width: 560, over: OVER, onkey,
            onclose: move |()| prompt.set(None),
            div { class: "fts-w-note", style: "overflow-wrap:anywhere;", "{where_to}" }
            if !reason.is_empty() { div { class: "fts-w-warn", style: "overflow-wrap:anywhere;", "{reason}" } }
            match step {
                Prompt::Copying(_) => rsx! {
                    div { "Saving a copy\u{2026}" }
                    div { class: "fts-w-foot",
                        Button { onpress: move |()| prompt.set(Some(Prompt::Ask)), "Stop waiting" }
                    }
                },
                Prompt::Warning => rsx! {
                    div { "Closing now may permanently lose the latest changes to this song." }
                    div { class: "fts-w-foot",
                        Button { onpress: move |()| prompt.set(Some(Prompt::Ask)), "Go back" }
                        Button { tone: Tone::Danger, onpress: move |()| leave(prompt), "Close without saving" }
                    }
                },
                other => rsx! {
                    if let Prompt::Failed(why) = &other { div { class: "fts-w-warn", style: "overflow-wrap:anywhere;", "{why}" } }
                    if let Prompt::Saved(path, _) = &other { div { style: "overflow-wrap:anywhere;", "{path.display()} was saved." } }
                    div { "A copy keeps the song edits and links to the original media. It does not copy recordings or undo history." }
                    div { class: "fts-w-foot",
                        Button { onpress: move |()| prompt.set(None), "Wait" }
                        if let Prompt::Saved(_, state) = other {
                            Button { onpress: move |()| {
                                    if *project.peek() == *state {
                                        leave(prompt);
                                    } else {
                                        let why = "The song changed after the copy. Save another copy to keep the latest changes.";
                                        prompt.set(Some(Prompt::Failed(why.into())));
                                    }
                                },
                                "Close"
                            }
                        } else {
                            Button { onpress: move |()| prompt.set(Some(Prompt::Warning)), "Close anyway\u{2026}" }
                        }
                        Button { tone: Tone::Main, onpress: move |()| choose.call(()), "Save a copy elsewhere\u{2026}" }
                    }
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_says_nothing_a_second_says_saving_and_the_question_goes_once_written() {
        let secs = Duration::from_secs;
        let slow = |step: &Prompt, waited| next(Some(step), false, false, waited);
        assert_eq!(slow(&Prompt::Quiet, Duration::from_millis(900)), Next::Wait);
        assert_eq!(slow(&Prompt::Quiet, secs(1)), Next::Say);
        assert_eq!(slow(&Prompt::Saving, secs(7)), Next::Wait);
        assert_eq!(slow(&Prompt::Saving, secs(8)), Next::Ask);
        assert_eq!(slow(&Prompt::Ask, secs(60)), Next::Wait);
        // A drive that says no is asked about at once.
        assert_eq!(next(Some(&Prompt::Quiet), false, true, secs(0)), Next::Ask);
        for asking in [Prompt::Quiet, Prompt::Saving, Prompt::Ask, Prompt::Warning] {
            assert_eq!(next(Some(&asking), true, true, secs(9)), Next::Leave);
        }
        // "Wait" put it away, or a copy is being made: that's the person's.
        assert_eq!(next(None, true, true, secs(9)), Next::Stop);
        assert_eq!(next(Some(&Prompt::Copying(Arc::new(()))), true, true, secs(9)), Next::Stop);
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
