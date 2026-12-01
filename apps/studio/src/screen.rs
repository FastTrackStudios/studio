//! The window: the transport on top, the arrangement in the middle, the
//! mixer below, docked (the kit's `dock`), and the line that says how the
//! window is performing.
//!
//! The [`Studio`] is not reactive state. What the window *draws* from it
//! is, in pieces that each change only when their value does
//! ([`Screen::redraw`]):
//!
//! | Signal | Changes when | Who re-renders |
//! |---|---|---|
//! | `project` | the document changes | the arrangement, the mixer |
//! | `timeline` | our selection, edit cursor or view changes | the arrangement, the mixer |
//! | `pointer` | our pointer moves | the pointer's own leaf |
//! | `others` | someone else moves, selects or comes and goes | their pointers' leaf |
//! | `playhead` | the transport moves | the arrangement's playhead leaf |
//! | `transport` | play, stop, loop | the transport bar |
//! | (memos of `project` and `playhead`) | the sections; the playhead | the progress bar's leaves (`progress_view`'s table) |
//! | `perf` | once a second | the bottom line |
//!
//! So moving the pointer re-renders the pointer, and nothing else
//! (`tests/rerenders.rs` counts it). Every edit, from every panel, goes to
//! [`Screen::run`], and from there as one named action to the one
//! [`Studio::execute`].

use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::Pin,
    rc::Rc,
};

use actions::{Action, Request};
use dioxus::prelude::*;
use dock::host::{Catalog, DockHost, Kind, use_dock, use_dock_provider, use_panel};
use dock_model::dockspace::{Chrome, Dockspace, InstanceId, Place, Side};
use dock_model::screenset::{FormClass, Screenset, Screensets};
use mixer_view::MixerPanel;
use progress_view::ProgressBar;
use project::ProjectState;
use session::{Author, Device, Pointer, Presence, Tool};
use strip_art::art::geometry::tcp::ROW_W;
use timeline::Timeline;
use timeline_view::ArrangementView;
use timeline_view_model::Edit;
use transport::{Transport, TransportAction, TransportState};
use transport_bar::TransportControlBar;

use crate::hub::Hub;
use crate::meter::{FrameMeter, Perf};
use crate::studio::{Studio, named};

/// Presence goes out at most once every this many frames: 30 times a
/// second at 60 Hz, however fast the pointer moves.
const PRESENCE_EVERY_FRAMES: u64 = 2;
/// How often we say who we are and what we have: about two seconds.
const HEARTBEAT_FRAMES: u64 = 120;

/// What the window needs from wherever it runs.
#[derive(Clone)]
pub struct Platform {
    /// "desktop", or "headless" under test: measurements are split by it.
    pub kind: &'static str,
    pub studio: Rc<RefCell<Studio>>,
    /// The engine in this process, when there is one: the window's frame
    /// loop takes in what arrived for it too.
    pub hub: Option<Rc<RefCell<Hub>>>,
    /// This machine's clock, in milliseconds.
    pub now_ms: fn() -> f64,
    /// Resolves at the next screen refresh.
    pub next_frame: fn() -> Pin<Box<dyn Future<Output = ()>>>,
    /// Filled with the window's [`Screen`] once it's built: for the host
    /// and the tests.
    pub screen: Rc<RefCell<Option<Screen>>>,
    /// The screenset the window opens on, by its number key (1 Edit,
    /// 2 Transport, 3 Collaborate).
    pub screenset: u8,
}

/// How often each part of the window has rendered. Not reactive state:
/// counting a render must not cause one.
#[derive(Debug, Default)]
pub struct Renders {
    pub root: Cell<u32>,
    pub arrangement: Cell<u32>,
    pub mixer: Cell<u32>,
    pub transport: Cell<u32>,
    pub pointer: Cell<u32>,
    pub others: Cell<u32>,
    /// The progress bar's parts, counted by the bar itself.
    pub progress: Rc<progress_view::Renders>,
}

impl Renders {
    fn count(cell: &Cell<u32>) {
        cell.set(cell.get() + 1);
    }

