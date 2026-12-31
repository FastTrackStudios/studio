//! What a song came back with that its file doesn't say: a few words in the
//! status line with the way back beside them, and, when its file was changed
//! outside under changes never saved, the question which is wanted. Nothing
//! chosen here is final: each is a step, undone as any other, and what
//! wasn't chosen stays in the song's history.

use actions::Action;
use dioxus::prelude::*;
use history::{HistoryAction, RestoreTo, Revision};
use project_file::{CameBack, When};

use crate::screen::Screen;

/// What this window shows of it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Shown {
    pub said: Signal<Option<CameBack>>,
    pub unreadable: Signal<Option<Unreadable>>,
    asking: Signal<bool>,
    /// Asked to go back, and not there yet: what it says once it is.
    going: Signal<Option<&'static str>>,
    /// Gone back: what it says, with undo beside it, until the song changes
    /// from what it was then.
    gone: Signal<Option<&'static str>>,
    then: Signal<Option<sync::Version>>,
}

const SAVED_FILE: &str = "Went back to the saved file";
const CHOSEN: &str = "Changed to your choice";

impl Shown {
    /// Whether it says the song went back, which is the last step too.
    pub fn went_back(&self) -> bool {
        self.gone.read().is_some()
    }

    /// The engine says `said` now, of the song at `version`.
    pub fn follow(mut self, said: Option<CameBack>, version: sync::Version, playing: bool) {
        if *self.said.peek() != said {
            // Asked in front of everything once, never over a song playing
            // or in the middle of work: written over while it's open, the
            // song here is as it was.
            let asks = said.as_ref().is_some_and(|said| said.is_a_question() && !said.waiting);
            self.asking.set(asks && !playing);
            self.said.set(said);
        }
        if self.going.peek().is_some() && self.said.peek().is_none() {
            let says = self.going.take();
            self.gone.set(says);
            self.then.set(None);
        } else if self.gone.peek().is_some() {
            let then = self.then.peek().clone();
            match then {
                None => self.then.set(Some(version)),
                Some(then) if then != version => self.gone.set(None),
                Some(_) => {}
            }
        }
    }
}

impl Shown {
    /// Whether the song's file was written over by something else, and
    /// nobody has chosen yet: a save asks first.
    pub fn asks_before_saving(mut self) -> bool {
        let waiting = self.said.peek().as_ref().is_some_and(|said| said.waiting);
        if waiting {
            self.asking.set(true);
        }
        waiting
    }
}

/// When it was, as the clock here has it: the time today, else the day too.
pub(crate) fn clock(when: When, now: &jiff::Zoned) -> String {
    let Ok(at) = jiff::Timestamp::from_second(when.0) else {
        return String::new();
    };
    let at = at.to_zoned(now.time_zone().clone());
    let format = if at.date() == now.date() { "%H:%M" } else { "%-d %b %H:%M" };
    at.strftime(format).to_string()
}

/// The status line's words, and those of the button beside them.
#[must_use]
pub(crate) fn says(back: &CameBack, now: &jiff::Zoned) -> Option<(String, &'static str)> {
    match (back.unsaved, back.outside) {
        (_, Some(outside)) if back.waiting => Some((format!("Song file changed outside Session, {}", clock(outside, now)), "Compare…")),
        (Some(_), Some(_)) => Some(("Two versions of this song".into(), "Choose…")),
        (Some(unsaved), None) => Some((format!("Unsaved changes from {}", clock(unsaved, now)), "Go back to the saved file")),
        (None, Some(outside)) => Some((
            format!("Song file changed outside Session, {}", clock(outside, now)),
            "Go back to how it was",
        )),
        (None, None) => None,
    }
}

/// The song as it was here before its file's changes came in.
fn mine(back: &CameBack) -> Option<RestoreTo> {
    back.before.map(|before| RestoreTo::Step {
        revision: Revision(before),
    })
}

/// The file as it was found, or as it is.
fn file(back: &CameBack) -> RestoreTo {
    back.file_kept_as
        .clone()
        .map_or(RestoreTo::SavedFile, |name| RestoreTo::Version { name })
}

fn go(screen: &Screen, to: RestoreTo, says: &'static str) {
    let mut shown = screen.status.came_back;
    shown.asking.set(false);
    shown.going.set(Some(says));
    screen.run_action(Action::ProjectHistory(HistoryAction::RestoreHistory { to }));
}

