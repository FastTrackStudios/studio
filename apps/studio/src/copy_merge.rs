//! Another copy of the song, worked on apart and brought back (File, Bring in
//! a Copy of This Song…): what it would change here is read first, then it's
//! brought in, opened on its own beside this one, or left. Brought in, it's
//! one step, and the way back stays in the status line until something else
//! is done.

use std::path::{Path, PathBuf};

use actions::Action;
use dioxus::prelude::*;
use history::{HistoryAction, RestoreTo, Revision};
use project_file::{CopyCompared, CopyMerged, When};
use sync::SharedDocument as _;

use crate::came_back::{BUTTON, CHOICE, CLOSE, apart, clock};
use crate::screen::Screen;

/// What this window shows of it.
#[derive(Clone, Copy, Default)]
pub(crate) struct Shown {
    /// The copy looked at, and what it would do.
    asked: Signal<Option<Asked>>,
    /// The copy that was brought in, until the song is changed again.
    merged: Signal<Option<Merged>>,
}

#[derive(Clone, PartialEq)]
struct Asked {
    copy: PathBuf,
    compared: CopyCompared,
}

#[derive(Clone, PartialEq)]
struct Merged {
    name: String,
    done: CopyMerged,
    /// The song with the copy in it.
    then: sync::Version,
    here: Here,
}

/// Whether this window has the song with the copy in it.
#[derive(Clone, Copy, PartialEq)]
enum Here {
    /// Not yet, since then.
    OnItsWay(Option<f64>),
    Shown,
}

/// How long the window may take to have what the engine brought in.
const ON_ITS_WAY_MS: f64 = 2_000.0;

impl Shown {
    /// Each frame at `now_ms`, `song` as this window has it: a step after the
    /// copy came in, there is another way back.
    pub fn follow(mut self, song: impl FnOnce() -> sync::Version, now_ms: f64) {
        let next = match self.merged.peek().as_ref() {
            None => return,
            Some(merged) => (merged.then == song(), merged.here),
        };
        match next {
            (true, Here::Shown) => {}
            (true, Here::OnItsWay(_)) => self.is_here(Here::Shown),
            (false, Here::OnItsWay(None)) => self.is_here(Here::OnItsWay(Some(now_ms))),
            (false, Here::OnItsWay(Some(since))) if now_ms - since < ON_ITS_WAY_MS => {}
            (false, _) => self.merged.set(None),
        }
    }

    fn is_here(&mut self, here: Here) {
        if let Some(merged) = self.merged.write().as_mut() {
            merged.here = here;
        }
    }
}

/// What the copy is called: its folder, which its file mostly is too.
fn name(copy: &Path) -> String {
    let folder = if copy.is_dir() { Some(copy) } else { copy.parent() };
    folder.and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned()
}

/// "34 steps, 28 Dec 13:40 to 30 Dec 22:05".
fn steps(compared: &CopyCompared, now: &jiff::Zoned) -> String {
    let count = match compared.steps {
        0 => return String::new(),
        1 => "1 step".to_owned(),
        many => format!("{many} steps"),
    };
    let at = |when: Option<When>| when.map(|when| clock(when, now)).filter(|at| !at.is_empty());
    match (at(compared.since), at(compared.until)) {
        (Some(since), Some(until)) if since != until => format!("{count}, {since} to {until}"),
        (Some(at), _) | (None, Some(at)) => format!("{count}, {at}"),
        (None, None) => count,
    }
}

/// Look at the copy at `path`, then ask.
pub(crate) fn look(screen: &Screen, path: &Path) {
    let (asked, copy) = (path.to_path_buf(), path.to_path_buf());
    let mut shown = screen.status.copy_merge;
    shown.merged.set(None);
    apart(
        screen,
        move |engine| engine.compare_copy(&asked).map_err(|why| why.to_string()),
        move |screen, compared| {
            let mut shown = screen.status.copy_merge;
            shown.asked.set(Some(Asked { copy, compared }));
        },
    );
}

fn bring_in(screen: &Screen, Asked { copy, compared }: Asked) {
    let by = screen.platform.studio.borrow().who().author;
    let called = name(&copy);
    let mut shown = screen.status.copy_merge;
    shown.asked.set(None);
    apart(
        screen,
        move |engine| {
            let done = engine.merge_copy(&copy, Some(&compared.seen), by).map_err(|why| why.to_string())?;
            Ok((done, engine.shared().version()))
        },
        move |screen, (done, then)| {
            let mut shown = screen.status.copy_merge;
            shown.merged.set(Some(Merged {
                name: called,
                done,
                then,
                here: Here::OnItsWay(None),
            }));
        },
    );
}

