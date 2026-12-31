//! The view bench's window: ONE view in the thinnest shell (the window's
//! background and font, the view, a line saying how it performs and what
//! was refused), drawn from a [`Source`], every edit to the source's one
//! `execute`.
//!
//! - [`Source`]: where the project comes from. The [`view_fixtures::Desk`]
//!   (a fixture, in memory) is one; `view-bench-join` adds a copy of a
//!   running session's project. The view code is the same for each.
//! - [`Host`]: what the window needs from wherever it runs: the source,
//!   which view, the clock and the frame timer.
//! - [`Bench`]: the window's handles, made when it mounts. Each thing drawn
//!   is a signal set only when its value changes, as in `apps/studio`'s
//!   screen, so its render counts mean the same.
//!
//! The source is not reactive state: [`Bench::redraw`] copies what changed
//! into the signals after every edit and every frame.

use std::{cell::Cell, cell::RefCell, future::Future, pin::Pin, rc::Rc};

use dioxus::prelude::*;
use project::ProjectState;
use timeline::Timeline;
use timeline_view_model::{Edit, Refusal, gesture::PointerAt, people::Someone};
use transport::TransportAction;
use view_fixtures::Desk;

#[cfg(feature = "window")]
pub mod window;

/// The views a bench opens, by the name on the command line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Arrangement,
    Mixer,
    Progress,
    Transport,
    Video,
    Signal,
    MidiEditor,
    /// The chart view: the engraved master rhythm chart, edited in its
    /// input modes (`notation-view`), and the performer's Music Stand.
    Chart,
    CueEditor,
    /// The arrangement over the mixer, as the app's Session screenset lays
    /// them out (a scroll or a zoom resting before the document hears it,
    /// as the app's does): what the whole window's frames are measured on.
    Session,
}

impl View {
    pub const ALL: [View; 9] = [
        View::Arrangement,
        View::Mixer,
        View::Progress,
        View::Transport,
        View::Video,
        View::Signal,
        View::MidiEditor,
        View::Chart,
        View::CueEditor,
    ];

    pub fn name(self) -> &'static str {
        match self {
            View::Arrangement => "arrangement",
            View::Mixer => "mixer",
            View::Progress => "progress",
            View::Transport => "transport",
            View::Video => "video",
            View::Signal => "signal",
            View::MidiEditor => "midi editor",
            View::Chart => "chart",
            View::CueEditor => "cue editor",
            View::Session => "session",
        }
    }

    /// The view by its name; `midi` and `midi-editor` are the MIDI editor
    /// too (a name with no space, for a command line).
    pub fn parse(name: &str) -> Option<View> {
        let name = name.trim();
        if matches!(name, "midi" | "midi-editor") {
            return Some(View::MidiEditor);
        }
        View::ALL.into_iter().chain([View::Session]).find(|view| view.name() == name)
    }
}

/// What the transport bar shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Shown {
    pub playing: bool,
    pub looping: bool,
}

/// Where a bench's project, timeline and transport come from, and where
/// its edits go.
pub trait Source {
    fn project(&self) -> &ProjectState;
    fn timeline(&self) -> &Timeline;
    /// The playhead at `now_ms` on the window's clock, in seconds.
    fn playhead(&self, now_ms: f64) -> f64;
    fn shown(&self) -> Shown;
    /// Apply one edit: the one way the view changes anything.
    fn execute(&mut self, edit: Edit, now_ms: f64) -> Result<(), Refusal>;
    /// Once a frame: take in whatever arrived from elsewhere.
    fn tick(&mut self, now_ms: f64) {
        let _ = now_ms;
    }
    /// The pointer over the arrangement, or none when it left.
    fn pointer(&mut self, at: Option<PointerAt>) {
        let _ = at;
    }
    /// What this person is in the middle of in the arrangement, and the
    /// tool the pointer would take up: their presence.
    fn gesture(&mut self, tool: timeline::Tool, gesture: Option<timeline::Gesture>) {
        let _ = (tool, gesture);
    }
    /// Everyone else here and what each is doing, at `now_ms`.
    fn people(&mut self, now_ms: f64) -> Vec<Someone> {
        let _ = now_ms;
        Vec::new()
    }
    /// Who this person is.
    fn me(&self) -> Someone {
        Someone {
            name: "You".into(),
            initials: "YO".into(),
            is_me: true,
            ..Someone::default()
        }
    }
}

/// Frames of the desk's transport at `now_ms`.
pub fn desk_clock(now_ms: f64) -> u64 {
    (now_ms.max(0.0) * f64::from(view_fixtures::RATE.hz()) / 1_000.0) as u64
}

impl Source for Desk {
    fn project(&self) -> &ProjectState {
        Desk::project(self)
    }

    fn timeline(&self) -> &Timeline {
        Desk::timeline(self)
    }

    fn playhead(&self, now_ms: f64) -> f64 {
        Desk::playhead(self, desk_clock(now_ms))
    }

    fn shown(&self) -> Shown {
        let transport = self.transport();
        Shown {
            playing: transport.playing,
            looping: transport.looping,
        }
    }

    fn execute(&mut self, edit: Edit, now_ms: f64) -> Result<(), Refusal> {
        Desk::execute(self, edit, desk_clock(now_ms))
    }
    fn people(&mut self, now_ms: f64) -> Vec<Someone> {
        let _ = now_ms;
        Desk::people(self).to_vec()
    }
}

/// A source shared by the window and whoever made it (the test, the app).
pub type SourceRef = Rc<RefCell<dyn Source>>;

/// What the window needs from wherever it runs.
#[derive(Clone)]
pub struct Host {
    pub source: SourceRef,
    pub view: View,
    /// This machine's clock, in milliseconds.
    pub now_ms: fn() -> f64,
    /// Resolves at the next frame. A test hands one that never does, and
    /// ticks by hand.
    pub next_frame: fn() -> Pin<Box<dyn Future<Output = ()>>>,
    /// Filled with the window's [`Bench`] once it's built.
    pub bench: Rc<RefCell<Option<Bench>>>,
    /// The host counts the frames the window presents ([`Bench::presented`]);
    /// without, each tick is a frame (headless, tests).
    pub presents: bool,
    /// A window of its own size rather than the whole screen (a window
    /// opens borderless fullscreen unless this says so).
    pub windowed: bool,
    /// The arrangement has the window's bar (snapping, the grid, the zoom as
    /// sliders) and its New track, as an installed Session's, in place of its
    /// own templates and zoom buttons.
    pub window_bar: bool,
    /// Where the arrangement's waveforms come from, if anywhere.
    pub peaks: Option<media::PeakStoreRef>,
    /// Whether each item's media is here, if anyone says.
    pub media: Option<media::MediaStoreRef>,
    /// The picture showing at a playhead (seconds), for the video panel.
    pub pictures: Option<Pictures>,
    /// Where lighting items' pictures come from in the arrangement, if anywhere.
    pub item_pictures: Option<timeline_view::ItemPictures>,
    /// The look the views start in (else the default, FTS's).
    pub look: Option<std::sync::Arc<theme::Look>>,
    /// An effect's name pressed in the mixer: the host shows it. None: a
    /// press does nothing.
    pub on_effect: Option<Callback<effect_chains::BlockId>>,
    /// The mixer has the master's strip at its right, as an installed Session's.
    pub master: bool,
    /// The arrangement is its track panel alone, its rows for fingers, as a
    /// phone's page of tracks.
    pub tracks_alone: bool,
    /// The multi-tool's zones are over what's selected.
    pub multi_tool: bool,
}

