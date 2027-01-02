//! Who did what to the song: every step made in this window, yours and
//! your agents', in a person's words, newest last. The bottom line says the
//! last one, and an agent's with an Undo beside it; pressing it lists them,
//! and pressing one goes back (or forward) to the song as it was after it.
//!
//! An agent edits as you do, on this window's copy, so its steps are in
//! your undo: one line here is one Undo. [`Steps`] keeps the lines in step
//! with it. The words are the song's own ([`step_words`]): what a step came
//! to, whatever made it.
//!
//! Beside them, everyone's: the song's shared history, where any one step
//! can be reverted, whoever made it and whatever came after
//! ([`project::RevertAction`]). That's a step of its own, listed and undone
//! here as the rest.

use std::sync::Arc;

use dioxus::prelude::*;
use project::ProjectState;

use crate::screen::Screen;
use crate::studio::Source;

/// How many steps are listed: as many as an undo goes back.
const KEPT: usize = 100;
/// How long an agent's step is offered an Undo on the bottom line, seconds.
const FRESH: i64 = 60;
/// How long after the song changed the step that did it may be heard of,
/// seconds: made on another thread, and the window's a frame behind.
const LATE: i64 = 10;

/// Who made a step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum By {
    You,
    Agent,
}

impl By {
    pub(crate) fn of(source: Source) -> By {
        match source {
            Source::Socket | Source::AgentPointer => By::Agent,
            Source::Window | Source::Key | Source::Menu | Source::YourTool => By::You,
        }
    }

    /// What whoever made a step is called: an agent by its `name`, when it
    /// said one.
    fn name(self, name: Option<&str>) -> &str {
        match self {
            By::You => "You",
            By::Agent => name.unwrap_or("Agent"),
        }
    }
}

/// Which way an edit went through the undo.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Way {
    /// A step of its own.
    #[default]
    New,
    /// A mix gone back to: a step of its own that says what it left.
    Back(mix_snapshot::SnapshotAction),
    Undo,
    Redo,
}

impl Way {
    pub(crate) fn of(action: &actions::Action) -> Way {
        match action.project() {
            Some(project::ProjectAction::History(project::HistoryAction::Undo)) => Way::Undo,
            Some(project::ProjectAction::History(project::HistoryAction::Redo)) => Way::Redo,
            Some(project::ProjectAction::Snapshot(recall @ mix_snapshot::SnapshotAction::RecallSnapshot { .. })) => Way::Back(recall),
            _ => Way::New,
        }
    }
}

/// One step, as it's listed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub by: By,
    /// The agent that made it, where it said its name.
    pub agent: Option<Arc<str>>,
    pub words: String,
    /// When, seconds.
    pub at: i64,
    /// Taken back: a Redo brings it again.
    pub undone: bool,
    /// It moved a whole edited kit, or many clips a little, and nobody asked
    /// for that by name: said with an Undo while it's fresh ([`Shown::slid`]).
    pub slid: bool,
}

/// A step made and not described yet.
#[derive(Debug, Clone)]
struct Made {
    by: By,
    agent: Option<Arc<str>>,
    way: Way,
    at: i64,
    /// What was asked for, when that says more than what it changed
    /// (`Best comp, Bass`).
    called: Option<String>,
}

/// The steps made in this window, as its undo has them.
#[derive(Default)]
pub struct Steps {
    lines: Vec<Line>,
    /// The song the last line left, or as it was opened.
    seen: Option<ProjectState>,
    /// The song before it last changed with no step made, and when: one made
    /// apart ([`crate::studio::Apart`]) can be in the song read before the
    /// window hears it was made.
    unsaid: Option<(ProjectState, i64)>,
    /// Made since `seen`. Mostly one; more when the song is read behind.
    made: Vec<Made>,
    /// How many an undo could take back, since the song was opened.
    depth: i64,
}

/// A step to put in the song's history, for whoever asks the engine for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub by: By,
    pub agent: Option<Arc<str>>,
    pub words: String,
    pub kind: history::ChangeKind,
    pub track: Option<u64>,
}

impl Steps {
    pub(crate) fn lines(&self) -> &[Line] {
        &self.lines
    }

    pub(crate) fn depth(&self) -> i64 {
        self.depth
    }

