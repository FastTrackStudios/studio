//! Macros in a window: what's done here noted as steps, and a macro run on
//! what's selected here, one undo step whatever it's made of.
//!
//! A step runs as its key or button would ([`Screen::run_binding`]), the
//! next once the engine has worked it out. One refused takes back all the
//! macro did. While one is recorded, everything a person runs is noted once,
//! as it was asked for ([`Macros::note`]), aimed at the selection rather
//! than at the items it held ([`steps_of`]).

use std::cell::Cell;
use std::rc::Rc;

use action_call::{Call, Value};
use actions::{Action, Refusal, Request};
use dioxus::prelude::*;
use history::HistoryAction;
use item::ItemId;
use item_editing::On;
use macros::{Macro, MacroAction, MacroError, OnRefusal, Selected, Step, Target};
use project::ProjectState;
use window_parts::{Button, Field, Tone};

use crate::screen::Screen;

/// How often a step is looked at for being done.
const LOOKED_AT_EVERY: std::time::Duration = std::time::Duration::from_millis(8);
/// How long the undo step stays open: a step may listen to a whole song.
const STEP_OPEN_S: f64 = 3600.0;

/// The macro being recorded, or run, in one window.
#[derive(Clone, PartialEq)]
pub(crate) struct Macros {
    recording: Signal<bool>,
    /// What's been noted, kept until it's saved or put away.
    steps: Signal<Vec<Step>>,
    running: Rc<Cell<bool>>,
    /// How deep in one press: what an action runs in turn isn't noted.
    depth: Rc<Cell<u32>>,
}

impl Default for Macros {
    fn default() -> Macros {
        Macros {
            recording: Signal::new(false),
            steps: Signal::new(Vec::new()),
            running: Rc::default(),
            depth: Rc::default(),
        }
    }
}

/// One press being run. What it noted goes again if it was refused at once.
pub(crate) struct Noting {
    depth: Rc<Cell<u32>>,
    undone: Option<(Screen, Option<String>, Vec<Step>)>,
}

impl Drop for Noting {
    fn drop(&mut self) {
        self.depth.set(self.depth.get() - 1);
        if let Some((screen, refused, before)) = self.undone.take() {
            let now = screen.refused.peek().clone();
            if now.is_some() && now != refused {
                let mut steps = screen.macros.steps;
                steps.set(before);
            }
        }
    }
}

impl Macros {
    pub(crate) fn running(&self) -> bool {
        self.running.get()
    }

    /// `actions` noted as steps while a macro is recorded, and nothing they
    /// run in turn until what's answered is dropped.
    pub(crate) fn note(&self, screen: &Screen, actions: impl FnOnce() -> Vec<Action>) -> Noting {
        let first = self.depth.get() == 0;
        let mut noting = self.part_of_one();
        if first && *self.recording.peek() && !self.running() {
            let before = self.steps.peek().clone();
            let after = noted(screen, &before, &actions());
            if after != before {
                let mut steps = self.steps;
                steps.set(after);
                noting.undone = Some((screen.clone(), screen.refused.peek().clone(), before));
            }
        }
        noting
    }

    /// What runs until this is dropped is part of something noted already.
    pub(crate) fn part_of_one(&self) -> Noting {
        self.depth.set(self.depth.get() + 1);
        Noting {
            depth: self.depth.clone(),
            undone: None,
        }
    }
}

/// `steps` with `actions` after them. An undo takes the last away, and a
/// value set again (a fader on its way) is the one it ends at.
fn noted(screen: &Screen, steps: &[Step], actions: &[Action]) -> Vec<Step> {
    let mut steps = steps.to_vec();
    if let [Action::History(project::HistoryAction::Undo) | Action::Command(key_bindings::Command::Undo)] = actions {
        steps.pop();
        return steps;
    }
    let project = screen.studio().borrow().project();
    let aim = Aim::now(screen, &project, &[]);
    for step in steps_of(actions, &aim) {
        let sets = |step: &Step| step.run.parsed_name().action.starts_with("set_");
        match steps.last_mut() {
            Some(last) if sets(last) && last.run.name == step.run.name && last.target == step.target && step.target != Target::AsSaid => {
                *last = step;
            }
            _ => steps.push(step),
        }
    }
    steps
}