/// What the video panel shows at a playhead, in seconds.
pub type Pictures = Rc<dyn Fn(f64) -> Option<video_view::Picture>>;

impl Host {
    pub fn new(source: SourceRef, view: View, now_ms: fn() -> f64, next_frame: fn() -> Pin<Box<dyn Future<Output = ()>>>) -> Host {
        Host {
            source,
            view,
            now_ms,
            next_frame,
            bench: Rc::new(RefCell::new(None)),
            presents: false,
            windowed: false,
            window_bar: false,
            peaks: None,
            media: None,
            pictures: None,
            item_pictures: None,
            look: None,
            on_effect: None,
            master: false,
            tracks_alone: false,
            multi_tool: false,
        }
    }

    /// The same host, the views drawn in `look` from the start.
    pub fn with_look(self, look: std::sync::Arc<theme::Look>) -> Host {
        Host { look: Some(look), ..self }
    }

    /// The same host, the arrangement with the window's bar.
    pub fn with_window_bar(self) -> Host {
        Host { window_bar: true, ..self }
    }

    /// The same host, an effect pressed in the mixer shown by `on_effect`.
    pub fn with_effects(self, on_effect: Callback<effect_chains::BlockId>) -> Host {
        Host {
            on_effect: Some(on_effect),
            ..self
        }
    }

    /// The same host, the mixer with the master's strip.
    pub fn with_master(self) -> Host {
        Host { master: true, ..self }
    }

    /// The same host, the arrangement a phone's page of tracks.
    pub fn with_tracks_alone(self) -> Host {
        Host {
            tracks_alone: true,
            ..self
        }
    }

    /// The same host, the multi-tool on.
    pub fn with_multi_tool(self) -> Host {
        Host { multi_tool: true, ..self }
    }

    /// The same host, the video panel showing what `pictures` says.
    pub fn with_pictures(self, pictures: Pictures) -> Host {
        Host {
            pictures: Some(pictures),
            ..self
        }
    }

    /// The same host, the arrangement drawing an item whose media `media`
    /// says is offline as offline.
    pub fn with_media(self, media: media::MediaStoreRef) -> Host {
        Host {
            media: Some(media),
            ..self
        }
    }

    /// The same host, the arrangement drawing lighting items' pictures
    /// from `pictures`.
    pub fn with_item_pictures(self, pictures: timeline_view::ItemPictures) -> Host {
        Host {
            item_pictures: Some(pictures),
            ..self
        }
    }

    /// The same host, the arrangement drawing waveforms from `peaks`.
    pub fn with_peaks(self, peaks: media::PeakStoreRef) -> Host {
        Host {
            peaks: Some(peaks),
            ..self
        }
    }
}

/// A frame timer that never fires: the frames are ticked by hand.
pub fn never() -> Pin<Box<dyn Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// How often each part of the window has rendered. Not reactive state:
/// counting a render must not cause one.
#[derive(Debug, Default)]
pub struct Renders {
    pub root: Cell<u32>,
    /// The panel holding the view: it re-renders when what it reads does.
    pub view: Cell<u32>,
    /// The progress bar's parts, counted by the bar itself.
    pub progress: Rc<progress_view::Renders>,
    /// The arrangement's parts (its waveforms), counted by themselves.
    pub arrangement: Rc<timeline_view::Renders>,
    /// The chain editor's faces and their controls, counted by themselves.
    pub faces: Rc<face::Renders>,
    /// Every read of the look: one per component that draws with it, per
    /// render. Kept out of [`Renders::all`]: every render of a drawing
    /// part reads it, so it would double what each test counts.
    pub looks: Rc<theme::current::LookReads>,
}

impl Renders {
    fn count(cell: &Cell<u32>) {
        cell.set(cell.get() + 1);
    }

    /// Every count, by name.
    pub fn all(&self) -> Vec<(&'static str, u32)> {
        [("root", self.root.get()), ("view", self.view.get())]
            .into_iter()
            .chain(self.progress.all())
            .chain(self.arrangement.all())
            .chain(self.faces.all())
            .collect()
    }
}

/// Frames counted over the last second: how fast the window is drawing.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FrameRate {
    pub frames: u32,
    /// The longest gap between two frames in that second, milliseconds.
    pub longest_ms: f64,
    /// What the arrangement did in that second, in a window that shows it.
    pub arrangement: Option<timeline_view::ArrangementReport>,
    /// What the mixer did in that second, in a window that shows it.
    pub mixer: Option<mixer_canvas::MixerReport>,
    /// What the MIDI editor did in that second, in a window that shows it.
    pub midi: Option<midi_editor_canvas::EditorReport>,
}

impl FrameRate {
    pub fn line(&self) -> String {
        let arrangement = self.arrangement.filter(|a| a.canvas.painted > 0 || a.renders > 0).map_or_else(String::new, |a| {
            format!(
                " · arrangement: paint {:.1} ms (longest {:.1}), {} painted, {} kept, {} pages recorded, {} stretched, {} wave columns · {} renders (longest {:.1} ms), {} lanes built",
                a.canvas.paint_ms, a.canvas.paint_max_ms, a.canvas.painted, a.canvas.reused, a.canvas.recorded, a.canvas.pending, a.canvas.columns, a.renders, a.render_max_ms, a.lanes_built
            )
        });
        let mixer = self.mixer.filter(|m| m.painted > 0).map_or_else(String::new, |m| {
            format!(
                " · mixer: paint {:.1} ms (longest {:.1}), {} painted, {} kept, {} pages recorded",
                m.paint_ms, m.paint_max_ms, m.painted, m.reused, m.recorded
            )
        });
        let midi = self.midi.filter(|m| m.painted > 0).map_or_else(String::new, |m| {
            format!(
                " · MIDI editor: paint {:.1} ms (longest {:.1}), {} painted, {} kept, {} pages recorded",
                m.paint_ms, m.paint_max_ms, m.painted, m.reused, m.recorded
            )
        });
        format!(
            "{} fps, longest frame {:.1} ms{arrangement}{mixer}{midi}",
            self.frames, self.longest_ms
        )
    }
}

#[derive(Debug, Default)]
struct Meter {
    since_ms: Option<f64>,
    last_ms: Option<f64>,
    frames: u32,
    longest_ms: f64,
}