    /// Every count, by name, for a test to compare.
    pub fn all(&self) -> Vec<(&'static str, u32)> {
        let window = [
            ("root", self.root.get()),
            ("arrangement", self.arrangement.get()),
            ("mixer", self.mixer.get()),
            ("transport", self.transport.get()),
            ("pointer", self.pointer.get()),
            ("others", self.others.get()),
        ];
        window.into_iter().chain(self.progress.all()).collect()
    }
}

/// What the transport bar shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub playing: bool,
    pub looping: bool,
}

/// The window's handles: what it draws, each a signal, and the Studio
/// behind them.
#[derive(Clone)]
pub struct Screen {
    platform: Platform,
    pub project: Signal<ProjectState>,
    pub timeline: Signal<Timeline>,
    /// Everyone else's presence: what's drawn of them, not when they
    /// were last heard from, so a heartbeat with nothing new draws nothing.
    pub others: Signal<Vec<(Author, Presence)>>,
    pub pointer: Signal<Option<Pointer>>,
    pub playhead: Signal<f32>,
    pub transport: Signal<Shown>,
    pub perf: Signal<Option<Perf>>,
    pub refused: Signal<Option<String>>,
    pub renders: Rc<Renders>,
    meter: Rc<RefCell<FrameMeter>>,
    frames: Rc<Cell<u64>>,
    /// How far the arrangement's lanes are scrolled, `(left, top)`: read
    /// only by what's drawn over them (the pointers).
    pub scroll: Signal<(f64, f64)>,
    /// The key profile in use, and the keys of a sequence begun (`z` …).
    keys: Rc<key_bindings::KeyBindings>,
    pending: Rc<RefCell<Vec<key_bindings::Chord>>>,
    /// What the last key did, or the sequence waiting: the bottom line.
    pub key_line: Signal<Option<String>>,
}

impl Screen {
    fn new(platform: Platform) -> Screen {
        let (project, timeline, others) = {
            let studio = platform.studio.borrow();
            (studio.project(), studio.timeline().clone(), drawn(&studio.others()))
        };
        let now = (platform.now_ms)();
        Screen {
            project: Signal::new(project),
            timeline: Signal::new(timeline),
            others: Signal::new(others),
            pointer: Signal::new(None),
            playhead: Signal::new(0.0),
            transport: Signal::new(Shown {
                playing: false,
                looping: false,
            }),
            perf: Signal::new(None),
            refused: Signal::new(None),
            renders: Rc::new(Renders::default()),
            meter: Rc::new(RefCell::new(FrameMeter::new(platform.kind, now * 1_000.0))),
            frames: Rc::new(Cell::new(0)),
            scroll: Signal::new((0.0, 0.0)),
            keys: Rc::new(crate::keys::bindings()),
            pending: Rc::new(RefCell::new(Vec::new())),
            key_line: Signal::new(None),
            platform,
        }
    }

    fn now(&self) -> f64 {
        (self.platform.now_ms)()
    }

    pub fn studio(&self) -> &Rc<RefCell<Studio>> {
        &self.platform.studio
    }

    /// After anything that may have changed the Studio: update what's
    /// drawn from it, and only the parts that really changed.
    pub fn redraw(&self) {
        let (project, timeline, others) = {
            let studio = self.platform.studio.borrow();
            (studio.project(), studio.timeline().clone(), drawn(&studio.others()))
        };
        let (mut project_signal, mut timeline_signal, mut others_signal) = (self.project, self.timeline, self.others);
        if *project_signal.peek() != project {
            project_signal.set(project);
        }
        if *timeline_signal.peek() != timeline {
            timeline_signal.set(timeline);
        }
        if *others_signal.peek() != others {
            others_signal.set(others);
        }
    }

    /// Run one named action, as this window's person: the one way any
    /// panel changes anything. A refusal is shown on the window's line.
    pub fn run_action(&self, action: Action) {
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute(Request { by, action }, now);
        let mut refused = self.refused;
        match done {
            Ok(_) => {
                if refused.peek().is_some() {
                    refused.set(None);
                }
            }
            Err(why) => {
                tracing::info!(refusal = %why, "refused");
                refused.set(Some(why.to_string()));
            }
        }
        self.redraw();
    }