    /// A step was made: described when the song after it is read
    /// ([`Steps::read`]).
    pub(crate) fn made(&mut self, by: By, way: Way, at: i64) {
        self.depth += if way == Way::Undo { -1 } else { 1 };
        self.made.push(Made {
            by,
            agent: None,
            way,
            at,
            called: None,
        });
    }

    /// The step just made is the agent `name`'s.
    pub(crate) fn last_is_agents(&mut self, name: Option<Arc<str>>) {
        if let Some(last) = self.made.last_mut().filter(|made| made.by == By::Agent) {
            last.agent = name;
        }
    }

    /// Whose step an undo would take back, or a redo bring again: an
    /// agent's name, or none for a person's (or an agent's that said none).
    /// Nothing for anything else, or with no step there.
    pub(crate) fn ahead(&self, way: &Way) -> Option<Option<Arc<str>>> {
        // The steps made since the song was last read, gone through too.
        let mut there: Vec<Option<Arc<str>>> = Vec::new();
        let mut gone: Vec<Option<Arc<str>>> = Vec::new();
        for line in &self.lines {
            if line.undone { &mut gone } else { &mut there }.push(line.agent.clone());
        }
        gone.reverse();
        for made in &self.made {
            match made.way {
                Way::New | Way::Back(_) => {
                    there.push(made.agent.clone());
                    gone.clear();
                }
                Way::Undo => gone.extend(there.pop()),
                Way::Redo => there.extend(gone.pop()),
            }
        }
        match way {
            Way::Undo => there.pop(),
            Way::Redo => gone.pop(),
            Way::New | Way::Back(_) => None,
        }
    }

    /// The step just made is a computed edit's, known by its name.
    pub(crate) fn last_is_called(&mut self, name: String) {
        if let Some(last) = self.made.last_mut().filter(|made| made.way == Way::New) {
            last.called = Some(name);
        }
    }

    /// The song as it is now, `at` (seconds): what was made since the last
    /// time is described by what it changed. What came from elsewhere
    /// (another computer) is not a step of this window's. Answers what's to
    /// be told to the song's history.
    pub(crate) fn read(&mut self, now: &ProjectState, at: i64) -> Vec<Told> {
        let mut told = Vec::new();
        let made = std::mem::take(&mut self.made);
        if made.is_empty() {
            let changed = self.seen.take().filter(|seen| !seen.same_as(now));
            self.unsaid = changed.map(|seen| (seen, at)).or(self.unsaid.take());
        } else {
            let unsaid = self.unsaid.take().filter(|(_, changed)| at - changed <= LATE);
            let said = self
                .seen
                .as_ref()
                .and_then(|seen| step_words::said(seen, now))
                .or_else(|| step_words::said(&unsaid?.0, now));
            let kind = said.as_ref().map_or_else(Default::default, |said| said.kind);
            let track = said.as_ref().and_then(|said| said.track).map(|track| track.0);
            let slid = said.as_ref().is_some_and(|said| said.slid);
            let words = said.map_or_else(|| "A setting changed".to_owned(), |said| said.words);
            for Made {
                by,
                agent,
                way,
                at,
                called,
            } in made
            {
                let (words, kind) = match way {
                    Way::New | Way::Back(_) => {
                        let back = match &way {
                            Way::Back(recall) => step_words::went_back(now, recall),
                            _ => None,
                        };
                        let slid = slid && back.is_none() && called.is_none();
                        let words = back.or(called).unwrap_or_else(|| words.clone());
                        self.push(Line {
                            by,
                            agent: agent.clone(),
                            words: words.clone(),
                            at,
                            undone: false,
                            slid,
                        });
                        (words, kind)
                    }
                    Way::Undo => (format!("Undo: {}", self.back()), history::ChangeKind::Undo),
                    Way::Redo => (format!("Redo: {}", self.forward()), history::ChangeKind::Undo),
                };
                told.push(Told {
                    by,
                    agent,
                    words,
                    kind,
                    track,
                });
            }
        }
        self.seen = Some(now.clone());
        told
    }

    /// A step of its own ends what was taken back, as it does in the undo.
    fn push(&mut self, line: Line) {
        self.lines.retain(|line| !line.undone);
        self.lines.push(line);
        let over = self.lines.len().saturating_sub(KEPT);
        self.lines.drain(..over);
    }

    /// The last step still there is taken back: its words.
    fn back(&mut self) -> String {
        let last = self.lines.iter_mut().rev().find(|line| !line.undone);
        last.map_or_else(String::new, |line| {
            line.undone = true;
            line.words.clone()
        })
    }