impl Meter {
    /// A frame at `now_ms`; a report once a second has passed.
    fn frame(&mut self, now_ms: f64) -> Option<FrameRate> {
        let since = *self.since_ms.get_or_insert(now_ms);
        if let Some(last) = self.last_ms.replace(now_ms) {
            self.longest_ms = self.longest_ms.max(now_ms - last);
        }
        self.frames += 1;
        if now_ms - since < 1_000.0 {
            return None;
        }
        let report = FrameRate {
            frames: self.frames,
            longest_ms: self.longest_ms,
            arrangement: None,
            mixer: None,
            midi: None,
        };
        *self = Meter {
            since_ms: Some(now_ms),
            last_ms: Some(now_ms),
            ..Meter::default()
        };
        Some(report)
    }
}

/// The window's handles: what it draws, each a signal, and the source
/// behind them.
#[derive(Clone)]
pub struct Bench {
    host: Host,
    pub project: Signal<ProjectState>,
    pub timeline: Signal<Timeline>,
    pub playhead: Signal<f32>,
    pub shown: Signal<Shown>,
    pub people: Signal<Vec<Someone>>,
    /// What the view last told this person (someone else's item).
    pub said: Signal<Option<String>>,
    /// What's dragged in from outside the view, as a window tells it.
    pub dropping: Signal<Option<timeline_view_model::dropping::Dropping>>,
    pub me: Signal<Someone>,
    pub refused: Signal<Option<String>>,
    pub rate: Signal<Option<FrameRate>>,
    pub renders: Rc<Renders>,
    /// The look the view draws in: what a test switches.
    pub look: Signal<std::sync::Arc<theme::Look>>,
    /// The peak store's version as last seen: what the waveforms watch.
    pub peaks: Signal<u64>,
    /// The picture the video panel shows.
    pub picture: Signal<Option<video_view::Picture>>,
    /// The chain editor's lane meters, by layer: what a test moves.
    pub levels: Signal<Vec<(String, f32)>>,
    /// Every strip's levels, for the track panel's and the mixer's meters,
    /// as the app's window feeds them: what a test moves.
    pub strip_levels: Signal<Vec<(mixer::StripId, mixer::Levels)>>,
    /// Presets saved in the chain editor, in memory.
    pub presets: Signal<signal::Presets>,
    /// Every preset edit the chain editor sent, in order (its effects
    /// edits are the desk's `sent`).
    pub preset_edits: Signal<Vec<signal::PresetAction>>,
    /// What the arrangement last published of what it draws, in its lanes'
    /// own coordinates: what a test or a script aims by (`tool::Geometry`).
    pub geometry: Rc<RefCell<Option<std::sync::Arc<tool::Geometry>>>>,
    /// What the mixer last published of what it draws (its strips).
    pub mixer_geometry: Rc<RefCell<Option<std::sync::Arc<tool::Geometry>>>>,
    /// What the arrangement last said this person is in the middle of (a
    /// marquee, an item on its way, tracks dragged in the panel).
    pub gesture: Rc<RefCell<Option<timeline::Gesture>>>,
    /// What the MIDI editor last published of what it draws.
    pub midi_geometry: Rc<RefCell<Option<std::sync::Arc<tool::Geometry>>>>,
    /// What the MIDI editor costs, taken into each frame-rate report.
    pub midi_meter: midi_editor_canvas::Meter,
    /// What the MIDI editor shows (grid, snap, lane, camera), as a
    /// window keeps it: `midi_editor`'s rule.
    pub midi_view: Signal<midi_editor::MidiView>,
    /// The notes selected in the MIDI editor: `midi_selection`'s rule.
    pub midi_selection: Signal<midi_selection::MidiSelection>,
    /// What the MIDI editor asked to be heard, in order.
    pub midi_heard: Rc<RefCell<Vec<midi_audition::MidiAuditionAction>>>,
    /// The items it was asked to open in the full editor, in order (the
    /// bench shows one view, the host's).
    pub midi_opened: Rc<RefCell<Vec<item::ItemId>>>,
    /// The factory keymap: what a key in the MIDI editor runs.
    keys: Rc<key_bindings::KeyBindings>,
    /// What the arrangement costs, taken into each frame-rate report.
    pub arrangement_meter: timeline_view::ArrangementMeter,
    /// The arrangement's pointer, for an agent (or a test) to press, move
    /// and let go through, as the mouse does.
    pub pointer: timeline_view::AgentPointer,
    /// What the mixer costs, taken into each frame-rate report.
    pub mixer_meter: mixer_canvas::Meter,
    meter: Rc<RefCell<Meter>>,
}

impl Bench {
    fn new(host: Host) -> Bench {
        let now = (host.now_ms)();
        let (project, timeline, playhead, shown, people, me) = {
            let mut source = host.source.borrow_mut();
            (
                source.project().clone(),
                source.timeline().clone(),
                source.playhead(now) as f32,
                source.shown(),
                source.people(now),
                source.me(),
            )
        };
        Bench {
            project: Signal::new(project),
            timeline: Signal::new(timeline),
            playhead: Signal::new(playhead),
            shown: Signal::new(shown),
            people: Signal::new(people),
            said: Signal::new(None),
            dropping: Signal::new(None),
            me: Signal::new(me),
            refused: Signal::new(None),
            rate: Signal::new(None),
            renders: Rc::new(Renders::default()),
            look: Signal::new(host.look.clone().unwrap_or_else(theme::Look::fts)),
            peaks: Signal::new(host.peaks.as_ref().map_or(0, |peaks| media::PeakStore::version(&**peaks))),
            picture: Signal::new(None),
            levels: Signal::new(Vec::new()),
            strip_levels: Signal::new(Vec::new()),
            presets: Signal::new(signal::Presets::default()),
            preset_edits: Signal::new(Vec::new()),
            geometry: Rc::new(RefCell::new(None)),
            mixer_geometry: Rc::new(RefCell::new(None)),
            gesture: Rc::new(RefCell::new(None)),
            midi_geometry: Rc::new(RefCell::new(None)),
            midi_meter: midi_editor_canvas::Meter::new(),
            midi_view: Signal::new(midi_editor::MidiView::default()),
            midi_selection: Signal::new(midi_selection::MidiSelection::default()),
            midi_heard: Rc::default(),
            midi_opened: Rc::default(),
            keys: Rc::new(factory_keys()),
            arrangement_meter: timeline_view::ArrangementMeter::new(),
            pointer: timeline_view::AgentPointer::new(),
            mixer_meter: mixer_canvas::Meter::new(),
            meter: Rc::new(RefCell::new(Meter::default())),
            host,
        }
    }

    pub fn source(&self) -> &SourceRef {
        &self.host.source
    }

    pub fn view(&self) -> View {
        self.host.view
    }

    /// Run one edit. A refusal is shown on the window's line.
    pub fn run(&self, edit: Edit) -> Result<(), Refusal> {
        let now = (self.host.now_ms)();
        let done = self.host.source.borrow_mut().execute(edit, now);
        let mut refused = self.refused;
        match &done {
            Ok(()) if refused.peek().is_some() => refused.set(None),
            Ok(()) => {}
            Err(why) => refused.set(Some(why.to_string())),
        }
        self.redraw();
        done
    }