/// `work` on a thread of its own, what it couldn't do said in the window;
/// `then`, in the window, once it's done.
pub(crate) fn apart<T: Send + 'static>(
    screen: &Screen,
    work: impl FnOnce(&studio_engine::Engine) -> Result<T, String> + Send + 'static,
    then: impl FnOnce(&Screen, T) + 'static,
) {
    let mut shown = screen.status.came_back;
    shown.asking.set(false);
    let Some(engine) = screen.platform.hub.as_ref().map(|hub| hub.borrow().engine().clone()) else {
        return;
    };
    let (send, receive) = std::sync::mpsc::channel();
    let work = move || drop(send.send(work(&engine)));
    let mut refused = screen.refused;
    if let Err(why) = std::thread::Builder::new().name("song chosen".into()).spawn(work) {
        refused.set(Some(why.to_string()));
        return;
    }
    let screen = screen.clone();
    // The dialog it was chosen in is gone before it's done.
    dioxus::core::spawn_forever(async move {
        let done = loop {
            match receive.try_recv() {
                Ok(done) => break done,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break Err("It couldn't be done".into()),
                Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(std::time::Duration::from_millis(30)).await,
            }
        };
        match done {
            Ok(done) => then(&screen, done),
            Err(why) => refused.set(Some(why)),
        }
    });
}

/// The file as something else wrote it, as a song of its own beside this
/// one, opened; this one stays as it is here.
fn open_as_a_copy(screen: &Screen, outside: String) {
    let Some(folder) = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().session_folder()) else {
        return;
    };
    let copied = move |engine: &studio_engine::Engine| {
        let theirs = engine.file_as_song()?;
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        // A colon isn't a folder's everywhere.
        let name = format!("{name} from outside {}", outside.replace(':', "."));
        let copy = crate::closing::save_beside(&folder, &name, &theirs)
            .map_err(|why| format!("The copy couldn't be written beside {}: {why}", folder.display()))?;
        engine.choose_outside(studio_engine::Outside::Mine)?;
        Ok(copy)
    };
    apart(screen, copied, open_copy);
}

pub(crate) fn open_copy(screen: &Screen, copy: std::path::PathBuf) {
    // As Home opens one, its folder kept for this Session.
    if screen.platform.home.is_some() {
        return crate::launcher::press_open(screen, &copy.display().to_string());
    }
    screen.run_action(
        project_file::ProjectFileAction::OpenSession {
            name: None,
            path: Some(copy.display().to_string()),
        }
        .into(),
    );
}

#[derive(Clone)]
pub(crate) struct Unreadable {
    pub folder: std::path::PathBuf,
    pub reason: &'static str,
    pub history: Option<std::sync::Arc<project::ProjectState>>,
}

#[component]
pub(crate) fn RefusedSong() -> Element {
    let screen: Screen = use_context();
    let mut shown = screen.status.came_back.unreadable;
    let Some(Unreadable { folder, reason, history }) = shown() else {
        return rsx! {};
    };
    let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let copy = format!("{name} recovered");
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"unreadable-song",
            style:"position:absolute;inset:0;z-index:120;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |event: KeyboardEvent| {
                event.stop_propagation();
                if event.key() == Key::Named(NamedKey::Escape) { shown.set(None); }
            },
            crate::dialogs::Escape { close:move |()| shown.set(None) }
            div { style:"display:flex;flex-direction:column;gap:12px;width:480px;max-width:90%;padding:24px;background:#202024;color:#eee;border-radius:10px;font-size:15px;",
                strong { "{name}" }
                div { "{reason} The original file is unchanged." }
                if let Some(state) = history {
                    button { style:CHOICE, "data-testid":"unreadable-copy",
                        onclick:move |_| {
                            let (folder, copy, state) = (folder.clone(), copy.clone(), state.clone());
                            shown.set(None);
                            apart(&screen, move |_| crate::closing::save_beside(&folder, &copy, &state).map_err(|why| why.to_string()), open_copy);
                        },
                        span { "Open the last state this version knows" }
                        span { style:"color:#c4c4cb;font-size:13px;", "As a separate copy" }
                    }
                }
                button { style:CHOICE, onclick:move |_| shown.set(None), "Close" }
            }
        }
    }
}

/// What it came back with is wanted as it is.
fn keep(screen: &Screen) {
    let mut shown = screen.status.came_back;
    shown.asking.set(false);
    shown.going.set(None);
    if shown.said.peek().as_ref().is_some_and(|said| said.waiting) {
        return apart(screen, |engine| engine.choose_outside(studio_engine::Outside::Mine), |_, ()| ());
    }
    if let Some(hub) = &screen.platform.hub {
        hub.borrow().engine().keep_came_back();
    }
    shown.said.set(None);
}

