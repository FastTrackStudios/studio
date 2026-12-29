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
            // Asked in front of everything once, never over a song playing.
            let asks = said.as_ref().is_some_and(CameBack::is_a_question);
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

/// When it was, as the clock here has it: the time today, else the day too.
fn clock(when: When, now: &jiff::Zoned) -> String {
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

/// What it came back with is wanted as it is.
fn keep(screen: &Screen) {
    let mut shown = screen.status.came_back;
    shown.asking.set(false);
    shown.going.set(None);
    if let Some(hub) = &screen.platform.hub {
        hub.borrow().engine().keep_came_back();
    }
    shown.said.set(None);
}

const BUTTON: &str = "flex:none;box-sizing:border-box;height:18px;align-self:center;padding:0 8px;border-radius:4px;font-size:12px;background:transparent;cursor:pointer;";
const CLOSE: &str = "flex:none;width:24px;font-size:14px;background:transparent;cursor:pointer;";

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

const CHOICE: &str = "display:flex;align-items:baseline;justify-content:space-between;gap:20px;padding:12px 14px;border:1px solid #2a2c31;border-radius:6px;background:#26282d;color:#e8e9ec;font-size:13px;text-align:left;cursor:pointer;";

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