    /// A MIDI editor's action: what it comes to on the project's items
    /// (`midi_item::MidiItemAction::to_item_actions`), run as one step. A refusal is shown on the window's line.
    pub fn run_midi(&self, action: midi_item::MidiItemAction) -> Result<(), String> {
        let actions = {
            let source = self.host.source.borrow();
            let project = source.project();
            action.to_item_actions(&project.items, &project.tempo)
        };
        match actions {
            Ok(mut actions) => {
                let edit = match actions.pop() {
                    None => return Ok(()),
                    Some(only) if actions.is_empty() => Edit::Project(only.into()),
                    Some(last) => Edit::Together(actions.into_iter().chain([last]).map(Into::into).collect()),
                };
                self.run(edit).map_err(|why| why.to_string())
            }
            Err(why) => {
                let mut refused = self.refused;
                refused.set(Some(why.to_string()));
                Err(why.to_string())
            }
        }
    }

    /// A MIDI editor's edit: the item's through [`Bench::run_midi`], a
    /// selection or a view change by its contract's rule, kept here.
    pub fn run_midi_edit(&self, edit: midi_editor_view::Edit) -> Result<(), String> {
        match edit {
            midi_editor_view::Edit::Item(action) => self.run_midi(action),
            midi_editor_view::Edit::Select(action) => {
                let content = action
                    .item()
                    .and_then(|id| self.project.peek().items.get(id).and_then(midi_item::MidiItem::of))
                    .unwrap_or_default();
                let next = self.midi_selection.peek().apply(&content, &action).map_err(|why| why.to_string())?;
                let mut selection = self.midi_selection;
                selection.set(next);
                Ok(())
            }
            midi_editor_view::Edit::Names(action) => self.run(Edit::Project(action.into())).map_err(|why| why.to_string()),
            midi_editor_view::Edit::Hear(action) => {
                action.check().map_err(|why| why.to_string())?;
                self.midi_heard.borrow_mut().push(action);
                Ok(())
            }
            midi_editor_view::Edit::Open(item) => {
                self.midi_opened.borrow_mut().push(item);
                Ok(())
            }
            midi_editor_view::Edit::View(action) => {
                let next = self.midi_view.peek().apply(&action).map_err(|why| why.to_string())?;
                let mut view = self.midi_view;
                if *view.peek() != next {
                    view.set(next);
                }
                Ok(())
            }
        }
    }

    /// A key gone down in the MIDI editor, as the window runs it: the
    /// factory keymap's binding in the `Midi` context (a MIDI command
    /// resolved against the items open, or a `midi_editor` action).
    /// True when the keymap took it.
    pub fn midi_key(&self, chord: key_bindings::Chord) -> bool {
        let found = match self.keys.lookup(&key_bindings::Context::Midi, &key_bindings::Keys(vec![chord])) {
            key_bindings::Lookup::Run(binding) => binding.run.clone(),
            _ => return false,
        };
        if let Some(key) = key_bindings::Command::of_call(&found).and_then(midi_editor_view::model::gesture::key_of) {
            let project = self.project.peek().clone();
            let open = midi_editor_view::opened_all(project.items.all(), &self.timeline.peek().presence.items);
            let named = |item: &item::Item| project.note_maps.resolve(item.id, item.track, None).map(|(_, map)| map.clone());
            let (selection, view) = (self.midi_selection.peek().clone(), self.midi_view.peek().clone());
            let Some(edits) = midi_editor_view::key_edits(&open, &project.tempo, &selection, &view, named, (0, key)) else {
                return false;
            };
            midi_editor_view::send_edits(edits, |edit| self.run_midi_edit(edit).is_ok());
            return true;
        }
        match view_action_of(&found) {
            Some(action) => {
                let _ = self.run_midi_edit(midi_editor_view::Edit::View(action)); // A refusal is said on the window's line.
                true
            }
            None => false,
        }
    }

    /// A key gone down over MIDI notes: [`Bench::midi_key`]'s, and nobody
    /// else's when the keymap takes it.
    pub fn midi_key_down(&self, evt: &KeyboardEvent) {
        let held = evt.modifiers();
        let modifiers = key_bindings::Modifiers {
            ctrl: held.ctrl(),
            alt: held.alt(),
            shift: held.shift(),
            meta: held.meta(),
        };
        let chord = key_bindings::Chord::from_key(&evt.key().to_string(), modifiers);
        if chord.is_some_and(|chord| self.midi_key(chord)) {
            evt.prevent_default();
            evt.stop_propagation();
        }
    }

    /// What's selected in `item`, nothing if the selection is another's.
    pub fn selected_in(&self, item: item::ItemId) -> midi_editor_view::Selected {
        midi_editor_view::Selected::of(&self.midi_selection.read(), item)
    }

    /// A cue editor's change: a lighting item's edit as its item's edits, or
    /// the show's, one step.
    pub fn run_lighting(&self, change: lighting_item_view::model::Change) -> Result<(), String> {
        use lighting_item_view::model::Change;
        let actions: Result<Vec<project::ProjectAction>, String> = match change {
            Change::Item(action) => {
                let source = self.host.source.borrow();
                action
                    .to_item_actions(&source.project().items)
                    .map(|edits| edits.into_iter().map(project::ProjectAction::from).collect())
                    .map_err(|why| why.to_string())
            }
            Change::Show(actions) => Ok(actions.into_iter().map(project::ProjectAction::from).collect()),
            Change::Palette(actions) => Ok(actions.into_iter().map(project::ProjectAction::from).collect()),
            // The bench has no engine to play the cue list by hand.
            Change::Hand(_) => Err("the cue list by hand is played by the engine, and the bench has none".to_owned()),
        };
        match actions {
            Ok(actions) => self.run(Edit::Together(actions)).map_err(|why| why.to_string()),
            Err(why) => {
                let mut refused = self.refused;
                refused.set(Some(why.clone()));
                Err(why)
            }
        }
    }

    /// A chart edit: the song's chart item's MIDI written again (and the
    /// song laid out by it), one step (`chart_editing::edit`).
    pub fn run_chart(&self, action: chart::ChartAction) -> Result<(), String> {
        let actions = chart_editing::edit_song(self.host.source.borrow().project(), &action);
        match actions {
            Ok(actions) => self.run(Edit::Together(actions)).map_err(|why| why.to_string()),
            Err(why) => {
                let mut refused = self.refused;
                refused.set(Some(why.to_string()));
                Err(why.to_string())
            }
        }
    }