/// What's selected in the window.
#[derive(Debug, Default, PartialEq)]
struct Aim {
    on: On,
    items: Vec<ItemId>,
    tracks: Vec<track::TrackId>,
    kit: Vec<editing::EditGroupId>,
}

impl Aim {
    /// `made`: pieces the steps before made of what's selected.
    fn now(screen: &Screen, project: &ProjectState, made: &[ItemId]) -> Aim {
        let studio = screen.studio().borrow();
        let timeline = studio.timeline();
        let mut on = timeline_view_model::by_hand::chosen(project, timeline);
        let mut items = timeline.presence.items.clone();
        if !on.items.is_empty() {
            // The window may have selected some of them itself.
            let more: Vec<ItemId> = made.iter().copied().filter(|id| !items.contains(id)).collect();
            on.items.extend(&more);
            items.extend(more);
        }
        let there = |id: &ItemId| project.items.get(*id).is_some();
        on.items.retain(there);
        items.retain(there);
        Aim {
            on,
            items,
            tracks: timeline.presence.tracks.clone(),
            kit: screen
                .selected_kit(project)
                .map(|folder| timeline_view_model::editing_ui::groups(project, folder).0)
                .unwrap_or_default(),
        }
    }

    fn selected(&self) -> Selected {
        let something = !self.on.items.is_empty() || !self.on.tracks.is_empty();
        Selected {
            on: something.then(|| value(&self.on)),
            items: self.items.iter().map(|id| id.0).collect(),
            tracks: self.tracks.iter().map(|id| id.0).collect(),
            kit: self.kit.iter().map(|id| id.0).collect(),
        }
    }
}

fn value(of: &impl serde::Serialize) -> Value {
    let json = serde_json::to_value(of).expect("our own values serialize");
    serde_json::from_value(json).expect("any JSON is a value")
}

/// The steps `actions`, run together, are: each aimed at the selection
/// where that's what it was done to. What only shows or plays is none.
fn steps_of(actions: &[Action], aim: &Aim) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for action in actions {
        let Some(run) = kept(action) else { continue };
        let step = aimed(action, run, actions, aim);
        if !steps.contains(&step) {
            steps.push(step);
        }
    }
    steps
}

/// `action` as a call, if it changes the song or what's selected in it.
fn kept(action: &Action) -> Option<Call> {
    let keeps = match action {
        Action::Command(command) => {
            let name = command.name().trim_start_matches("command.");
            let shows = [
                "play",
                "stop",
                "toggle_",
                "open_",
                "zoom_",
                "recall_",
                "peaks_",
                "undo",
                "redo",
                "new_project",
                "go_to_",
            ];
            let lanes = ["toggle_volume_envelope", "toggle_pan_envelope"];
            command.panel().is_none() && (lanes.contains(&name) || !shows.iter().any(|shows| name.starts_with(shows)))
        }
        Action::Edit(_) | Action::Arrange(_) => true,
        other => other.is_document_edit(),
    };
    if !keeps {
        return None;
    }
    let mut run = Call::from_value(value(action)).ok()?;
    run.name = action.name().to_string();
    Some(run)
}

fn aimed(action: &Action, run: Call, together: &[Action], aim: &Aim) -> Step {
    let without = |field: &str| {
        let mut run = run.clone();
        run.args.remove(field);
        run
    };
    let id = match run.args.get("id") {
        Some(Value::Uint(id)) => Some(*id),
        _ => None,
    };
    // The same done to each of them: never where each has a value of its own.
    let to_each = |ids: Vec<u64>| {
        let same = |id: &u64| {
            let its = run.clone().with("id", Value::Uint(*id));
            together.iter().any(|other| kept(other).as_ref() == Some(&its))
        };
        id.is_some_and(|id| ids.contains(&id)) && ids.iter().all(same)
    };
    let sets = run.parsed_name().action.starts_with("set_");
    let (target, run) = match action {
        Action::Arrange(_) if run.args.get("on").is_some_and(|on| is_selection(on, aim)) => (Target::Selection, without("on")),
        Action::Edit(_) if matches!(run.args.get("group"), Some(Value::Uint(id)) if aim.kit.iter().any(|kit| kit.0 == *id)) => {
            (Target::Kit, without("group"))
        }
        Action::Item(_) | Action::AudioItem(_) if sets && to_each(aim.items.iter().map(|id| id.0).collect()) => {
            (Target::EachItem, without("id"))
        }
        Action::Track(_) | Action::Mixer(_) if sets && to_each(aim.tracks.iter().map(|id| id.0).collect()) => {
            (Target::EachTrack, without("id"))
        }
        _ => (Target::AsSaid, run),
    };
    Step { run, target }
}