    fn forward(&mut self) -> String {
        let next = self.lines.iter_mut().find(|line| line.undone);
        next.map_or_else(String::new, |line| {
            line.undone = false;
            line.words.clone()
        })
    }
}

/// How many times to go back (below 0) or forward, to have the song as it
/// was after line `to`; none of them: as it was before the first.
fn steps_to(lines: &[Line], to: Option<usize>) -> i64 {
    let there = lines.iter().filter(|line| !line.undone).count() as i64;
    to.map_or(0, |to| to as i64 + 1) - there
}

/// How long ago, as it's read.
fn ago(seconds: i64) -> String {
    match seconds {
        ..10 => "now".to_owned(),
        10..60 => "less than a minute ago".to_owned(),
        60..3600 => format!("{} min ago", seconds / 60),
        _ => format!("{} h {} min ago", seconds / 3600, seconds / 60 % 60),
    }
}

/// The steps as the window shows them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shown {
    pub lines: Vec<Line>,
    /// Now, to the ten seconds a line's age is read by.
    pub now: i64,
}

impl Shown {
    /// The step the song is at.
    pub(crate) fn last(&self) -> Option<&Line> {
        self.lines.iter().rev().find(|line| !line.undone)
    }

    /// The step the song is at, when it's one easily made unseen and it was
    /// just made.
    pub(crate) fn slid(&self) -> Option<&Line> {
        self.last().filter(|line| line.slid && self.now - line.at < FRESH)
    }
}

/// Everyone's steps, read while they're looked at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Everyones {
    /// Shown in place of this window's own.
    pub looked_at: bool,
    /// The song they were read of.
    pub at: Option<sync::Version>,
    pub steps: Vec<project::SharedStep>,
    /// Who made each that isn't this window's, where that's known.
    pub who: std::collections::BTreeMap<u64, String>,
    /// The one asked about: some of it was changed again since.
    pub partly: Option<project::StepId>,
}

/// Revert `step`. With some of it changed again since, ask first.
fn revert(screen: &Screen, step: project::StepId, keep_later: bool) {
    let mut everyones = screen.status.everyones;
    everyones.write().partly = None;
    let action = project::RevertAction::RevertStep { step, keep_later };
    let answer = screen.run_request(action.into());
    let refused = match answer {
        Ok(_) => return,
        Err(actions::Refusal::Project(project::ProjectRefusal::ChangedSince { .. })) => {
            everyones.write().partly = Some(step);
            return;
        }
        Err(refused) => refused,
    };
    let mut said = screen.refused;
    said.set(Some(refused.to_string()));
}

/// Take the song to where it was after line `to`.
fn go_to(screen: &Screen, lines: &[Line], to: Option<usize>) {
    go(screen, steps_to(lines, to));
}

/// `steps` back (below 0) or forward through the undo, one after the other:
/// one asked for while the last is still being worked out is refused.
pub(crate) fn go(screen: &Screen, steps: i64) {
    let way = if steps < 0 {
        project::HistoryAction::Undo
    } else {
        project::HistoryAction::Redo
    };
    let screen = screen.clone();
    spawn(async move {
        // Asked for after the step gone back to: never mind it.
        let back_to = screen.studio().borrow().depth() + steps.min(0);
        screen.stop_those_since(back_to);
        for _ in 0..steps.unsigned_abs() {
            if !screen.edits_done().await || screen.answered(|screen| screen.run_action(way.into())).is_err() {
                return;
            }
        }
    });
}

/// What the bottom line keeps for an agent's Undo, px, when there's no room
/// for the words of its step.
const UNDO_ROOM: u32 = 72;

