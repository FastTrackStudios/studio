//! Edited kits that stay where the edit put them.
//!
//! [`JustMoved`] says it when a whole kit, or many clips at once, moved a
//! little: one line with an Undo, at the window's foot, gone by itself. It's
//! the step list's own last line ([`crate::steps`]), so it costs an edit
//! nothing and asks nothing. [`Kits`] lists each edited kit: what in it is no
//! longer where the edit put it, with Put back, and a press that locks it in
//! place. That's worked out only while the list is open. Both are the same on
//! a phone, in a finger's size (`tall`).

use dioxus::prelude::*;
use editing::{EditGroupId, EditRequest, MovedRun, Span, standing};
use project::ProjectState;
use timeline_view_model::editing_ui::EngineAsk;

use crate::screen::Screen;

/// The stretches a kit lists; the rest are counted.
const LISTED: usize = 4;

/// An edited kit, as listed.
#[derive(Debug, Clone, PartialEq)]
struct Kit {
    id: EditGroupId,
    name: String,
    locked: bool,
    /// What moved since its edit, in time order.
    runs: Vec<MovedRun>,
}

/// The kits of `project` that have been edited.
fn kits(project: &ProjectState) -> Vec<Kit> {
    let song = editing::Song {
        editing: project.editing.clone(),
        tracks: project.tracks.clone(),
        items: project.items.clone(),
        ..editing::Song::default()
    };
    let is_edited = |group: &&editing::EditGroup| {
        let edit_lane = |track: &editing::GroupTrack| track.lanes.map(|lanes| (track.track, lanes.edit));
        group
            .tracks
            .iter()
            .filter_map(edit_lane)
            .any(|(track, lane)| song.items.on(track).any(|item| item.lane == Some(lane)))
    };
    let kit = |group: &editing::EditGroup| {
        let moved = standing::moved_clips(&song, group, None, Some(0));
        let name = group.name.trim();
        Kit {
            id: group.id,
            name: if name.is_empty() { "Kit".to_owned() } else { name.to_owned() },
            locked: moved.locked,
            runs: moved.runs,
        }
    };
    song.editing.groups().iter().filter(is_edited).map(kit).collect()
}

/// Minutes and seconds.
fn clock(at: f64) -> String {
    let at = at.max(0.0) as u64;
    format!("{}:{:02}", at / 60, at % 60)
}

/// A stretch that moved: "214 clips 262 ms earlier, 1:02 to 3:40".
fn words(run: &MovedRun) -> String {
    let clips = if run.clips == 1 {
        "1 clip".to_owned()
    } else {
        format!("{} clips", run.clips)
    };
    let far = step_words::far(run.by_ms / 1000.0);
    let (from, to) = (clock(run.from), clock(run.to));
    if from == to {
        format!("{clips} {far}, at {from}")
    } else {
        format!("{clips} {far}, {from} to {to}")
    }
}

/// What puts `run` of `kit` back.
fn back(kit: EditGroupId, run: &MovedRun) -> EditRequest {
    EditRequest::PutBack {
        group: kit,
        span: Some(Span {
            from: run.from,
            to: run.to,
        }),
        by_ms: Some(run.by_ms),
    }
}

/// What just moved, and its Undo: nothing at any other time.
#[component]
pub(crate) fn JustMoved(#[props(default)] tall: bool) -> Element {
    let screen: Screen = use_context();
    let steps = screen.status.steps;
    let said = use_memo(move || steps.read().slid().map(|line| line.words.clone()));
    let chrome = theme::current::use_look().chrome;
    let Some(words) = said() else {
        return rsx! {};
    };
    // Over the page's foot, moving nothing. In the middle by its layout: a
    // finger finds its Undo where it's drawn.
    let over = if tall {
        "position:absolute; left:16px; right:16px; bottom:28px; display:flex; justify-content:center; pointer-events:none;"
    } else {
        "flex:1 1 0; min-width:0; display:flex; align-items:stretch;"
    };
    let placed = if tall {
        format!(
            "flex:0 1 auto; min-width:0; pointer-events:auto; box-sizing:border-box; \
             height:44px; padding-left:18px; border-radius:22px; font-size:14px; background:{};",
            chrome.surface_raised.css()
        )
    } else {
        "flex:1 1 0; min-width:72px; padding-left:10px; font-size:12px;".to_owned()
    };
    let room = if tall { "0 18px" } else { "0 10px" };
    rsx! {
        div {
            style: "{over}",
            div {
                "data-testid": "just-moved",
                role: "status",
                style: "{placed} display:flex; align-items:stretch; overflow:hidden; color:{chrome.text.css()};",
                span {
                    title: "{words}",
                    style: "flex:0 1 auto; min-width:0; align-self:center; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;",
                    "{words}"
                }
                button {
                    "data-testid": "undo-move",
                    style: "flex:none; padding:{room}; font-size:inherit; color:{chrome.accent.css()}; background:transparent; cursor:pointer;",
                    onclick: move |_| screen.run_action(project::HistoryAction::Undo.into()),
                    "Undo"
                }
            }
        }
    }
}