    /// A chain editor's edit: an effects edit run on the project as any
    /// edit is, a preset edit applied to the presets held here (a load
    /// replacing the chain it loads into, as one project edit).
    pub fn run_signal(&self, edit: signal_view_model::SignalEdit) -> Result<(), String> {
        use signal_view_model::SignalEdit;
        match edit {
            SignalEdit::Effects(action) => self
                .run(Edit::Project(project::ProjectAction::Effects(action)))
                .map_err(|why| why.to_string()),
            SignalEdit::Together(actions) => {
                let actions = actions.into_iter().map(project::ProjectAction::Effects).collect();
                self.run(Edit::Together(actions)).map_err(|why| why.to_string())
            }
            SignalEdit::Presets(action) => {
                let mut edits = self.preset_edits;
                edits.write().push(action.clone());
                let owner = action.owner().map(chain_owner);
                let project = self.project.peek().clone();
                let chain = owner
                    .and_then(|owner| project.effects.chain(owner).cloned())
                    .or_else(|| owner.map(effect_chains::new_chain))
                    .unwrap_or_else(|| signal::Chain::serial("", Vec::new()));
                let (presets, after) = self.presets.peek().apply(&chain, &action).map_err(|why| why.to_string())?;
                let mut held = self.presets;
                if *held.peek() != presets {
                    held.set(presets);
                }
                match owner {
                    Some(owner) if after != chain => self
                        .run(Edit::Project(project::ProjectAction::Effects(effect_chains::EffectsAction {
                            owner,
                            action: signal::ChainAction::ReplaceChain { chain: after },
                        })))
                        .map_err(|why| why.to_string()),
                    _ => Ok(()),
                }
            }
            // A plug-in's editor is the engine's: a shell with no engine has none.
            SignalEdit::Plugin(_) => Err("plug-in editors open where the engine runs".to_string()),
        }
    }

    /// After anything that may have changed the source: update what's
    /// drawn from it, and only the parts that really changed.
    pub fn redraw(&self) {
        let now = (self.host.now_ms)();
        let people = self.host.source.borrow_mut().people(now);
        set_if_changed(self.people, &people);
        let source = self.host.source.borrow();
        set_if_changed(self.me, &source.me());
        set_if_changed(self.project, source.project());
        set_if_changed(self.timeline, source.timeline());
        set_if_changed(self.shown, &source.shown());
        if let Some(peaks) = &self.host.peaks {
            set_if_changed(self.peaks, &media::PeakStore::version(&**peaks));
        }
        if let Some(pictures) = &self.host.pictures {
            // Only a different frame redraws the panel.
            let picture = pictures(source.playhead(now));
            let mut shown = self.picture;
            if shown.peek().as_ref().map(|shown| (shown.index, shown.frame))
                != picture.as_ref().map(|picture| (picture.index, picture.frame))
            {
                shown.set(picture);
            }
        }
        let seconds = source.playhead(now) as f32;
        let mut playhead = self.playhead;
        if (*playhead.peek() - seconds).abs() > 0.000_5 {
            playhead.set(seconds);
        }
    }

    /// One frame: take in what arrived, move the playhead, count it.
    pub fn tick(&self) {
        let now = (self.host.now_ms)();
        self.host.source.borrow_mut().tick(now);
        self.redraw();
        if !self.host.presents {
            self.count_frame(now);
        }
    }

    /// The window presented a frame (the host says so: a redraw).
    pub fn presented(&self) {
        self.count_frame((self.host.now_ms)());
    }

    fn count_frame(&self, now: f64) {
        let report = self.meter.borrow_mut().frame(now);
        if let Some(mut report) = report {
            // In a window, what the arrangement did meanwhile (headless, its
            // times are the machine's, and a snapshot would differ run to run).
            if self.host.presents {
                report.arrangement = Some(self.arrangement_meter.report());
                report.mixer = Some(self.mixer_meter.report());
                report.midi = Some(self.midi_meter.report());
            }
            tracing::info!(view = self.host.view.name(), frames = report.frames, longest_ms = report.longest_ms, arrangement = ?report.arrangement, mixer = ?report.mixer, midi = ?report.midi, "frame rate");
            let mut rate = self.rate;
            rate.set(Some(report));
        }
    }
}

fn set_if_changed<T: PartialEq + Clone + 'static>(mut signal: Signal<T>, value: &T) {
    if *signal.peek() != *value {
        signal.set(value.clone());
    }
}

/// The window's root: the shell and the one view. Its body reads no
/// signal, so nothing that changes re-renders it.
#[component]
pub fn Shell() -> Element {
    let host: Host = use_context();
    let bench = use_hook(|| {
        let bench = Bench::new(host.clone());
        *host.bench.borrow_mut() = Some(bench.clone());
        bench
    });
    use_context_provider(|| bench.clone());
    use_context_provider(|| theme::current::CurrentLook(bench.look));
    // The effect panels' faces: the factory's, read from the source tree
    // (a saved edit redraws), then `STUDIO_FACES`'s.
    effect_panel::window::use_faces_provider(|| {
        let mut folders = vec![(
            std::path::PathBuf::from(face_library::factory::SOURCE),
            face_library::Origin::Factory,
        )];
        if let Some(local) = std::env::var_os("STUDIO_FACES") {
            folders.push((local.into(), face_library::Origin::Local));
        }
        face_library::Library::open(folders, effect_schemas::all())
    });
    use_context_provider(|| bench.renders.looks.clone());
    use_context_provider(|| bench.renders.progress.clone());
    use_context_provider(|| bench.renders.arrangement.clone());
    // Every strip's meter, for every view here that shows meters, fed
    // below from `strip_levels` (the app's window feeds its own the same way).
    use_context_provider(mixer_store::Meters::new);
    if let Some(store) = host.peaks.clone() {
        use_context_provider(|| timeline_view::Waves {
            store,
            version: bench.peaks.into(),
            media: host.media.clone(),
        });
    }
    if let Some(pictures) = host.item_pictures.clone() {
        use_context_provider(|| pictures);
    }
    Renders::count(&bench.renders.root);
    // The shell's ground and ink are the look's: a switch redraws it.
    let (ground, ink) = {
        let look = bench.look.read();
        (look.chrome.surface.css(), look.chrome.text.css())
    };
    let next_frame = host.next_frame;
    let ticking = bench.clone();
    use_future(move || {
        let bench = ticking.clone();
        async move {
            loop {
                next_frame().await;
                bench.tick();
            }
        }
    });
    rsx! {
        style { {mixer_view::TAILWIND_CSS} }
        mixer_store::MeterFeed { levels: bench.strip_levels }
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:{ground}; color:{ink}; \
                    font-family:system-ui, sans-serif; font-size:13px; overflow:hidden;",
            div { style: "flex:1 1 0; min-height:0; display:flex; position:relative;",
                match bench.view() {
                    // In a window, a scroll or a zoom moves only the canvas
                    // until the view rests, as in the app; headless (tests),
                    // the document hears each at once.
                    View::Arrangement => rsx! { ArrangementPanel { view_settle_ms: if bench.host.presents { 120 } else { 0 } } },
                    View::Mixer => rsx! { MixerPanelHere {} },
                    View::Progress => rsx! { ProgressPanel {} },
                    View::Transport => rsx! { TransportPanel {} },
                    View::Video => rsx! { VideoPanelHere {} },
                    View::Signal => rsx! { SignalPanelHere {} },
                    View::MidiEditor => rsx! { MidiEditorPanel {} },
                    View::Chart => rsx! { ChartPanel {} },
                    View::CueEditor => rsx! { CueEditorPanel {} },
                    View::Session => rsx! { SessionPanel {} },
                }
            }
            BottomLine {}
        }
    }
}