/// The last step, on the bottom line: an agent's in the accent's colour
/// with its Undo while it's fresh. A press lists them all. It has what the
/// line leaves over, and is cut there: a long one moves nothing beside it.
#[component]
pub(crate) fn LastStep() -> Element {
    let screen: Screen = use_context();
    let shown = (screen.status.steps)();
    let mut open = screen.status.steps_open;
    let look = theme::current::use_look();
    let mut everyones = screen.status.everyones;
    // Nothing done here yet, but somebody else is in the song.
    let Some(last) = shown.last().cloned() else {
        return rsx! {
            button {
                "data-testid": "last-step",
                title: "What was done to the song, and by whom",
                aria_expanded: open(),
                style: "flex:none; padding:0 10px; font-size:12px; color:{look.chrome.text_dim.css()}; background:transparent; cursor:pointer;",
                onclick: move |_| {
                    everyones.write().looked_at = true;
                    open.toggle();
                },
                "Steps"
            }
        };
    };
    if shown.slid().is_some() {
        return rsx! { crate::in_place::JustMoved {} };
    }
    let agents = last.by == By::Agent && shown.now - last.at < FRESH;
    let tone = if agents { look.chrome.accent } else { look.chrome.text_dim };
    let undo = screen.clone();
    let room = if agents { UNDO_ROOM } else { 0 };
    rsx! {
        div { style: "flex:1 1 0; min-width:{room}px; overflow:hidden; display:flex;",
            button {
                "data-testid": "last-step",
                title: "What was done to the song, and by whom",
                aria_expanded: open(),
                style: "flex:0 1 auto; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; \
                        padding:0 10px; font-size:12px; color:{tone.css()}; background:transparent; cursor:pointer;",
                onclick: move |_| open.toggle(),
                if last.by == By::Agent { "{last.by.name(last.agent.as_deref())} \u{b7} {last.words}" } else { "{last.words}" }
            }
            if agents {
                button {
                    "data-testid": "undo-agents-step",
                    title: "Take the agent's last step back",
                    style: "flex:none; padding:0 10px; font-size:12px; color:{look.chrome.text.css()}; background:transparent; cursor:pointer;",
                    onclick: move |_| undo.run_action(project::HistoryAction::Undo.into()),
                    "Undo"
                }
            }
        }
    }
}

/// The steps, newest first, over the window's bottom right.
#[component]
pub(crate) fn List() -> Element {
    let screen: Screen = use_context();
    let mut open = screen.status.steps_open;
    let look = theme::current::use_look();
    let chrome = look.chrome;
    if !open() {
        return rsx! {};
    }
    let shown = (screen.status.steps)();
    let start = screen.clone();
    let (lines, all, first) = (shown.lines.clone(), shown.lines.clone(), shown.lines.clone());
    let at = lines.iter().rposition(|line| !line.undone);
    // Room for an agent's name, once one that says it did something.
    let names = if lines.iter().any(|line| line.agent.is_some()) { 92 } else { 44 };
    let mut everyones = screen.status.everyones;
    let all_of_us = everyones.read().looked_at;
    rsx! {
        components::InFront {
            div {
                "data-testid": "steps",
                style: "position:absolute; bottom:22px; right:0; width:min(560px,100%); max-height:65%; display:flex; flex-direction:column; \
                        z-index:66; background:{chrome.surface_raised.css()}; color:{chrome.text.css()}; \
                        border:1px solid {chrome.border.css()}; font-size:13px;",
                div { style: "display:flex; align-items:center; gap:12px; flex:none; padding:4px 12px;",
                    for (label, theirs) in [("This window", false), ("Everyone", true)] {
                        button {
                            key: "{label}",
                            "data-testid": if theirs { "steps-everyone" } else { "steps-window" },
                            aria_pressed: all_of_us == theirs,
                            style: "flex:none; padding:4px 0; cursor:pointer; background:transparent; color:{tab(all_of_us == theirs, &chrome)};",
                            onclick: move |_| everyones.write().looked_at = theirs,
                            "{label}"
                        }
                    }
                    span {
                        style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:{chrome.text_dim.css()};",
                        if all_of_us { "Revert one, keep the rest" } else { "Press one to go back to it" }
                    }
                    button {
                        title: "Close", style: "color:inherit; padding:4px 8px;",
                        onclick: move |_| open.set(false),
                        "\u{d7}"
                    }
                }
                Agents {}
                crate::in_place::Kits {}
                crate::guided::Strip {}
                if all_of_us {
                    EveryonesList { now: shown.now }
                } else {
                div { style: "flex:1 1 auto; min-height:0; overflow-y:auto; display:flex; flex-direction:column;",
                    for (index, line) in lines.into_iter().enumerate().rev() {
                        button {
                            key: "{index}",
                            "data-testid": "step-{index}",
                            title: if line.undone { "Taken back. Press to bring it again" } else { "Press for the song as it was after this step" },
                            style: "flex:none; display:flex; align-items:baseline; gap:10px; padding:6px 12px 6px 9px; text-align:left; cursor:pointer; \
                                    color:inherit; {row(at == Some(index), &chrome)}; opacity:{fade(line.undone)};",
                            onclick: {
                                let (screen, all) = (screen.clone(), all.clone());
                                move |_: MouseEvent| go_to(&screen, &all, Some(index))
                            },
                            span {
                                style: "flex:0 0 {names}px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:{who(line.by, &chrome)};",
                                {line.by.name(line.agent.as_deref()).to_owned()}
                            }
                            span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", title: "{line.words}", "{line.words}" }
                            span { style: "flex:none; font-size:12px; color:{chrome.text_dim.css()};", {ago(shown.now - line.at)} }
                        }
                    }
                    button {
                        "data-testid": "step-start",
                        style: "flex:none; padding:6px 12px 6px 9px; text-align:left; cursor:pointer; color:{chrome.text_dim.css()}; {row(at.is_none(), &chrome)};",
                        onclick: move |_| go_to(&start, &first, None),
                        "As it was when these began"
                    }
                }
                }
            }
        }
    }
}