pub(crate) const BUTTON: &str = "flex:none;box-sizing:border-box;height:18px;align-self:center;padding:0 8px;border-radius:4px;font-size:12px;background:transparent;cursor:pointer;";
pub(crate) const CLOSE: &str = "flex:none;width:24px;font-size:14px;background:transparent;cursor:pointer;";

/// In the status line.
#[component]
pub(crate) fn InBar() -> Element {
    let screen: Screen = use_context();
    let mut shown = screen.status.came_back;
    let look = theme::current::use_look();
    let line = format!(
        "flex:none;max-width:75%;display:flex;align-items:stretch;gap:8px;padding-left:10px;font-size:12px;white-space:nowrap;color:{};",
        look.meters.warn.css()
    );
    // Quiet: the way back, not what to do next.
    let button_style = format!(
        "{BUTTON}color:{};border:1px solid {};",
        look.chrome.text.css(),
        look.chrome.border_strong.css()
    );
    let close_style = format!("{CLOSE}color:{};", look.chrome.text_dim.css());
    if let Some(says) = (shown.gone)() {
        let undo = screen.clone();
        return rsx! {
            div { "data-testid":"went-back", style:"{line}",
                span { style:"align-self:center;color:{look.chrome.text.css()};", "{says}" }
                button { "data-testid":"went-back-undo", style:"{button_style}",
                    onclick:move |_| {
                        shown.gone.set(None);
                        undo.run_action(Action::History(project::HistoryAction::Undo));
                    },
                    "Undo"
                }
                button { title:"Close", style:"{close_style}", onclick:move |_|shown.gone.set(None), "×" }
            }
        };
    }
    let back = (shown.said)();
    let Some((back, (says, button))) = back.and_then(|back| {
        let says = says(&back, &jiff::Zoned::now())?;
        Some((back, says))
    }) else {
        return rsx! {};
    };
    let closing = screen.clone();
    let going = (shown.going)().is_some();
    rsx! {
        div { "data-testid":"came-back", style:"{line}",
            span { style:"align-self:center;overflow:hidden;text-overflow:ellipsis;", "●   {says}" }
            button { "data-testid":"came-back-go", style:"{button_style}", disabled:going,
                onclick:move |_| {
                    if back.is_a_question() {
                        shown.asking.set(true);
                    } else if back.unsaved.is_some() {
                        go(&screen, RestoreTo::SavedFile, SAVED_FILE);
                    } else if let Some(mine) = mine(&back) {
                        go(&screen, mine, CHOSEN);
                    }
                },
                "{button}"
            }
            button { "data-testid":"came-back-keep", title:"Keep the song as it is now", style:"{close_style}", onclick:move |_|keep(&closing), "×" }
        }
    }
}

pub(crate) const CHOICE: &str = "display:flex;align-items:baseline;justify-content:space-between;gap:20px;padding:12px 14px;border:1px solid #2a2c31;border-radius:6px;background:#26282d;color:#e8e9ec;font-size:13px;text-align:left;cursor:pointer;";

/// The question itself, in front of the song.
#[component]
pub(crate) fn Ask() -> Element {
    let screen: Screen = use_context();
    let mut shown = screen.status.came_back;
    let Some(back) = (shown.said)().filter(|back| (shown.asking)() && back.is_a_question()) else {
        return rsx! {};
    };
    let now = jiff::Zoned::now();
    let (unsaved, outside) = (
        back.unsaved.map(|when| clock(when, &now)).unwrap_or_default(),
        back.outside.map(|when| clock(when, &now)).unwrap_or_default(),
    );
    let name = screen
        .platform
        .hub
        .as_ref()
        .and_then(|hub| hub.borrow().session_folder())
        .and_then(|folder| Some(folder.file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "the song".into());
    if back.waiting {
        return rsx! { Outside { name, back, outside } };
    }
    let (to_file, to_mine, both) = (screen.clone(), screen.clone(), screen.clone());
    let (file, mine) = (file(&back), mine(&back));
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"came-back-ask",
            style:"position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |e:KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Named(NamedKey::Escape) { shown.asking.set(false); }
            },
            crate::dialogs::Escape { close:move |()| shown.asking.set(false) }
            div { style:"display:flex;flex-direction:column;gap:10px;width:520px;max-width:94%;padding:24px;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;",
                strong { style:"font-size:15px;font-weight:600;", "Which version of {name}?" }
                div { style:"color:#c4c4cb;margin-bottom:6px;", "Its file was changed outside Session while it had changes you hadn’t saved." }
                // First: it has everything from either, and most want just that.
                button { "data-testid":"choose-both", style:"{CHOICE}border-color:#3b82f6;background:#3b82f6;color:#fff;", onclick:move |_| keep(&both),
                    span { "Both together" } span { style:"color:#dbe6fb;font-size:13px;", "nothing is lost" }
                }
                button { "data-testid":"choose-file", style:CHOICE, onclick:move |_| go(&to_file, file.clone(), CHOSEN),
                    span { "The song file" } span { style:"color:#c4c4cb;font-size:13px;", "written {outside}" }
                }
                if let Some(mine) = mine {
                    button { "data-testid":"choose-mine", style:CHOICE, onclick:move |_| go(&to_mine, mine.clone(), CHOSEN),
                        span { "My unsaved changes" } span { style:"color:#c4c4cb;font-size:13px;", "last one {unsaved}" }
                    }
                }
                div { style:"color:#a1a1aa;font-size:13px;", "The others stay in the song’s history." }
            }
        }
    }
}