/// The arrangement over the mixer: the app's Session screenset (the
/// arrangement 62% of the height, `OVER_THE_MIXER`).
#[component]
fn SessionPanel() -> Element {
    rsx! {
        div { style: "position:relative; width:100%; height:100%; display:flex; flex-direction:column;",
            div { style: "flex:0 0 62%; min-height:0; display:flex; position:relative;", ArrangementPanel { view_settle_ms: 120 } }
            div { style: "flex:1 1 0; min-height:0; display:flex; position:relative;", MixerPanelHere {} }
        }
    }
}

#[component]
fn ArrangementPanel(#[props(default)] view_settle_ms: u32) -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let project = bench.project.read().clone();
    let timeline = bench.timeline.read().clone();
    let me = bench.me.read().clone();
    let (running, pointing, holding, telling) = (bench.clone(), bench.clone(), bench.clone(), bench.clone());
    let execute = use_callback(move |edit: Edit| running.run(edit));
    let published = bench.geometry.clone();
    let opening = bench.clone();
    let inlined = (bench.midi_view)()
        .inlined()
        .filter(|item| bench.project.read().items.get(*item).is_some());
    let draw_inside = use_callback(move |at: timeline_view::InItem| rsx! { MidiInline { at } });
    let keyed = bench.clone();
    let (barred, adding) = (bench.host.window_bar, bench.clone());
    let add_track = use_callback(move |()| {
        let new = timeline_view_model::gesture::add_track(&adding.project.peek());
        let _ = adding.run(new.edit);
    });
    rsx! {
        div { style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex; outline:none;",
            tabindex: "0",
            // The one MIDI key there is over the arrangement: the item
            // selected edited where it lies (the rest are the window's).
            onkeydown: move |evt: KeyboardEvent| {
                if evt.modifiers().shift() && evt.key().to_string().eq_ignore_ascii_case("e") {
                    keyed.midi_key_down(&evt);
                }
            },
            timeline_view::ArrangementView {
                rows_for: match bench.host.tracks_alone {
                    true => timeline_view::tcp::RowsFor::Fingers { arm: false },
                    false => timeline_view::tcp::RowsFor::Mouse,
                },
                only_tracks: bench.host.tracks_alone,
                multi_tool: bench.host.multi_tool,
                toolbar: !bench.host.tracks_alone,
                top_bar: barred.then(|| rsx! {}),
                below_tracks: barred.then(|| rsx! { timeline_view::NewTrackBelow { on_press: add_track } }),
                on_geometry: move |geometry| *published.borrow_mut() = Some(geometry),
                project,
                timeline,
                play_position: bench.playhead,
                execute,
                people: Some(bench.people.into()),
                dropping: Some(bench.dropping.into()),
                on_removed: move |words| {
                    let mut said = telling.said;
                    said.set(Some(words));
                },
                me,
                inside: inlined.map(|item| timeline_view::Inside { item, draw: draw_inside }),
                on_open: move |what| {
                    if let timeline_view_model::tools::Opens::Item(item) = what {
                        let _ = opening.run_midi_edit(midi_editor_view::Edit::Open(item)); // Said on the window's line.
                    }
                },
                on_pointer: move |at| pointing.host.source.borrow_mut().pointer(at),
                on_gesture: {
                    let said = bench.gesture.clone();
                    move |(tool, gesture): (timeline::Tool, Option<timeline::Gesture>)| {
                        said.borrow_mut().clone_from(&gesture);
                        holding.host.source.borrow_mut().gesture(tool, gesture);
                    }
                },
                view_settle_ms,
                meter: Some(bench.arrangement_meter.clone()),
                pointer: Some(bench.pointer.clone()),
            }
        }
    }
}

/// The MIDI item edited where it lies: the same editor, in the box the
/// arrangement has for it.
#[component]
fn MidiInline(at: timeline_view::InItem) -> Element {
    let bench: Bench = use_context();
    let gone = bench.midi_geometry.clone();
    use_drop(move || drop(gone.take()));
    let running = bench.clone();
    let execute = use_callback(move |edit: midi_editor_view::Edit| running.run_midi_edit(edit));
    let project = bench.project.read().clone();
    let view = (bench.midi_view)();
    let Some(item) = view.inlined().and_then(|id| project.items.get(id).cloned()) else {
        return rsx! {};
    };
    let timebase = project.timebases.resolve(item.timebase, item.track);
    let drawn = (at.from, at.seconds_per_pixel);
    let Some(inline) = midi_editor_view::Inline::of((&item, &project.tempo, timebase), drawn, (at.width, at.height), at.strip) else {
        return rsx! {};
    };
    let selection = bench.selected_in(item.id);
    let named = project
        .note_maps
        .resolve(item.id, item.track, None)
        .map(|(owner, map)| (owner, map.clone()));
    let (keyed, picking, id) = (bench.clone(), bench.clone(), item.id);
    let published = bench.midi_geometry.clone();
    rsx! {
        div { style: "position:relative; width:100%; height:100%; display:flex;",
            onkeydown: move |evt: KeyboardEvent| keyed.midi_key_down(&evt),
            // Its keys are the selected item's: pressed, it's that.
            onmousedown: move |_| {
                if !picking.timeline.peek().presence.items.contains(&id) {
                    let picked = timeline::TimelineAction::SelectItems { items: vec![id], how: timeline::Pick::Only };
                    let _ = picking.run(picked.into()); // Said on the window's line.
                }
            },
            midi_editor_view::MidiEditor {
                item,
                tempo: project.tempo.clone(),
                selection,
                view,
                execute,
                named,
                inline: Some(inline),
                on_geometry: move |geometry| *published.borrow_mut() = Some(geometry),
                meter: Some(bench.midi_meter.clone()),
            }
        }
    }
}

/// The factory keymap, as a window with no keymap folder reads it.
fn factory_keys() -> key_bindings::KeyBindings {
    let (profile, _) = factory_settings::keymaps::keymap(None);
    let name = Some(profile.name.clone());
    key_bindings::KeyBindings::from_profiles(vec![profile], name)
}

/// The `midi_editor` action a binding names (`midi_editor.toggle_midi_snap`).
fn view_action_of(call: &action_call::Call) -> Option<midi_editor::MidiEditorAction> {
    use serde::Deserialize as _;
    let name = call.name.strip_prefix("midi_editor.")?;
    let mut fields = call.args.clone();
    fields.insert(action_call::ACTION.to_owned(), action_call::Value::Text(name.to_owned()));
    midi_editor::MidiEditorAction::deserialize(action_call::Value::Map(fields)).ok()
}