    /// Several named actions as one step (Delete's items, all at once).
    pub fn run_actions(&self, actions: Vec<Action>) {
        if actions.len() == 1 {
            return self.run_action(actions.into_iter().next().expect("one"));
        }
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute_all(by, actions, now);
        if let Err(why) = done {
            let mut refused = self.refused;
            refused.set(Some(why.to_string()));
        }
        self.redraw();
    }

    /// A key pressed in the window: looked up in the profile in use (with
    /// any sequence begun), and what its binding names run. True when the
    /// key was the profile's (the window shouldn't use it otherwise).
    pub fn key(&self, chord: key_bindings::Chord) -> bool {
        use key_bindings::{Context, Keys, Lookup};
        let mut pending = self.pending.borrow_mut();
        pending.push(chord.clone());
        let keys = Keys(pending.clone());
        let found = match self.keys.lookup(&Context::Main, &keys) {
            // A sequence that went nowhere: the key alone, as if fresh.
            Lookup::Miss if pending.len() > 1 => {
                *pending = vec![chord];
                (Keys(pending.clone()), self.keys.lookup(&Context::Main, &Keys(pending.clone())))
            }
            found => (keys, found),
        };
        let mut line = self.key_line;
        match found {
            (keys, Lookup::Run(binding)) => {
                pending.clear();
                drop(pending);
                let run = binding.run.clone();
                line.set(Some(format!("{keys} → {}", binding.description.clone().unwrap_or_else(|| run.name.clone()))));
                self.run_binding(run);
                true
            }
            (keys, Lookup::Prefix) => {
                line.set(Some(format!("{keys} …")));
                true
            }
            (_, Lookup::Miss) => {
                pending.clear();
                false
            }
        }
    }

    /// What a binding names: a named action as it is, or a REAPER id
    /// resolved from what the window shows now.
    fn run_binding(&self, run: action_call::Call) {
        if actions::is_action(&run.name) {
            match Action::from_call(run) {
                Ok(action) => self.run_action(action),
                Err(why) => {
                    let mut refused = self.refused;
                    refused.set(Some(why.to_string()));
                }
            }
            return;
        }
        let now = {
            let studio = self.platform.studio.borrow();
            let project = studio.project();
            let ruler = timeline_view_model::ruler(&project);
            crate::keys::Now {
                playing: self.transport.peek().playing,
                edit_cursor: studio.timeline().presence.edit_cursor,
                bar: timeline_view_model::gesture::bar_seconds(ruler.bpm, ruler.beats_per_bar),
                selected_items: studio.timeline().presence.items.clone(),
                view: studio.timeline().view.clone(),
            }
        };
        match crate::keys::reaper(&run.name, &now) {
            Some(actions) => self.run_actions(actions),
            None => {
                let mut refused = self.refused;
                refused.set(Some(format!("REAPER action {} isn't served here yet", run.name)));
            }
        }
    }

    /// A panel's edit, as the named action it is.
    pub fn run(&self, edit: Edit) {
        let action = match edit {
            Edit::Project(action) => match named(action) {
                Some(action) => action,
                None => {
                    let mut refused = self.refused;
                    refused.set(Some("a grouped mixer edit has no action of its own yet".into()));
                    return;
                }
            },
            Edit::Timeline(action) => action.into(),
            Edit::Transport(action) => action.into(),
        };
        self.run_action(action);
    }

    /// The pointer over the arrangement, as the arrangement says it is
    /// (time and track, scroll honoured), or none when it left. Changes our
    /// presence and the pointer's own signal; nothing else.
    pub fn pointer_at(&self, at: Option<timeline_view_model::gesture::PointerAt>) {
        self.point(at.map(|at| Pointer {
            seconds: at.seconds,
            track: at.track,
            tool: Tool::Pointer,
        }));
    }

    /// Our pointer, or none when it has left the arrangement.
    pub fn point(&self, pointer: Option<Pointer>) {
        self.platform.studio.borrow_mut().point(pointer);
        let mut signal = self.pointer;
        if *signal.peek() != pointer {
            signal.set(pointer);
        }
    }