/// Each edited kit: what moved in it, and whether it's locked in place.
#[component]
pub(crate) fn Kits(#[props(default)] tall: bool) -> Element {
    let screen: Screen = use_context();
    let project = screen.project;
    let kits = use_memo(move || kits(&project.read()));
    let chrome = theme::current::use_look().chrome;
    let ask = {
        let screen = screen.clone();
        use_callback(move |request: EditRequest| screen.run(timeline_view_model::Edit::Engine(vec![EngineAsk::Edit(request)])))
    };
    let go = use_callback(move |at: f64| {
        screen.run_actions(vec![
            timeline::TimelineAction::ScrollTo { at: (at - 1.0).max(0.0) }.into(),
            timeline::TimelineAction::SetEditCursor { at }.into(),
        ]);
    });
    let (high, size) = if tall { (44, 14) } else { (28, 13) };
    let row = format!(
        "flex:none; display:flex; align-items:center; min-height:{high}px; padding-left:{}px;",
        if tall { 16 } else { 12 }
    );
    let press = format!(
        "flex:none; align-self:stretch; padding:0 12px; font-size:{}px; color:{}; background:transparent; cursor:pointer;",
        size - 1,
        chrome.accent.css()
    );
    let cut = "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;";
    let dim = chrome.text_dim.css();
    rsx! {
        for Kit { id, name, locked, runs } in kits() {
            div {
                key: "{id.0}",
                "data-testid": "kit-{id.0}",
                style: "flex:none; font-size:{size}px;",
                div { style: "{row}",
                    span { style: "flex:0 1 auto; min-width:0; margin-right:10px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{name}" }
                    span { style: "{cut} color:{dim};",
                        if locked { "Locked in place" } else if runs.is_empty() { "Nothing moved" } else { "Moved since its edit" }
                    }
                    button {
                        "data-testid": "kit-lock-{id.0}",
                        title: if locked { "Let its clips be moved and edited again" } else { "The edit is finished: nothing moves its clips from now on. Mixing and samples go on as before" },
                        style: "{press}",
                        onclick: move |_| ask.call(EditRequest::LockInPlace { group: id, locked: !locked }),
                        if locked { "Unlock" } else { "Lock in place" }
                    }
                }
                for (n, run) in runs.iter().copied().enumerate().take(LISTED) {
                    div { key: "{n}", "data-testid": "kit-moved-{id.0}-{n}", style: "{row}",
                        button {
                            title: "Go there",
                            style: "{cut} align-self:stretch; padding:0; text-align:left; font-size:inherit; color:{dim}; background:transparent; cursor:pointer;",
                            onclick: move |_| go.call(run.from),
                            {words(&run)}
                        }
                        if !locked {
                            button {
                                "data-testid": "kit-back-{id.0}-{n}",
                                title: "Put these where the edit had them",
                                style: "{press}",
                                onclick: move |_| ask.call(back(id, &run)),
                                "Put back"
                            }
                        }
                    }
                }
                if runs.len() > LISTED && !locked {
                    div { style: "{row}",
                        span { style: "{cut} color:{dim};", "{runs.len() - LISTED} more" }
                        button {
                            "data-testid": "kit-back-{id.0}",
                            style: "{press}",
                            onclick: move |_| ask.call(EditRequest::PutBack { group: id, span: None, by_ms: None }),
                            "Put all back"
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
    fn a_stretch_says_how_many_how_far_and_where() {
        let run = MovedRun {
            from: 62.0,
            to: 220.4,
            by_ms: -262.0,
            clips: 214,
            tracks: 12,
        };
        assert_eq!(words(&run), "214 clips 262 ms earlier, 1:02 to 3:40");
        let one = MovedRun {
            to: 62.4,
            by_ms: 2.5,
            clips: 1,
            ..run
        };
        assert_eq!(words(&one), "1 clip 2.5 ms later, at 1:02");
    }

    #[test]
    fn a_kit_never_edited_is_not_listed() {
        let song = ProjectState::from_parts([track::Track::new(track::TrackId(1), "Kick")], []);
        assert!(kits(&song).is_empty());
    }
}