/// The agents at work here, each with its colour in the song and a Stop;
/// one stopped does nothing more until it's let in again.
#[component]
fn Agents() -> Element {
    let screen: Screen = use_context();
    let chrome = theme::current::use_look().chrome;
    let agents = (screen.status.agents)();
    rsx! {
        for AgentShown { name, hue, stopped } in agents {
            div {
                key: "{name}",
                "data-testid": "agent-{name}",
                style: "flex:none; display:flex; align-items:center; gap:10px; padding:0 0 0 12px;",
                span { style: "flex:none; width:8px; height:8px; border-radius:4px; background:{theme::pages::person_color(hue).css()};" }
                span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;",
                    if stopped { "{name} is stopped" } else { "{name} is at work here" }
                }
                button {
                    "data-testid": "agent-stop-{name}",
                    title: if stopped { "Let it go on" } else { "Refuse everything it asks from now on. What it did stays" },
                    style: "flex:none; padding:6px 12px; font-size:12px; cursor:pointer; background:transparent; color:{chrome.accent.css()};",
                    onclick: {
                        let (screen, name) = (screen.clone(), name.clone());
                        move |_| screen.stop_agent(&name, !stopped)
                    },
                    if stopped { "Let in" } else { "Stop" }
                }
            }
        }
    }
}

/// An agent as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentShown {
    pub name: String,
    /// Its colour round the wheel, 0 to 359: the session's, as its cursor's.
    pub hue: u16,
    pub stopped: bool,
}

/// Everyone's steps, newest first, each with its Revert.
#[component]
fn EveryonesList(now: i64) -> Element {
    let screen: Screen = use_context();
    let chrome = theme::current::use_look().chrome;
    let everyones = screen.status.everyones;
    let Everyones { steps, partly, who, .. } = everyones();
    let names = if who.is_empty() { 44 } else { 92 };
    rsx! {
        div { style: "flex:1 1 auto; min-height:0; overflow-y:auto; display:flex; flex-direction:column;",
            for (index, step) in steps.into_iter().enumerate() {
                div {
                    key: "{String::from(step.step)}",
                    "data-testid": "everyones-step-{index}",
                    style: "flex:none; display:flex; align-items:center; gap:10px; padding:0 0 0 12px;",
                    span {
                        style: "flex:0 0 {names}px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; font-size:12px; color:{chrome.text_dim.css()};",
                        if step.yours { "You" } else { {who.get(&step.step.author).cloned().unwrap_or_else(|| "Other".to_owned())} }
                    }
                    span { style: "flex:1; min-width:0; overflow:hidden; text-overflow:ellipsis; white-space:nowrap;", title: "{step.label}",
                        if partly == Some(step.step) { "Partly changed since. That stays" } else { "{step.label}" }
                    }
                    span { style: "flex:none; font-size:12px; color:{chrome.text_dim.css()};", {ago(now - step.when)} }
                    button {
                        "data-testid": "revert-{index}",
                        title: "Take this step back and keep everything done since",
                        style: "flex:none; padding:6px 12px; font-size:12px; cursor:pointer; background:transparent; color:{chrome.accent.css()};",
                        onclick: {
                            let screen = screen.clone();
                            let keep_later = partly == Some(step.step);
                            move |_| revert(&screen, step.step, keep_later)
                        },
                        if partly == Some(step.step) { "Revert the rest" } else { "Revert" }
                    }
                }
            }
        }
    }
}