    /// One screen refresh: take in what arrived, send our presence at its
    /// rate, say who we are now and then, move the playhead, measure.
    pub fn tick(&self) {
        let frame = self.frames.get() + 1;
        self.frames.set(frame);
        let now = self.now();
        if let Some(hub) = &self.platform.hub {
            let mut hub = hub.borrow_mut();
            hub.receive();
            hub.keep_time(now);
        }
        let arrived = self.platform.studio.borrow_mut().receive(now);
        self.meter.borrow_mut().took_in(arrived.frames);
        if frame % PRESENCE_EVERY_FRAMES == 0 {
            self.platform.studio.borrow_mut().send_presence(now);
        }
        if frame % HEARTBEAT_FRAMES == 0 {
            self.platform.studio.borrow_mut().heartbeat(now);
            if let Some(hub) = &self.platform.hub {
                hub.borrow_mut().heartbeat();
            }
        }
        self.redraw();
        self.follow_transport();
        let report = self.meter.borrow_mut().frame(now * 1_000.0);
        if let Some(report) = report {
            report.report();
            let mut perf = self.perf;
            perf.set(Some(report));
        }
    }

    /// The playhead and the transport bar, from the engine's transport.
    fn follow_transport(&self) {
        let (state, now) = {
            let studio = self.platform.studio.borrow();
            let transport = studio.transport();
            (transport.state(), transport.now())
        };
        let seconds = playhead_seconds(&state, now);
        let mut playhead = self.playhead;
        if (*playhead.peek() - seconds).abs() > 0.000_5 {
            playhead.set(seconds);
        }
        let shown = Shown {
            playing: state.playing,
            looping: state.looping,
        };
        let mut transport = self.transport;
        if *transport.peek() != shown {
            transport.set(shown);
        }
    }
}

/// What's drawn of everyone else: who, and what they're doing.
fn drawn(others: &[Device]) -> Vec<(Author, Presence)> {
    others.iter().map(|device| (device.author, device.presence.clone())).collect()
}

/// Where the playhead is, in seconds, on frame `now` of the engine's clock.
pub fn playhead_seconds(state: &TransportState, now: u64) -> f32 {
    state.rate.seconds(state.position_at(now)).0 as f32
}

// ── the window ──────────────────────────────────────────────────────────

/// The window's root. Its body reads no signal, so nothing that changes
/// re-renders it.
#[component]
pub fn App() -> Element {
    let platform: Platform = use_context();
    let screen = use_hook(|| {
        let screen = Screen::new(platform.clone());
        *platform.screen.borrow_mut() = Some(screen.clone());
        screen
    });
    use_context_provider(|| screen.clone());
    // The progress bar counts its own parts into the window's counts.
    use_context_provider(|| screen.renders.progress.clone());
    Renders::count(&screen.renders.root);
    screen.meter.borrow_mut().rendered();

    let next_frame = platform.next_frame;
    let ticking = screen.clone();
    use_future(move || {
        let screen = ticking.clone();
        async move {
            loop {
                next_frame().await;
                screen.tick();
            }
        }
    });

    let opens = platform.screenset;
    let sets = use_signal(move || screensets(opens));
    let class = use_signal(|| FormClass::Desk);
    use_dock_provider(sets, class, catalog());

    rsx! {
        // The mixer's controls are written in Tailwind classes: its compiled sheet.
        style { {mixer_view::TAILWIND_CSS} }
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:#09090b; color:#e4e4e7; \
                    font-family:system-ui, sans-serif; font-size:13px; overflow:hidden;",
            tabindex: "0",
            // Keys: the profile's (space plays, Ctrl+Z undoes, + zooms…).
            onkeydown: {
                let screen = screen.clone();
                move |e: KeyboardEvent| {
                    let held = e.modifiers();
                    let chord = crate::keys::chord(&e.key().to_string(), held.ctrl(), held.alt(), held.shift(), held.meta());
                    if let Some(chord) = chord
                        && screen.key(chord)
                    {
                        e.prevent_default();
                    }
                }
            },
            div { style: "flex:1 1 0; min-height:0; display:flex;", DockHost {} }
            RefusedLine {}
            KeyLine {}
            PerfLine {}
        }
    }
}