fn is_selection(on: &Value, aim: &Aim) -> bool {
    let bare = |on: &On| On {
        independent: false,
        ..on.clone()
    };
    let Ok(on) = serde_json::to_value(on).and_then(serde_json::from_value::<On>) else {
        return false;
    };
    on != On::default() && (bare(&on) == bare(&aim.on) || (!aim.items.is_empty() && bare(&on) == On::items(aim.items.clone())))
}

/// Yours, then the shipped ones.
fn all(screen: &Screen) -> Vec<Macro> {
    yours(screen).into_iter().chain(macros::shipped()).collect()
}

fn yours(screen: &Screen) -> Vec<Macro> {
    let hub = screen.platform.hub.as_ref();
    hub.map(|hub| hub.borrow().engine().device_settings().macros).unwrap_or_default()
}

/// A macro action, in this window.
pub(crate) fn execute(screen: &Screen, asked: &MacroAction) -> Result<Option<serde_json::Value>, Refusal> {
    match asked {
        MacroAction::RunMacro { name } => start(screen, name).map(|()| None).map_err(Refusal::Macros),
        MacroAction::RecordMacro { on } => {
            let Macros {
                mut recording, mut steps, ..
            } = screen.macros.clone();
            if *on && !recording() {
                steps.set(Vec::new());
            }
            recording.set(*on);
            Ok((!on).then(|| serde_json::json!({ "steps": *steps.peek() })))
        }
        MacroAction::ListMacros | MacroAction::SaveMacro { .. } | MacroAction::DeleteMacro { .. } => {
            let action = Action::Macros(asked.clone());
            let Some(hub) = &screen.platform.hub else {
                return Err(Refusal::Action(actions::ActionError::NotServed {
                    name: action.name().to_string(),
                }));
            };
            let by = screen.studio().borrow().who().author;
            let done = hub.borrow().engine().run(Request { by, action });
            // The Action List lists them.
            let mut version = screen.keys_version;
            version += 1;
            done
        }
    }
}

fn start(screen: &Screen, name: &str) -> Result<(), MacroError> {
    if screen.macros.running() {
        return Err(MacroError::Running);
    }
    let found = all(screen).into_iter().find(|one| one.name == name);
    let found = found.ok_or_else(|| MacroError::NoSuchMacro { name: name.to_owned() })?;
    screen.unrefuse();
    screen.macros.running.set(true);
    let screen = screen.clone();
    // The list it was picked in may be gone by then.
    dioxus::core::spawn_forever(async move {
        let done = run(&screen, &found).await;
        screen.macros.running.set(false);
        let mut line = screen.refused;
        line.set(done.err());
        screen.redraw();
    });
    Ok(())
}

/// `found` run, one undo step; why not, with the song as it was before.
async fn run(screen: &Screen, found: &Macro) -> Result<(), String> {
    let song = screen.studio().borrow().song();
    if !settled(screen, song).await {
        return Err(another_song(found));
    }
    let project = || screen.studio().borrow().project();
    let before = project();
    let begin = HistoryAction::BeginHistoryStep {
        name: found.name.clone(),
        timeout_s: Some(STEP_OPEN_S),
    };
    screen.run_request(begin.into()).map_err(|why| why.to_string())?;
    let mut made = Vec::new();
    let mut failed = None;
    for (n, step) in found.steps.iter().enumerate() {
        match one(screen, song, step, &mut made).await {
            Ok(true) => {}
            Ok(false) => return Err(another_song(found)),
            Err(_) if found.on_refusal == OnRefusal::Skip => {}
            Err(why) => {
                failed = Some(format!(
                    "{}: step {}, {}: {why}. Nothing was changed.",
                    found.name,
                    n + 1,
                    action_list::action_words(&step.run.name)
                ));
                break;
            }
        }
    }
    let end = HistoryAction::EndHistoryStep {
        name: found.name.clone(),
        unfinished: false,
        discard_if_exclusive: false,
    };
    screen.run_request(end.into()).map_err(|why| why.to_string())?;
    let Some(why) = failed else { return Ok(()) };
    if project() != before {
        screen
            .run_request(Action::History(project::HistoryAction::Undo))
            .map_err(|undo| format!("{why} It couldn't be taken back: {undo}"))?;
        settled(screen, song).await;
    }
    Err(why)
}