/// The song's file was written over while it's open: what it has otherwise,
/// and what to do with it.
#[component]
fn Outside(name: String, back: CameBack, outside: String) -> Element {
    let screen: Screen = use_context();
    let mut shown = screen.status.came_back;
    let (mine, to_file, both, copy) = (screen.clone(), screen.clone(), screen.clone(), screen.clone());
    let (file, at) = (file(&back), outside.clone());
    let detail = "color:#c4c4cb;font-size:13px;";
    let chosen = |screen: &Screen, choice| apart(screen, move |engine| engine.choose_outside(choice), |_, ()| ());
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"changed-outside",
            style:"position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |e:KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Named(NamedKey::Escape) { shown.asking.set(false); }
            },
            crate::dialogs::Escape { close:move |()| shown.asking.set(false) }
            div { style:"display:flex;flex-direction:column;gap:10px;width:560px;max-width:94%;max-height:90%;padding:24px;background:#202024;color:#eee;border-radius:10px;font-size:15px;",
                div { style:"display:flex;align-items:baseline;justify-content:space-between;",
                    strong { style:"font-size:17px;", "{name}’s file was changed outside Session" }
                    span { style:detail, "{outside}" }
                }
                if !back.differences.is_empty() {
                    div { "data-testid":"outside-differences",
                        style:"display:flex;flex-direction:column;gap:5px;min-height:0;max-height:240px;overflow-y:auto;padding:12px 14px;margin-bottom:4px;border-radius:8px;background:#151518;font-size:13px;color:#d4d4d8;",
                        for (at, line) in back.differences.iter().enumerate() {
                            div { key:"{at}", style:"flex:none;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;", "{line}" }
                        }
                    }
                }
                button { "data-testid":"outside-mine", style:CHOICE, onclick:move |_| chosen(&mine, studio_engine::Outside::Mine),
                    span { "Keep mine" } span { style:detail, "saving writes the file over" }
                }
                button { "data-testid":"outside-copy", style:CHOICE, onclick:move |_| open_as_a_copy(&copy, at.clone()),
                    span { "Open the other as a copy" } span { style:detail, "beside this song" }
                }
                button { "data-testid":"outside-file", style:CHOICE, onclick:move |_| go(&to_file, file.clone(), CHOSEN),
                    span { "Change to the other" } span { style:detail, "undo brings yours back" }
                }
                button { "data-testid":"outside-both", style:CHOICE, onclick:move |_| chosen(&both, studio_engine::Outside::Both),
                    span { "Both together" } span { style:detail, "what each changed" }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_today_is_a_clock_and_another_day_has_its_date() {
        let now: jiff::Zoned = "2026-12-28T14:10:00[Europe/Berlin]".parse().unwrap();
        let at = |time: &str| When(time.parse::<jiff::Zoned>().unwrap().timestamp().as_second());
        let unsaved = |time: &str| CameBack {
            unsaved: Some(at(time)),
            ..CameBack::default()
        };
        let words = |back: &CameBack| says(back, &now).map(|(says, _)| says);
        assert_eq!(
            words(&unsaved("2026-12-28T13:41:20[Europe/Berlin]")).unwrap(),
            "Unsaved changes from 13:41"
        );
        assert_eq!(
            words(&unsaved("2026-12-27T23:05:00[Europe/Berlin]")).unwrap(),
            "Unsaved changes from 27 Dec 23:05"
        );
        assert_eq!(words(&CameBack::default()), None);
        let both = CameBack {
            outside: Some(at("2026-12-28T14:02:00[Europe/Berlin]")),
            ..unsaved("2026-12-28T13:41:20[Europe/Berlin]")
        };
        assert_eq!(says(&both, &now).unwrap().1, "Choose…");
    }
}