/// What it would change, and what to do with it.
#[component]
pub(crate) fn Ask() -> Element {
    let screen: Screen = use_context();
    let mut asked = screen.status.copy_merge.asked;
    let Some(asking) = asked() else {
        return rsx! {};
    };
    let title = name(&asking.copy);
    let steps = steps(&asking.compared, &jiff::Zoned::now());
    let Asked { copy, compared } = asking.clone();
    let folder = if copy.is_dir() {
        copy.clone()
    } else {
        copy.parent().unwrap_or(&copy).to_path_buf()
    };
    let opening = screen.clone();
    let detail = "color:#c4c4cb;font-size:13px;";
    rsx! {
        div { role:"dialog", "aria-modal":"true", tabindex:"0", "data-testid":"copy-merge",
            style:"position:absolute;inset:0;z-index:119;display:flex;align-items:center;justify-content:center;background:rgba(0,0,0,0.6);",
            onmounted:move |event| async move { let _ = event.set_focus(true).await; },
            onkeydown:move |e:KeyboardEvent| {
                e.stop_propagation();
                if e.key() == Key::Named(NamedKey::Escape) { asked.set(None); }
            },
            crate::dialogs::Escape { close:move |()| asked.set(None) }
            div { style:"display:flex;flex-direction:column;gap:10px;width:560px;max-width:94%;max-height:90%;padding:24px;background:#1b1c20;border:1px solid #2a2c31;color:#e8e9ec;border-radius:10px;font-size:13px;",
                div { style:"display:flex;align-items:flex-start;justify-content:space-between;gap:16px;",
                    strong { style:"font-size:15px;font-weight:600;",
                        if compared.changes.is_empty() { "Nothing new in “{title}”" } else { "What “{title}” would change here" }
                    }
                    button { "data-testid":"copy-close", title:"Close", style:"{CLOSE}height:32px;margin:-6px -8px 0 0;font-size:18px;color:inherit;", onclick:move |_| asked.set(None), "×" }
                }
                if !steps.is_empty() {
                    div { "data-testid":"copy-steps", style:detail, "{steps}" }
                }
                if !compared.changes.is_empty() {
                    div { "data-testid":"copy-changes",
                        style:"display:flex;flex-direction:column;gap:5px;min-height:0;max-height:280px;overflow-y:auto;padding:12px 14px;border-radius:8px;background:#151518;font-size:13px;color:#d4d4d8;",
                        for (at, line) in compared.changes.iter().enumerate() {
                            div { key:"{at}", style:"flex:none;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;", "{line}" }
                        }
                    }
                    if !compared.both_changed.is_empty() {
                        div { "data-testid":"copy-both", style:"color:#f5b84a;font-size:13px;",
                            "Changed here too: {compared.both_changed.join(\", \")}"
                        }
                    }
                    button { "data-testid":"copy-bring-in", style:"{CHOICE}border-color:#3b82f6;background:#3b82f6;color:#fff;",
                        onclick:move |_| bring_in(&screen, asking.clone()),
                        span { "Bring it in" } span { style:"color:#dbe6fb;font-size:13px;", "beside what you did, one step to undo" }
                    }
                }
                button { "data-testid":"copy-open", style:CHOICE,
                    onclick:move |_| {
                        asked.set(None);
                        crate::came_back::open_copy(&opening, folder.clone());
                    },
                    span { "Keep it apart" } span { style:detail, "open it as a song of its own" }
                }
            }
        }
    }
}

/// In the status line: it's in the song, and the way back.
#[component]
pub(crate) fn InBar() -> Element {
    let screen: Screen = use_context();
    let mut merged = screen.status.copy_merge.merged;
    let look = theme::current::use_look();
    let Some(Merged { name, done, .. }) = merged() else {
        return rsx! {};
    };
    rsx! {
        div { "data-testid":"copy-merged",
            style:"flex:none;max-width:75%;display:flex;align-items:stretch;gap:8px;padding-left:10px;font-size:12px;white-space:nowrap;",
            span { style:"align-self:center;overflow:hidden;text-overflow:ellipsis;color:{look.chrome.text.css()};", "Brought in “{name}”" }
            button { "data-testid":"copy-undo", style:"{BUTTON}color:{look.chrome.text.css()};border:1px solid {look.chrome.border_strong.css()};",
                onclick:move |_| {
                    merged.set(None);
                    let to = RestoreTo::Step { revision: Revision(done.before) };
                    screen.run_action(Action::ProjectHistory(HistoryAction::RestoreHistory { to }));
                },
                "Undo"
            }
            button { title:"Close", style:"{CLOSE}color:{look.chrome.text_dim.css()};", onclick:move |_| merged.set(None), "×" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_say_how_many_and_over_which_days() {
        let now: jiff::Zoned = "2026-12-30T22:10:00[Europe/Berlin]".parse().unwrap();
        let at = |time: &str| Some(When(time.parse::<jiff::Zoned>().unwrap().timestamp().as_second()));
        let mut compared = CopyCompared {
            steps: 34,
            since: at("2026-12-28T13:40:00[Europe/Berlin]"),
            until: at("2026-12-30T22:05:00[Europe/Berlin]"),
            ..CopyCompared::default()
        };
        assert_eq!(steps(&compared, &now), "34 steps, 28 Dec 13:40 to 22:05");
        (compared.steps, compared.since) = (1, compared.until);
        assert_eq!(steps(&compared, &now), "1 step, 22:05");
        assert_eq!(steps(&CopyCompared::default(), &now), "");
    }
}