fn another_song(found: &Macro) -> String {
    format!("{}: another song was opened", found.name)
}

/// One step on what's selected now, waited for. False: another song.
async fn one(screen: &Screen, song: u64, step: &Step, made: &mut Vec<ItemId>) -> Result<bool, String> {
    let before = screen.studio().borrow().project();
    if step.target == Target::Kit {
        let folder = screen.selected_kit(&before).ok_or("select a drum track first")?;
        let (_, making) = timeline_view_model::editing_ui::groups(&before, folder);
        if !making.is_empty() {
            screen.unrefuse();
            screen.run(timeline_view_model::Edit::Engine(making));
            if !done(screen, song).await? {
                return Ok(false);
            }
        }
    }
    let project = screen.studio().borrow().project();
    let calls = step.calls(&Aim::now(screen, &project, made).selected());
    if calls.is_empty() {
        return Err("nothing is selected".into());
    }
    for call in calls {
        screen.unrefuse();
        let name = call.name.clone();
        screen.run_binding(call, &name);
        if !done(screen, song).await? {
            return Ok(false);
        }
    }
    // What's cut out of the selection is still what the macro is about.
    let after = screen.studio().borrow().project();
    made.extend(
        after
            .items
            .all()
            .iter()
            .map(|item| item.id)
            .filter(|id| before.items.get(*id).is_none()),
    );
    Ok(true)
}

/// The song settled, or what was refused meanwhile. False: another song.
async fn done(screen: &Screen, song: u64) -> Result<bool, String> {
    let same = settled(screen, song).await;
    match screen.refused.peek().clone() {
        Some(why) => Err(why),
        None => Ok(same),
    }
}

async fn settled(screen: &Screen, song: u64) -> bool {
    loop {
        if screen.studio().borrow().song() != song {
            return false;
        }
        if screen.at_work() == 0 {
            return true;
        }
        futures_timer::Delay::new(LOOKED_AT_EVERY).await;
    }
}

// ── on screen ───────────────────────────────────────────────────────────

/// Each macro a row of the Action List, so it's found, run and bound to
/// keys as any other.
pub(crate) fn add_rows(screen: &Screen, rows: &mut Vec<action_list::ActionRow>) {
    for one in all(screen) {
        let run = running(&one.name);
        let said = format!("Macro: {}", one.name);
        match rows.iter_mut().find(|row| row.run == run) {
            Some(row) => row.said = said,
            None => rows.push(action_list::ActionRow {
                name: run.name.clone(),
                said,
                run,
                bindable: true,
                effect: "changes".into(),
                shortcuts: Vec::new(),
            }),
        }
    }
    rows.sort_by_cached_key(|row| row.said.to_lowercase());
}

fn running(name: &str) -> Call {
    Call::new("macros.run_macro").with("name", Value::Text(name.to_owned()))
}

/// A step in a person's words.
fn words(step: &Step) -> String {
    let what = action_list::action_words(&step.run.name);
    let args = action_list::args(&step.run);
    let on = match step.target {
        Target::AsSaid => "",
        Target::Selection => " · the selection",
        Target::EachItem => " · each selected item",
        Target::EachTrack => " · each selected track",
        Target::Kit => " · the selected kit",
    };
    let with = if args.is_empty() { String::new() } else { format!(" ({args})") };
    format!("{what}{with}{on}")
}