/// The panels this window offers, each its own component so its hooks
/// and its re-renders are its own. Every one bare: the screenset puts each
/// panel where it goes, and no tab strip sits over any of them (switching
/// layout is switching screenset, not clicking a tab). The kit's `dock`
/// draws a stack's tab strip only for `Chrome::Tabs`.
fn catalog() -> Catalog {
    let kind = |kind: &'static str, title: &'static str, short: &'static str, home: Place, chrome: Chrome, render: fn(InstanceId) -> Element| Kind {
        kind,
        title,
        short,
        home,
        chrome,
        attach: None,
        render,
    };
    Catalog::new(vec![
        kind("transport", "Transport", "▶", Place::Edge(Side::Top), Chrome::Bare, |_| rsx! { TransportPanel {} }),
        kind("arrangement", "Arrangement", "ARR", Place::Center, Chrome::Bare, |_| rsx! { ArrangementPanel {} }),
        kind("mixer", "Mixer", "MIX", Place::Edge(Side::Bottom), Chrome::Bare, |_| rsx! { MixerPanelHere {} }),
    ])
}

/// The layouts, by number key (Ctrl+1, Ctrl+2, Ctrl+3: the dock's
/// screenset keys): 1, **Edit**: the arrangement and the mixer, nothing
/// else; 2, **Transport**: the same under the transport's buttons;
/// 3, **Collaborate**: the arrangement with a thin track panel (numbers and
/// names), so more of the timeline shows, over the mixer. The window opens
/// on `opens` (Edit when there's no such set).
fn screensets(opens: u8) -> Screensets {
    let edit = Screenset::new("Edit").in_slot(1).with(FormClass::Desk, layout(&["arrangement", "mixer"], None));
    let mut transport_layout = layout(&["transport", "arrangement", "mixer"], None);
    transport_layout.set_edge_size(Side::Top, TRANSPORT_WITH_PROGRESS);
    let transport = Screenset::new("Transport").in_slot(2).with(FormClass::Desk, transport_layout);
    let collaborate = Screenset::new("Collaborate").in_slot(3).with(FormClass::Desk, layout(&["arrangement", "mixer"], Some(THIN_TRACK_PANEL)));
    let mut sets = Screensets::new(vec![edit, transport, collaborate]);
    let id = sets.in_slot(opens).or_else(|| sets.in_slot(1)).map(|set| set.id).expect("Edit is in slot 1");
    sets.recall(id);
    sets
}

/// The top edge's height in the Transport screenset, pixels: the progress
/// bar (its meter cards over it, its tempo cards under it, the section
/// line and the section bar) over the transport's row of buttons.
const TRANSPORT_WITH_PROGRESS: f32 = 330.0;

/// The thin track panel's width, pixels: the track's number and name.
const THIN_TRACK_PANEL: f32 = 150.0;

/// An arrangement panel's own state, as the dock keeps it per panel: the
/// track panel's width, when it isn't full.
fn track_panel_state(width: f32) -> String {
    format!("tcp={width}")
}

fn track_panel_width(state: &str) -> Option<f32> {
    state.split(';').find_map(|part| part.strip_prefix("tcp=")).and_then(|width| width.parse().ok())
}

/// The panels of these `kinds`, each in its kind's home, with its kind's
/// chrome; an arrangement with a track panel `tcp` wide, when given.
fn layout(kinds: &[&str], tcp: Option<f32>) -> Dockspace {
    let catalog = catalog();
    let mut space = Dockspace::empty();
    for kind in catalog.kinds().filter(|kind| kinds.contains(&kind.kind)) {
        let id = space.open(kind.kind, kind.home).expect("an empty dockspace takes each panel once");
        // The model opens every stack bare; the kind says whether it has tabs.
        let (_, stack) = space.locate(id).expect("just opened");
        space.set_chrome(stack, kind.chrome).expect("its own stack");
        if let (Some(width), "arrangement") = (tcp, kind.kind) {
            space.panel_mut(id).expect("just opened").state = track_panel_state(width);
        }
    }
    // The transport is one row of buttons; the mixer's strips want room.
    space.set_edge_size(Side::Top, 64.0);
    space.set_edge_size(Side::Bottom, 300.0);
    space
}