/// The MIDI editor on the MIDI items selected. Its pointer is the
/// person's presence, in the project's seconds; its keys the factory
/// keymap's, in the `Midi` context.
#[component]
fn MidiEditorPanel() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let project = bench.project.read().clone();
    let timeline = bench.timeline.read().clone();
    let view = (bench.midi_view)();
    let open = midi_editor_view::opened_named(project.items.all(), &timeline.presence.items, |id| {
        let colour = project.mixer.look(id).color;
        Some((project.tracks.get(id)?.name.clone(), colour.map(midi_editor_view::rgb_of)))
    });
    let items: Vec<&item::Item> = open.iter().map(|open| &open.item).collect();
    let opened = midi_editor_view::in_front(&items, &view).cloned();
    let bands = timeline_view_model::song_lanes::roll_bands(&project);
    let running = bench.clone();
    let execute = use_callback(move |edit: midi_editor_view::Edit| running.run_midi_edit(edit));
    let Some(item) = opened else {
        return rsx! { div { "data-midi-editor": "none", style: "padding:12px;", "Select a MIDI item to edit it here." } };
    };
    let (pointing, placed, tempo) = (bench.clone(), item.clone(), project.tempo.clone());
    let timebase = project.timebases.resolve(item.timebase, item.track);
    let keyed = bench.clone();
    let selection = bench.selected_in(item.id);
    let named = project
        .note_maps
        .resolve(item.id, item.track, None)
        .map(|(owner, map)| (owner, map.clone()));
    rsx! {
        div { style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex; outline:none;",
            // As the panel a window opens has the keys, with no click first.
            tabindex: "0",
            onmounted: move |evt: MountedEvent| async move {
                let _ = evt.set_focus(true).await; // A window that can't: its first click does.
            },
            onkeydown: move |evt: KeyboardEvent| keyed.midi_key_down(&evt),
            midi_editor_view::MidiEditor {
                item,
                tempo: project.tempo.clone(),
                selection,
                view,
                execute,
                multi_tool: bench.host.multi_tool,
                named,
                open,
                bands,
                on_geometry: {
                    let published = bench.midi_geometry.clone();
                    move |geometry| *published.borrow_mut() = Some(geometry)
                },
                meter: Some(bench.midi_meter.clone()),
                on_pointer: move |at: Option<midi_editor_view::Pointing>| {
                    let at = at.and_then(|at| midi_editor_view::model::measure::seconds_of(&placed, &tempo, timebase, at.ticks)).map(|seconds| PointerAt {
                        seconds,
                        track: Some(placed.track), across: 0.5 });
                    pointing.host.source.borrow_mut().pointer(at);
                },
            }
        }
    }
}

/// The chart view on the song's chart item: the engraved master rhythm
/// chart, at the panel's width, edited in its input modes; every edit is a
/// chart action (`chart_editing`).
#[component]
fn ChartPanel() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let reading = bench.clone();
    // Read again only when the song changes, not each frame it plays.
    let read = use_memo(move || {
        let project = reading.project.read();
        (
            chart_editing::page(&project, chart_editing::UNTITLED),
            chart_editing::chart_source(&project, chart_editing::UNTITLED).unwrap_or_default(),
        )
    });
    let window: Option<(u32, u32)> = try_use_context();
    let width = window.map_or(1280.0, |(w, _)| w as f32);
    let running = bench.clone();
    let execute = use_callback(move |action: chart::ChartAction| running.run_chart(action));
    let (page, text) = read();
    let playhead = f64::from((bench.playhead)());
    let seeking = bench.clone();
    rsx! {
        notation_view::EngravedPage {
            text,
            page,
            execute,
            width,
            playhead,
            onseek: move |seconds: f64| {
                // A seek the desk refuses changes nothing to show.
                let _ = seeking.run(TransportAction::Seek { seconds }.into());
            },
        }
    }
}

/// The cue editor on the song's first lighting item (or the one
/// selected), the playhead marking what plays.
#[component]
fn CueEditorPanel() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let project = bench.project.read().clone();
    let timeline = bench.timeline.read().clone();
    let playhead = f64::from((bench.playhead)());
    let lighting = |id: &item::ItemId| project.items.get(*id).is_some_and(|item| item.kind == lighting_item::KIND);
    let item = timeline.presence.items.iter().copied().find(|id| lighting(id)).or_else(|| {
        project
            .items
            .all()
            .iter()
            .find(|item| item.kind == lighting_item::KIND)
            .map(|item| item.id)
    });
    let editor = item.and_then(|item| lighting_item_view::model::editor(&project, item, playhead));
    let look = ::theme::current::use_look();
    let look = lighting_item_view::EditorLook {
        ground: look.chrome.surface_sunken.css(),
        ink: look.chrome.text_bright.css(),
        faint: look.chrome.text_faint.css(),
        rule: look.chrome.border.css(),
        accent: look.chrome.accent.css(),
    };
    let running = bench.clone();
    let execute = use_callback(move |change: lighting_item_view::model::Change| running.run_lighting(change));
    rsx! { lighting_item_view::CueEditor { editor, look, execute } }
}

/// The effects owner a preset names.
fn chain_owner(owner: signal::Owner) -> effect_chains::Owner {
    match owner {
        signal::Owner::Track(id) => effect_chains::Owner::Track(track::TrackId(id)),
        signal::Owner::Input(id) => effect_chains::Owner::Input(track::TrackId(id)),
        signal::Owner::Item(id) => effect_chains::Owner::Item(item::ItemId(id)),
        signal::Owner::Master => effect_chains::Owner::Master,
        signal::Owner::Monitoring => effect_chains::Owner::Monitoring,
    }
}

/// The chain editor on the project's first chain (a track's effects).
#[component]
fn SignalPanelHere() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    use_context_provider(|| bench.renders.faces.clone());
    use_context_provider(|| signal_view::Meters(bench.levels.into()));
    let project = bench.project.read().clone();
    let catalog = use_hook(|| signal_view::builtin::catalog(vec![signal_view::builtin::example_hosted()]));
    let registry = use_hook(signal_view::builtin::registry);
    let running = bench.clone();
    let execute = use_callback(move |edit: signal_view_model::SignalEdit| running.run_signal(edit));
    let panel = theme::current::use_look().chrome.surface_raised.css();
    let whose = project
        .effects
        .chains()
        .first()
        .map_or(effect_chains::Owner::Master, |owned| owned.owner);
    let presets: Vec<signal_view::PresetEntry> = {
        let held = bench.presets.read();
        let level = |name: &'static str| {
            move |(id, preset_name): (&signal::PresetId, &String)| signal_view::PresetEntry {
                id: id.0.clone(),
                name: preset_name.clone(),
                level: name,
            }
        };
        held.blocks
            .iter()
            .map(|preset| (&preset.id, &preset.name))
            .map(level("block"))
            .chain(held.layers.iter().map(|preset| (&preset.id, &preset.name)).map(level("layer")))
            .chain(held.chains.iter().map(|preset| (&preset.id, &preset.name)).map(level("chain")))
            .collect()
    };
    rsx! {
        div { style: "flex:1 1 auto; overflow:auto; padding:8px; background:{panel};",
            signal_view::ChainEditor {
                chains: project.effects.clone(),
                whose,
                registry,
                catalog,
                form: face_form::FormFactor::Rack { units: 2 },
                execute,
                presets,
            }
        }
    }
}

#[component]
fn VideoPanelHere() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    rsx! {
        video_view::VideoPanel { picture: bench.picture }
    }
}

