//! The workflow an agent is in the middle of (`workflows`), where the song's
//! steps are listed: which one, the step it's at, and the way out of it.

use dioxus::prelude::*;
use history::{HistoryAction, RestoreTo};
use workflows::{Run, kept, shipped};

use crate::screen::Screen;

/// How long a run nobody goes on with is still shown, s.
const SHOWN_S: u64 = 12 * 3600;

/// A run as it's shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    run: u64,
    pub(crate) name: String,
    pub(crate) step: String,
    /// The step's number and how many there are.
    pub(crate) at: (usize, usize),
}

/// The run being gone through among `runs`, at `now_s`: the last begun that
/// isn't over, unless nothing has been done in it for long.
pub(crate) fn shown(runs: &[Run], now_s: u64) -> Option<Shown> {
    runs.iter().rev().find_map(|run| {
        let workflow = shipped().iter().find(|workflow| workflow.name == run.workflow)?;
        let next = run.next(workflow)?;
        let last = run.done.last().map_or(run.begun, |done| done.at);
        (now_s.saturating_sub(last) < SHOWN_S).then(|| Shown {
            run: run.run,
            name: run.workflow.clone(),
            step: next.name.clone(),
            at: (run.done.len() + 1, workflow.steps.len()),
        })
    })
}

/// The run being gone through in the song open here.
pub(crate) fn here(screen: &Screen) -> Option<Shown> {
    let folder = screen.platform.hub.as_ref()?.borrow().session_folder()?;
    shown(&kept::runs(&folder), crate::scripting::now_s())
}

/// Give it up: the song as it is, or (`restore`) as it was before.
fn end(screen: &Screen, run: u64, restore: bool) {
    let folder = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().session_folder());
    let Some((folder, mut run)) = folder.and_then(|folder| Some((folder.clone(), kept::read(&folder, run)?))) else {
        return;
    };
    if restore {
        let to = RestoreTo::Mark { name: run.mark(None) };
        screen.run_action(actions::Action::ProjectHistory(HistoryAction::RestoreHistory { to }));
    }
    run.abandoned = Some(crate::scripting::now_s());
    let kept = kept::write(&folder, &run);
    let mut guided = screen.status.guided;
    guided.set(None);
    if let Err(why) = kept {
        let mut refused = screen.refused;
        refused.set(Some(why.to_string()));
    }
}

#[component]
pub(crate) fn Strip() -> Element {
    let screen: Screen = use_context();
    let chrome = theme::current::use_look().chrome;
    let Some(Shown {
        run,
        name,
        step,
        at: (n, of),
    }) = (screen.status.guided)()
    else {
        return rsx! {};
    };
    let button = format!(
        "flex:none; padding:6px 12px; font-size:12px; cursor:pointer; background:transparent; color:{};",
        chrome.accent.css()
    );
    let ends = |restore: bool| {
        let screen = screen.clone();
        move |_: MouseEvent| end(&screen, run, restore)
    };
    rsx! {
        div {
            "data-testid": "workflow-strip",
            style: "flex:none; display:flex; align-items:center; padding:0 0 0 12px;",
            span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;",
                "{name} \u{b7} {n}/{of} {step}"
            }
            button {
                "data-testid": "workflow-restore", title: "Give it up, the song back to how it was before", style: "{button}",
                onclick: ends(true),
                "Put back"
            }
            button {
                "data-testid": "workflow-end", title: "Give it up, what was done stays", style: "{button}",
                onclick: ends(false),
                "End"
            }
        }
    }
}