/// The transport panel: the song's progress bar over the transport's
/// buttons, as old Studio pinned them (its shell's `PinnedProgress` over
/// `PinnedTransport`). Reads no signal itself: each half re-renders alone.
#[component]
fn TransportPanel() -> Element {
    let screen: Screen = use_context();
    let seek = use_callback(move |seconds: f64| screen.run_action(TransportAction::Seek { seconds }.into()));
    let screen: Screen = use_context();
    rsx! {
        div {
            style: "width:100%; height:100%; display:flex; flex-direction:column; gap:12px; padding:4px 16px 8px; \
                    box-sizing:border-box; overflow:hidden;",
            div { style: "flex:1 1 auto; min-height:0;",
                ProgressBar { project: screen.project, playhead: screen.playhead, on_seek: seek }
            }
            div { style: "flex:0 0 56px; min-height:0;", TransportButtons {} }
        }
    }
}

/// The transport's buttons: what play, stop and loop re-render.
#[component]
fn TransportButtons() -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.transport);
    let Shown { playing, looping } = (screen.transport)();
    let run = move |action: TransportAction| {
        let screen = screen.clone();
        move |()| screen.run_action(action.into())
    };
    rsx! {
        TransportControlBar {
            is_playing: playing,
            is_looping: looping,
            is_recording: false,
            is_armed: false,
            on_play_pause: run(if playing { TransportAction::Stop } else { TransportAction::Play }),
            on_loop_toggle: run(TransportAction::SetLooping { on: !looping }),
            on_record_toggle: |()| {},
            on_arm_toggle: |()| {},
            on_back: run(TransportAction::Seek { seconds: 0.0 }),
            on_forward: |()| {},
            show_recording: false,
        }
    }
}

#[component]
fn ArrangementPanel() -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.arrangement);
    // This panel's own track panel width, from its state in the dock.
    let (dock, me) = (use_dock(), use_panel());
    let tcp = track_panel_width(&dock.state(me));
    let project = screen.project.read().clone();
    let timeline = screen.timeline.read().clone();
    // What others have selected, each in their colour: a memo, so their
    // pointers moving (which changes `others`) doesn't change it.
    let others = screen.others;
    let others_selected = use_memo(move || {
        others
            .read()
            .iter()
            .flat_map(|(author, presence)| presence.timeline.items.iter().map(move |item| (*item, (author.person.0 % 360) as u16)))
            .collect::<Vec<_>>()
    })();
    let running = screen.clone();
    let execute = use_callback(move |edit: Edit| {
        running.run(edit);
        Ok(())
    });
    let (pointing, scrolling) = (screen.clone(), screen.scroll);
    let row_w = tcp.unwrap_or(ROW_W);
    rsx! {
        div {
            style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex;",
            ArrangementView {
                project,
                timeline,
                play_position: screen.playhead,
                execute,
                track_panel_width: tcp,
                others_selected,
                on_pointer: move |at| pointing.pointer_at(at),
                on_scroll: move |at: (f64, f64)| {
                    let mut scroll = scrolling;
                    if *scroll.peek() != at {
                        scroll.set(at);
                    }
                },
            }
            OwnPointer { row_w }
            OthersPointers { row_w }
        }
    }
}

#[component]
fn MixerPanelHere() -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.mixer);
    let project = screen.project.read().clone();
    let timeline = screen.timeline.read().clone();
    let running = screen.clone();
    let execute = use_callback(move |edit: mixer_view_model::Edit| {
        running.run(edit.into());
        Ok(())
    });
    rsx! { MixerPanel { project, timeline: Some(timeline), execute } }
}

/// Where a time is across the arrangement panel, in pixels: past the
/// track panel, at the zoom, less the scroll. `None` when it's scrolled
/// out of sight (under the track panel).
fn x_of(timeline: &Timeline, seconds: f64, row_w: f32, scrolled_left: f64) -> Option<f64> {
    let x = f64::from(row_w) + seconds * timeline.view.zoom - scrolled_left;
    (x >= f64::from(row_w)).then_some(x)
}