/// What the mixer's inserts reach outside it: `open` shows one. What only an
/// installed Session does is refused on the window's line.
fn use_inserts(bench: &Bench, open: Callback<effect_chains::BlockId>) {
    let mut refused = bench.refused;
    let mut away = move || refused.set(Some("Do this in the installed Session: it isn't here yet.".to_owned()));
    let unavailable = use_signal(Vec::new);
    let replace = use_callback(move |_| away());
    let transfer = use_callback(move |()| away());
    let freeze = use_callback(move |_| away());
    let stage = use_callback(move |_| away());
    use_context_provider(|| mixer_view::InsertsHost {
        refused,
        unavailable: unavailable.into(),
        why_not: None,
        song: bench.project.into(),
        timeline: bench.timeline.into(),
        replace,
        compare: None,
        scope: None,
        show_only: None,
        previews: None,
        punch: None,
        versions: None,
        transfer,
        render_stems: None,
        print_path: None,
        freeze,
        presets: bench.presets.into(),
        open,
        let_go: None,
        browse: None,
        stage,
    });
}

#[component]
fn MixerPanelHere() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let project = bench.project.read().clone();
    let timeline = bench.timeline.read().clone();
    let running = bench.clone();
    let execute = use_callback(move |edit: mixer_view_model::Edit| running.run(edit.into()).map_err(timeline_view_model::mixer_refusal));
    // Each FX slot's embedded face: its block in the strip form, as the app's.
    let project_signal = bench.project;
    let chains = use_memo(move || project_signal.read().effects.clone());
    let signal_running = bench.clone();
    let signal_execute = use_callback(move |edit: signal_view_model::SignalEdit| signal_running.run_signal(edit));
    use_context_provider(|| signal_view::strip::StripFaces {
        chains: chains.into(),
        registry: signal_view::builtin::registry(),
        catalog: signal_view::builtin::catalog(vec![signal_view::builtin::example_hosted()]),
        execute: signal_execute,
    });
    use_context_provider(|| bench.renders.faces.clone());
    let mut guis = mixer_view::controls::use_embedded_fx_guis();
    use_hook(|| signal_view::strip::register_strip_faces(&mut guis));
    // What shows an effect may take room beside the mixer: its strip stays.
    let remote = use_hook(mixer_view::MixerRemote::default);
    if let Some(open) = bench.host.on_effect {
        let remote = remote.clone();
        let shown = use_callback(move |block: effect_chains::BlockId| {
            let track = match project_signal.peek().effects.block(block.0) {
                Some((effect_chains::Owner::Track(track), ..)) => Some(track),
                _ => None,
            };
            remote.keep(track);
            open.call(block);
        });
        use_inserts(&bench, shown);
    }
    // One rack's height for the tracks and the master.
    let inserts_shown = use_signal(Vec::new);
    use_context_provider(|| mixer_view::InsertsShown(inserts_shown));
    let published = bench.mixer_geometry.clone();
    let tracks = rsx! { mixer_view::MixerPanel { project: project.clone(), timeline: Some(timeline.clone()), execute, on_geometry: move |geometry| *published.borrow_mut() = Some(geometry), meter: Some(bench.mixer_meter.clone()), remote } };
    if !bench.host.master {
        return tracks;
    }
    let width = mixer_view::components::strip::strip_width(&theme::current::use_look());
    let (shown, inset, corner, switch) = mixer_view::use_bank(false);
    rsx! {
        div {style:"position:relative;display:flex;flex:1 1 0;min-width:0;height:100%;box-sizing:border-box;padding-top:{inset}px;",
        {switch}
        div { style: "flex:1 1 0; min-width:0; height:100%;", {tracks} }
        if shown { div { "data-master": "", style: "flex:0 0 {width}px; width:{width}px; height:100%; box-sizing:border-box;padding-top:{corner}px; border-left:1px solid rgba(255,255,255,0.12);",
            mixer_view::MixerPanel { project, timeline: Some(timeline), execute, meter: Some(bench.mixer_meter.clone()), master: true }
        }}
        }
    }
}

#[component]
fn ProgressPanel() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let running = bench.clone();
    let seek = use_callback(move |seconds: f64| {
        // A refusal is on the bottom line already.
        let _ = running.run(TransportAction::Seek { seconds }.into());
    });
    rsx! {
        div { style: "width:100%; height:100%; padding:4px 16px 8px; box-sizing:border-box;",
            progress_view::ProgressBar { project: bench.project, playhead: bench.playhead, on_seek: seek }
        }
    }
}

#[component]
fn TransportPanel() -> Element {
    let bench: Bench = use_context();
    Renders::count(&bench.renders.view);
    let Shown { playing, looping } = (bench.shown)();
    let run = move |action: TransportAction| {
        let bench = bench.clone();
        move |()| {
            // A refusal is on the bottom line already.
            let _ = bench.run(action.into());
        }
    };
    rsx! {
        div { style: "width:100%; padding:8px 16px; box-sizing:border-box;",
            transport_bar::TransportControlBar {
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
}

/// The frame rate, and the last refusal: its own component, so a new
/// report re-renders this line only.
#[component]
fn BottomLine() -> Element {
    let bench: Bench = use_context();
    let look = theme::current::use_look();
    let (rule, ink) = (look.chrome.border.css(), look.chrome.text_dim.css());
    let rate = (bench.rate)().map_or_else(|| "measuring…".to_owned(), |rate| rate.line());
    let refused = (bench.refused)().map(|why| format!(" · refused: {why}")).unwrap_or_default();
    // In a browser nothing measures the frames: the line is there for a refusal alone.
    if cfg!(target_arch = "wasm32") && refused.is_empty() {
        return rsx! {};
    }
    rsx! {
        div {
            style: "flex:0 0 auto; padding:2px 8px; border-top:1px solid {rule}; color:{ink}; font-size:11px; \
                    font-family:ui-monospace, monospace;",
            "{bench.view().name()} · {rate}{refused}"
        }
    }
}

/// Draw `host`'s view off screen and tick `frames` frames (each after
/// `between`, the caller's wait: nothing here sleeps), then say what it
/// showed and how often each part rendered.
pub fn headless(host: Host, frames: u32, between: &dyn Fn()) -> String {
    let slot = host.bench.clone();
    let mut dom = VirtualDom::new(Shell).with_root_context(host);
    dom.rebuild_in_place();
    let bench = slot.borrow().clone().expect("the shell made its bench");
    for _ in 0..frames {
        between();
        dom.in_runtime(|| bench.tick());
        dom.render_immediate(&mut dioxus::dioxus_vdom::NoOpMutations);
    }
    let source = bench.source().borrow();
    let project = source.project();
    let rate = dom.in_runtime(|| *bench.rate.peek());
    format!(
        "{}: {} tracks, {} items, {} regions; {}; renders {:?}",
        bench.view().name(),
        project.tracks.len(),
        project.items.all().len(),
        project.marks.regions().len(),
        rate.map_or_else(|| "under a second of frames".to_owned(), |rate| rate.line()),
        bench.renders.all()
    )
}