/// The list looked at is in the text's colour, the other faint.
fn tab(is_here: bool, chrome: &theme::look::Chrome) -> String {
    if is_here { chrome.text.css() } else { chrome.text_dim.css() }
}

/// What was taken back is faint.
fn fade(undone: bool) -> &'static str {
    if undone { "0.45" } else { "1" }
}

/// The row the song is at has a bar in the accent on a deeper ground, one
/// the words are made to be read on.
fn row(here: bool, chrome: &theme::look::Chrome) -> String {
    if !here {
        return "background:transparent; border-left:3px solid transparent".to_owned();
    }
    format!(
        "background:{}; border-left:3px solid {}",
        chrome.surface_sunken.css(),
        chrome.accent.css()
    )
}

fn who(by: By, chrome: &theme::look::Chrome) -> String {
    match by {
        By::You => chrome.text_dim.css(),
        By::Agent => chrome.accent.css(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use track::{Track, TrackId};

    fn song(gain: f64) -> ProjectState {
        let song = ProjectState::from_parts([Track::new(TrackId(1), "Snare")], []);
        let id = mixer::StripId::Track(TrackId(1));
        song.apply(&mixer::MixerAction::SetVolume { id, gain }.into()).expect("a level")
    }

    /// A song with one edited track of twelve clips, `by` seconds on.
    fn kit(by: f64) -> ProjectState {
        let clip = |n: u64| item::Item::new(item::ItemId(n), TrackId(1), "audio", n as f64 + by, 1.0);
        ProjectState::from_parts([Track::new(TrackId(1), "Snare")], (0..12).map(clip))
    }

    #[test]
    fn many_clips_slid_are_said_while_it_is_fresh_and_not_when_asked_for() {
        let mut steps = Steps::default();
        let song = kit(1.0);
        let slide = |song: &ProjectState, by: f64| {
            let moves = song.items.all().iter().map(|item| {
                item::ItemAction::MoveItem {
                    id: item.id,
                    track: item.track,
                    position: item.position + by,
                }
                .into()
            });
            song.apply_all(&moves.collect::<Vec<_>>()).expect("moved")
        };
        steps.read(&song, 0);
        let moved = slide(&song, -0.262);
        steps.made(By::You, Way::New, 1);
        let told = steps.read(&moved, 1);
        assert_eq!(told[0].words, "Snare: 12 clips moved 262 ms earlier", "the history says how far");
        let shown = |steps: &Steps, now| Shown {
            lines: steps.lines().to_vec(),
            now,
        };
        assert!(shown(&steps, 10).slid().is_some());
        assert!(shown(&steps, 1 + FRESH).slid().is_none(), "it goes by itself");
        steps.made(By::You, Way::Undo, 2);
        steps.read(&song, 2);
        assert!(shown(&steps, 10).slid().is_none(), "taken back");
        steps.made(By::You, Way::New, 3);
        steps.last_is_called("Quantize, Drums".into());
        steps.read(&moved, 3);
        assert!(shown(&steps, 10).slid().is_none(), "asked for by name");
    }

    fn read(steps: &Steps) -> Vec<(By, &str, bool)> {
        steps
            .lines()
            .iter()
            .map(|line| (line.by, line.words.as_str(), line.undone))
            .collect()
    }

    #[test]
    fn an_agents_step_has_its_name_and_the_undo_ahead_says_whose_it_is() {
        let mut steps = Steps::default();
        steps.read(&song(1.0), 0);
        assert_eq!(steps.ahead(&Way::Undo), None, "nothing to take back");
        steps.made(By::You, Way::New, 1);
        steps.last_is_agents(Some("Mix".into()));
        assert_eq!(steps.ahead(&Way::Undo), Some(None), "a person's, whoever is asking");
        steps.read(&song(0.5), 0);
        steps.made(By::Agent, Way::New, 2);
        steps.last_is_agents(Some("Mix".into()));
        assert_eq!(steps.ahead(&Way::Undo), Some(Some("Mix".into())), "before it's read too");
        steps.read(&song(0.25), 0);
        let last = steps.lines().iter().find(|line| line.agent.is_some()).expect("the agent's");
        assert_eq!(last.by.name(last.agent.as_deref()), "Mix");
        steps.made(By::Agent, Way::Undo, 3);
        assert_eq!(steps.ahead(&Way::Undo), Some(None), "the person's is next");
        assert_eq!(steps.ahead(&Way::Redo), Some(Some("Mix".into())));
        assert_eq!(steps.ahead(&Way::New), None);
    }

    #[test]
    fn each_step_is_listed_with_who_made_it_and_undo_takes_back_the_last() {
        let mut steps = Steps::default();
        assert!(steps.read(&song(1.0), 0).is_empty(), "the song opened is no step");
        steps.made(By::You, Way::New, 1);
        steps.read(&song(0.5), 0);
        steps.made(By::Agent, Way::New, 2);
        let told = steps.read(&song(0.25), 0);
        assert_eq!((told[0].by, told[0].track), (By::Agent, Some(1)));
        let (mine, theirs) = ("Snare: volume 0.0 \u{2192} -6.0 dB", "Snare: volume -6.0 \u{2192} -12.0 dB");
        assert_eq!(read(&steps), [(By::You, mine, false), (By::Agent, theirs, false)]);
        steps.made(By::You, Way::Undo, 3);
        let told = steps.read(&song(0.5), 0);
        assert_eq!(told[0].words, format!("Undo: {theirs}"));
        assert_eq!(read(&steps), [(By::You, mine, false), (By::Agent, theirs, true)]);
        steps.made(By::You, Way::Redo, 4);
        steps.read(&song(0.25), 0);
        assert_eq!(read(&steps)[1], (By::Agent, theirs, false));
        // A step made after an undo ends what was taken back.
        steps.made(By::You, Way::Undo, 5);
        steps.read(&song(0.5), 0);
        steps.made(By::You, Way::New, 6);
        steps.read(&song(1.0), 0);
        assert_eq!(
            read(&steps),
            [(By::You, mine, false), (By::You, "Snare: volume -6.0 \u{2192} 0.0 dB", false)]
        );
    }

    #[test]
    fn a_computed_edit_is_listed_by_its_name() {
        let mut steps = Steps::default();
        steps.read(&song(1.0), 0);
        steps.made(By::You, Way::New, 1);
        steps.last_is_called("Best comp, Bass".into());
        assert_eq!(steps.read(&song(0.5), 0)[0].words, "Best comp, Bass");
        steps.made(By::You, Way::Undo, 2);
        assert_eq!(steps.read(&song(1.0), 0)[0].words, "Undo: Best comp, Bass");
        steps.made(By::You, Way::New, 3);
        steps.read(&song(0.5), 0);
        assert_eq!(read(&steps), [(By::You, "Snare: volume 0.0 \u{2192} -6.0 dB", false)]);
    }

    #[test]
    fn what_another_computer_changed_is_not_a_step_of_this_windows() {
        let mut steps = Steps::default();
        steps.read(&song(1.0), 0);
        steps.read(&song(0.5), 0);
        assert!(steps.lines().is_empty());
        steps.made(By::You, Way::New, 1);
        steps.read(&song(0.25), 0);
        assert_eq!(read(&steps), [(By::You, "Snare: volume -6.0 \u{2192} -12.0 dB", false)]);
    }

    #[test]
    fn a_step_heard_of_after_the_song_has_it_still_says_what_it_did() {
        let mut steps = Steps::default();
        steps.read(&song(1.0), 0);
        // Made on another thread: the song read has it, the window doesn't
        // know yet.
        steps.read(&song(0.5), 100);
        steps.made(By::You, Way::New, 101);
        steps.read(&song(0.5), 101);
        let mine = (By::You, "Snare: volume 0.0 \u{2192} -6.0 dB", false);
        assert_eq!(read(&steps), [mine]);
        // One that changes nothing isn't given what somebody else did.
        steps.read(&song(0.25), 200);
        steps.made(By::You, Way::New, 300);
        steps.read(&song(0.25), 300);
        assert_eq!(read(&steps), [mine, (By::You, "A setting changed", false)]);
    }

    #[test]
    fn a_line_pressed_is_so_many_undos_or_redos() {
        let line = |undone| Line {
            by: By::You,
            agent: None,
            words: String::new(),
            at: 0,
            undone,
            slid: false,
        };
        let lines = [line(false), line(false), line(false), line(true)];
        assert_eq!(steps_to(&lines, Some(2)), 0, "it is there");
        assert_eq!(steps_to(&lines, Some(0)), -2);
        assert_eq!(steps_to(&lines, Some(3)), 1);
        assert_eq!(steps_to(&lines, None), -3);
    }
}