/// The Action List's Macros page.
#[component]
pub(crate) fn MacrosHere() -> Element {
    let screen: Screen = use_context();
    let _ = (screen.keys_version)();
    let Macros { recording, mut steps, .. } = screen.macros.clone();
    let mut name = use_signal(String::new);
    let ask = {
        let screen = screen.clone();
        move |asked: MacroAction| screen.run_action(asked.into())
    };
    let keep = {
        let ask = ask.clone();
        let screen = screen.clone();
        EventHandler::new(move |()| {
            let saved = Macro {
                name: name.peek().trim().to_owned(),
                says: String::new(),
                steps: steps.peek().clone(),
                on_refusal: OnRefusal::TakeBack,
            };
            let called = saved.name.clone();
            ask(MacroAction::SaveMacro { saved });
            if yours(&screen).iter().any(|one| one.name == called) {
                steps.set(Vec::new());
                name.set(String::new());
            }
        })
    };
    let record = ask.clone();
    let listed: Vec<(Macro, bool)> = yours(&screen)
        .into_iter()
        .map(|one| (one, true))
        .chain(macros::shipped().into_iter().map(|one| (one, false)))
        .collect();
    let empty = steps.read().is_empty();
    rsx! {
        div { class: "fts-al-bar",
            Button { "data-macro-record": "{recording()}", tone: if recording() { Tone::Main } else { Tone::default() },
                onpress: move |()| record(MacroAction::RecordMacro { on: !recording() }),
                if recording() { "Stop" } else { "Record" }
            }
            if recording() || empty {
                span { class: "fts-al-program",
                    if recording() { "Do the edits, then stop. Undo takes the last one out." } else { "Record edits to repeat them on another selection" }
                }
            } else {
                Field { style: "flex:1 1 120px; min-width:0;", "data-macro-name": "", placeholder: "Name", value: name(),
                    first: true, oninput: move |text| name.set(text), onenter: keep }
                Button { tone: Tone::Main, "data-macro-keep": "", disabled: name.read().trim().is_empty(), onpress: keep, "Save" }
                Button { "data-macro-drop": "", onpress: move |()| steps.set(Vec::new()), "Discard" }
            }
        }
        div { class: "fts-al-rows",
            for (n , step) in steps.read().iter().enumerate() {
                div { class: "fts-al-row", "data-macro-step": "{n}",
                    div { class: "fts-al-name", span { class: "fts-al-said", "{n + 1}. {words(step)}" } }
                    Button { bar: true, title: "Take this step out", onpress: move |()| drop(steps.write().remove(n)), "×" }
                }
            }
            for (one , mine) in listed {
                MacroLine { key: "{one.name}", one, mine, ask: { let ask = ask.clone(); move |asked| ask(asked) } }
            }
        }
    }
}

#[component]
fn MacroLine(one: Macro, mine: bool, ask: EventHandler<MacroAction>) -> Element {
    let mut open = use_signal(|| false);
    let (runs, goes) = (one.name.clone(), one.name.clone());
    let says = if one.says.is_empty() {
        format!("{} steps", one.steps.len())
    } else {
        one.says.clone()
    };
    rsx! {
        div { class: "fts-al-row", "data-macro": "{one.name}",
            div { class: "fts-al-name", title: "{says}", onclick: move |_| open.toggle(),
                // Narrow, the name keeps its room and what it does is cut.
                span { class: "fts-al-said", style: "flex:none; max-width:70%;", "{one.name}" }
                span { class: "fts-al-program", style: "flex:1 1 0; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", "{says}" }
            }
            if mine {
                Button { bar: true, tone: Tone::Quiet, "data-macro-delete": "{one.name}", onpress: move |()| ask.call(MacroAction::DeleteMacro { name: goes.clone() }), "Delete" }
            }
            Button { bar: true, "data-macro-run": "{one.name}", onpress: move |()| ask.call(MacroAction::RunMacro { name: runs.clone() }), "Run" }
        }
        if open() {
            for (n , step) in one.steps.iter().enumerate() {
                div { class: "fts-al-row", style: "padding-left:26px;", span { class: "fts-al-program", "{n + 1}. {words(step)}" } }
            }
        }
    }
}