/// Our pointer's hairline: the one thing a moving pointer re-renders.
#[component]
fn OwnPointer(row_w: f32) -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.pointer);
    let (left, _) = (screen.scroll)();
    let shown = (screen.pointer)().and_then(|pointer| x_of(&screen.timeline.peek(), pointer.seconds, row_w, left));
    // Every property in every state: Dioxus doesn't clear one that drops out.
    let (display, left) = match shown {
        Some(x) => ("block", x),
        None => ("none", 0.0),
    };
    rsx! {
        div {
            style: "display:{display}; position:absolute; top:0; bottom:0; left:{left}px; width:1px; z-index:30; \
                    background:rgba(228,228,231,0.35); pointer-events:none;",
        }
    }
}

/// Everyone else's pointers, each in their colour, with their name.
#[component]
fn OthersPointers(row_w: f32) -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.others);
    let others = (screen.others)();
    let (scrolled_left, _) = (screen.scroll)();
    let timeline = screen.timeline.peek().clone();
    let session = screen.studio().borrow().session().clone();
    rsx! {
        for (author, presence) in others.iter().filter(|(_, presence)| presence.pointer.is_some()) {
            {
                let pointer = presence.pointer.expect("filtered: they have one");
                let person = session.person(author.person);
                let hue = person.map_or(0, session::Person::hue);
                // Their name, and the track they're over.
                let track = pointer.track.and_then(|track| project_track_name(&screen, track));
                let name = match (person.map(|person| person.name.clone()), track) {
                    (Some(name), Some(track)) => format!("{name} · {track}"),
                    (Some(name), None) => name,
                    (None, _) => String::new(),
                };
                let (display, left) = match x_of(&timeline, pointer.seconds, row_w, scrolled_left) {
                    Some(x) => ("block", x),
                    None => ("none", 0.0),
                };
                rsx! {
                    div {
                        key: "{author.person.0}-{author.device.0}",
                        style: "display:{display}; position:absolute; top:0; bottom:0; left:{left}px; width:2px; z-index:30; \
                                background:hsl({hue} 70% 60%); pointer-events:none;",
                        span {
                            style: "position:absolute; top:34px; left:4px; padding:0 4px; font-size:11px; \
                                    background:hsl({hue} 70% 30%); color:#fff; white-space:nowrap;",
                            "{name}"
                        }
                    }
                }
            }
        }
    }
}

/// A track's name, as the window's project has it.
fn project_track_name(screen: &Screen, track: track::TrackId) -> Option<String> {
    screen.project.peek().tracks.get(track).map(|track| track.name.clone())
}

/// What the last key did, or the sequence waiting for its next key.
#[component]
fn KeyLine() -> Element {
    let screen: Screen = use_context();
    let line = (screen.key_line)();
    let (display, text) = match &line {
        Some(text) => ("block", text.as_str()),
        None => ("none", ""),
    };
    rsx! {
        div {
            style: "display:{display}; flex:0 0 auto; padding:2px 8px; color:#a1a1aa; font-size:11px; \
                    font-family:ui-monospace, monospace; border-top:1px solid #2b2b31;",
            "{text}"
        }
    }
}

#[component]
fn RefusedLine() -> Element {
    let screen: Screen = use_context();
    let refused = (screen.refused)();
    let (display, text) = match &refused {
        Some(why) => ("block", why.as_str()),
        None => ("none", ""),
    };
    rsx! {
        div {
            style: "display:{display}; flex:0 0 auto; padding:2px 8px; background:#7f1d1d; color:#fecaca; font-size:12px;",
            "Refused: {text}"
        }
    }
}

/// How the window has been performing over the last second: its own
/// component, so a new report re-renders this line only. Amber after a
/// second with a long frame.
#[component]
fn PerfLine() -> Element {
    let screen: Screen = use_context();
    let perf = (screen.perf)();
    let (colour, text) = match &perf {
        Some(perf) if perf.long_frames > 0 => ("#f59e0b", perf.line()),
        Some(perf) => ("#80808a", perf.line()),
        None => ("#80808a", "measuring…".to_owned()),
    };
    rsx! {
        div {
            style: "flex:0 0 auto; padding:2px 8px; border-top:1px solid #2b2b31; color:{colour}; font-size:11px; \
                    font-family:ui-monospace, monospace;",
            "{text}"
        }
    }
}
