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
use automation_writing::WritingAction;
use dioxus::prelude::*;
use dock::host::{Catalog, Dock, DockHost, Kind, use_dock, use_dock_provider, use_panel};
use dock_model::dockspace::{Chrome, Dockspace, InstanceId, Place, Share, Side, Zone};
use dock_model::intent::DockIntent;
use dock_model::screenset::{FormClass, Screenset, ScreensetId, Screensets};
use mixer_view::MixerPanel;
use progress_view::ProgressBar;
use project::ProjectState;
use session::{Author, Device, Pointer, Presence, SessionHost as _};
use session_people as people;
use timeline::Timeline;
use timeline::Tool;
use timeline_view::ArrangementView;
use timeline_view::tcp::RowsFor;
use timeline_view_model::Edit;
use timeline_view_model::people::Someone;
use transport::{Transport, TransportAction, TransportState};
use transport_bar::TransportControlBar;

use crate::hub::Hub;
use crate::meter::{FrameMeter, Perf};
use crate::presses::{self, Press};
use crate::studio::{Studio, named};

/// Presence goes out at most once every this many frames: 30 times a
/// second at 60 Hz, however fast the pointer moves.
const PRESENCE_EVERY_FRAMES: u64 = 2;
/// How often we say who we are and what we have, ms: by the clock, for a
/// window drawn seldom is still here, and the others forget whoever is quiet
/// ([`session::PRESENCE_TIMEOUT_MS`]).
const HEARTBEAT_EVERY_MS: f64 = 2_000.0;
/// How often everyone's presence is looked at again with nothing heard,
/// ms: someone goes idle in steps of seconds.
const PEOPLE_EVERY_MS: f64 = 1_000.0;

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
    /// The screenset the window opens on: its number key or its name
    /// (`3`, `Session`, `Collaborate`).
    pub screenset: String,
    /// The host counts the frames the window presents ([`Screen::presented`],
    /// a redraw on the desktop); without, each tick is a frame (headless).
    pub presents: bool,
    /// Its frames pass the offline engine's time ([`Hub::keep_time`]): a
    /// window's do; a copy drawn for a look doesn't. Each of a drawn copy's
    /// frames rendered the live mix again, so a look at a mix slower than
    /// real time never settled and held the window's thread (Voyager,
    /// 2026-12-20: 52 minutes, the render asked for behind it never begun).
    pub keeps_time: bool,
    /// The folder theme packs a person adds are kept in (the config's
    /// `themes`), if there is one.
    pub themes: Option<std::path::PathBuf>,
    /// The folder of a person's own keymap files (the config's `keymaps`),
    /// read over the factory's keymap, if there is one.
    pub keymaps: Option<std::path::PathBuf>,
    /// Where requests from outside (an agent's tools, `crate::control`)
    /// wait for this window: taken in on each frame.
    pub control: Option<crate::control::Slot>,
    /// Where Home finds and makes projects, in a window that has Home (the
    /// app's own: not a harness's or a showcase's unless asked); with it,
    /// the places rail and Ctrl+N.
    pub home: Option<std::rc::Rc<crate::launcher::Places>>,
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
    pub midi_editor: Cell<u32>,
    /// The progress bar's parts, counted by the bar itself.
    pub progress: Rc<progress_view::Renders>,
    /// The arrangement's own leaves (others' pointers, everyone's
    /// selections, waveforms), counted by the view.
    pub lanes: Rc<timeline_view::Renders>,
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
            ("others", self.lanes.pointers.get()),
            ("selections", self.lanes.selections.get()),
            ("midi editor", self.midi_editor.get()),
        ];
        window.into_iter().chain(self.progress.all()).collect()
    }
}

/// A panel its key hid, and the layout on show when it did: the
/// screenset and form class it was hidden in, and the layout that says
/// where the panel was there and the room it had.
#[derive(Debug, Clone)]
struct Hidden {
    kind: String,
    set: Option<ScreensetId>,
    class: FormClass,
    layout: Dockspace,
}

/// What the transport bar shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub playing: bool,
    pub looping: bool,
    /// As last asked, for a button that undoes it: a song on another computer
    /// plays there before it's heard here, or without.
    pub asked_playing: bool,
    pub asked_looping: bool,
    /// The engine's recorder is recording.
    pub recording: bool,
    /// How many tracks are armed to record.
    pub armed: usize,
    /// The click is on.
    pub metronome: bool,
    /// The tempo, quarter notes a minute, and the time signature.
    pub bpm: f64,
    pub numerator: u16,
    pub denominator: u16,
    /// Samples a second.
    pub rate: u32,
    /// How fast it plays, 1 its own speed.
    pub play_rate: f64,
    /// Whether recordings keep their pitch at it.
    pub preserve_pitch: bool,
    /// The loop range, seconds: here so that a new one is drawn at once
    /// (the ruler's band followed `looping` alone, so a range dragged while
    /// looping was drawn only on the next redraw, a range behind).
    pub loop_range: Option<(f64, f64)>,
}

impl Default for Shown {
    fn default() -> Self {
        Shown {
            playing: false,
            looping: false,
            asked_playing: false,
            asked_looping: false,
            recording: false,
            armed: 0,
            metronome: false,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            rate: 48_000,
            play_rate: 1.0,
            preserve_pitch: false,
            loop_range: None,
        }
    }
}

/// What an agent's pointer (`session point`) last went to in a window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PointerOn {
    #[default]
    Arrangement,
    Mixer,
    Midi,
    /// The window's own document (`crate::window_pointer`): the title bar,
    /// the dock, a bay, anything else off the lanes and the strips.
    Window,
}

/// What the keymap was made from: your changes, when your files last changed,
/// and your mouse map.
type KeysFrom = (
    Option<key_bindings::Profile>,
    Option<std::time::SystemTime>,
    Vec<key_bindings::MouseBinding>,
    Option<key_bindings::ReaperKeys>,
);

/// What was copied or cut last, with the project it was in and which open song that was.
type HeldItems = (crate::held::Held, Option<(ProjectState, u64)>);

/// Media files and their lengths, seconds, from the thread that looks.
type MediaScan = std::sync::mpsc::Receiver<Vec<(String, f64)>>;

/// The window's handles: what it draws, each a signal, and the Studio
/// behind them.
#[derive(Clone)]
pub struct Screen {
    pub(crate) platform: Platform,
    pub project: Signal<ProjectState>,
    pub timeline: Signal<Timeline>,
    /// The new track an arrangement is to scroll to and name, and when it
    /// was made.
    new_track: Signal<Option<track::TrackId>>,
    new_track_at: Rc<Cell<f64>>,
    /// When we last said who we are and what we have, ms.
    heartbeat_at: Rc<Cell<Option<f64>>>,
    pub hit_selection: Signal<timeline_view_model::hits::Selection>,
    pub hit_quantize: Signal<timeline_view_model::hits::Quantize>,
    /// The notes this person has selected in the MIDI editor, and what
    /// this window's editor shows (`midi_selection`, `midi_editor`).
    pub midi_shown: Signal<(midi_selection::MidiSelection, midi_editor::MidiView)>,
    /// Everyone else's presence: what's drawn of them, not when they
    /// were last heard from, so a heartbeat with nothing new draws nothing.
    pub others: Signal<Vec<(Author, Presence)>>,
    /// Everyone else as the arrangement draws them (`people`), and this
    /// person.
    pub people: Signal<Vec<Someone>>,
    pub me: Signal<Someone>,
    /// When each of the others last changed what they're doing.
    seen: Rc<RefCell<people::Seen>>,
    /// Late frames the window thread was busy for, told as they happen.
    freezes: Rc<RefCell<crate::freezes::Freezes>>,
    /// The project's version when it was last read ([`Screen::redraw`]).
    project_version: Rc<RefCell<Option<sync::Version>>>,
    /// The project last taken was a read behind its version.
    project_behind: Rc<Cell<bool>>,
    /// Only the presentation moves ahead of the serial edit queue.
    presentation: Rc<RefCell<Presentation>>,
    listening: Rc<std::cell::OnceCell<Auditions>>,
    choices: Rc<pending::Choices>,
    /// When everyone's presence was last looked at, and how much had been
    /// heard then ([`Studio::heard`]).
    people_looked: Rc<Cell<Option<(f64, u64)>>>,
    /// Whether the project has a video item: only then is the engine asked
    /// for the picture (which reads its whole project).
    has_video: Rc<std::cell::Cell<bool>>,
    item_views: item_views::Recent,
    pub pointer: Signal<Option<Pointer>>,
    /// The arrangement's view, moved by a scripted run (`studio --bench`).
    pub driver: timeline_view::Driver,
    /// The arrangement's pointer for an agent (`session point`): pressed,
    /// moved and let go through what the mouse's events go through.
    pub agent_pointer: timeline_view::AgentPointer,
    /// The window's own pointer for an agent: the mouse's events given to
    /// its live document, for everything that isn't the arrangement's or
    /// the mixer's (`crate::window_pointer`).
    pub window_pointer: crate::window_pointer::WindowPointer,
    /// The actions run while an agent's pointer is heard
    /// ([`Screen::hearing`]): what its step committed.
    heard: Rc<RefCell<Option<Vec<serde_json::Value>>>>,
    /// The scripted run on this screen, when asked for (`STUDIO_BENCH`).
    pub bench: Rc<RefCell<Option<crate::benchrun::Run>>>,
    /// Made-up people moving about (`STUDIO_FAKE_PEOPLE=3`), drawn with
    /// everyone else ([`crate::fakes`]).
    pub fakes: Option<Rc<RefCell<crate::fakes::Fakes>>>,
    pub playhead: Signal<f32>,
    /// The rides hands are writing now, drawn before the song has them.
    pub riding: Signal<timeline_view_model::riding::Riding>,
    pub transport: Signal<Shown>,
    /// The transport link as the engine reads it, what the setlist hears,
    /// the song Ableton is in, and whether the mode menu is open: the top
    /// bar's mode selector (`link_mode`).
    pub link: Signal<transport_link::Following>,
    pub hearing: Signal<setlist::Hearing>,
    /// The mix against its reference, as the engine has it.
    pub compared: Signal<reference_compare::Compared>,
    /// Whether the song is heard through its mastering section.
    pub mastering: Signal<mastering_section::Heard>,
    /// How many times the master's loudness was measured afresh.
    pub measured_afresh: Signal<u64>,
    pub link_song: Signal<Option<String>>,
    pub link_menu: Signal<bool>,
    /// The link's follow offset, ms (`transport_link.set_follow_offset`).
    pub link_offset: Signal<f64>,
    /// The lights' link as the window bar's chip shows it (the Console's
    /// too), and whether its menu is open (`lights_link`).
    pub lights_chip: Signal<crate::lights_link::Chip>,
    pub lights_menu: Signal<bool>,
    /// Whether the title bar's Open lists the recent sessions.
    pub sessions_menu: Signal<bool>,
    pub(crate) status: crate::status::Status,
    /// The title bar's status panel open (Audio, MIDI, Sync), if any.
    pub status_menu: Signal<Option<crate::status_icons::Panel>>,
    /// Settings open in the window, where it's a drawer (a phone; a window
    /// with no OS windows of its own to open).
    pub settings_drawer: Signal<Option<crate::settings::Section>>,
    /// The Render window over this window (⌘⌥R).
    pub render_sheet: Signal<crate::render_window::RenderSheet>,
    /// The title bar's open menu, and what its display shows.
    pub title_menu: Signal<Option<crate::title_bar::Menu>>,
    /// Where across the window the open title menu was asked for, px: it
    /// drops down there, under what opened it.
    pub title_menu_at: Signal<f64>,
    /// Where the playback under way started, seconds: Play pressed again
    /// goes back there (Logic's).
    pub played_from: Rc<Cell<f64>>,
    /// …and the setlist's song it was in.
    played_in: Rc<Cell<Option<setlist::EntryId>>>,
    /// What the inspector's selection asks the browser to show (Logic's
    /// Browser Focus): a rig's module or slot.
    pub browse_focus: Signal<Option<browser::Focus>>,
    /// The slot or the gap the browser was opened for: what's picked in it
    /// goes there, until it's left.
    pub(crate) browse_into: Signal<Option<mixer_view_model::placement::Place>>,
    /// How many rows the browser's pick was moved from outside it.
    pub(crate) browse_step: Signal<i32>,
    pub(crate) browse_set: Signal<browser::Setting>,
    /// The sounds in the folders kept in the browser, and how many times
    /// those were changed here.
    pub(crate) browse_sounds: Signal<crate::browse::folders::Sounds>,
    pub(crate) browse_kept: Signal<u64>,
    /// Where those folders are written down; none where nothing's kept.
    pub(crate) browse_folders: Rc<RefCell<Option<std::path::PathBuf>>>,
    pub monitor_open: Signal<bool>,
    pub send_faders: Signal<Option<track::TrackId>>,
    pub monitor: Signal<audio_device::Monitor>,
    pub title_prefs: Signal<crate::title_bar::Prefs>,
    /// The multi-tool's zones, off until asked for.
    pub multi_tool: Signal<bool>,
    pub held_files: Rc<RefCell<Vec<std::path::PathBuf>>>,
    /// The lighting effect the pointer picked up in the browser, by name.
    pub(crate) held_effect: Rc<RefCell<Option<String>>>,
    /// What the pointer drags into the window, for the arrangement to draw
    /// where it would land.
    pub(crate) dropping: Signal<Option<timeline_view_model::dropping::Dropping>>,
    pub(crate) held_row: crate::browse::HeldRow,
    pub insert_media: Signal<bool>,
    pub(crate) versions: Signal<bool>,
    pub(crate) matched: Signal<crate::versions::Preview>,
    pub insert_panel: Signal<Option<effect_chains::Owner>>,
    /// The track whose way to the master is shown.
    pub sound_path: Signal<Option<track::TrackId>>,
    pub alternates: Signal<std::collections::BTreeMap<effect_chains::Owner, signal::Chain>>,
    pub mixer_layouts: Signal<crate::mixer_layout::Layouts>,
    pub mixer_scope: Signal<Option<(track::TrackId, bool)>>,
    pub print_path: Signal<Option<track::TrackId>>,
    /// The first run's card ([`crate::start_here`]).
    pub(crate) start_here: Signal<crate::start_here::Card>,
    pub master_history: Signal<bool>,
    pub align: Signal<bool>,
    pub render_takes: Signal<Vec<item::ItemId>>,
    pub item_effects: Signal<Option<item::ItemId>>,
    /// The ruler's global tracks open, or folded into it (the default).
    pub ruler_open: Signal<bool>,
    /// The workspace's mode (Organize, Record, Edit, Mix…), as drawn: which
    /// toolbars the window shows where (`toolbars::shown`). Set from the
    /// workspace on each redraw, so a `workspace.set_mode` from anywhere shows.
    pub mode: Signal<workspace::WindowMode>,
    /// What the arrangement's zooms hold still, and whether a hairline
    /// follows the pointer over the lanes (off unless asked for): set in
    /// Settings (another window, so shared cells, read as they're used).
    pub zooming: timeline_view_model::tools::ZoomingCell,
    /// How this window opens Settings (`command.open_settings`), set as it renders.
    pub open_settings: Rc<Cell<Option<EventHandler<Option<crate::settings::Section>>>>>,
    pub pointer_line: Rc<Cell<bool>>,
    /// How many times a second the meters are read, Hz (REAPER's meter
    /// update frequency; set in Settings).
    pub meter_hz: Rc<Cell<u32>>,
    mixer_master: Signal<bool>,
    /// The look each effect opens with (this person's setting), and the
    /// looks there are.
    effect_looks: Signal<effect_panel::Looks>,
    installed_looks: crate::settings::Installed,
    settings_command: Rc<Cell<Option<key_bindings::Command>>>,
    pub perf: Signal<Option<Perf>>,
    /// What the arrangement costs, taken into each report.
    pub arrangement: timeline_view::ArrangementMeter,
    /// What the mixer costs, taken into each report.
    pub mixer: mixer_canvas::Meter,
    /// What the MIDI editor costs, taken into each report.
    pub midi: midi_editor_canvas::Meter,
    /// What the audio editor's lanes cost, taken into each report.
    pub audio: audio_editor_canvas::Meter,
    /// What this window's audio editor shows.
    pub audio_shown: Signal<audio_editor::AudioView>,
    /// The audio editor shown: its keys, and what it draws where.
    pub audio_remote: audio_editor_view::AudioRemote,
    /// What this window's note editor shows, and whether it's shown rather
    /// than the audio.
    pub tuning_shown: Signal<tuning_editor::TuningView>,
    /// What's sung in each recording it has asked the engine about.
    pub tuning_heard: Signal<tuning_editor_view::Heard>,
    /// How many times the engine is hearing a take for it.
    pub tuning_hearing: Signal<u32>,
    /// The note editor shown: its keys, and what it draws where.
    pub tuning_remote: tuning_editor_view::TuningRemote,
    /// What the MIDI editor last published of what it draws (its notes,
    /// keys, rows and the lane's points).
    pub midi_geometry: Rc<RefCell<Option<std::sync::Arc<::tool::Geometry>>>>,
    /// What this person is doing in the MIDI editor, as it last said: on
    /// its way to their presence.
    midi_doing: Rc<RefCell<Option<session::in_midi::InMidi>>>,
    /// Every strip's levels as the meters show them (the mixer's, the
    /// track panel's): the engine's meters read at [`Self::meter_hz`],
    /// falling between readings (none without an engine in this process).
    pub levels: Signal<Vec<(mixer::StripId, mixer::Levels)>>,
    meters: Option<studio_engine::Meters>,
    /// When the meters are next read, and when they last were (ms).
    meter_pace: Rc<Cell<(mixer_view_model::meters::Pace, f64)>>,
    pub refused: Signal<Option<String>>,
    /// The notes being recorded now, on their tracks.
    pub incoming: Signal<Vec<(track::TrackId, midi_editor_view::Incoming)>>,
    /// Step input's chord, and how much of what was played it has heard.
    stepping: Rc<RefCell<(midi_editor_view::model::step::Keys, Option<u64>)>>,
    /// The chart's note input on a MIDI item's staff: the way in, and what
    /// the next note takes.
    entering: Rc<RefCell<midi_editor_view::model::entry::Entry>>,
    /// What the last undo or redo left as somebody else had made it since,
    /// or what of ours somebody else's change replaced, until the next action.
    pub kept: Signal<Option<String>>,
    /// The last of those said, and how many steps there were then.
    kept_said: Rc<RefCell<Option<(usize, String)>>>,
    level_preview: Signal<Option<gain_staging::Staged>>,
    /// What the last best comp said of each phrase.
    pub(crate) comp_report: Signal<Option<timeline_view_model::comp_reasons::CompReport>>,
    pub(crate) low_space: Signal<Option<u64>>,
    /// This window's edits of the looks and colour presets, to take back.
    pub look_history: Rc<RefCell<desk_items::look_history::LookHistory>>,
    /// What the last look for the song's missing files came to, until its
    /// line is closed.
    pub missing_media: Signal<Option<media_finding::Finding>>,
    pub(crate) media_standing: Rc<RefCell<Option<crate::missing_media::Standing>>>,
    /// The song's effects that aren't running, as the engine last said.
    pub unavailable_slots: Signal<Vec<u64>>,
    /// Every effect the engine isn't running, as it last said.
    pub effects_off: Signal<Vec<studio_engine::EffectOff>>,
    pub effects_not_running: Signal<Vec<crate::effects_not_running::NotRunning>>,
    /// How the song imported differs from its file, a line each.
    pub not_imported: Signal<std::sync::Arc<Vec<String>>>,
    /// Why the song's edits aren't being written to disk, while they aren't.
    pub unwritten: Signal<Option<String>>,
    /// What last happened to the song by itself (a recording that stopped),
    /// until it's closed.
    pub told: Signal<Option<String>>,
    /// An edited song with no folder being saved in one of its own, where a
    /// try that failed was, and when the next may be.
    keeping: Rc<RefCell<Keeping>>,
    edit_defaults: Rc<RefCell<device_settings::EditingDefaults>>,
    /// The MIDI panels kept on this device, as this window last had them.
    midi_presets: Rc<RefCell<Vec<midi_editor::MidiPreset>>>,
    status_checked: Rc<Cell<f64>>,
    kept_looked: Rc<Cell<f64>>,
    /// Which look that was (the engine numbers them).
    media_look: Rc<Cell<u64>>,
    /// What the open song is called: its folder's name, or the project
    /// file's it was opened from. None until it has one.
    pub song_name: Signal<Option<String>>,
    /// The folder [`song_name`](Self::song_name) was read in.
    song_named: Rc<RefCell<Option<std::path::PathBuf>>>,
    #[cfg(feature = "window")]
    pub(crate) closing: Signal<Option<crate::closing::Prompt>>,
    /// The folder chooser, while it is open.
    pub picking: Signal<Option<crate::folder_pick::Pick>>,
    pub renders: Rc<Renders>,
    meter: Rc<RefCell<FrameMeter>>,
    frames: Rc<Cell<u64>>,
    /// Where the arrangement's lanes are drawn, `(left, zoom)`: scrolled
    /// `left` pixels across at `zoom` pixels a second. Read only by what's
    /// drawn over them (the pointer's hairline).
    pub scroll: Signal<(f64, f64)>,
    /// What the arrangement last published of what its canvas draws (its
    /// anchors): what a script's words find there.
    pub geometry: Rc<RefCell<Option<std::sync::Arc<::tool::Geometry>>>>,
    /// What the mixer last published of what it draws (its strips).
    pub mixer_geometry: Rc<RefCell<Option<std::sync::Arc<::tool::Geometry>>>>,
    /// The keymap in use (the factory's, your Keymaps folder's files, your
    /// changes on this device over them), and the sequence being typed
    /// (`z` …).
    pub(crate) keys: Rc<RefCell<key_bindings::KeyBindings>>,
    /// What the keymap was made from: your changes, and when your files last
    /// changed. Made again when either moves (`follow_keymap`).
    keys_from: Rc<RefCell<KeysFrom>>,
    /// The mouse map in use: the factory's with your changes over it (the
    /// arrangement's drags read it, `timeline_view_model::bindings`).
    pub mouse: timeline_view_model::bindings::MouseMap,
    /// The value controls' mouse map (the title bar's numbers, the zoom
    /// sliders, the progress bar, the mixer's faders and knobs): the
    /// factory's with your changes on their places over it.
    pub values: value_drag::ValueMap,
    /// The MIDI editor's mouse map (`midi.` places), with your changes.
    pub midi_mouse: midi_editor_view::model::mouse::MidiMap,
    /// Moves on each time the keymap or the mouse map is made again: what
    /// the Action List renders by.
    pub keys_version: Signal<u64>,
    pub previous_keys: Signal<Option<Option<key_bindings::ReaperKeys>>>,
    /// Your tools (the Tools folder's), for the arrangement to add; their
    /// ids, for the Action List; and when their files last changed.
    pub your_tools: timeline_view_model::tools::YourTools,
    pub your_tool_ids: Rc<RefCell<Vec<String>>>,
    key_files: Rc<RefCell<crate::keys::Files>>,
    sequence: Rc<RefCell<key_sequence::Sequence>>,
    /// The context of the panel a key went down in, said by the panel as
    /// the key passes it on its way to the window (none: the window's own).
    key_context: Rc<RefCell<Option<key_bindings::Context>>>,
    /// The context the sequence pending is typed in.
    typed_in: Rc<RefCell<key_bindings::Context>>,
    /// The held bindings whose keys are down, by key: each one's release
    /// runs as it comes up ([`key_bindings::Binding::release`]).
    held_keys: Rc<RefCell<Vec<(String, key_bindings::Binding)>>>,
    /// The key held down that moves something a step at a time: all of it
    /// is one undo ([`Screen::end_nudging`]).
    nudging: Rc<RefCell<Option<Nudging>>>,
    /// The chart shown, which runs `chart_view.*` (its keys, the keymap's
    /// `chart` context).
    pub chart_keys: notation_view::WindowKeys,
    /// The 3D stage viewer keys were last pressed in, which runs
    /// `stage_camera.*` (the keymap's `stage` context).
    pub stage_keyed: Rc<Cell<&'static str>>,
    /// Where an effect's window was put by hand, kept while it's closed.
    effect_places: Rc<RefCell<std::collections::HashMap<u64, EffectPlace>>>,
    /// Where the panels' box is in the window, left and width, as it was
    /// last laid out (a float's bounds are measured from its left).
    panels_across: Rc<Cell<Option<(f32, f32)>>>,
    pinned_effects: Signal<Vec<u64>>,
    /// The effects' windows that are open, by their panels.
    effect_windows: Rc<RefCell<std::collections::HashMap<InstanceId, EffectWindow>>>,
    /// The clip picked in the cue editor, while the editor is up.
    picked_clip: Rc<Cell<Option<(item::ItemId, u32)>>>,
    /// The body's size, px: what a layout put back fits in (`looks`), and
    /// an effect's window opens over.
    size: Rc<Cell<(f32, f32)>>,
    /// The panels put back as they were left, while nobody moved them.
    #[cfg(feature = "window")]
    fitted: Rc<RefCell<Option<looks::Fitted>>>,
    removed_windows: Rc<RefCell<Vec<(u64, signal::BlockKind)>>>,
    /// The last song whose inserts have reached this window.
    insert_song: Rc<Cell<u64>>,
    /// The mixer shown: an agent's pointer on it, its scroll
    /// (`mixer_view.*`), where its strips are.
    pub mixer_remote: mixer_view::MixerRemote,
    /// The MIDI editor shown: an agent's pointer on it, where it is.
    pub midi_remote: midi_editor_view::MidiRemote,
    /// Where the agent's pointer last went (a drag begun on the mixer or
    /// the MIDI editor stays theirs until it's let go).
    pointer_on: Rc<Cell<PointerOn>>,
    /// The views the zoom keys framed: `z u`, `z r` and the toggles walk them.
    zooms: Rc<RefCell<crate::keys::zoom::History>>,
    /// Each song's view of the arrangement as this window left it, for the
    /// run: a song shown first fits across the lanes (`crate::song_views`).
    song_views: Rc<RefCell<crate::song_views::SongViews>>,
    /// The arrangement's page, turned as the song plays (`crate::page_turn`).
    page_turn: Rc<Cell<crate::page_turn::PageTurn>>,
    /// What the last key did: the bottom line.
    pub key_line: Signal<Option<String>>,
    /// While a sequence waits for its next key, what can follow it: shown
    /// in the bottom line's place.
    pub which_key: Signal<Option<which_key::WhichKey>>,
    /// The window's dock, once it's built: what a screenset recalled
    /// changes.
    dock: Rc<Cell<Option<Dock>>>,
    /// How many docks this window has had: what draws from the dock and may
    /// render before it's built (the title bar's song buttons) reads it, so
    /// it draws again with the dock there ([`Screen::shown_dock`]).
    docked: Signal<u64>,
    /// Panels hidden by their key (X: the mixer), each with the layout it
    /// was hidden from: what the next press puts back.
    hidden: Rc<RefCell<Vec<Hidden>>>,
    /// The browser and the inspector in a small window.
    beside: Rc<Beside>,
    /// The page under a finger is shown: its browser is a sheet of its own,
    /// never the panel behind it.
    pub(crate) touched: Rc<Cell<bool>>,
    /// Its part in the panels that have a window of their own.
    pub(crate) own_windows: crate::own_windows::Slot,
    /// The engine's peak store's version as last seen: what the
    /// arrangement's waveforms watch (with an engine in this process).
    pub peaks: Signal<u64>,
    peak_zoom: Signal<i8>,
    /// When `peaks` was last told (ms): it's told at most every
    /// [`PEAKS_EVERY_MS`].
    peaks_told: Rc<Cell<f64>>,
    /// The picture the video panel shows: the engine's frame in effect at
    /// the clock frame being heard, worked out each refresh.
    pub picture: Signal<Option<video_view::Picture>>,
    /// The stage as the engine's lights leave it (None: no engine here to
    /// read them from).
    pub stage: Signal<Option<stage_picture::StagePicture>>,
    /// The look every view draws in: the theme the workspace names
    /// (`workspace.set_theme`), provided to the views as
    /// `theme::current::CurrentLook`.
    pub look: Signal<std::sync::Arc<theme::Look>>,
    /// Actions to run on the next frames, one a frame (see [`Screen::run_actions`]).
    deferred: Rc<RefCell<std::collections::VecDeque<Action>>>,
    /// The macro being recorded, or run.
    pub(crate) macros: crate::macros::Macros,
    /// What was copied or cut last, for the next paste, the project it was
    /// in then, and which of the songs opened here that was.
    held_items: Rc<RefCell<HeldItems>>,
    /// What the engine was asked apart from the frames (hits, a comp's
    /// analysis, quantising: it listens to the audio) and its answers, taken
    /// in each frame ([`Screen::take_engine_answers`]).
    engine_asks: Rc<RefCell<Option<EngineAsks>>>,
    /// In-place saves have their own serial worker. Save As changes
    /// the open folder and still runs in order with song edits.
    saves: Rc<RefCell<Option<EngineAsks>>>,
    saving_since: Rc<Cell<Option<std::time::Instant>>>,
    save_count: Rc<Cell<usize>>,
    /// What takes long has queues of its own, so nothing else waits behind
    /// it ([`long`]): what's worked out of the song, and what measures it.
    computing: Rc<RefCell<Option<EngineAsks>>>,
    measurements: Rc<RefCell<Option<EngineAsks>>>,
    /// The search for missing files walks whole drives: nothing waits for it
    /// either, nor it for what's worked out.
    searches: Rc<RefCell<Option<EngineAsks>>>,
    /// The notes a MIDI editor has sounding: never behind an edit.
    auditions: Rc<RefCell<Option<EngineAsks>>>,
    /// The keyboard to play from, and what's held on it.
    pub(crate) keyboard: crate::keyboard::Playing,
    long: Signal<Vec<long::UnderWay>>,
    /// How many of those it's still at.
    pub engine_busy: Signal<usize>,
    /// How many of those change the song in a moment: until then it isn't
    /// undone, saved or exported. Not what takes [`long`].
    working: Rc<Cell<usize>>,
    work_started: Rc<Cell<Option<f64>>>,
    /// When this window began, on its own clock ([`Screen::now`]).
    pub(crate) began: f64,
    show_work: Signal<Option<&'static str>>,
    /// Held once more by each edit an agent has worked out on this window's
    /// copy, until it's done ([`Screen::agent_at_work`]).
    agents_at_work: Rc<RefCell<std::sync::Arc<()>>>,
    /// The agents in the session from this window ([`crate::agents_here`]).
    agents_here: Rc<RefCell<crate::agents_here::AgentsHere>>,
    /// The song all of those are of ([`Studio::song`]).
    asked_on: Rc<Cell<u64>>,
    /// How many times the audio editor has asked for a change: whether a key
    /// of its did anything.
    audio_asked: Rc<Cell<u64>>,
    /// What the engine last said to the Clean Up window.
    pub clean_up_said: Signal<clean_up_view::Said>,
    /// Its page and settings, as they were left.
    pub clean_up: clean_up_view::Kept,
    /// What it wants worked out next, once it has stopped changing.
    clean_up_wanted: Rc<RefCell<Option<PreviewWanted>>>,
    /// What the engine heard under the drum markers.
    pub no_hit_said: Signal<no_hit_view::Said>,
    /// When it's to listen again, and the kits it's still listening to.
    no_hit_wanted: Rc<Cell<Option<f64>>>,
    no_hit_asked: Rc<RefCell<Vec<editing::EditGroupId>>>,
    /// What the engine last said of the mix, while its page is open.
    pub mix_check_said: Signal<mix_check_view::Said>,
    /// When the mix is checked again.
    mix_check_wanted: Rc<Cell<Option<f64>>>,
    /// The places a list has, drawn on their tracks.
    pub found_places: Signal<Vec<timeline_view::Found>>,
    /// What the engine last said to the audio editor's reads.
    pub audio_reads: Signal<audio_editor_view::Reads>,
    /// The session's media files and their lengths (seconds): the
    /// arrangement's media browser. Looked at every [`MEDIA_EVERY_FRAMES`].
    pub media: Signal<Vec<(String, f64)>>,
    /// The scan of the session's media folder under way, on its own
    /// thread: the folder may be on a network or FUSE drive (Drive), where
    /// reading it took seconds, and the window froze for them.
    media_scan: Rc<RefCell<Option<MediaScan>>>,
    /// What the engine's taps heard of the chain the Signal panel shows
    /// (None: no engine here, or no panel), read every [`LIVE_EVERY_FRAMES`].
    pub live: Signal<Option<signal_view::Live>>,
    /// Counts those reads: a panel with feeds of its own reads them again.
    pub(crate) live_beat: Signal<u64>,
    taps: Rc<RefCell<crate::live::Taps>>,
    /// The signal presets the engine keeps, looked at every [`PRESETS_EVERY_FRAMES`].
    pub presets: Signal<signal::Presets>,
    /// Whether the effect window last left had its own bars out: the next
    /// one opened begins so.
    pub(crate) effect_bars: Signal<bool>,
    /// The files the look is drawn from (a pack read from disk), as last
    /// seen, and when they were last looked at: a change to any redraws
    /// the window in them ([`THEME_EVERY_MS`]).
    theme_files: Rc<RefCell<Option<(String, theme::Watch)>>>,
    theme_looked: Rc<Cell<f64>>,
    /// The paired venue the stage is drawn from, kept between frames.
    venue: Rc<RefCell<crate::venue_read::VenueRead>>,
    /// What [`Screen::stage`] was last drawn from.
    stage_from: Rc<RefCell<Option<StageFrom>>>,
    /// The library's setlists (which open here, which shown): the setlist
    /// bar's switcher. Empty: no setlist open, and the bar takes no room.
    pub setlists: Signal<Vec<setlist_bar::model::Listed>>,
    /// The setlist shown: its songs, the one loaded.
    pub set: Signal<setlist_bar::model::Set>,
    /// Each of its songs' outlines, as their sessions were read.
    pub outlines: Signal<std::collections::BTreeMap<setlist::EntryId, setlist_bar::model::Outline>>,
    /// Where each of its songs was left.
    pub left_at: Signal<std::collections::BTreeMap<setlist::EntryId, f64>>,
    /// The hub's setlist revision when they were last read.
    sets_seen: Rc<Cell<Option<u64>>>,
    /// Who was given a seat, and where this window's person sits.
    pub(crate) seats: Rc<RefCell<crate::players::Seats>>,
    /// Joined a session on another computer, which isn't to be heard.
    pub(crate) on_its_own: Signal<bool>,
    /// The setlist's navigator down the window's left, open.
    pub navigator: Signal<bool>,
    /// The setlist is drawn in the window's own title bar (the shell's,
    /// `native.rs`), not as a row of the window's.
    pub in_title_bar: Rc<Cell<bool>>,
    /// What's open over the window: its editing keys are that's, not the
    /// arrangement's ([`Screen::key`]).
    pub(crate) over: components::Over,
    /// The last press in the arrangement.
    pub(crate) arrangement_pressed: Rc<Cell<Option<ArrangementPress>>>,
}

/// What the stage picture was drawn from: the engine's lights, the venue
/// (as read: one read, one pointer) and the project's version, as one
/// value of whatever type they make ([`drawn_from_again`]).
type StageFrom = Box<dyn std::any::Any>;

/// Whether `now` is what `last` was: keep `now` in its place when it isn't.
fn drawn_from_again<T: PartialEq + 'static>(last: &RefCell<Option<StageFrom>>, now: T) -> bool {
    let same = last
        .borrow()
        .as_ref()
        .and_then(|last| last.downcast_ref::<T>())
        .is_some_and(|last| *last == now);
    if !same {
        *last.borrow_mut() = Some(Box::new(now));
    }
    same
}

/// How often the window looks at its theme's files, by its clock: four
/// times a second (Frame's `ThemeHost` cadence, `POLL`), whatever the
/// frame rate.
const THEME_EVERY_MS: f64 = 250.0;

/// How often the window looks whether the song's edits are safe on disk.
const KEPT_EVERY_MS: f64 = 1_000.0;

/// How long after a song couldn't be given a folder it's tried again.
const KEEP_AGAIN_MS: f64 = 30_000.0;

/// An edited song with no folder of its own, on its way into one.
#[derive(Default)]
struct Keeping {
    going: Option<crate::launcher::Keeping>,
    /// The document the last try failed for, the folder it was to be in, and
    /// when it may be tried again.
    failed: Option<(u64, std::path::PathBuf, f64)>,
}

/// How often the Signal panel's taps are read: fifteen times a second.
const LIVE_EVERY_FRAMES: u64 = 4;
/// How often the window looks at the engine's presets: ten times a second.
const PRESETS_EVERY_FRAMES: u64 = 6;

/// How often the window looks at the session's media folder: half a second.
const MEDIA_EVERY_FRAMES: u64 = 30;

/// The look a window opens in: its workspace's theme, else (none named,
/// or a pack that won't read, which the log says) the default.
fn opening_look(platform: &Platform) -> std::sync::Arc<theme::Look> {
    let Some(choice) = platform.studio.borrow().workspace().theme.clone() else {
        return theme::Look::fts();
    };
    theme::Look::find(platform.themes.as_deref(), &choice.pack, choice.theme.as_deref()).unwrap_or_else(|why| {
        tracing::info!(pack = %choice.pack, refusal = %why, "a theme that can't be shown");
        theme::Look::fts()
    })
}

impl Screen {
    fn new(platform: Platform) -> Screen {
        let recent = platform.home.as_ref().and_then(|places| places.recent_file.as_ref());
        let browse_folders = recent.map(|recent| recent.with_file_name("browser-folders"));
        let key_files = crate::keys::Files::open(platform.keymaps.as_deref());
        let settings = platform
            .hub
            .as_ref()
            .map(|hub| hub.borrow().engine().device_settings())
            .unwrap_or_default();
        let display = settings.display;
        let edit_defaults = settings.editing;
        platform.studio.borrow_mut().edit_defaults(&edit_defaults, None);
        let now = (platform.now_ms)();
        let seen = Rc::new(RefCell::new(people::Seen::default()));
        let (project, timeline, others, everyone, me) = {
            let studio = platform.studio.borrow();
            let (session, author) = (studio.session(), studio.who().author);
            (
                studio.project(),
                studio.timeline().clone(),
                drawn(&studio.others()),
                people::others(&session, author, now, &mut seen.borrow_mut()),
                people::me(&session, author),
            )
        };
        let version = platform.studio.borrow().version();
        let song = platform.studio.borrow().song();
        let mode = platform.studio.borrow().workspace().mode;
        Screen {
            freezes: Rc::new(RefCell::new(crate::freezes::Freezes::watching())),
            item_views: Default::default(),
            has_video: Rc::new(std::cell::Cell::new(project.items.all().iter().any(|item| item.kind == "video"))),
            project_version: Rc::new(RefCell::new(Some(version))),
            project_behind: Rc::new(Cell::new(false)),
            presentation: Rc::default(),
            listening: Rc::default(),
            choices: Rc::default(),
            people_looked: Rc::new(Cell::new(None)),
            project: Signal::new(project),
            timeline: Signal::new(timeline),
            hit_selection: Signal::new(Default::default()),
            hit_quantize: Signal::new(Default::default()),
            midi_shown: Signal::new(Default::default()),
            others: Signal::new(others),
            people: Signal::new(everyone),
            me: Signal::new(me),
            seen,
            pointer: Signal::new(None),
            driver: timeline_view::Driver::new(),
            agent_pointer: timeline_view::AgentPointer::new(),
            window_pointer: crate::window_pointer::WindowPointer::default(),
            heard: Rc::default(),
            bench: Rc::new(RefCell::new(std::env::var_os("STUDIO_BENCH").map(|_| crate::benchrun::Run::new()))),
            fakes: crate::fakes::Fakes::from_env().map(|fakes| Rc::new(RefCell::new(fakes))),
            playhead: Signal::new(0.0),
            link: Signal::new(transport_link::Following::default()),
            hearing: Signal::new(setlist::Hearing::default()),
            compared: Signal::new(reference_compare::Compared::default()),
            mastering: Signal::new(mastering_section::Heard::default()),
            measured_afresh: Signal::new(0),
            riding: Signal::new(Default::default()),
            link_song: Signal::new(None),
            link_menu: Signal::new(false),
            link_offset: Signal::new(0.0),
            lights_chip: Signal::new(None),
            lights_menu: Signal::new(false),
            sessions_menu: Signal::new(false),
            status: Default::default(),
            status_menu: Signal::new(None),
            settings_drawer: Signal::new(None),
            render_sheet: Signal::new(crate::render_window::RenderSheet::default()),
            title_menu: Signal::new(None),
            title_menu_at: Signal::new(0.0),
            played_from: Rc::new(Cell::new(0.0)),
            played_in: Rc::new(Cell::new(None)),
            browse_focus: Signal::new(None),
            browse_into: Signal::new(None),
            browse_step: Signal::new(0),
            browse_set: Signal::new(browser::Setting::default()),
            browse_sounds: Signal::new(crate::browse::folders::Sounds::default()),
            browse_kept: Signal::new(0),
            browse_folders: Rc::new(RefCell::new(browse_folders)),
            monitor_open: Signal::new(false),
            send_faders: Signal::new(None),
            monitor: Signal::new(settings.output.monitor),
            title_prefs: Signal::new(crate::title_bar::Prefs::default()),
            multi_tool: Signal::new(false),
            held_files: Default::default(),
            held_effect: Default::default(),
            dropping: Signal::new(None),
            held_row: Default::default(),
            insert_media: Signal::new(false),
            versions: Signal::new(false),
            matched: Signal::new(Default::default()),
            insert_panel: Signal::new(None),
            sound_path: Signal::new(None),
            alternates: Signal::new(Default::default()),
            mixer_layouts: Signal::new(Default::default()),
            mixer_scope: Signal::new(None),
            print_path: Signal::new(None),
            start_here: Signal::new(Default::default()),
            master_history: Signal::new(false),
            align: Signal::new(false),
            render_takes: Signal::new(Vec::new()),
            item_effects: Signal::new(None),
            ruler_open: Signal::new(false),
            mode: Signal::new(mode),
            zooming: timeline_view_model::tools::ZoomingCell(Rc::new(Cell::new(crate::settings::zoom(display)))),
            open_settings: Rc::default(),
            pointer_line: Rc::new(Cell::new(display.pointer_line)),
            meter_hz: Rc::new(Cell::new(mixer_view_model::meters::rate(display.meter_hz))),
            mixer_master: Signal::new(display.mixer_master),
            effect_looks: Signal::new(effect_panel::Looks(settings.effect_looks)),
            installed_looks: Default::default(),
            settings_command: Default::default(),
            transport: Signal::new(Shown::default()),
            // The root writes it (each report): owned there, not by `Hosted`.
            perf: Signal::new_in_scope(None, dioxus::prelude::ScopeId::ROOT),
            arrangement: timeline_view::ArrangementMeter::new(),
            mixer: mixer_canvas::Meter::new(),
            midi: midi_editor_canvas::Meter::new(),
            audio: audio_editor_canvas::Meter::default(),
            audio_shown: Signal::new(audio_editor::AudioView::default()),
            audio_remote: audio_editor_view::AudioRemote::default(),
            tuning_shown: Signal::new(tuning_editor::TuningView::default()),
            tuning_heard: Signal::new(tuning_editor_view::Heard::default()),
            tuning_hearing: Signal::new(0),
            tuning_remote: tuning_editor_view::TuningRemote::default(),
            midi_geometry: Rc::default(),
            midi_doing: Rc::default(),
            levels: Signal::new(Vec::new()),
            meters: platform.hub.as_ref().map(|hub| hub.borrow().levels()),
            meter_pace: Rc::new(Cell::new((mixer_view_model::meters::Pace::default(), now))),
            refused: Signal::new(None),
            incoming: Signal::new(Vec::new()),
            stepping: Rc::default(),
            entering: Rc::default(),
            kept: Signal::new(None),
            kept_said: Rc::default(),
            level_preview: Signal::new(None),
            comp_report: Signal::new(None),
            low_space: Signal::new(None),
            look_history: Rc::default(),
            missing_media: Signal::new(None),
            media_standing: Rc::default(),
            unavailable_slots: Signal::new(Vec::new()),
            effects_off: Signal::new(Vec::new()),
            effects_not_running: Signal::new(Vec::new()),
            not_imported: Signal::default(),
            unwritten: Signal::new(None),
            told: Signal::new(None),
            keeping: Rc::default(),
            edit_defaults: Rc::new(RefCell::new(edit_defaults)),
            midi_presets: Rc::default(),
            status_checked: Rc::new(Cell::new(f64::NEG_INFINITY)),
            kept_looked: Rc::new(Cell::new(f64::NEG_INFINITY)),
            media_look: Rc::default(),
            song_name: Signal::new(None),
            song_named: Rc::default(),
            #[cfg(feature = "window")]
            closing: Signal::new(None),
            picking: Signal::new(None),
            renders: Rc::new(Renders::default()),
            meter: Rc::new(RefCell::new(FrameMeter::new(platform.kind, now * 1_000.0))),
            frames: Rc::new(Cell::new(0)),
            scroll: Signal::new((0.0, 0.0)),
            geometry: Rc::default(),
            new_track: Signal::new(None),
            new_track_at: Rc::default(),
            heartbeat_at: Rc::default(),
            mixer_geometry: Rc::default(),
            keys: Rc::new(RefCell::new(key_files.profiles.configured(None, None))),
            keys_from: Rc::default(),
            mouse: timeline_view_model::bindings::MouseMap::default(),
            values: value_drag::ValueMap::default(),
            midi_mouse: midi_editor_view::model::mouse::MidiMap::default(),
            keys_version: Signal::new(0),
            previous_keys: Signal::new(None),
            your_tools: timeline_view_model::tools::YourTools(Rc::new(RefCell::new((0, Rc::new(Vec::new))))),
            your_tool_ids: Rc::default(),
            key_files: Rc::new(RefCell::new(key_files)),
            sequence: Rc::new(RefCell::new(key_sequence::Sequence::new())),
            key_context: Rc::new(RefCell::new(None)),
            typed_in: Rc::new(RefCell::new(key_bindings::Context::default())),
            held_keys: Rc::default(),
            nudging: Rc::default(),
            chart_keys: notation_view::WindowKeys::default(),
            stage_keyed: Rc::new(Cell::new(crate::stage_pane::KEY)),
            effect_places: Rc::default(),
            effect_windows: Rc::default(),
            picked_clip: Rc::default(),
            size: Rc::default(),
            #[cfg(feature = "window")]
            fitted: Rc::default(),
            panels_across: Rc::default(),
            removed_windows: Rc::default(),
            insert_song: Rc::new(Cell::new(song)),
            pinned_effects: Signal::new(Vec::new()),
            mixer_remote: mixer_view::MixerRemote::default(),
            midi_remote: midi_editor_view::MidiRemote::default(),
            pointer_on: Rc::default(),
            zooms: Rc::default(),
            song_views: Rc::default(),
            page_turn: Rc::default(),
            key_line: Signal::new(None),
            which_key: Signal::new(None),
            dock: Rc::new(Cell::new(None)),
            docked: Signal::new(0),
            hidden: Rc::default(),
            beside: Rc::default(),
            touched: Rc::default(),
            own_windows: Rc::default(),
            peaks: Signal::new(0),
            peak_zoom: Signal::new(0),
            peaks_told: Rc::new(Cell::new(f64::NEG_INFINITY)),
            picture: Signal::new(None),
            stage: Signal::new(None),
            look: Signal::new(opening_look(&platform)),
            deferred: Rc::default(),
            macros: crate::macros::Macros::default(),
            held_items: Rc::default(),
            clean_up_said: Signal::new(clean_up_view::Said::default()),
            clean_up: clean_up_view::Kept::default(),
            clean_up_wanted: Rc::default(),
            no_hit_said: Signal::new(no_hit_view::Said::default()),
            no_hit_wanted: Rc::default(),
            no_hit_asked: Rc::default(),
            mix_check_said: Signal::new(mix_check_view::Said::default()),
            mix_check_wanted: Rc::default(),
            found_places: Signal::new(Vec::new()),
            computing: Rc::default(),
            long: Signal::new(Vec::new()),
            measurements: Rc::default(),
            searches: Rc::default(),
            auditions: Rc::default(),
            keyboard: crate::keyboard::Playing::new(),
            engine_asks: Rc::default(),
            saves: Rc::default(),
            saving_since: Rc::default(),
            save_count: Rc::default(),
            engine_busy: Signal::new(0),
            working: Rc::default(),
            work_started: Rc::default(),
            began: now,
            show_work: Signal::new(None),
            agents_at_work: Rc::default(),
            agents_here: Rc::default(),
            asked_on: Rc::new(Cell::new(song)),
            audio_asked: Rc::default(),
            audio_reads: Signal::new(audio_editor_view::Reads::default()),
            media: Signal::new(Vec::new()),
            media_scan: Rc::new(RefCell::new(None)),
            live: Signal::new(None),
            live_beat: Signal::new(0),
            taps: Rc::default(),
            effect_bars: Signal::new(false),
            presets: Signal::new(platform.hub.as_ref().map(|hub| hub.borrow().engine().presets()).unwrap_or_default()),
            theme_files: Rc::default(),
            theme_looked: Rc::new(Cell::new(f64::NEG_INFINITY)),
            venue: Rc::default(),
            stage_from: Rc::default(),
            setlists: Signal::new(Vec::new()),
            set: Signal::new(setlist_bar::model::Set::default()),
            outlines: Signal::new(std::collections::BTreeMap::new()),
            left_at: Signal::new(std::collections::BTreeMap::new()),
            sets_seen: Rc::new(Cell::new(None)),
            seats: Rc::default(),
            on_its_own: Signal::new(false),
            navigator: Signal::new(false),
            in_title_bar: Rc::new(Cell::new(false)),
            over: components::Over::default(),
            arrangement_pressed: Rc::default(),
            platform,
        }
    }

    /// The engine's peak store and media store, when the engine is in
    /// this process.
    pub(crate) fn peak_store(&self) -> Option<(media::PeakStoreRef, media::MediaStoreRef)> {
        self.platform.hub.as_ref().map(|hub| {
            let hub = hub.borrow();
            (hub.engine().peaks.clone(), hub.engine().media.clone())
        })
    }

    /// The window's dock is built: panels stay where their screenset puts
    /// them (no tab strip to grab them by, so no arranging), a recall from
    /// the dock's own keys comes here as the named action, and the window
    /// shows the screenset it opens on.
    fn attach(&self, dock: Dock) {
        self.dock.set(Some(dock));
        let mut docked = self.docked;
        docked += 1;
        dock.set_arrangeable(false);
        let screen = self.clone();
        dock.set_router(Rc::new(move |intent| screen.dock_asks(intent)));
        let opens = workspace::ScreensetRef::parse(&self.platform.screenset);
        self.run_action(workspace::WorkspaceAction::RecallScreenset { screenset: opens }.into());
        if let Some(alone) = crate::own_windows::alone(self) {
            dock.edit(|space| *space = alone);
        }
    }

    /// What the dock asks for: each a named action through the one
    /// `run_action` (a divider let go is `dock.set_split_share`, an edge
    /// dragged `workspace.set_edge_size`, double-clicked or its rail pressed
    /// `workspace.set_edge_shown`), so a drag is traced, and `session do`
    /// can do what a hand does. A recall names its screenset; save-as and
    /// Arrange have no control in this window (a layout changes by
    /// screenset, arranging is off).
    fn dock_asks(&self, intent: DockIntent) {
        let Some(dock) = self.dock.get() else {
            return;
        };
        if let DockIntent::Recall { set } = intent {
            let name = dock.sets.peek().get(set).map(|set| set.name.clone());
            if let Some(name) = name {
                self.run_action(
                    workspace::WorkspaceAction::RecallScreenset {
                        screenset: workspace::ScreensetRef::Name(name),
                    }
                    .into(),
                );
            }
            return;
        }
        match crate::dock_actions::named(&intent) {
            Some(action) => self.run_action(action),
            None => tracing::debug!(?intent, "a layout changes by screenset here"),
        }
    }

    /// A dock action carried out on this window's dock (its ids are the
    /// dock's, as `session do` reads them from `dock.*`'s answers): the
    /// window's own layout, not the workspace's, under its `action.run`.
    fn run_dock(&self, action: &workspace::DockAction) -> Result<(), actions::Refusal> {
        let source = self.platform.studio.borrow().source.get();
        let name = || Action::Dock(action.clone()).name().to_string();
        let _span = tracing::info_span!("action.run", action = %name(), source = source.word()).entered();
        let Some(dock) = self.dock.get() else {
            return Err(actions::Refusal::Action(actions::ActionError::NotServed { name: name() }));
        };
        // A window floating over the layout is nobody's screenset's: it closes.
        let floating = matches!(action, workspace::DockAction::ClosePanel { panel } if floats(&dock.space(), &panel.0));
        if let Some(why) = crate::dock_actions::by_screenset_only(action).filter(|_| !floating) {
            return Err(actions::Refusal::Action(actions::ActionError::BadArguments {
                name: name(),
                why: why.to_owned(),
            }));
        }
        let Some(intent) = crate::dock_actions::intent(action)? else {
            return Ok(());
        };
        apply_to_dock(dock, intent)?;
        self.redraw();
        Ok(())
    }

    /// Show the workspace's screenset, when the dock shows another: what's
    /// on show is kept in the set it belonged to first (a divider dragged
    /// stays dragged when the set comes back, for as long as the window is
    /// open), then the other is recalled.
    fn follow_workspace(&self) {
        let Some(dock) = self.dock.get() else {
            return;
        };
        let wanted = self.platform.studio.borrow().workspace().active().map(|set| set.name.clone());
        let mut sets = dock.sets;
        let (shown, target) = {
            let sets = sets.peek();
            let shown = sets.active;
            let target = wanted.and_then(|name| sets.sets.iter().find(|set| set.name == name).map(|set| set.id));
            (shown, target)
        };
        let Some(target) = target else {
            return;
        };
        if shown == Some(target) {
            return;
        }
        let class = *dock.class.peek();
        let mut sets = sets.write();
        sets.save(class);
        sets.recall(target);
    }

    /// Draw the window in the theme the workspace names, when it isn't
    /// already. A pack that can't be read leaves the look as it was, and
    /// the window's line says why.
    fn follow_theme(&self) {
        let wanted = self.platform.studio.borrow().workspace().theme.clone();
        let mut look = self.look;
        let (pack, name) = match &wanted {
            Some(choice) => (choice.pack.as_str(), choice.theme.as_deref()),
            None => ("fts", None),
        };
        {
            let shown = look.peek();
            if shown.pack == pack && name.is_none_or(|name| shown.name == name) {
                return;
            }
        }
        match theme::Look::find(self.platform.themes.as_deref(), pack, name) {
            Ok(next) => {
                tracing::info!(pack, theme = %next.name, "the window's theme");
                look.set(next);
            }
            Err(why) => {
                tracing::info!(pack, refusal = %why, "a theme that can't be shown");
                let mut refused = self.refused;
                refused.set(Some(format!("the theme: {why}")));
            }
        }
    }

    /// Live reload: when a file the look is drawn from changed (an edit
    /// to a pack's `.frame` file, one added or taken away), the window is
    /// drawn in the pack as it is now. A pack that no longer compiles
    /// leaves the last good look on screen, and the window's line says why.
    #[tracing::instrument(skip_all, name = "ui.follow_theme_files")]
    pub(crate) fn follow_theme_files(&self) {
        let shown = self.look.peek().clone();
        let Some((_, layers)) = &shown.source else { return };
        let key = format!("{}/{}", shown.pack, shown.name);
        let mut watched = self.theme_files.borrow_mut();
        match watched.as_mut() {
            Some((watching, watch)) if *watching == key => {
                if !watch.changed() {
                    return;
                }
            }
            // A new look: watch its files from how they are now.
            _ => {
                *watched = Some((key, theme::Watch::new(layers.clone())));
                return;
            }
        }
        drop(watched);
        match shown.reopen() {
            Some(Ok(next)) => {
                tracing::info!(pack = %next.pack, theme = %next.name, "the theme's files changed: redrawn in them");
                let mut look = self.look;
                look.set(std::sync::Arc::new(next));
                let mut refused = self.refused;
                refused.set(None);
            }
            Some(Err(why)) => {
                tracing::info!(refusal = %why, "the theme's files changed and don't compile: the last good one stays");
                let mut refused = self.refused;
                refused.set(Some(format!("the theme: {why}")));
            }
            None => {}
        }
    }

    /// The window's dock, once it's built.
    pub fn dock(&self) -> Option<Dock> {
        self.dock.get()
    }

    /// The window's dock for a render: [`Screen::dock`], the reader drawn
    /// again when a dock is attached (one built after it first rendered,
    /// or a new one after a remount). A handler asks [`Screen::dock`] when
    /// it runs instead of keeping this one: a dock kept from an earlier
    /// render may be gone (#1402).
    pub fn shown_dock(&self) -> Option<Dock> {
        let _ = (self.docked)();
        self.dock.get()
    }

    /// The taskbar follows the front float while it shows an effect.
    pub(crate) fn front_effect_title(&self) -> Option<String> {
        let dock = self.shown_dock()?;
        let sets = dock.sets.read();
        let space = sets.shown((dock.class)())?;
        let panel = space.floats.last()?.root.stacks().first()?.active_tab()?;
        effect_title(self.project, space.panel(panel)?)
    }

    /// The screenset this window shows now, by name.
    pub fn screenset(&self) -> Option<String> {
        let dock = self.dock.get()?;
        let sets = dock.sets.peek();
        sets.active_set().map(|set| set.name.clone())
    }

    /// [`Screen::screenset`], read so that whoever reads it in a render is
    /// drawn again when it changes (use it in a memo: the dock's sets
    /// change for more than which is active).
    pub fn screenset_read(&self) -> Option<String> {
        let dock = self.dock.get()?;
        let sets = dock.sets.read();
        sets.active_set().map(|set| set.name.clone())
    }

    pub(crate) fn now(&self) -> f64 {
        (self.platform.now_ms)()
    }

    pub fn studio(&self) -> &Rc<RefCell<Studio>> {
        &self.platform.studio
    }

    pub(crate) fn visible_items(&self) -> Rc<item_views::View> {
        self.item_views.of(&self.project.read().items)
    }

    /// After anything that may have changed the Studio: update what's
    /// drawn from it, and only the parts that really changed.
    #[tracing::instrument(skip_all, name = "ui.redraw")]
    pub fn redraw(&self) {
        let now = (self.platform.now_ms)();
        // Everyone's presence looked at again only when some arrived since,
        // or a second on (someone going idle): copying the session and
        // making everyone again was a frame's work at 240 frames a second.
        let heard = self.platform.studio.borrow().heard();
        let people_due = self.fakes.is_some()
            || self
                .people_looked
                .get()
                .is_none_or(|(at, was)| was != heard || now - at >= PEOPLE_EVERY_MS);
        if people_due {
            self.people_looked.set(Some((now, heard)));
        }
        let (project, timeline, others, everyone, me, session) = {
            let studio = self.platform.studio.borrow();
            let session = people_due.then(|| studio.session());
            let author = studio.who().author;
            // The project taken again only when its version moved, or the
            // last taken was a read behind it (made on the reader's thread:
            // taken once it's made, never waited for).
            let version = studio.version();
            let changed = self.project_version.borrow().as_ref() != Some(&version) || self.project_behind.get();
            let busy = self.working.get() != 0 || std::sync::Arc::strong_count(&self.agents_at_work.borrow()) > 1;
            if !busy {
                self.choices.settled(&studio, &version);
            }
            let showing = self.presentation.borrow_mut().show(busy.then(|| studio.step_view()).flatten());
            let latest = if let Some((view, fresh)) = showing {
                self.project_behind.set(true);
                fresh.then(|| {
                    tracing::debug!(target: "studio::edits", phase = "step shown", "edit");
                    if let Some(apart) = studio.apart() {
                        self.listening.get_or_init(Auditions::start).send(apart.clone(), view.clone());
                        if let Some(pair) = studio.step_view()
                            && pair.after.items.changed_since(&pair.before.items).len() >= 1000
                        {
                            self.choices.shown(apart, version.clone(), view.clone(), &pair);
                        }
                    }
                    (*view).clone()
                })
            } else if changed {
                *self.project_version.borrow_mut() = Some(version);
                let latest = studio.latest();
                // Said once for each undo: a later edit of somebody else's
                // doesn't bring back what was read. The song forgets it with
                // the next edit, the window's own upkeep too; the line stays
                // until it's read, or something else is asked for.
                let theirs = studio.kept_theirs().map(|theirs| (studio.steps().len(), theirs));
                if *self.kept_said.borrow() != theirs {
                    if let Some((_, theirs)) = &theirs {
                        let mut kept = self.kept;
                        kept.set(Some(theirs.clone()));
                    }
                    *self.kept_said.borrow_mut() = theirs;
                }
                if let Some(replaced) = studio.take_replaced() {
                    let mut kept = self.kept;
                    kept.set(Some(replaced));
                }
                self.project_behind.set(!latest.current);
                // A large import may complete between receive calls. Mark the
                // first refresh with its new version even in that case.
                if latest.current {
                    tracing::debug!(target: "studio::edits", phase = "project current", "edit");
                }
                self.presentation.borrow_mut().accept_read(latest.current).then_some(latest.project)
            } else {
                None
            };
            (
                latest,
                studio.timeline().clone(),
                session.as_ref().map(|_| drawn(&studio.others())),
                session
                    .as_ref()
                    .map(|session| people::others(session, author, now, &mut self.seen.borrow_mut())),
                session.as_ref().map(|session| people::me(session, author)),
                session,
            )
        };
        if let Some(session) = &session {
            crate::players::sit(self, session);
        }
        if let (Some(mut everyone), Some(me)) = (everyone, me) {
            // And the made-up people, as they last moved.
            if let Some(fakes) = &self.fakes {
                everyone.extend(fakes.borrow().people.iter().cloned());
            }
            let (mut people_signal, mut me_signal) = (self.people, self.me);
            if *people_signal.peek() != everyone {
                people_signal.set(everyone);
            }
            if *me_signal.peek() != me {
                me_signal.set(me);
            }
        }
        let (mut project_signal, mut timeline_signal, mut others_signal) = (self.project, self.timeline, self.others);
        // Taken again: set unless it's the same read (its items one list,
        // so the comparison doesn't walk them).
        if let Some(project) = project
            && !project.same_as(&project_signal.peek())
        {
            if !project.items.shares(&project_signal.peek().items) {
                self.has_video.set(self.item_views.of(&project.items).video());
            }
            let effects_changed = project.effects != project_signal.peek().effects;
            let previous = project_signal.replace(project);
            let song = self.studio().borrow().song();
            if effects_changed || self.insert_song.get() != song {
                self.follow_insert_windows(&previous, song);
            }
        }
        if *timeline_signal.peek() != timeline {
            timeline_signal.set(timeline);
        }
        let midi = {
            let studio = self.platform.studio.borrow();
            (studio.midi_selection().clone(), studio.midi_view().clone())
        };
        let mut midi_signal = self.midi_shown;
        if *midi_signal.peek() != midi {
            midi_signal.set(midi);
        }
        let mode = self.platform.studio.borrow().workspace().mode;
        let mut mode_signal = self.mode;
        if *mode_signal.peek() != mode {
            mode_signal.set(mode);
        }
        if let Some(others) = others
            && *others_signal.peek() != others
        {
            others_signal.set(others);
        }
    }

    /// `run` with what it runs said to come from `source` (each action's
    /// `action.run` span); what it ran from before, after.
    pub fn from<R>(&self, source: crate::studio::Source, run: impl FnOnce() -> R) -> R {
        let was = self.platform.studio.borrow().source.replace(source);
        let out = run();
        self.platform.studio.borrow().source.set(was);
        out
    }

    /// Run one named action, as this window's person: the one way any
    /// panel changes anything. A refusal is shown on the window's line.
    pub fn run_action(&self, action: Action) {
        let _noting = self.macros.note(self, || vec![action.clone()]);
        if needs_written_song(&action) && self.history_wait(wait_for_disk(&action)) != Ok(false) {
            let screen = self.clone();
            // The list or menu it was picked in may be gone by then.
            dioxus::core::spawn_forever(async move {
                if screen.await_history(wait_for_disk(&action)).await {
                    screen.run_action(action);
                }
            });
            return;
        }
        // A command of the keymap's (a menu, a deferred list): as its key runs it.
        if let Action::Command(command) = action {
            return self.run_command(command);
        }
        // What this window can't show is said in its own words, not as a
        // call's bad arguments (that wording is for a caller outside).
        if let Some(why) = self.not_shown_here(&action) {
            let mut refused = self.refused;
            refused.set(Some(why));
            return;
        }
        // The last refusal is over; one the action says itself on the way (a
        // theme that couldn't be found, drawn as it was) stays, though it's
        // word for word the same. The view moved answers nothing: the window
        // moves it by itself too (fitted to the song, a page turned).
        if !moves_the_view(&action) {
            self.unrefuse();
        }
        let output = matches!(&action, Action::AudioOutput(_));
        let done = self.run_request(action);
        if output
            && done.is_ok()
            && let Some(hub) = &self.platform.hub
        {
            let mut monitor = self.monitor;
            monitor.set(hub.borrow().engine().device_settings().output.monitor);
        }
        let mut refused = self.refused;
        match done {
            Err(actions::Refusal::Recording(recording::RecordingError::LowSpace { seconds })) => {
                let mut ask = self.low_space;
                ask.set(Some(seconds));
            }
            // A person's first save of an imported song: asked where.
            Err(actions::Refusal::ProjectFile(project_file::ProjectFileError::Untitled)) => self.choose_first_save(),
            Ok(_) => {}
            Err(why) => {
                tracing::info!(refusal = %why, "refused");
                refused.set(Some(self.words(&why)));
            }
        }
    }

    /// `run`, and the refusal it said on the window's line, for the control
    /// that asked: it shows what's there again.
    pub(crate) fn answered(&self, run: impl FnOnce(&Self)) -> Result<(), String> {
        self.unrefuse();
        run(self);
        self.refused.peek().clone().map_or(Ok(()), Err)
    }

    /// `why`, with the names of who is meant.
    fn words(&self, why: &actions::Refusal) -> String {
        self.platform.studio.borrow().in_words(why)
    }

    /// Nothing refused now.
    pub(crate) fn unrefuse(&self) {
        let (mut refused, mut kept) = (self.refused, self.kept);
        if kept.peek().is_some() {
            kept.set(None);
        }
        if refused.peek().is_some() {
            refused.set(None);
        }
    }

    /// How many edits the engine is still working out for this window, and
    /// the last thing refused: what a caller outside waits on
    /// (`crate::control`).
    pub(crate) fn still_working(&self) -> (usize, Option<String>) {
        let macros = usize::from(self.macros.running());
        (self.at_work() + macros, self.refused.peek().clone())
    }

    /// The edits alone, and what's left of a list run one a frame.
    pub(crate) fn at_work(&self) -> usize {
        self.follow_open_song();
        let long = self.long.peek().iter().filter(|each| each.asked.changes_the_song()).count();
        self.working.get() + self.agents() + long + self.deferred.borrow().len()
    }

    /// How many edits agents have worked out on this window's copy.
    fn agents(&self) -> usize {
        std::sync::Arc::strong_count(&self.agents_at_work.borrow()) - 1
    }

    /// A large undo uses the same worker path as the edit. Keep pending
    /// staging cancellation and refused concurrent edits on the window.
    pub(crate) fn socket_history(&self, action: &Action) -> Option<crate::studio::Apart> {
        if !matches!(action, Action::History(_)) || self.still_working().0 != 0 || !self.large_history() {
            return None;
        }
        let studio = self.platform.studio.borrow();
        studio.may(action.needs()).ok()?;
        let apart = studio.apart()?;
        if let Action::History(direction) = action
            && let Some(view) = studio.step_view()
        {
            // A single mixer control already runs in one window turn.
            // Its inverse can too. Handing it to the socket worker here
            // makes confirmation wait behind drawing the preview.
            if studio_engine::Engine::single_fader_step(&view, *direction) {
                return None;
            }
            self.presentation.borrow_mut().reverse(&view, *direction, 0);
        }
        self.hear(|| serde_json::to_value(action).unwrap_or_default());
        Some(apart)
    }

    fn large_history(&self) -> bool {
        let project = self.project.peek();
        project.items.all().len() >= 1000
            || project
                .editing
                .groups()
                .iter()
                .any(|group| group.events.len().saturating_mul(group.tracks.len()) >= 4096)
    }

    /// Edits asked for that aren't in the song yet, those that take [`long`]
    /// apart: they're stopped.
    pub(crate) fn edits_being_made(&self) -> bool {
        self.working.get() != 0
    }

    pub(crate) fn history_wait(&self, disk: bool) -> Result<bool, &'static str> {
        if self.choice_wait()? || self.nearly_done() {
            return Ok(true);
        }
        if disk && let Some(hub) = &self.platform.hub {
            let engine = hub.borrow().engine().clone();
            if engine.saving_for().is_some() {
                if self.unwritten.peek().is_some() {
                    return Err("The drive could not save the latest edit. Reconnect it or save a copy.");
                }
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn choice_wait(&self) -> Result<bool, &'static str> {
        if self.choices.waiting()? {
            return Ok(true);
        }
        let queue = self.engine_asks.borrow();
        queue
            .as_ref()
            .and_then(|queue| queue.lag.as_ref())
            .map_or(Ok(false), lag::Lag::waiting)
    }

    /// Wait off the event loop. A switched song cannot inherit a save
    /// destination or render settings meant for its predecessor.
    pub(crate) async fn await_history(&self, disk: bool) -> bool {
        let song = self.studio().borrow().song();
        let why = loop {
            if self.studio().borrow().song() != song {
                return false;
            }
            match self.history_wait(disk) {
                Ok(false) => return true,
                Ok(true) => futures_timer::Delay::new(std::time::Duration::from_millis(16)).await,
                Err(why) => break why,
            }
        };
        let mut refused = self.refused;
        refused.set(Some(why.into()));
        false
    }

    /// Wait off the event loop until this window's edits are made, those that
    /// take [`long`] aside: false when another song was opened meanwhile.
    pub(crate) async fn edits_done(&self) -> bool {
        let song = self.studio().borrow().song();
        while self.working.get() != 0 {
            futures_timer::Delay::new(std::time::Duration::from_millis(16)).await;
            if self.studio().borrow().song() != song {
                return false;
            }
        }
        true
    }

    fn progress(&self, now: f64) {
        let busy = self.still_working().0 != 0;
        let pending = self.choice_wait() == Ok(true);
        let (started, show) = work_progress(self.work_started.get(), busy || pending, now);
        let show = show.then_some(if pending { "Saving recent edits…" } else { "Working…" });
        self.work_started.set(started);
        if show != *self.show_work.peek() {
            let mut visible = self.show_work;
            visible.set(show);
        }
    }

    /// An agent's edit begins to be worked out on this window's copy: it's
    /// counted until what this answers is dropped.
    pub(crate) fn agent_at_work(&self) -> std::sync::Arc<()> {
        self.follow_open_song();
        self.agents_at_work.borrow().clone()
    }

    /// The agent `name` did `action` here: it's in the session, its cursor
    /// on what that worked on.
    pub(crate) fn agent_did(&self, name: &str, action: &Action) {
        let (me, cursor) = {
            let studio = self.platform.studio.borrow();
            (studio.who().author, studio.timeline().presence.edit_cursor)
        };
        let touched = crate::agents_here::touched(action, &self.project.peek());
        self.agents_here.borrow_mut().did(name, me, touched, cursor, self.now());
        self.say_agents();
    }

    /// The session told where the agents at work here are, when it's due.
    fn say_agents(&self) {
        if self.agents_here.borrow().is_empty() {
            return;
        }
        let studio = self.platform.studio.borrow();
        let said = self
            .agents_here
            .borrow_mut()
            .say(&studio.session(), studio.who().author, self.now());
        for (by, action) in said {
            if let Err(why) = studio.host().act(by, action) {
                tracing::debug!(%why, "an agent's place in the session");
            }
        }
    }

    /// The agents at work here, and those stopped, as the steps list them.
    pub(crate) fn agents_shown(&self) -> Vec<crate::steps::AgentShown> {
        let Some(control) = &self.platform.control else { return Vec::new() };
        let passes = control.inbox.passes();
        let mut names = self.agents_here.borrow().names();
        names.extend(passes.stopped());
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Vec::new();
        }
        let studio = self.platform.studio.borrow();
        let session = studio.session();
        let hue = |name: &str| session.hue_of(crate::agents_here::author_of(name, studio.who().author).person);
        names
            .into_iter()
            .map(|name| crate::steps::AgentShown {
                hue: hue(&name),
                stopped: passes.is_stopped(&name),
                name,
            })
            .collect()
    }

    /// A person here stops the agent `name`, or lets it go on.
    pub(crate) fn stop_agent(&self, name: &str, stop: bool) {
        let Some(control) = &self.platform.control else { return };
        if stop {
            control.inbox.passes().stop(name);
        } else {
            control.inbox.passes().let_in(name);
        }
    }

    /// Another song opened in this window: what was asked for the last one
    /// is waited for no more, and its answers are dropped as they come.
    fn follow_open_song(&self) {
        let song = self.platform.studio.borrow().song();
        if self.asked_on.replace(song) == song {
            return;
        }
        *self.presentation.borrow_mut() = Presentation::default();
        self.choices.switched();
        self.song_views.borrow_mut().another_song();
        self.item_views.clear();
        self.riding.clone().set(Default::default());
        if let Some(queue) = self.engine_asks.borrow_mut().as_mut() {
            queue.lag = None;
        }
        self.mixer_scope.clone().set(None);
        self.mixer_layouts.clone().write().clear();
        self.send_faders.clone().set(None);
        self.insert_panel.clone().set(None);
        self.sound_path.clone().set(None);
        self.print_path.clone().set(None);
        self.level_preview.clone().set(None);
        self.comp_report.clone().set(None);
        self.versions.clone().set(false);
        self.master_history.clone().set(false);
        self.matched.clone().set(Default::default());
        self.alternates.clone().write().clear();
        let mut failure = self.status.save_error;
        failure.set(None);
        let mut saving = self.status.saving;
        self.saving_since.set(None);
        self.save_count.set(0);
        saving.set(false);
        self.stop_all();
        let mut pins = self.pinned_effects;
        pins.write().clear();
        self.effect_places.borrow_mut().clear();
        // Those open stay, on this song's effects: no hand has put them for
        // those yet.
        for window in self.effect_windows.borrow_mut().values_mut() {
            window.is_placed = false;
        }
        self.removed_windows.borrow_mut().clear();
        self.working.set(0);
        self.agents_at_work.take();
        let (mut busy, mut hearing) = (self.engine_busy, self.tuning_hearing);
        busy.set(0);
        hearing.set(0);
        self.clean_up_wanted.take();
        self.clean_up.forget_song();
        self.no_hit_wanted.take();
        self.no_hit_asked.take();
        let mut heard = self.no_hit_said;
        heard.set(no_hit_view::Said::default());
        let mut mix = self.mix_check_said;
        mix.set(mix_check_view::Said::default());
        // Named by the last song's tracks: this one's have the same numbers.
        let next = {
            let shown = self.audio_shown.peek();
            let mut next = shown.clone();
            (next.folder, next.quantise.groove) = (None, None);
            next.alone.clear();
            (next != *shown).then_some(next)
        };
        if let Some(next) = next {
            let mut shown = self.audio_shown;
            shown.set(next);
        }
    }

    /// Why `action` waits for an edit made in a moment: an undo would take
    /// back the step before it, a save or an export leave it out. For what
    /// takes [`long`] nothing waits, nor does a person for an agent's.
    fn waits(&self, action: &Action) -> Result<(), actions::Refusal> {
        use project_file::ProjectFileAction as File;
        let after_it = match action {
            Action::History(_) | Action::ProjectExport(_) => true,
            Action::ProjectFile(file) => !matches!(file, File::PruneCheckpoints { .. }),
            Action::AudioEditor(key) => key.edits(),
            _ => false,
        };
        self.follow_open_song();
        let agent = crate::steps::By::of(self.platform.studio.borrow().source.get()) == crate::steps::By::Agent;
        let lands = matches!(action, Action::History(_)) && self.one_lands();
        if !after_it || self.working.get() == 0 && !lands && !(agent && self.agents() != 0) {
            return Ok(());
        }
        Err(actions::Refusal::Action(actions::ActionError::BadArguments {
            name: action.name().to_string(),
            why: "an edit is still being worked out: try again when it's done".into(),
        }))
    }

    /// A key of the audio editor's, run by name: whether it did anything,
    /// for one that edits.
    fn run_audio_key(&self, key: audio_editor::AudioKey) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let asked = self.audio_asked.get();
        self.unrefuse();
        if !self.audio_remote.key(key) {
            return Err(actions::Refusal::AudioEditor(audio_editor::AudioEditorError::NotShown));
        }
        let did = self.audio_asked.get() != asked;
        Ok(key.edits().then(|| serde_json::json!({ "did": did })))
    }

    /// What the audio editor shows, changed by name: of one that's shown,
    /// on tracks there are.
    fn run_audio_view(&self, asked: &audio_editor::AudioEditorAction) -> Result<(), actions::Refusal> {
        use audio_editor::AudioEditorAction as Asked;
        // A folder opened is what shows it.
        if !self.audio_remote.shown() && !matches!(asked, Asked::OpenFolder { .. }) {
            return Err(actions::Refusal::AudioEditor(audio_editor::AudioEditorError::NotShown));
        }
        let track = match asked {
            Asked::OpenFolder { folder } => *folder,
            Asked::SetTrackAlone { track, .. } => Some(*track),
            _ => None,
        };
        if let Some(track) = track
            && self.project.peek().tracks.get(track).is_none()
        {
            return Err(actions::Refusal::Action(actions::ActionError::BadArguments {
                name: Action::AudioEditorView(*asked).name().to_string(),
                why: format!("there's no track {}", track.0),
            }));
        }
        // Read and let go of first: the signal can't be set while it's read.
        let next = self.audio_shown.peek().apply(asked).map_err(actions::Refusal::AudioEditor)?;
        let mut shown = self.audio_shown;
        shown.set(next);
        Ok(())
    }

    fn send_save(&self, apart: &crate::studio::Apart, action: Action, reply: Option<SaveReply>) {
        let asked = if matches!(
            &action,
            Action::ProjectFile(project_file::ProjectFileAction::SaveSession { to: None })
        ) {
            AskedFor::Save(reply)
        } else {
            AskedFor::SaveAs(reply)
        };
        self.send_asks(apart, vec![(action, asked)]);
    }

    pub(crate) fn slow_save(&self) -> bool {
        self.saving_since.get().is_some_and(|started| started.elapsed().as_secs() >= 3)
    }

    /// Accept a save on this frame. Only its requester waits for the durable write.
    pub(crate) fn socket_save(&self, action: Action, reply: SaveReply) -> Result<(), actions::Refusal> {
        self.waits(&action)?;
        self.hear(|| serde_json::to_value(&action).unwrap_or_default());
        if let Some(apart) = self.platform.studio.borrow().apart() {
            self.send_save(&apart, action, Some(reply));
        } else {
            return Err(actions::Refusal::Action(actions::ActionError::NotServed {
                name: action.name().to_string(),
            }));
        }
        Ok(())
    }

    /// The song at `path` opened for an agent or a script, as a press on
    /// Open does it: its folder held, read on a thread of its own while the
    /// window goes on. Told once it's open, or why it isn't.
    pub(crate) fn socket_open(&self, path: &str) -> Result<std::sync::mpsc::Receiver<Result<(), String>>, project_file::ProjectFileError> {
        let not_yet = |why: String| project_file::ProjectFileError::NotYet { why };
        let action = Action::ProjectFile(project_file::ProjectFileAction::OpenSession {
            name: None,
            path: Some(path.to_owned()),
        });
        self.waits(&action).map_err(|why| not_yet(why.to_string()))?;
        self.hear(|| serde_json::to_value(&action).unwrap_or_default());
        let (Some(places), Some(hub)) = (&self.platform.home, &self.platform.hub) else {
            return Err(not_yet("this window has no Home to open it from".into()));
        };
        let mut hub = hub.borrow_mut();
        hub.engine().may_open(path)?;
        crate::launcher::open_project(&mut hub, places, std::path::Path::new(path), self.now()).map_err(not_yet)?;
        let opened = hub.when_opened();
        drop(hub);
        // Shown, not left behind Home. (A phone's Home goes to the song's pages.)
        if !cfg!(feature = "phone") && self.screenset().as_deref() == Some(crate::launcher::LAUNCHER) {
            crate::launcher::recall(self, crate::launcher::PROJECT);
        }
        Ok(opened)
    }

    /// Run one named action as this window's person and say what it
    /// answered: what a press does ([`Screen::run_action`]), and what a
    /// request from outside the process runs (`crate::control`).
    pub fn run_request(&self, action: Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let edit = crate::meter::EditTime::begin(&action);
        self.timed_request(action, edit)
    }

    pub(crate) fn timed_request(
        &self,
        action: Action,
        edit: Option<crate::meter::EditTime>,
    ) -> Result<Option<serde_json::Value>, actions::Refusal> {
        if let Some(edit) = edit {
            edit.mark("command");
        }
        // A command of the keymap's: run as its key runs it.
        if let Action::Command(command) = action {
            self.run_command(command);
            return Ok(None);
        }
        // A render over the time selection: this window's (a selection is
        // the person's, and the engine rendering never holds one).
        let action = match action {
            Action::Listen(listen) => {
                let selection = self.platform.studio.borrow().timeline().presence.time_selection;
                Action::Listen(listen.with_time_selection(selection.map(|range| (range.start, range.end))))
            }
            other => other,
        };
        self.hear(|| serde_json::to_value(&action).unwrap_or_else(|_| serde_json::json!(action.name().to_string())));
        if matches!(action, Action::History(project::HistoryAction::Undo)) {
            self.follow_open_song();
            if self.undo_takes_back_a_ride() {
                return Ok(None);
            }
            if self.working.get() == 0 && self.undo_stops_the_last() {
                return Ok(None);
            }
        }
        // A reversal of an already validated edit can join its writer
        // even before the first change has finished encoding.
        if let Action::History(direction) = &action
            && matches!(
                self.platform.studio.borrow().source.get(),
                crate::studio::Source::Key | crate::studio::Source::Menu | crate::studio::Source::Window
            )
            && !self.one_lands()
            && self.agents() == 0
            && let Some((apart, view)) = {
                let studio = self.platform.studio.borrow();
                studio.apart().zip(studio.step_view())
            }
            && { self.presentation.borrow_mut().reverse(&view, *direction, self.working.get()) }
        {
            self.platform.studio.borrow().host().begin_reversal();
            let request = Reversal::new(&view, *direction);
            self.send_asks(&apart, vec![(action, AskedFor::Reverse(request))]);
            // Read the requested side in this input turn. The player worker
            // and the arrangement can start before the next display tick.
            self.redraw();
            return Ok(None);
        }
        self.waits(&action)?;
        // Its file was written over by something else: which one is wanted
        // is asked before it's written over again.
        if matches!(
            action,
            Action::ProjectFile(project_file::ProjectFileAction::SaveSession { to: None })
        ) && matches!(
            self.platform.studio.borrow().source.get(),
            crate::studio::Source::Key | crate::studio::Source::Menu | crate::studio::Source::Window
        ) && self.status.came_back.asks_before_saving()
        {
            return Ok(None);
        }
        // Saving a named song includes encoding the whole arrangement and
        // syncing it to disk. Explicit destinations also run on the writer.
        if matches!(action, Action::ProjectFile(project_file::ProjectFileAction::SaveSession { .. }))
            && matches!(
                self.platform.studio.borrow().source.get(),
                crate::studio::Source::Key | crate::studio::Source::Menu | crate::studio::Source::Window
            )
            && (self.song_file().0.is_some()
                || matches!(
                    &action,
                    Action::ProjectFile(project_file::ProjectFileAction::SaveSession { to: Some(_) })
                ))
            && let Some(apart) = self.platform.studio.borrow().apart()
        {
            self.send_save(&apart, action, None);
            return Ok(None);
        }
        // Gone back to a whole song, its text read and compared.
        if matches!(action, Action::ProjectHistory(history::HistoryAction::RestoreHistory { .. }))
            && matches!(
                self.platform.studio.borrow().source.get(),
                crate::studio::Source::Key | crate::studio::Source::Menu | crate::studio::Source::Window
            )
            && let Some(apart) = self.platform.studio.borrow().apart()
        {
            self.send_asks(&apart, vec![(action, AskedFor::Done)]);
            return Ok(None);
        }
        // A kit or section can change thousands of items in one step.
        if matches!(action, Action::History(_))
            && matches!(
                self.platform.studio.borrow().source.get(),
                crate::studio::Source::Key | crate::studio::Source::Menu | crate::studio::Source::Window
            )
            && self.large_history()
            && let Some(apart) = self.platform.studio.borrow().apart()
        {
            self.send_asks(&apart, vec![(action, AskedFor::Done)]);
            return Ok(None);
        }
        if let Some(why) = self.not_shown_here(&action) {
            return Err(actions::Refusal::Action(actions::ActionError::BadArguments {
                name: action.name().to_string(),
                why,
            }));
        }
        if let Action::Macros(asked) = &action {
            return crate::macros::execute(self, asked);
        }
        // The keymap as it stands: this window's to answer.
        if let Action::KeyBindings(asked) = &action
            && let Some(answer) = crate::keys::read(&self.keys.borrow(), &self.mouse_rows(), &self.your_tool_ids.borrow(), asked)
        {
            return Ok(Some(answer));
        }
        // The chart shown's: its selection and input modes.
        if let Action::ChartView(asked) = &action {
            let source = self.platform.studio.borrow().source.get();
            let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
            return self.chart_keys.run(*asked).map(|()| None).map_err(|why| {
                actions::Refusal::Action(actions::ActionError::BadArguments {
                    name: action.name().to_string(),
                    why,
                })
            });
        }
        // The audio editor's: the one shown does what the key does, and this
        // window holds what it shows.
        if let Action::AudioEditor(_) | Action::AudioEditorView(_) = &action {
            let source = self.platform.studio.borrow().source.get();
            let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
            return match &action {
                Action::AudioEditor(key) => self.run_audio_key(*key),
                Action::AudioEditorView(asked) => self.run_audio_view(asked).map(|()| None),
                _ => Ok(None),
            };
        }
        // A tool armed in the arrangement (a held `z`): its tool host's.
        if let Action::Arrangement(timeline::ArrangementAction::ArmTool { tool }) = &action {
            let source = self.platform.studio.borrow().source.get();
            let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
            // Its key held or let go of with no arrangement to arm it in (the
            // mixer shown meanwhile): nothing to say.
            if source == crate::studio::Source::Key && !self.agent_pointer.is_drawn() {
                return Ok(None);
            }
            return self.agent_pointer.arm(tool).map(|()| None).map_err(|why| {
                actions::Refusal::Action(actions::ActionError::BadArguments {
                    name: action.name().to_string(),
                    why,
                })
            });
        }
        // Where the mixer's strips are scrolled: the mixer shown.
        if let Action::MixerView(asked) = &action {
            let source = self.platform.studio.borrow().source.get();
            let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
            if let mixer::MixerViewAction::PrintPath { track, operation } = *asked {
                return crate::prints::execute(self, track, operation).map_err(|why| {
                    actions::Refusal::Action(actions::ActionError::BadArguments {
                        name: action.name().to_string(),
                        why,
                    })
                });
            }
            if let mixer::MixerViewAction::MixVersions { operation, id } = *asked {
                return crate::versions::execute(self, operation, id).map_err(|why| {
                    actions::Refusal::Action(actions::ActionError::BadArguments {
                        name: action.name().to_string(),
                        why,
                    })
                });
            }
            if let mixer::MixerViewAction::CompareInserts { track, operation } = *asked {
                return crate::insert_compare::execute(self, track, operation).map_err(|why| {
                    actions::Refusal::Action(actions::ActionError::BadArguments {
                        name: action.name().to_string(),
                        why,
                    })
                });
            }
            if let mixer::MixerViewAction::ShowOnly { track, vca } = *asked {
                if let Some(id) = track
                    && self.project.peek().tracks.get(id).is_none()
                {
                    return Err(actions::Refusal::Action(actions::ActionError::BadArguments {
                        name: action.name().to_string(),
                        why: "No such track".into(),
                    }));
                }
                self.mixer_scope.clone().set(track.map(|id| (id, vca)));
                let _ = self.mixer_remote.scroll(mixer::MixerViewAction::ScrollMixerTo { x: 0. });
                return Ok(None);
            }
            if *asked == mixer::MixerViewAction::ResetLoudness {
                if let Some(meters) = &self.meters {
                    meters.measure_master_afresh();
                }
                return Ok(None);
            }
            return self.mixer_remote.scroll(*asked).map(|()| None).map_err(|why| {
                actions::Refusal::Action(actions::ActionError::BadArguments {
                    name: action.name().to_string(),
                    why,
                })
            });
        }
        // The 3D stage's camera: the viewer keys were last pressed in.
        if let Action::StageCamera(asked) = &action {
            let source = self.platform.studio.borrow().source.get();
            let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
            return crate::stage_pane::camera(self.stage_keyed.get(), *asked)
                .map(|()| None)
                .map_err(|why| {
                    actions::Refusal::Action(actions::ActionError::BadArguments {
                        name: action.name().to_string(),
                        why,
                    })
                });
        }
        // A setlist's: the hub's, which loads the song in the engine and
        // has every window follow it.
        if let Action::Perform(perform) = action {
            return self.try_perform(perform).map(|()| None);
        }
        // The 3D stage's viewer started again: this process's, as Restart does.
        if let Action::Workspace(workspace::WorkspaceAction::RestartStage3d) = &action {
            return crate::stage_pane::restart().map(|()| None).map_err(|why| {
                actions::Refusal::Action(actions::ActionError::BadArguments {
                    name: action.name().to_string(),
                    why,
                })
            });
        }
        // A panel shown or hidden: this window's layout, not the workspace's.
        if let Action::Dock(workspace::DockAction::TogglePanelKind { kind }) = &action {
            let source = self.platform.studio.borrow().source.get();
            let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
            return self.toggle_panel(kind).map(|()| None).map_err(|why| {
                actions::Refusal::Action(actions::ActionError::BadArguments {
                    name: action.name().to_string(),
                    why,
                })
            });
        }
        // A divider, a stack's tabs, a panel shown: this window's layout.
        if let Action::Dock(dock) = &action {
            return self.run_dock(dock).map(|()| None);
        }
        // A named match uses the panel's cancellable measurement. The
        // controls change only when this window receives the answer.
        if let Action::GainStaging(gain_staging::GainStagingAction::MatchLoudness(wanted)) = &action
            && !wanted.dry_run
        {
            self.platform.studio.borrow().may(action.needs())?;
            self.stage_gains(wanted.clone());
            return Ok(None);
        }
        // An edit the engine works out (from a key, a menu): off this
        // thread, then this window's own step. A refusal is said when it's
        // known.
        if (matches!(&action, Action::Edit(_) | Action::Arrange(_) | Action::EffectSettings(_)) || self.bulk_edit(&action))
            && let Some(apart) = self.platform.studio.borrow().apart()
        {
            self.platform.studio.borrow().may(action.needs())?;
            let asked = AskedFor::step_of(&action);
            self.send_asks(&apart, vec![(action, asked)]);
            return Ok(None);
        }
        // An edge's thickness or how much of it shows: the workspace's,
        // and the dock on show follows it.
        let edge = match &action {
            Action::Workspace(asked) => crate::dock_actions::edge(asked),
            _ => None,
        };
        let arranging = match &action {
            Action::Workspace(workspace::WorkspaceAction::SetArranging { on }) => Some(*on),
            _ => None,
        };
        let workspace = matches!(action, Action::Workspace(_));
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        if let Some(edit) = edit {
            edit.mark("execute");
        }
        let here = self.platform.studio.borrow_mut().execute_timed(
            edit,
            Request {
                by,
                action: action.clone(),
            },
            now,
        );
        if let Some(edit) = edit {
            edit.mark("executed");
        }
        let done = match here {
            // Not this window's copy's to do (saving the session, a render, a
            // device's setting): the engine's, as a request from outside goes.
            Err(actions::Refusal::Action(actions::ActionError::NotServed { .. })) if !action.is_document_edit() => {
                self.run_on_engine(action)
            }
            done => done,
        };
        if let (Ok(_), Some(edge), Some(dock)) = (&done, edge, self.dock.get()) {
            // An edge is always there to size or show: nothing to refuse.
            let _ = apply_to_dock(dock, edge);
        }
        // Arranging is the dock's to draw (off in a window whose layouts
        // change by screenset: then it stays off).
        if let (Ok(_), Some(on), Some(dock)) = (&done, arranging, self.dock.get()) {
            dock.set_arrange(on);
        }
        if workspace {
            self.follow_workspace();
            self.follow_theme();
        }
        if let Some(edit) = edit {
            edit.mark("view model");
        }
        self.redraw_after_edit(edit.filter(|_| done.is_ok()));
        done
    }

    pub(crate) fn redraw_after_edit(&self, edit: Option<crate::meter::EditTime>) {
        self.redraw();
        if let Some(edit) = edit {
            edit.mark("refreshed");
            if self.platform.presents {
                self.meter.borrow_mut().edited(edit);
            }
        }
    }

    /// A panel of `kind` shown in this window, or hidden. Hidden, the
    /// panels beside it take its room; shown again in the same screenset
    /// (and form class), it's where it was, and what was closed or moved
    /// meanwhile stays so. Anywhere else it opens where its kind lives.
    /// Where it's all the middle holds (the mixer in Mix), hiding it shows
    /// the arrangement, the Session screenset's, and never an empty window.
    pub fn toggle_panel(&self, kind: &str) -> Result<(), String> {
        crate::own_windows::press(self, kind, || self.toggle_docked(kind))
    }

    /// The panels in this window as they are now.
    pub(crate) fn dockspace(&self) -> Option<Dockspace> {
        self.dock.get().map(|dock| dock.space())
    }

    /// [`Screen::toggle_panel`] in this window alone.
    fn toggle_docked(&self, kind: &str) -> Result<(), String> {
        let Some(dock) = self.dock.get() else {
            return Err("the window's panels aren't built yet".to_owned());
        };
        // The song's chart, lyrics and clips, its notes and the comments: the
        // right side, each column's over one another when several show.
        if RIGHT_GROUP.contains(&kind) {
            dock.edit(|space| show_or_hide_stacked(space, kind));
            self.redraw();
            return Ok(());
        }
        // A panel of an edge's group (the Session's editor, FX and mixer
        // along the bottom, its inspector and browser at the left): that
        // edge opened on it, or shut when it's already showing it.
        if LEFT_GROUP.contains(&kind)
            && dock
                .space()
                .of_kind(LEFT_GROUP[0])
                .chain(dock.space().of_kind(LEFT_GROUP[1]))
                .any(|panel| {
                    matches!(
                        dock.space().locate(panel.id),
                        Some((dock_model::dockspace::AreaRef::Edge(Side::Left), _))
                    )
                })
        {
            self.beside.last(kind);
            // Put away, it's no slot's any more.
            if kind == LEFT_GROUP[0] && dock.shows(kind) {
                self.browse_into.clone().set(None);
            }
            dock.edit(|space| show_or_hide_beside(space, kind, self.beside.small.get()));
            self.redraw();
            return Ok(());
        }
        if dock
            .space()
            .of_kind(kind)
            .next()
            .is_some_and(|panel| matches!(dock.space().locate(panel.id), Some((dock_model::dockspace::AreaRef::Edge(_), _))))
        {
            dock.edit(|space| open_or_shut_in_its_group(space, kind));
            self.redraw();
            return Ok(());
        }
        let (set, class) = (dock.sets.peek().active, *dock.class.peek());
        let mut hidden = self.hidden.borrow_mut();
        if dock.shows(kind) {
            let layout = dock.space();
            dock.toggle_kind(kind);
            if layout.center.is_some() && dock.space().center.is_none() {
                dock.edit(|space| *space = layout);
                drop(hidden);
                crate::launcher::recall(self, crate::launcher::PROJECT);
                return Ok(());
            }
            hidden.retain(|each| each.kind != kind);
            hidden.push(Hidden {
                kind: kind.to_owned(),
                set,
                class,
                layout,
            });
        } else {
            let was = hidden
                .iter()
                .position(|each| each.kind == kind && each.set == set && each.class == class)
                .map(|at| hidden.remove(at).layout);
            let back = was.is_some_and(|was| dock.edit(|space| space.put_back(kind, &was)));
            if !back && !dock.toggle_kind(kind) {
                return Err(format!("this window has no {kind} to show"));
            }
        }
        drop(hidden);
        self.redraw();
        Ok(())
    }

    /// The browser shown, for something to go to `place`.
    pub(crate) fn browse(&self, place: mixer_view_model::placement::Place) {
        self.browse_into.clone().set(Some(place));
        self.browse_focus
            .clone()
            .set(Some(crate::browse::focus_for(&self.project.peek(), place)));
        if !self.touched.get() && self.dock.get().is_some_and(|dock| !dock.shows(key_bindings::command::BROWSER)) {
            let _ = self.toggle_panel(key_bindings::command::BROWSER);
        }
    }

    /// The window is a laptop's now, or isn't any more: the browser and the
    /// inspector took two fifths of one, so it shows one of them, the one
    /// opened last. The other comes back with the room.
    pub(crate) fn window_is(&self, small: bool) {
        if self.beside.small.replace(small) == small {
            return;
        }
        let Some(dock) = self.dock.get() else { return };
        let showing = beside(&dock.space());
        let made_room = self.beside.made_room.replace(small && showing == [true; 2]);
        let changes = match (small, showing) {
            (true, [true, true]) => LEFT_GROUP.into_iter().find(|kind| *kind != self.beside.last.get()),
            (false, [true, false]) if made_room => Some(LEFT_GROUP[1]),
            (false, [false, true]) if made_room => Some(LEFT_GROUP[0]),
            _ => None,
        };
        if let Some(kind) = changes {
            dock.edit(|space| show_or_hide_beside(space, kind, false));
            self.redraw();
        }
    }

    /// Close the whole panel when an edit takes its insert away. Redo
    /// restores the window with its remembered bounds, as well as the face.
    fn follow_insert_windows(&self, previous: &project::ProjectState, song: u64) {
        let Some(dock) = self.dock.get() else { return };
        let current = self.project.peek();
        let switching = self.insert_song.get() != song;
        let mut removed = self.removed_windows.borrow_mut();
        if switching {
            // follow_session starts with an empty copy. A missing insert
            // only means something once the new document has arrived.
            removed.clear();
            if self.project_behind.get()
                || current.tracks.is_empty()
                    && self
                        .platform
                        .hub
                        .as_ref()
                        .is_some_and(|hub| !hub.borrow().engine().is_at(&self.studio().borrow().version()))
            {
                return;
            }
            self.insert_song.set(song);
        }
        let mut reopen = Vec::new();
        removed.retain(|(id, kind)| {
            let Some((_, _, block)) = current.effects.block(*id) else {
                return true;
            };
            if block.kind == *kind {
                reopen.push(*id);
            }
            false
        });
        let space = dock.space();
        let mut close = Vec::new();
        for panel in space.of_kind(EFFECT) {
            if let Ok(id) = panel.state.parse::<u64>()
                && current.effects.block(id).is_none()
            {
                if !switching {
                    let Some((_, _, block)) = previous.effects.block(id) else {
                        continue;
                    };
                    removed.push((id, block.kind.clone()));
                }
                close.push(panel.id);
            }
        }
        drop(space);
        drop(removed);
        drop(current);
        for panel in close {
            dock.edit(|space| space.close(panel).ok());
        }
        for id in reopen {
            self.open_effect(effect_chains::BlockId(id), OpenedFrom::Strip);
        }
    }

    /// What was opened over the panels, put away: the mix snapshots, then
    /// the list of steps; false with neither.
    fn close_top_list(&self) -> bool {
        let mut steps = self.status.steps_open;
        if *self.versions.peek() {
            self.run_action(
                mixer::MixerViewAction::MixVersions {
                    operation: mixer::view::VersionOperation::Close,
                    id: None,
                }
                .into(),
            );
            return true;
        }
        if *steps.peek() {
            steps.set(false);
            return true;
        }
        false
    }

    /// The effect's window drawn over the others, closed; false with none.
    fn close_top_effect(&self) -> bool {
        let Some(dock) = self.dock.get() else { return false };
        let space = dock.space();
        let top = space
            .floats
            .iter()
            .rev()
            .flat_map(|float| float.root.stacks())
            .flat_map(|stack| stack.tabs.clone())
            .find(|panel| space.panel(*panel).is_some_and(|panel| panel.kind == EFFECT.into()));
        let Some(panel) = top else { return false };
        dock.edit(|space| space.close(panel).ok());
        self.redraw();
        true
    }

    /// The window of an effect listed beside the arrangement, or why it has
    /// none here.
    pub(crate) fn open_listed_effect(&self, block: effect_chains::BlockId) {
        let loaded = self.project.peek().effects.block(block.0).is_some_and(|(_, _, it)| !it.unloaded);
        if loaded && !self.unavailable_slots.peek().contains(&block.0) {
            self.open_effect(block, OpenedFrom::Elsewhere);
        } else {
            let mut refused = self.refused;
            refused.set(Some("This effect isn't loaded here. Its row in the mixer has what to do.".into()));
        }
    }

    /// What this person has open beside the arrangement, for the others: the
    /// effects whose windows are up, and the clip picked in the cue editor.
    pub(crate) fn say_open(&self) {
        let mut open: Vec<session::Open> = self.dock.get().map_or_else(Vec::new, |dock| {
            dock.space()
                .of_kind(EFFECT)
                .filter_map(|panel| panel.state.parse().ok())
                .map(|block| session::Open::Effect { block })
                .collect()
        });
        open.extend(self.picked_clip.get().map(|(item, clip)| session::Open::Clip { item, clip }));
        self.platform.studio.borrow_mut().show_open(open);
    }

    /// Everyone else's `what` they have open, each with who.
    pub(crate) fn opened_by_others<T: PartialEq + 'static>(
        &self,
        what: impl Fn(session::Open) -> Option<T> + 'static,
    ) -> Memo<Vec<(T, theme_widget::Here)>> {
        let screen = self.clone();
        use_memo(move || {
            let others = screen.others.read();
            if others.iter().all(|(_, presence)| presence.open.is_empty()) {
                return Vec::new();
            }
            let studio = screen.studio().borrow();
            let session = studio.session();
            let mut found = Vec::new();
            for (author, presence) in others.iter() {
                let Some(person) = session.person(author.person) else { continue };
                found.extend(presence.open.iter().filter_map(|open| what(*open)).map(|open| {
                    let here = theme_widget::Here {
                        name: person.name.clone(),
                        initials: timeline_view_model::people::initials(&person.name),
                        hue: session.hue_of(author.person),
                    };
                    (open, here)
                }));
            }
            found
        })
    }

    /// Where `owner`'s strip is among the panels; none when it's not in
    /// sight.
    fn strip_across(&self, owner: effect_chains::Owner) -> Option<StripAcross> {
        let (from, _, width, _) = self.mixer_remote.surface()?;
        let (start, wide) = self.panels_across.get().unwrap_or((0.0, (from + width) as f32));
        let (left, right) = match owner {
            effect_chains::Owner::Track(id) | effect_chains::Owner::Input(id) => {
                let geometry = self.mixer_geometry.borrow();
                let geometry = geometry.as_ref()?;
                let rect = geometry.get(&format!("strip:{}", mixer_view_model::guid_of(id.into())))?.rect;
                let x = rect.x - geometry.visible.x;
                (x < width && x + rect.w > 0.0).then_some((x.max(0.0), (x + rect.w).min(width)))?
            }
            // Its strip begins where the tracks' end.
            effect_chains::Owner::Master => (width, width),
            _ => return None,
        };
        let among = |x: f64| (from + x) as f32 - start;
        Some(StripAcross {
            left: among(left),
            right: among(right),
            end: among(width),
            wide,
        })
    }

    /// Effect `block`'s window: the one it has, brought to the front, or a
    /// new one, beside its strip when it's asked for there; a hosted
    /// plug-in's is its own editor.
    pub(crate) fn open_effect(&self, block: effect_chains::BlockId, from: OpenedFrom) {
        let hosted = self
            .project
            .peek()
            .effects
            .block(block.0)
            .is_some_and(|(_, _, block)| block.kind.processor().format != plugin_host::Format::BuiltIn);
        if hosted {
            self.run_action(Action::PluginQuery(plugin_host::PluginQuery::OpenEditor { slot: block.0 }));
            return;
        }
        let Some(dock) = self.dock.get() else { return };
        let state = block.0.to_string();
        let space = dock.space();
        let here = space.of_kind(EFFECT).find(|panel| panel.state == state).map(|panel| panel.id);
        if let Some(here) = here {
            dock.edit(|space| {
                if let Some(at) = space
                    .floats
                    .iter()
                    .position(|f| f.root.stacks().iter().any(|stack| stack.tabs.contains(&here)))
                {
                    let float = space.floats.remove(at);
                    space.floats.push(float);
                }
            });
            self.redraw();
            return;
        }
        // Reuse the unpinned float. Raising an existing window never
        // remounts its face or loses its A/B state.
        let pins = self.pinned_effects.peek();
        let replace = space
            .of_kind(EFFECT)
            .find(|p| {
                p.state.parse::<u64>().is_ok_and(|id| !pins.contains(&id))
                    && space.floats.iter().any(|f| f.root.stacks().iter().any(|s| s.tabs.contains(&p.id)))
            })
            .map(|p| p.id);
        drop(pins);
        if let Some(id) = replace {
            dock.edit(|space| space.close(id).ok());
        }
        let count = dock.space().of_kind(EFFECT).count();
        let by_hand = self.effect_places.borrow().get(&block.0).copied();
        let (strip, kind) = match self.project.peek().effects.block(block.0) {
            Some((owner, _, insert)) => (self.strip_across(owner), Some(insert.kind.clone())),
            None => (None, None),
        };
        let Some(panel) = dock.open(EFFECT) else { return };
        dock.set_state(panel, state);
        let stepped = 28.0 * (count % 6) as f32;
        // Clear of the list it was picked in, at the left.
        let left = dock.space().edges.get(Side::Left).clone();
        let listed = if left.root.is_some() && left.shown == dock_model::dockspace::Shown::Open {
            left.size + 12.0
        } else {
            0.0
        };
        dock.edit(|space| {
            let Some(float) = space
                .floats
                .iter()
                .find(|float| float.root.stacks().iter().any(|stack| stack.tabs.contains(&panel)))
                .map(|float| float.id)
            else {
                return;
            };
            let mut opened = OpenedOver {
                made: dock_model::dockspace::Rect {
                    x: EFFECT_MADE.x.max(listed) + stepped,
                    y: EFFECT_MADE.y + stepped,
                    ..EFFECT_MADE
                },
                window: self.main_window(),
                room: strip.map(StripAcross::room),
            };
            if let Some(strip) = strip {
                opened.made.x = beside_strip(opened.shows(opened.made, kind.as_ref()), strip, from);
            }
            let window = EffectWindow::opened(opened, by_hand, kind.as_ref());
            let bounds = window.applied;
            self.effect_windows.borrow_mut().insert(panel, window);
            // It was just found there.
            let _ = space.set_float_bounds(float, bounds);
        });
        self.redraw();
    }

    /// The main window, as wide and high as it is: nothing across while it
    /// hasn't said.
    fn main_window(&self) -> (f32, f32) {
        let (width, body) = self.size.get();
        (width, body + SHELL_TOP_BAR + STATUS_LINE)
    }

    /// Why `action` can't be done in this window: a screenset it has no
    /// layout for.
    fn not_shown_here(&self, action: &Action) -> Option<String> {
        let Action::Workspace(workspace::WorkspaceAction::RecallScreenset { screenset }) = action else {
            return None;
        };
        let studio = self.platform.studio.borrow();
        let set = studio.workspace().screenset(screenset)?;
        if holds(&set.name).is_some() {
            return None;
        }
        let what = NOT_HERE_YET
            .iter()
            .find(|(name, _)| *name == set.name)
            .map_or("its panels", |(_, what)| *what);
        Some(format!("the {} screenset isn't in this window yet ({what})", set.name))
    }

    /// Several named actions as one step (Delete's items, all at once).
    /// The record button: start recording the armed tracks, or stop (the
    /// takes in), as `recorder.toggle_recording`.
    pub fn toggle_recording(&self) {
        self.run_action(recording::RecorderAction::ToggleRecording.into());
        self.follow_transport();
    }

    /// A transport button pressed: what `presses::press` says it does to
    /// the song as it is now.
    pub fn press(&self, pressed: Press) {
        if matches!(pressed, Press::Back | Press::Forward) && self.rolls_over() {
            return;
        }
        let Shown { playing, looping, .. } = *self.transport.peek();
        // Loop on: it loops the time selection, else its range, else the
        // first four bars; never "no loop range".
        if pressed == Press::Loop && !looping {
            let (start, end) = {
                let studio = self.platform.studio.borrow();
                let state = studio.transport().state();
                let selection = studio.timeline().presence.time_selection.map(|range| (range.start, range.end));
                presses::loop_range(
                    selection,
                    studio.loop_range(),
                    state.bpm,
                    state.meter.numerator,
                    state.meter.denominator,
                )
            };
            self.run_actions(vec![
                TransportAction::SetLoopRange { start, end }.into(),
                TransportAction::SetLooping { on: true }.into(),
            ]);
            return;
        }
        let does = {
            let project = self.project.peek();
            let song = presses::Song {
                playing,
                looping,
                at: f64::from(*self.playhead.peek()),
                started: self.played_from.get(),
                sections: project.marks.regions(),
                end: project.end(),
            };
            presses::press(pressed, &song)
        };
        match does {
            presses::Does::Transport(action) => self.run_action(action.into()),
            presses::Does::ToggleRecording => self.toggle_recording(),
            presses::Does::ToggleArm => self.toggle_arm_selected(),
        }
    }

    /// Whether the set has gone on to its next song while the one before
    /// plays out: the playhead is in that one still, the sections shown are
    /// the next one's, which comes in by itself.
    pub fn rolls_over(&self) -> bool {
        let hub = self.platform.hub.as_ref();
        hub.is_some_and(|hub| hub.borrow().engine().heard_now().plays_out)
    }

    /// The transport bar's Arm: the tracks this person has selected armed,
    /// or disarmed if every one of them already is; one step.
    pub fn toggle_arm_selected(&self) {
        let (selected, project) = {
            let studio = self.platform.studio.borrow();
            (studio.timeline().presence.tracks.clone(), studio.project())
        };
        if selected.is_empty() {
            return;
        }
        let armed = !selected.iter().all(|track| project.mixer.strip(*track).armed);
        let actions = selected
            .into_iter()
            .filter_map(|id| {
                named(mixer_view_model::gang::action(
                    &project,
                    mixer::MixerAction::SetRecordArm { id, armed },
                    false,
                ))
            })
            .collect();
        self.run_actions(actions);
    }

    pub fn run_actions(&self, actions: Vec<Action>) {
        if actions.len() == 1 {
            return self.run_action(actions.into_iter().next().expect("one"));
        }
        let _noting = self.macros.note(self, || actions.clone());
        // A shut folder's clips are one launch: they wait for the same beat.
        let launches = actions.iter().map(|action| match action {
            Action::ClipLaunch(clip_grid::ClipLaunchAction::RecordClip { .. }) => None,
            Action::ClipLaunch(launch) => Some(*launch),
            _ => None,
        });
        if let Some(launches) = launches.collect::<Option<Vec<_>>>().filter(|all| !all.is_empty()) {
            for action in &actions {
                self.hear(|| serde_json::to_value(action).expect("our own values serialize"));
            }
            self.unrefuse();
            let done = self.platform.studio.borrow().launch_clips(&launches);
            if let Err(why) = done {
                let mut refused = self.refused;
                refused.set(Some(self.words(&why)));
            }
            return;
        }
        // Only project actions are one step together. Anything else runs one
        // a frame: a transport command is applied by the next audio block,
        // and the one after it is checked against what blocks have applied
        // (the loop range, then looping on over it). The project actions
        // leading the list are still one step, now (tracks deleted, then
        // let go of: one undo, not one track a frame).
        if actions.iter().any(|action| action.project().is_none()) {
            let leading = actions.iter().take_while(|action| action.project().is_some()).count();
            let mut actions = actions.into_iter();
            match leading {
                0 => {
                    if let Some(first) = actions.next() {
                        self.run_action(first);
                    }
                }
                _ => self.run_actions(actions.by_ref().take(leading).collect()),
            }
            self.deferred.borrow_mut().extend(actions);
            return;
        }
        for action in &actions {
            self.hear(|| serde_json::to_value(action).unwrap_or_else(|_| serde_json::json!(action.name().to_string())));
        }
        // Copying a track may add thousands of clips. Let the window
        // display the checked step while its document is still committing.
        if actions.len() >= 128
            && actions
                .iter()
                .any(|action| matches!(action, Action::Track(track::TrackAction::AddTrack { .. })))
            && let Some(apart) = self.platform.studio.borrow().apart()
        {
            let studio = self.platform.studio.borrow();
            for action in &actions {
                if let Err(why) = studio.may(action.needs()) {
                    let mut refused = self.refused;
                    refused.set(Some(self.words(&why)));
                    return;
                }
            }
            let actions = actions.into_iter().map(|action| studio.name_ports(action)).collect();
            drop(studio);
            return self.send_steps(&apart, vec![(actions, AskedFor::Done)]);
        }
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute_all(by, actions, now);
        if let Err(why) = done {
            let mut refused = self.refused;
            refused.set(Some(self.words(&why)));
        }
        self.redraw();
    }

    /// `edit` as one step known by `called`.
    fn run_called(&self, called: String, edit: Edit) {
        let studio = || self.platform.studio.borrow_mut();
        studio().known_by(Some(called));
        self.run(edit);
        studio().known_by(None);
    }

    // Keep single gestures on their immediate path. A whole list can
    // keep the document writer busy for several frames.
    fn bulk_edit(&self, action: &Action) -> bool {
        use automation::AutomationAction as A;
        use editing::EditingAction as E;
        match action {
            Action::Automation(A::WritePoints { points, .. } | A::PasteSpan { points, .. } | A::WriteAuthored { points, .. }) => {
                points.len() >= 128
            }
            Action::Automation(
                A::ThinPoints { id, .. }
                | A::SmoothSpan { id, .. }
                | A::CutSpan { id, .. }
                | A::ClearPoints { id, .. }
                | A::ClearAuthored { id, .. }
                | A::ClearEnvelope { id },
            ) => self.project.peek().automation.get(*id).is_some_and(|lane| lane.points.len() >= 128),
            Action::Editing(E::AddEditGroup { group }) => group.events.len() >= 128,
            Action::Editing(E::ReplaceFound { events, .. }) if events.len() >= 128 => true,
            Action::Editing(
                edit @ (E::RemoveEditGroup { .. }
                | E::RemoveEditEvents { .. }
                | E::ForgetEvents { .. }
                | E::RenameEvents { .. }
                | E::ReplaceFound { .. }),
            ) => self
                .project
                .peek()
                .editing
                .group(edit.group())
                .is_some_and(|group| group.events.len() >= 128),
            _ => false,
        }
    }

    fn hit_key(&self, chord: &key_bindings::Chord, repeat: bool) -> bool {
        use key_bindings::{Context, Keys, Lookup};
        let mut selection = self.hit_selection;
        if selection.peek().ids.is_empty() {
            return false;
        }
        let context = Context::Custom("hits".into());
        let action = {
            let keys = self.keys.borrow();
            let Lookup::Run(binding) = keys.lookup(&context, &Keys(vec![chord.clone()])) else {
                return false;
            };
            if binding.context != context {
                return false;
            }
            binding.run.name.clone()
        };
        let mut selected = selection.peek().clone();
        let mut quantize = self.hit_quantize;
        let project = self.platform.studio.borrow().project();
        if !selected
            .group
            .and_then(|id| project.editing.group(id))
            .is_some_and(|g| selected.ids.iter().all(|id| g.event(id).is_some()))
        {
            selection.set(Default::default());
            return false;
        }
        let step = matches!(action.as_str(), "audio_editor.next_hit" | "audio_editor.previous_hit");
        if repeat && !step {
            return true;
        }
        let edit = match action.as_str() {
            "audio_editor.quantise_bar" => {
                let open = quantize.peek().open;
                quantize.write().open = !open;
                None
            }
            "audio_editor.quantise" => selected.timing(&project, Some(*quantize.peek()), false),
            "edit.revert" => selected.timing(&project, None, false),
            "audio_editor.delete_hits" => selected.timing(&project, None, true),
            "audio_editor.next_hit" | "audio_editor.previous_hit" => selected.step(
                &timeline_view_model::hits::hit_marks(&project),
                action == "audio_editor.previous_hit",
            ),
            _ => return false,
        };
        if *selection.peek() != selected {
            selection.set(selected);
        }
        if let Some(edit) = edit {
            self.run(edit);
        }
        true
    }

    /// A key gone down in the window: its one owner of keys. Typing comes
    /// first (a field with focus takes every key); then the focused
    /// panel's tools (a key a panel used reaches here with `used`); then the
    /// profile in use, in the context of the panel the key went down in
    /// (the panel says so on the way, [`Screen::key_in`]; the window's own
    /// otherwise), with any sequence begun. True when the key was the
    /// profile's (the window shouldn't use it otherwise).
    pub fn key(&self, chord: key_bindings::Chord, repeat: bool, used: bool) -> bool {
        let _span = tracing::info_span!("ui.key", repeat).entered();
        let context = self.key_context.borrow_mut().take().unwrap_or_default();
        if keyboard_focus::typing() || used {
            return false;
        }
        // What's open over the window has the keys, though the focus is still
        // where it was opened from: Escape shuts it, and of the bindings
        // only those run that aren't about what's under it.
        let covers = self.over.covers();
        let escape = chord.key == "escape"
            && chord.modifiers == key_bindings::Modifiers::default()
            && !repeat
            && self.sequence.borrow().pending().0.is_empty();
        if escape && covers == Some(components::Covers::Menu) && self.over.close_menu() {
            return true;
        }
        // The keyboard's keys play while it's open, before any binding.
        if covers.is_none() && self.sequence.borrow().pending().0.is_empty() && self.play_key(&chord, repeat) {
            return true;
        }
        let runs =
            |binding: &key_bindings::Binding| covers.is_none_or(|covers| crate::keys::passes(covers, &binding.context, &binding.run.name));
        if covers.is_none()
            && matches!(context, key_bindings::Context::Global | key_bindings::Context::Main)
            && self.sequence.borrow().pending().0.is_empty()
            && self.hit_key(&chord, repeat)
        {
            return true;
        }
        if self.hit_selection.peek().cleared_auto {
            let mut selected = self.hit_selection;
            selected.write().cleared_auto = false;
        }
        if covers.is_none()
            && context == key_bindings::Context::Midi
            && self.sequence.borrow().pending().0.is_empty()
            && self.enters_by(&chord)
        {
            return true;
        }
        // Escape puts what lies over the panels away first, then the
        // effect's window on top, once no sequence is waiting for it.
        if escape && (self.close_top_list() || self.close_top_effect()) {
            return true;
        }
        // Then, with the arrangement in front, what's still worked out.
        let in_front = covers.is_none() && matches!(context, key_bindings::Context::Global | key_bindings::Context::Main);
        if escape && in_front && self.stop_the_shown() {
            return true;
        }
        // A held binding (`z`, the zoom tool): run as its key goes down, its
        // release kept for when it comes up; the key goes on to any
        // sequence it starts all the same.
        let held = if repeat {
            None
        } else {
            self.keys.borrow().held(&context, &chord).filter(|binding| runs(binding)).cloned()
        };
        if let Some(binding) = &held {
            self.held_keys.borrow_mut().retain(|(key, _)| *key != chord.key);
            self.held_keys.borrow_mut().push((chord.key.clone(), binding.clone()));
            let description = binding.description.clone().unwrap_or_else(|| binding.run.name.clone());
            self.from(crate::studio::Source::Key, || self.run_binding(binding.run.clone(), &description));
        }
        let pressed = chord.key.clone();
        if !repeat {
            self.end_nudging(true);
        }
        // What the keys do, taken out of the keymap before a binding runs
        // (running it may change the keymap).
        let took = {
            let keys = self.keys.borrow();
            match self.sequence.borrow_mut().press(chord, repeat, &keys, &context) {
                // Left to what's open (a button there that has the focus).
                key_sequence::Pressed::Run(binding) if !runs(binding) => Took::Not,
                key_sequence::Pressed::Run(binding) => Took::Run(binding.clone()),
                key_sequence::Pressed::Ignored if repeat => Took::Repeated,
                key_sequence::Pressed::Pending | key_sequence::Pressed::Cancelled | key_sequence::Pressed::Ignored => Took::Held,
                key_sequence::Pressed::Unhandled => Took::Not,
            }
        };
        let mut line = self.key_line;
        let taken = match took {
            Took::Run(binding) => {
                let description = binding.description.clone().unwrap_or_else(|| binding.run.name.clone());
                line.set(Some(format!("{} → {description}", binding.keys)));
                if crate::keys::nudges(&binding.run.name) {
                    self.nudge_with(pressed);
                }
                self.from(crate::studio::Source::Key, || self.run_binding(binding.run.clone(), &description));
                true
            }
            Took::Repeated => {
                // A held key repeating, which changed nothing: which-key is
                // as it was (a held `z` repeats 30 times a second).
                *self.typed_in.borrow_mut() = context;
                return true;
            }
            Took::Held => true,
            Took::Not => held.is_some(),
        };
        self.show_which_key(&context);
        *self.typed_in.borrow_mut() = context;
        taken
    }

    /// `run`, and the actions this window ran meanwhile (each as its call
    /// reads, `{"contract": …, "action": …}`): what an agent's pointer
    /// step committed through the window's own handlers.
    pub fn hearing<R>(&self, run: impl FnOnce() -> R) -> (R, Vec<serde_json::Value>) {
        let was = self.heard.replace(Some(Vec::new()));
        let out = run();
        let heard = std::mem::replace(&mut *self.heard.borrow_mut(), was).unwrap_or_default();
        (out, heard)
    }

    /// One action run, noted while it's heard.
    fn hear(&self, action: impl FnOnce() -> serde_json::Value) {
        if let Some(heard) = self.heard.borrow_mut().as_mut() {
            heard.push(action());
        }
    }

    /// Where the agent's pointer last went.
    pub fn pointer_on(&self) -> PointerOn {
        self.pointer_on.get()
    }

    /// Where the agent's pointer went last.
    pub fn point_on(&self, on: PointerOn) {
        self.pointer_on.set(on);
    }

    /// Whether a panel said the key going down is in it ([`Screen::key_in`]).
    pub fn key_claimed(&self) -> bool {
        self.key_context.borrow().is_some()
    }

    /// A panel saying a key going down is in it: the bindings of `context`
    /// are looked in first (the arrangement's, the MIDI editor's).
    pub fn key_in(&self, context: key_bindings::Context) {
        *self.key_context.borrow_mut() = Some(context);
    }

    /// `key` is about to nudge something: what it moves until it comes up is
    /// one step. A finger's drag under way keeps it in its own.
    fn nudge_with(&self, key: String) {
        let mut nudging = self.nudging.borrow_mut();
        if nudging.is_none() {
            if self.platform.studio.borrow().in_hand() {
                return;
            }
            self.from(crate::studio::Source::Key, || self.platform.studio.borrow_mut().drag(true));
        }
        *nudging = Some(Nudging {
            key,
            last: self.now(),
            over: false,
        });
    }

    /// The key that nudged came up, another went down (`now`), or it stopped
    /// repeating (its coming up was never heard: the window lost the
    /// keyboard while it was held). Its step ends once everything it asked
    /// for has landed: the next key's edit waits for that, a moment at most.
    fn end_nudging(&self, now: bool) {
        match self.nudging.borrow_mut().as_mut() {
            Some(nudging) => nudging.over = true,
            None => return,
        }
        let began = std::time::Instant::now();
        while now && self.working.get() > 0 && began.elapsed() < NUDGES_LAND_WITHIN {
            std::thread::sleep(std::time::Duration::from_millis(1));
            self.take_engine_answers();
        }
        if now || self.working.get() == 0 {
            self.nudging.replace(None);
            self.platform.studio.borrow_mut().drag(false);
        }
    }

    /// A key gone up: a held first key let go ends its sequence. `used`:
    /// a panel used the key while it was down (`z` held and dragged as the
    /// zoom tool), so it was no sequence's first key: the sequence goes.
    pub fn key_up(&self, key: &str, used: bool) {
        if self.play_key_up(key) {
            return;
        }
        // A held binding's key let go: its release runs.
        let nudged = self.nudging.borrow().as_ref().is_some_and(|nudging| nudging.key == key);
        if nudged {
            self.end_nudging(false);
        }
        let released: Vec<key_bindings::Binding> = {
            let mut held = self.held_keys.borrow_mut();
            let (gone, kept) = held.drain(..).partition(|(down, _)| down == key);
            *held = kept;
            gone.into_iter().map(|(_, binding)| binding).collect()
        };
        for binding in released {
            if let Some(release) = binding.release {
                let description = binding.description.unwrap_or_else(|| release.name.clone());
                self.from(crate::studio::Source::Key, || self.run_binding(release, &description));
            }
        }
        let mut sequence = self.sequence.borrow_mut();
        sequence.release(key);
        if used && sequence.pending().0.first().is_some_and(|first| first.key == key) {
            sequence.cancel();
        }
        drop(sequence);
        let context = self.typed_in.borrow().clone();
        self.show_which_key(&context);
    }

    /// The song shown's view: fitted across the lanes the first time it's
    /// shown in this run, as it was left after (`crate::song_views`).
    #[tracing::instrument(skip_all, name = "ui.follow_song_view")]
    fn follow_song_view(&self) {
        let (key, part) = (self.set.peek().current, self.part_shown());
        let geometry = self.geometry.borrow().clone();
        let to = {
            let studio = self.platform.studio.borrow();
            let timeline = studio.timeline();
            let now = crate::keys::zoom::Framed::of(&timeline.view);
            let lanes = geometry
                .as_deref()
                .and_then(|geometry| crate::keys::zoom::Lanes::of(geometry, timeline.view.rows));
            let growing = if self.zooming.0.get().drag.time {
                crate::song_views::Growing::Followed
            } else {
                crate::song_views::Growing::Held
            };
            let mut views = self.song_views.borrow_mut();
            // The project as this window last took it (`redraw`): asking
            // the copy again was a clone of the whole project every frame.
            let span = views.span_of(part, &self.project.peek());
            views.grow(growing);
            views.follow(key, span, now, lanes.as_ref()).map(|to| to.actions(&now))
        };
        if let Some(actions) = to.filter(|actions| !actions.is_empty()) {
            self.run_actions(actions.into_iter().map(Action::from).collect());
        }
    }

    /// The arrangement turns its page as the playhead leaves it.
    fn turn_page(&self) {
        let playing = self.transport.peek().playing;
        let Some(across_px) = self.geometry.borrow().as_deref().map(|geometry| geometry.visible.w) else {
            return;
        };
        let (view, gesturing) = {
            let studio = self.platform.studio.borrow();
            let view = &studio.timeline().view;
            ((view.zoom, view.scroll), studio.gesturing())
        };
        if view.0 <= 0.0 || across_px <= 0.0 || gesturing || self.song_views.borrow().settling() {
            return;
        }
        let page = crate::page_turn::Page {
            from: view.1,
            across: across_px / view.0,
        };
        let Some(song) = self.song_views.borrow_mut().span_of(self.part_shown(), &self.project.peek()) else {
            return;
        };
        let mut turning = self.page_turn.get();
        let to = turning.turn(playing.then(|| f64::from(*self.playhead.peek())), page, song);
        self.page_turn.set(turning);
        if let Some(at) = to {
            self.run_actions(vec![timeline::TimelineAction::ScrollTo { at }.into()]);
        }
    }

    /// The part of a show that is the song shown, when it's one.
    fn part_shown(&self) -> Option<(f64, f64)> {
        let set = self.set.peek();
        let entry = set.current?;
        set.songs.iter().find(|song| song.entry == entry)?.part
    }

    /// A zoom key's frame (`z z`, `z v`…), fitted to the arrangement's
    /// lanes as last drawn, run as the timeline's view actions.
    fn frame(&self, zoom: key_bindings::Zoom) {
        let geometry = self.geometry.borrow().clone();
        let asked = {
            let studio = self.platform.studio.borrow();
            let timeline = studio.timeline();
            match geometry
                .as_deref()
                .and_then(|geometry| crate::keys::zoom::Lanes::of(geometry, timeline.view.rows))
            {
                Some(lanes) => crate::keys::zoom::frame(zoom, &studio.project(), timeline, &lanes, &mut self.zooms.borrow_mut()),
                None => Err("the arrangement isn't on screen to zoom".to_owned()),
            }
        };
        match asked {
            Ok(actions) if actions.is_empty() => {}
            Ok(actions) => self.run_actions(actions.into_iter().map(Action::from).collect()),
            Err(why) => {
                let mut refused = self.refused;
                refused.set(Some(why));
            }
        }
    }

    /// Which-key: what can follow the sequence pending, or nothing.
    fn show_which_key(&self, context: &key_bindings::Context) {
        let _span = tracing::info_span!("ui.which_key").entered();
        let pending = self.sequence.borrow().pending();
        let shown = which_key::WhichKey::of(&self.keys.borrow(), context, &pending, crate::keys::served);
        let mut which = self.which_key;
        if *which.peek() != shown {
            which.set(shown);
        }
    }

    /// What a binding names: a named action as it is, or a Studio command
    /// worked out from what the window shows now (`description`: what the
    /// profile calls it, for the line when it isn't served).
    /// The action or command `name` run as a key bound to it would run it
    /// (a toolbar's button, a menu's item, `command.insert_marker`).
    pub fn run_named(&self, name: &str) {
        self.run_binding(action_call::Call::new(name), name);
    }

    /// The kit the selected track is, or is in: its folder.
    pub(crate) fn selected_kit(&self, project: &ProjectState) -> Option<track::TrackId> {
        let track = self.platform.studio.borrow().timeline().presence.tracks.first().copied()?;
        let parent = project.tracks.get(track)?.parent;
        Some(
            parent
                .filter(|_| timeline_view_model::editing_ui::inside(project, track).is_empty())
                .unwrap_or(track),
        )
    }

    pub(crate) fn run_binding(&self, run: action_call::Call, description: &str) {
        // Quantise names no group: it's the selected track's (its folder's).
        if run.name == "edit.quantize_events" && !run.args.contains_key("group") {
            let project = self.platform.studio.borrow().project();
            match self.selected_kit(&project) {
                Some(folder) => self.run(timeline_view_model::editing_ui::quantise(&project, folder)),
                None => {
                    let mut refused = self.refused;
                    refused.set(Some("select a drum track to quantise its kit".into()));
                }
            }
            return;
        }
        if let Some(key) = tuning_editor::TuningKey::named(&run.name) {
            self.tuning_remote.key(key);
            return;
        }
        // A command of the keymap's: resolved here, as `session do
        // command.<name>` is ([`Screen::run_command`]).
        if let Some(command) = key_bindings::Command::of_call(&run) {
            return self.run_command(command);
        }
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
        let mut refused = self.refused;
        refused.set(Some(format!("{description} isn't served here yet")));
    }

    /// A command of the keymap's, as a key runs it and as `session do
    /// command.<name>` does: a zoom frames, a panel shows or hides, any
    /// other is resolved against what's here now and its actions run (one
    /// step where they're the document's).
    pub fn run_command(&self, command: key_bindings::Command) {
        self.run_command_at(command, None);
    }

    /// The same, from a menu opened on the lanes: `here` stands in for the
    /// edit cursor, which stays where it is, and for the playhead.
    pub fn run_command_at(&self, command: key_bindings::Command, here: Option<timeline_view_model::clip_menu::Here>) {
        let _noting = self.macros.note(self, || vec![command.into()]);
        self.hear(|| serde_json::json!({ "contract": "command", "command": command.name() }));
        let source = self.platform.studio.borrow().source.get();
        let _span = tracing::info_span!("action.run", action = command.name(), source = source.word()).entered();
        if self.run_window_command(command) {
            return;
        }
        // The key is the button: always a range of this song's to go round.
        if command == key_bindings::Command::ToggleRepeat {
            return self.press(Press::Loop);
        }
        if let Some(key) = midi_editor_view::model::gesture::key_of(command) {
            return self.run_midi_key(key);
        }
        if command == key_bindings::Command::InsertTrack {
            let new = {
                let studio = self.platform.studio.borrow();
                let timeline = studio.timeline();
                timeline_view_model::gesture::add_track_under(&studio.project(), &timeline.view.folded, &timeline.presence.tracks)
            };
            return self.run_new_track(new);
        }
        if let Some(zoom) = command.zoom() {
            return self.frame(zoom);
        }
        if command == key_bindings::Command::ToggleKeyboard && self.keyboard.toggled_under() {
            return;
        }
        if let Some(kind) = command.panel() {
            return self.run_action(workspace::DockAction::TogglePanelKind { kind: kind.to_owned() }.into());
        }
        let (asks, actions) = {
            use key_bindings::Command::{CopyItems, CutArea, CutItems, PasteInsert, PasteItems, SmartCopy, SmartCut};
            let folder = matches!(
                command,
                CopyItems | CutItems | CutArea | PasteItems | PasteInsert | SmartCopy | SmartCut
            )
            .then(|| self.media_folder())
            .flatten();
            let studio = self.platform.studio.borrow();
            let project = studio.project();
            let placed = here.map(|here| here.placed(studio.timeline()));
            let timeline = placed.as_ref().unwrap_or_else(|| studio.timeline());
            let shown = *self.transport.peek();
            let state = studio.transport().state();
            let (pasted, held_from) = if matches!(command, PasteItems | PasteInsert) {
                let held = self.held_items.borrow();
                (held.0.items_in(folder.as_deref()), held.1.clone())
            } else {
                (Vec::new(), None)
            };
            let now = timeline_view_model::commands::Now {
                held: &pasted,
                held_from: held_from.as_ref().map(|(project, song)| item_editing::CopiedFrom {
                    project,
                    elsewhere: *song != studio.songs() && !self.held_items.borrow().0.is_from(folder.as_deref()),
                }),
                project: &project,
                timeline,
                playing: shown.playing && here.is_none(),
                looping: shown.looping,
                metronome: state.metronome,
                playhead: f64::from(*self.playhead.peek()),
                loop_range: state
                    .loop_range
                    .map(|range| (state.rate.seconds(range.start).0, state.rate.seconds(range.end).0)),
            };
            let copied = matches!(command, CopyItems | CutItems | CutArea | SmartCopy | SmartCut)
                .then(|| {
                    if command == CutArea
                        || (matches!(command, SmartCopy | SmartCut)
                            && timeline.presence.time_selection.is_some()
                            && timeline.presence.razor.is_empty())
                    {
                        timeline_view_model::by_hand::held_area(&now)
                    } else {
                        timeline_view_model::by_hand::held(&now)
                    }
                })
                .filter(|copied| !copied.is_empty());
            let mut asked = timeline_view_model::commands::resolve(command, &now);
            if let Some(copied) = copied {
                *self.held_items.borrow_mut() = (crate::held::Held::new(copied, folder), Some((project.clone(), studio.songs())));
            }
            if here.is_some() {
                timeline_view_model::clip_menu::leave_the_cursor(&mut asked);
            }
            let asks = crate::keys::engine_asks(&mut asked);
            for each in &asked {
                if let timeline_view_model::commands::Asked::Edit(edit) = each
                    && let Some(missing) = timeline_view_model::takes::left_out(&project, timeline, edit)
                {
                    let mut told = self.told;
                    told.set(Some(missing));
                }
            }
            (asks, crate::keys::actions(asked))
        };
        if !asks.is_empty() {
            self.ask_engine(asks);
        }
        // Nothing to do it to (no track past the last, nothing selected): nothing.
        if !actions.is_empty() {
            self.run_actions(actions);
        }
    }

    /// A MIDI editor key (`command.midi_*`), resolved against the MIDI item
    /// this person has open, the notes they've selected in it and the
    /// editor's grid: its action, then the selection after, as the editor
    /// sends a gesture's.
    fn run_midi_key(&self, key: midi_editor_view::model::gesture::Key) {
        self.midi_edits(|open, project, (selection, view), named| {
            midi_editor_view::key_edits(open, &project.tempo, selection, view, named, (self.midi_ids(), key))
        });
    }

    /// With step input on and the staff shown, a key is the chart's: its
    /// note input done to the item in front. False when it means nothing
    /// there, and is the keymap's.
    fn enters_by(&self, chord: &key_bindings::Chord) -> bool {
        {
            let shown = self.midi_shown.peek();
            if !(shown.1.step && shown.1.staff) || self.transport.peek().recording {
                return false;
            }
        }
        let (name, held) = crate::keys::charts(chord);
        let mut entry = self.entering.borrow().clone();
        let was = entry.mode;
        let op = notation_view::keys::action_for(&name, held).and_then(|action| notation_view::keys::op_for(action, was));
        let Some(op) = op else { return false };
        let edits = {
            let studio = self.platform.studio.borrow();
            let project = studio.project();
            let open = midi_editor_view::opened_all(project.items.all(), &studio.timeline().presence.items);
            let named = |item: &item::Item| project.note_maps.resolve(item.id, item.track, None).map(|(_, map)| map.clone());
            let to = (self.midi_ids(), &mut entry, op);
            midi_editor_view::entry_edits(&open, &project.tempo, studio.midi_selection(), studio.midi_view(), named, to)
        };
        let Some(edits) = edits else { return false };
        if entry.mode != was {
            let mut said = self.refused;
            said.set(Some(entry.mode.name().to_owned()));
        }
        *self.entering.borrow_mut() = entry;
        midi_editor_view::send_edits(edits, |edit| self.run_midi_edit(edit).is_ok());
        true
    }

    /// What `makes` says of the MIDI items this person has open, sent as
    /// the editor sends a gesture's; said to be none when none is open.
    fn midi_edits(
        &self,
        makes: impl FnOnce(
            &[&item::Item],
            &ProjectState,
            (&midi_selection::MidiSelection, &midi_editor::MidiView),
            &dyn Fn(&item::Item) -> Option<note_map::NoteMap>,
        ) -> Option<Vec<midi_editor_view::Edit>>,
    ) {
        let edits = {
            let studio = self.platform.studio.borrow();
            let project = studio.project();
            let open = midi_editor_view::opened_all(project.items.all(), &studio.timeline().presence.items);
            let named = |item: &item::Item| project.note_maps.resolve(item.id, item.track, None).map(|(_, map)| map.clone());
            makes(&open, &project, (studio.midi_selection(), studio.midi_view()), &named)
        };
        let Some(edits) = edits else {
            let mut refused = self.refused;
            refused.set(Some("select a MIDI item to edit its notes".into()));
            return;
        };
        midi_editor_view::send_edits(edits, |edit| self.run_midi_edit(edit).is_ok());
    }

    /// What's played on the MIDI inputs, for the editor: while recording,
    /// the notes as they come; with step input on, a chord written at its
    /// cursor once its keys are let go.
    fn follow_keyboard(&self) {
        let Some(hub) = self.platform.hub.as_ref() else { return };
        let playing = |seconds: f64| {
            // A held note grows in steps: the editor is drawn for each.
            (seconds / HELD_GROWS).ceil() * HELD_GROWS
        };
        let recording = self.transport.peek().recording;
        let mut incoming = self.incoming;
        if recording || !incoming.peek().is_empty() {
            let now = playing(f64::from(*self.playhead.peek()));
            let live = if recording {
                hub.borrow().engine().live_notes()
            } else {
                Vec::new()
            };
            let notes: Vec<_> = live
                .iter()
                .map(|note| {
                    let shown = midi_editor_view::Incoming {
                        start: note.start,
                        end: note.end.unwrap_or(now).max(note.start),
                        pitch: note.pitch,
                        velocity: note.velocity,
                    };
                    (note.track, shown)
                })
                .collect();
            if *incoming.peek() != notes {
                incoming.set(notes);
            }
        }
        let on = self.midi_shown.peek().1.step && !recording;
        let mut stepping = self.stepping.borrow_mut();
        if !on {
            *stepping = Default::default();
            if !self.midi_shown.peek().1.step {
                *self.entering.borrow_mut() = Default::default();
            }
            return;
        }
        let (keys, heard) = &mut *stepping;
        // Only what's played from now on.
        let (messages, last) = hub.borrow().engine().midi_played(*heard);
        *heard = Some(last);
        let chords: Vec<_> = messages.iter().filter_map(|message| keys.hear(message)).collect();
        drop(stepping);
        for chord in chords {
            self.midi_edits(|open, project, (selection, view), named| {
                midi_editor_view::step_edits(open, &project.tempo, selection, view, named, (self.midi_ids(), &chord))
            });
        }
    }

    /// This person's base for new note ids: each person's count up in
    /// their own span, so two adding at once never pick one id.
    pub fn midi_ids(&self) -> u64 {
        let me = self.platform.studio.borrow().who().author.person.0;
        (me % (u64::MAX / midi_editor_view::model::gesture::ID_SPAN)) * midi_editor_view::model::gesture::ID_SPAN
    }

    /// A MIDI editor's edit, as the named action it is: an item's edit, a
    /// selection, or what the editor shows.
    pub fn run_midi_edit(&self, edit: midi_editor_view::Edit) -> Result<(), String> {
        let action = match edit {
            midi_editor_view::Edit::Item(action) => return self.run_midi(action),
            midi_editor_view::Edit::Select(action) => Action::MidiSelection(action),
            midi_editor_view::Edit::View(action) => Action::MidiEditor(action),
            midi_editor_view::Edit::Names(action) => Action::NoteMap(action),
            midi_editor_view::Edit::Hear(action) => {
                self.audition(action);
                return Ok(());
            }
            midi_editor_view::Edit::Open(item) => {
                self.open_in_editor(vec![item], None);
                return Ok(());
            }
        };
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute(Request { by, action }, now);
        let mut refused = self.refused;
        let done = match done {
            Ok(_) => Ok(()),
            Err(why) => {
                refused.set(Some(self.words(&why)));
                Err(self.words(&why))
            }
        };
        self.redraw();
        done
    }

    /// Notes heard while they're edited, on a thread of their own. Nothing
    /// is drawn or said for it: with no engine, or on another song by now,
    /// it's simply not heard.
    fn audition(&self, action: midi_audition::MidiAuditionAction) {
        let Some(apart) = self.platform.studio.borrow().apart() else {
            return;
        };
        let mut held = self.auditions.borrow_mut();
        let hearing = held.get_or_insert_with(EngineAsks::start);
        hearing.answers();
        let source = self.platform.studio.borrow().source.get();
        hearing.ask(apart, vec![Action::MidiAudition(action)], AskedFor::Done, source, None);
    }

    /// Notes played on the window's keyboard, in turn, on the thread edited
    /// notes are heard on. With no engine here the first says why not.
    pub(crate) fn play_into_keyboard(&self, played: Vec<Action>) {
        if played.is_empty() {
            return;
        }
        let Some(apart) = self.platform.studio.borrow().apart() else {
            if let Some(first) = played.into_iter().next() {
                self.run_action(first);
            }
            return;
        };
        let mut held = self.auditions.borrow_mut();
        let playing = held.get_or_insert_with(EngineAsks::start);
        for (ran, ..) in playing.answers() {
            if let Err(why @ actions::Refusal::MidiDevice(_)) = ran.answer {
                let mut refused = self.refused;
                refused.set(Some(why.to_string()));
            }
        }
        let source = self.platform.studio.borrow().source.get();
        for action in played {
            playing.ask(apart.clone(), vec![action], AskedFor::Done, source, None);
        }
    }

    /// What the audio editor asks for, as the actions it is.
    pub fn run_audio_edit(&self, edit: audio_editor_view::Edit) {
        use audio_editor_view::{Ask, Edit as Asked};
        use timeline_view_model::editing_ui::EngineAsk;
        if let Asked::Items(_)
        | Asked::Swipe { .. }
        | Asked::Envelope(_)
        | Asked::Slipped(_)
        | Asked::Editing(_)
        | Asked::Engine(_)
        | Asked::Lanes(_) = &edit
        {
            self.audio_asked.set(self.audio_asked.get() + 1);
        }
        match edit {
            Asked::View(action) => self.run_action(Action::AudioEditorView(action)),
            Asked::Items(actions) => self.run(Edit::Together(actions.into_iter().map(project::ProjectAction::Item).collect())),
            Asked::Envelope(action) => self.run(Edit::Together(vec![project::ProjectAction::Automation(action)])),
            Asked::Swipe { track, lane, from, to } => {
                let edit = timeline_view_model::drag::swiped(&self.project.peek(), &self.timeline.peek(), track, lane, from, to);
                match edit {
                    Some(edit) => self.run(edit),
                    None => {
                        let mut refused = self.refused;
                        refused.set(Some("That take can't be used here: something there is locked".into()));
                    }
                }
            }
            Asked::Levels(item) => {
                let query = Action::ArrangeRead(item_editing::ArrangeQuery::ItemLevels { item });
                self.ask_apart(vec![(query, AskedFor::Levels(item))]);
            }
            Asked::SetGain { item, db } => self.run_action(Action::Arrange(item_editing::ArrangeRequest::SetGain {
                on: item_editing::On::items(vec![item]),
                db,
            })),
            Asked::ItemEffects(id) => {
                let mut open = self.item_effects;
                open.set(Some(id));
            }
            Asked::RenderTakes(ids) => {
                let mut open = self.render_takes;
                open.set(ids);
            }
            Asked::Slipped(items) => {
                let mut actions: Vec<project::ProjectAction> = items.into_iter().map(project::ProjectAction::Item).collect();
                let project = self.project.peek().clone();
                // One that's refused is refused below, as a whole.
                if let Ok(slid) = project.apply_all(&actions) {
                    // Before the first cut, they're where the recording is.
                    let along = item_editing::hits_go_along(&project, &slid.items);
                    let slid = slid.apply_all(&along).unwrap_or(slid);
                    actions.extend(along);
                    let placed = audio_editor_view::model::hits::placed(&project, &slid);
                    actions.extend(placed.into_iter().map(project::ProjectAction::Editing));
                }
                self.run(Edit::Together(actions));
            }
            Asked::Editing(actions) => self.run(Edit::Together(actions.into_iter().map(project::ProjectAction::Editing).collect())),
            Asked::Engine(asks) => {
                let asks = asks.into_iter().map(|ask| match ask {
                    Ask::Editing(action) => EngineAsk::Editing(action),
                    Ask::Edit(request) => EngineAsk::Edit(request),
                });
                let asks = timeline_view_model::editing_ui::with_joining(&self.project.peek(), asks.collect());
                self.run(Edit::Engine(asks));
            }
            Asked::Read { number, query } => self.read_engine(number, *query),
            Asked::Lanes(actions) => self.run(Edit::Together(actions.into_iter().map(project::ProjectAction::Lanes).collect())),
            Asked::Audition { from, to, looped } => {
                use transport::TransportAction;
                if looped {
                    self.run(Edit::Transport(TransportAction::SetLoopRange { start: from, end: to }));
                    self.run(Edit::Transport(TransportAction::SetLooping { on: true }));
                }
                self.run(Edit::Transport(TransportAction::Seek { seconds: from }));
                if !self.transport.peek().playing {
                    self.run(Edit::Transport(TransportAction::Play));
                }
            }
            Asked::Unloop => self.run(Edit::Transport(transport::TransportAction::SetLooping { on: false })),
            Asked::Select(items) => self.run(Edit::Timeline(timeline::TimelineAction::SelectItems {
                items,
                how: timeline::Pick::Only,
            })),
            Asked::Seek(seconds) => self.run(Edit::Transport(transport::TransportAction::Seek { seconds })),
        }
    }

    /// What the note editor asks for, as the actions it is.
    pub fn run_tuning_edit(&self, edit: tuning_editor_view::Edit) {
        use tuning_editor_view::Edit as Asked;
        match edit {
            Asked::View(view) => {
                let mut shown = self.tuning_shown;
                shown.set(view);
            }
            Asked::Items(actions) => self.run(Edit::Together(actions.into_iter().map(project::ProjectAction::Item).collect())),
            Asked::Hear(items) => {
                let request = vocal_tuning::TuningRequest::AnalyseTakes { items, again: false };
                if self.ask_apart(vec![(Action::Tuner(request), AskedFor::Notes)]) {
                    let mut hearing = self.tuning_hearing;
                    hearing += 1;
                }
            }
            Asked::Sung(item) => self.ask_sung(item, 0),
            Asked::Seek(seconds) => self.run(Edit::Transport(transport::TransportAction::Seek { seconds })),
            Asked::Play => self.run(Edit::Transport(transport::TransportAction::Play)),
            Asked::Stop => self.run(Edit::Transport(transport::TransportAction::Stop)),
            Asked::Refused(why) => {
                let mut refused = self.refused;
                refused.set(Some(why));
            }
        }
    }

    /// The pitch sung in what `item` plays, asked of the engine; `tries`
    /// times already.
    fn ask_sung(&self, item: item::ItemId, tries: u8) {
        let source = {
            let project = self.project.peek();
            let takes = project.compings.get(project::lanes::Owner::Item(item));
            project
                .items
                .get(item)
                .and_then(|item| audio_item::AudioItem::from_data(audio_item::comp::played_data(item, takes)))
                .map(|audio| audio.source)
        };
        let Some(source) = source else { return };
        let song = self.tuning_heard.peek().song();
        self.ask_apart(vec![(
            Action::TuningRead(vocal_tuning::TuningQuery::GetSungCurve { id: item }),
            AskedFor::Sung { item, source, song, tries },
        )]);
    }

    /// An item, or a folder's tracks, opened in the editor: shown if it
    /// isn't, never hidden.
    pub fn open_editor(&self, what: timeline_view_model::tools::Opens) {
        use timeline_view_model::tools::Opens;
        let (items, folder) = match what {
            Opens::Item(item) if self.edit_defaults.borrow().item_open == 1 => {
                return self.run(Edit::Timeline(timeline::TimelineAction::SelectItems {
                    items: vec![item],
                    how: timeline::Pick::Only,
                }));
            }
            Opens::Item(item) => (vec![item], None),
            Opens::Folder(folder) => (Vec::new(), Some(folder)),
            Opens::Effects(track) => return self.open_effects_of(track),
        };
        self.open_in_editor(items, folder);
    }

    /// `items`, or `folder`'s tracks, shown in the editor panel, whatever a
    /// double-click does.
    pub(crate) fn open_in_editor(&self, items: Vec<item::ItemId>, folder: Option<track::TrackId>) {
        // An item's kind with no editor of its own here opens nothing.
        let known = items.iter().all(|item| {
            self.project
                .peek()
                .items
                .get(*item)
                .is_some_and(|item| item.kind == audio_item::KIND || item.kind == midi_item::KIND)
        });
        if !known {
            return;
        }
        if crate::own_windows::edit_there(self, &items, folder) {
            return;
        }
        self.run_audio_edit(audio_editor_view::Edit::Select(items));
        self.run_audio_edit(audio_editor_view::Edit::View(audio_editor::AudioEditorAction::OpenFolder {
            folder,
        }));
        if self.dock.get().is_some_and(|dock| !dock.shows(EDITOR)) {
            // It's in this window's catalog.
            let _ = self.toggle_panel(EDITOR);
        }
    }

    /// A track's FX button: its first effect that plays, opened as its strip
    /// in the mixer opens it, the track picked so the chain, when it's
    /// shown, is its. With none to open, the chain itself, to add one.
    fn open_effects_of(&self, track: track::TrackId) {
        self.pick_track(track);
        let first = first_playing(
            &self.project.peek().effects,
            effect_chains::Owner::Track(track),
            &self.unavailable_slots.peek(),
        );
        match first {
            Some(block) => self.open_effect(block, OpenedFrom::Elsewhere),
            None => self.show_chain_panel(),
        }
    }

    pub(crate) fn pick_track(&self, track: track::TrackId) {
        self.run(Edit::Timeline(timeline::TimelineAction::SelectTracks {
            tracks: vec![track],
            how: timeline::Pick::Only,
        }));
    }

    /// The panel with the picked track's whole chain, never hidden by this.
    fn show_chain_panel(&self) {
        if !self.dock.get().is_some_and(|dock| dock.shows("fx-row")) {
            let _ = self.toggle_panel("fx-row");
        }
    }

    /// The commands that are the window's own (Settings, a new project,
    /// the lights to manual): done here; false for any other.
    fn run_window_command(&self, command: key_bindings::Command) -> bool {
        use key_bindings::Command;
        match command {
            Command::PeaksUp | Command::PeaksDown => {
                let mut zoom = self.peak_zoom;
                let delta = if command == Command::PeaksUp { 1 } else { -1 };
                zoom.with_mut(|z| *z = (*z + delta).clamp(-6, 12));
            }
            Command::PlayHoveredTake => {
                let edit = self.pointer.peek().as_ref().and_then(|at| {
                    let track = at.track?;
                    let geometry = self.geometry.borrow();
                    let row = geometry
                        .as_ref()?
                        .anchors
                        .iter()
                        .find(|a| a.kind == "lane" && a.num("track") as u64 == track.0)?;
                    let studio = self.platform.studio.borrow();
                    timeline_view_model::commands::hovered_take(
                        &studio.project(),
                        studio.timeline(),
                        track,
                        at.seconds,
                        at.down,
                        row.rect.h,
                    )
                });
                if let Some(edit) = edit {
                    self.run(edit);
                }
            }
            Command::OpenSettings | Command::OpenAudioSettings => {
                let section = (command == Command::OpenAudioSettings).then_some(crate::settings::Section::Audio);
                if let Some(open) = self.open_settings.get() {
                    open.call(section);
                }
            }
            Command::InsertMedia => self.insert_media.clone().set(true),
            // Not open yet: opened, for the next press to step in.
            Command::StepBrowser { by } => {
                if !self.touched.get() && self.dock.get().is_some_and(|dock| !dock.shows(key_bindings::command::BROWSER)) {
                    let _ = self.toggle_panel(key_bindings::command::BROWSER);
                } else {
                    *self.browse_step.clone().write() += by;
                }
            }
            Command::PrintPath => {
                let id = self.timeline.peek().presence.tracks.first().copied();
                if let Some(id) = id {
                    self.print_path.clone().set(Some(id))
                }
            }
            Command::ToggleMultiTool => {
                let mut on = self.multi_tool;
                on.toggle();
            }
            Command::ToggleProgressBar => {
                if let Some(dock) = self.dock() {
                    self.run_action(crate::dock_actions::progress_toggled(dock.space().edges.top.shown).into());
                }
            }
            Command::ToggleMixerMaster => {
                let shown = !*self.mixer_master.peek();
                if let Some(hub) = &self.platform.hub
                    && let Err(why) = crate::settings::serve(hub.borrow().engine(), &serde_json::json!({"display":{"mixer_master":shown}}))
                {
                    tracing::warn!(%why, "could not save mixer master visibility");
                }
                self.mixer_master.clone().set(shown);
            }
            Command::MixVersions => self.run_action(
                mixer::MixerViewAction::MixVersions {
                    operation: mixer::view::VersionOperation::Show,
                    id: None,
                }
                .into(),
            ),
            Command::OpenSteps => {
                let mut steps = self.status.steps_open;
                steps.set(true);
            }
            Command::CompareInserts => {
                let track = self.timeline.peek().presence.tracks.first().copied();
                self.run_action(
                    mixer::MixerViewAction::CompareInserts {
                        track,
                        operation: mixer::view::InsertOperation::Show,
                    }
                    .into(),
                )
            }
            Command::SpillMixer => {
                let chosen = self.timeline.peek().presence.tracks.first().copied();
                let track = if self.mixer_scope.peek().is_some() { None } else { chosen };
                let vca = track.is_some_and(|id| mixer_view_model::spill::members(&self.project.peek(), id, true).len() > 1);
                self.run_action(mixer::MixerViewAction::ShowOnly { track, vca }.into())
            }
            Command::MasterHistory => self.master_history.clone().set(true),
            Command::AlignTracks => self.align.clone().set(true),
            Command::ShowStartHere | Command::OpenExampleSong | Command::BringOldSettings => return self.run_start_here(&command),
            Command::OpenRender => {
                let mut sheet = self.render_sheet;
                let opened = sheet.peek().opened();
                sheet.set(opened);
            }
            Command::NewProject if self.platform.home.is_some() => crate::launcher::press_new(self),
            Command::OpenProject if self.platform.home.is_some() => self.choose_project(),
            Command::OpenProject => return false,
            Command::BringInCopy => self.choose_copy(),
            Command::ToggleLightsManual if crate::launch::product() == crate::launch::Product::Ignition => {
                let on = !self.desk_live().manual;
                let _ = self.run_playback(playback::PlaybackAction::SetManual { on });
            }
            Command::NewProject | Command::ToggleLightsManual => {}
            _ => return false,
        }
        true
    }

    /// A new track's input monitoring, if the settings turn it on
    /// ("Monitor new tracks").
    fn monitored_as_set(&self, id: track::TrackId) -> Option<project::ProjectAction> {
        let hub = self.platform.hub.as_ref()?;
        let monitoring = match hub.borrow().engine().device_settings().recording.monitor {
            0 => return None,
            1 => mixer::Monitoring::Auto,
            _ => mixer::Monitoring::On,
        };
        Some(mixer::MixerAction::SetMonitoring { id, monitoring }.into())
    }

    /// A new track, with its input monitoring as the settings say, as one
    /// step. It's selected at once, arrangement shown or not: the next one
    /// goes under it. An arrangement scrolls to it and opens its name.
    pub fn run_new_track(&self, new: timeline_view_model::gesture::NewTrack) {
        let edit = match (new.edit, self.monitored_as_set(new.id)) {
            (Edit::Project(action), Some(monitored)) => Edit::Together(vec![action, monitored]),
            (Edit::Together(mut actions), Some(monitored)) => {
                actions.push(monitored);
                Edit::Together(actions)
            }
            (edit, _) => edit,
        };
        // Refused, it's said on the window's line: there's none to select.
        if self.answered(|screen| screen.run(edit)).is_err() {
            return;
        }
        self.platform.studio.borrow_mut().leave_selection_for(new.id);
        self.pick_track(new.id);
        self.new_track_at.set(self.now());
        let mut waiting = self.new_track;
        waiting.set(Some(new.id));
    }

    /// A panel's edit, as the named action it is.
    pub fn run(&self, edit: Edit) {
        if let Some(missing) = timeline_view_model::takes::left_out(&self.project.peek(), &self.timeline.peek(), &edit) {
            let mut told = self.told;
            told.set(Some(missing));
        }
        let action = match edit {
            Edit::Project(action) if self.rides_strip_control(&action) || self.rides_a_send(&action) => return,
            Edit::Project(action) => match named(action) {
                Some(action) => action,
                None => {
                    let mut refused = self.refused;
                    refused.set(Some("an old effect slot's edit has no action of its own".into()));
                    return;
                }
            },
            Edit::Together(actions) => {
                // One step: every action named, run together.
                let named: Option<Vec<Action>> = actions.into_iter().map(named).collect();
                match named {
                    Some(actions) => self.run_actions(actions),
                    None => {
                        let mut refused = self.refused;
                        refused.set(Some("an old effect slot's edit has no action of its own".into()));
                    }
                }
                return;
            }
            Edit::Engine(asks) => return self.ask_engine(asks),
            Edit::Timeline(action) => action.into(),
            Edit::Transport(action) => action.into(),
            Edit::Preset(action) => Action::Presets(action),
        };
        self.run_action(action);
    }

    /// A cue editor's change, as the named actions it is (a lighting item's
    /// edit, or the show's as one step); the refusal said on the window's
    /// line and handed back.
    pub fn run_lighting(&self, change: lighting_item_view::model::Change) -> Result<(), String> {
        use lighting_item_view::model::Change;
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = match change {
            Change::Item(action) => self
                .platform
                .studio
                .borrow_mut()
                .execute(
                    Request {
                        by,
                        action: Action::LightingItem(action),
                    },
                    now,
                )
                .map(drop),
            Change::Show(actions) => {
                self.platform
                    .studio
                    .borrow_mut()
                    .execute_all(by, actions.into_iter().map(Action::Show).collect(), now)
            }
            Change::Palette(actions) => {
                self.platform
                    .studio
                    .borrow_mut()
                    .execute_all(by, actions.into_iter().map(Action::Palette).collect(), now)
            }
            Change::Hand(action) => self
                .platform
                .studio
                .borrow_mut()
                .execute(
                    Request {
                        by,
                        action: Action::Hand(action),
                    },
                    now,
                )
                .map(drop),
        };
        let mut refused = self.refused;
        let done = match done {
            Ok(()) => {
                if refused.peek().is_some() {
                    refused.set(None);
                }
                Ok(())
            }
            Err(why) => {
                tracing::info!(refusal = %why, "refused");
                refused.set(Some(self.words(&why)));
                Err(self.words(&why))
            }
        };
        self.redraw();
        done
    }

    /// A read action's answer, as the engine has it (none when nothing
    /// here serves it).
    pub fn read_action(&self, action: Action) -> Option<serde_json::Value> {
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        self.platform
            .studio
            .borrow_mut()
            .execute(Request { by, action }, now)
            .ok()
            .flatten()
    }

    /// What's live on the show's desk, as the engine has it
    /// (`playback_read.desk_state`): nothing when no engine serves it here
    /// (a window joined to another's).
    pub fn desk_live(&self) -> playback::Live {
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let read = self.platform.studio.borrow_mut().execute(
            Request {
                by,
                action: Action::PlaybackRead(playback::PlaybackRead::DeskState),
            },
            now,
        );
        read.ok()
            .flatten()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default()
    }

    /// A press on the desk, as the named action it is (`playback.*`, the
    /// engine's); the refusal said on the window's line and handed back.
    pub fn run_playback(&self, action: playback::PlaybackAction) -> Result<(), String> {
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute(
            Request {
                by,
                action: Action::Playback(action),
            },
            now,
        );
        let mut refused = self.refused;
        let done = match done {
            Ok(_) => {
                if refused.peek().is_some() {
                    refused.set(None);
                }
                Ok(())
            }
            Err(why) => {
                tracing::info!(refusal = %why, "refused");
                refused.set(Some(self.words(&why)));
                Err(self.words(&why))
            }
        };
        self.redraw();
        done
    }

    /// A chart edit, as the named action it is (`chart`); the refusal, if
    /// any, said on the window's line and handed back to the chart.
    pub fn run_chart(&self, action: chart::ChartAction) -> Result<(), String> {
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute(
            Request {
                by,
                action: Action::Chart(action),
            },
            now,
        );
        let mut refused = self.refused;
        let done = match done {
            Ok(_) => {
                if refused.peek().is_some() {
                    refused.set(None);
                }
                Ok(())
            }
            Err(why) => {
                tracing::info!(refusal = %why, "refused");
                refused.set(Some(self.words(&why)));
                Err(self.words(&why))
            }
        };
        self.redraw();
        done
    }

    /// A MIDI editor's action, as the named action it is; the refusal, if
    /// any, said on the window's line and handed back to the editor.
    pub fn run_midi(&self, action: midi_item::MidiItemAction) -> Result<(), String> {
        let by = self.platform.studio.borrow().who().author;
        let now = self.now();
        let done = self.platform.studio.borrow_mut().execute(
            Request {
                by,
                action: Action::MidiItem(action),
            },
            now,
        );
        let mut refused = self.refused;
        let done = match done {
            Ok(answer) => {
                let gone = answer.and_then(|answer| answer["gone"].as_array().map(Vec::len)).unwrap_or(0);
                let said = match gone {
                    0 => None,
                    1 => Some("One of those notes is gone: someone else deleted it. The rest are done.".to_owned()),
                    n => Some(format!(
                        "{n} of those notes are gone: someone else deleted them. The rest are done."
                    )),
                };
                if *refused.peek() != said {
                    refused.set(said);
                }
                Ok(())
            }
            Err(why) => {
                tracing::info!(refusal = %why, "refused");
                refused.set(Some(self.words(&why)));
                Err(self.words(&why))
            }
        };
        self.redraw();
        done
    }

    /// The pointer over a MIDI editor on `item`, as the editor says it is
    /// (a tick of the item), or none when it left: our presence, in the
    /// project's seconds and the item's track, as the arrangement's is.
    pub fn midi_pointer(&self, item: &item::Item, at: Option<midi_editor_view::Pointing>) {
        if let Some(doing) = self.midi_doing.borrow_mut().as_mut() {
            doing.pitch = at.and_then(|at| at.pitch);
        }
        let project = self.project.peek().clone();
        let timebase = project.timebases.resolve(item.timebase, item.track);
        let seconds = at.and_then(|at| midi_editor_view::model::measure::seconds_of(item, &project.tempo, timebase, at.ticks));
        self.point(seconds.map(|seconds| Pointer {
            seconds,
            track: Some(item.track),
            tool: Tool::Pointer,
            down: 0.5,
        }));
    }

    /// The MIDI editor open on `item` says what this person is doing in it;
    /// none: it's gone.
    fn midi_does(&self, item: item::ItemId, doing: Option<midi_editor_view::Doing>) {
        let mut held = self.midi_doing.borrow_mut();
        let pitch = held.as_ref().filter(|was| was.item == item).and_then(|was| was.pitch);
        *held = doing.map(|doing| session::in_midi::InMidi {
            item,
            tool: doing.tool.name().to_owned(),
            pitch,
            looks: doing.shows.map(|shows| session::in_midi::Looks {
                from: shows.from,
                to: shows.to,
                top: shows.top,
                rows: shows.rows,
            }),
            drafts: doing
                .drafts
                .iter()
                .map(|draft| session::in_midi::Draft {
                    start: draft.start,
                    length: draft.length,
                    pitch: draft.pitch,
                })
                .collect(),
        });
    }

    /// The session's `media/*.wav`, each with its length from the engine's
    /// media store: what the media browser lists. Set only when it changed.
    /// Takes in the last scan of the session's media folder, and starts the
    /// next one on its own thread: never a disk read on the window's thread.
    #[tracing::instrument(skip_all, name = "ui.follow_media")]
    fn follow_media(&self) {
        let finished = match self.media_scan.borrow().as_ref().map(std::sync::mpsc::Receiver::try_recv) {
            None => true,
            Some(Ok(files)) => {
                let mut media = self.media;
                if *media.peek() != files {
                    media.set(files);
                }
                true
            }
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
            // The scan found no folder, or its thread ended without one.
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => true,
        };
        if !finished {
            return;
        }
        let Some(hub) = &self.platform.hub else { return };
        let (store, folder) = {
            let hub = hub.borrow();
            (hub.engine().media.clone(), hub.session_folder())
        };
        let Some(folder) = folder else { return };
        let (tell, told) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new().name("media-scan".into()).spawn(move || {
            if let Some(files) = media_files(&folder, &*store) {
                // The window may have gone: nobody to tell is fine.
                let _ = tell.send(files);
            }
        });
        // No thread to scan with: the list stays as it was, and the next
        // look tries again.
        *self.media_scan.borrow_mut() = started.ok().map(|_| told);
    }

    /// Asks of the engine, in order (each on its own copy, so the next sees
    /// it): an answer proposing a best comp is applied here as one step.
    fn ask_engine(&self, asks: Vec<timeline_view_model::editing_ui::EngineAsk>) {
        use timeline_view_model::editing_ui::{EngineAsk, steps};
        let _noting = self.macros.note(self, || {
            let edit = |ask: &EngineAsk| match ask {
                EngineAsk::Edit(request) => Some(Action::Edit(request.clone())),
                EngineAsk::Arrange(request) => Some(Action::Arrange(request.clone())),
                _ => None,
            };
            asks.iter().filter_map(edit).collect()
        });
        let action = |ask: EngineAsk| match ask {
            EngineAsk::Editing(action) => (Action::Editing(action), AskedFor::Done),
            EngineAsk::Edit(request) => (Action::Edit(request), AskedFor::Done),
            EngineAsk::Arrange(request) => {
                let action = Action::Arrange(request);
                let asked = AskedFor::step_of(&action);
                (action, asked)
            }
            EngineAsk::ZeroCrossing { tracks, at, back } => (
                Action::ArrangeRead(item_editing::ArrangeQuery::ZeroCrossing { tracks, at, back }),
                AskedFor::Cursor,
            ),
            EngineAsk::NextAttack { tracks, at, back } => (
                Action::ArrangeRead(item_editing::ArrangeQuery::NextAttack { tracks, at, back }),
                AskedFor::Cursor,
            ),
            EngineAsk::CompAnalysis { group, action } => (
                Action::CompAnalysis(actions::CompAnalysisRequest { group, action }),
                AskedFor::BestComp(group),
            ),
        };
        let step = |step: Vec<EngineAsk>| {
            let (actions, asked): (Vec<Action>, Vec<AskedFor>) = step.into_iter().map(action).unzip();
            Some((actions, asked.into_iter().next()?))
        };
        self.ask_steps(steps(asks).into_iter().filter_map(step).collect());
    }

    /// Each of `asks` run by the engine in order, on a thread of its own;
    /// answered in [`take_engine_answers`](Self::take_engine_answers). False
    /// when there's no engine here to ask.
    fn ask_apart(&self, asks: Vec<(Action, AskedFor)>) -> bool {
        self.ask_steps(asks.into_iter().map(|(action, asked)| (vec![action], asked)).collect())
    }

    /// [`ask_apart`](Self::ask_apart), each ask's edits one step.
    fn ask_steps(&self, asks: Vec<(Vec<Action>, AskedFor)>) -> bool {
        let Some(apart) = self.platform.studio.borrow().apart() else {
            let mut refused = self.refused;
            refused.set(Some("the engine isn't here to do it".into()));
            return false;
        };
        self.send_steps(&apart, asks);
        true
    }

    /// `asks` given to the engine's thread, each for the song open now, and
    /// counted until they're answered.
    fn send_asks(&self, apart: &crate::studio::Apart, asks: Vec<(Action, AskedFor)>) {
        self.send_steps(apart, asks.into_iter().map(|(action, asked)| (vec![action], asked)).collect());
    }

    /// [`send_asks`](Self::send_asks), each ask's edits one step.
    fn send_steps(&self, apart: &crate::studio::Apart, asks: Vec<(Vec<Action>, AskedFor)>) {
        self.follow_open_song();
        let long = self.take_long(&asks) || asks.iter().any(|(_, asked)| matches!(asked, AskedFor::Staging(..)));
        let waited = asks.iter().filter(|(_, asked)| asked.is_waited_for()).count();
        if waited > 0 {
            let mut busy = self.engine_busy;
            *busy.write() += waited;
        }
        if !long {
            if asks
                .iter()
                .any(|(actions, asked)| asked.changes_the_song() && !matches!(actions.as_slice(), [Action::History(_)]))
            {
                self.presentation.borrow_mut().requested = std::sync::Weak::new();
            }
            let steps = asks.iter().filter(|(_, asked)| asked.changes_the_song()).count();
            self.working.set(self.working.get() + steps);
        }
        for (actions, asked) in asks {
            if matches!(asked, AskedFor::Save(_) | AskedFor::SaveAs(_)) {
                let mut saving = self.status.saving;
                if self.save_count.get() == 0 {
                    self.saving_since.set(Some(std::time::Instant::now()));
                }
                self.save_count.set(self.save_count.get() + 1);
                saving.set(true);
            }
            let queue = if matches!(asked, AskedFor::Save(_)) {
                &self.saves
            } else if matches!(asked, AskedFor::Staging(..)) {
                &self.measurements
            } else if matches!(asked, AskedFor::MissingMedia | AskedFor::MixCheck(_)) {
                &self.searches
            } else if long {
                &self.computing
            } else {
                &self.engine_asks
            };
            let apart = apart.taking(long.then(|| self.begins(&actions, &asked)));
            let mut held = queue.borrow_mut();
            let asking = held.get_or_insert_with(EngineAsks::start);
            // What takes long isn't waited for: nor is a save by itself.
            let edit = (!long && asked.changes_the_song()).then(|| apart.at_window.edit());
            asking.ask(apart, actions, asked, self.platform.studio.borrow().source.get(), edit);
        }
    }

    /// A read for the audio editor, on the same thread, in its turn: what's
    /// said lands in `audio_reads` with its number.
    fn read_engine(&self, number: u64, query: editing::EditQuery) {
        let wanted = if matches!(query, editing::EditQuery::Judge { .. }) {
            AskedFor::Judged(number)
        } else {
            AskedFor::Preview(number)
        };
        let Some(apart) = self.platform.studio.borrow().apart() else {
            return;
        };
        self.send_asks(&apart, vec![(Action::EditRead(query), wanted)]);
    }

    /// What an edit would do, worked out for the Clean Up window once it has
    /// asked for nothing else for a moment ([`ask_clean_up`](Self::ask_clean_up)).
    pub(crate) fn preview_clean_up(&self, number: u64, request: item_editing::ArrangeRequest) {
        let due = self.now() + PREVIEW_AFTER_MS;
        self.clean_up_wanted.replace(Some(PreviewWanted { due, number, request }));
    }

    /// The Clean Up window's ask, sent when its moment has come: never while
    /// an edit is worked out, which is about to change what it hears.
    fn ask_clean_up(&self) {
        let due = self
            .clean_up_wanted
            .borrow()
            .as_ref()
            .is_some_and(|wanted| self.now() >= wanted.due);
        if !due || self.still_working().0 > 0 {
            return;
        }
        let Some(PreviewWanted { number, request, .. }) = self.clean_up_wanted.take() else {
            return;
        };
        let Some(apart) = self.platform.studio.borrow().apart() else {
            return;
        };
        let query = Action::ArrangeRead(item_editing::ArrangeQuery::PreviewEdit { request });
        self.send_asks(&apart, vec![(query, AskedFor::CleanUp(number))]);
    }

    /// The drum markers have changed: they're listened to again once they've
    /// stopped ([`ask_no_hit`](Self::ask_no_hit)).
    pub(crate) fn listen_for_hits(&self) {
        self.no_hit_wanted.set(Some(self.now() + PREVIEW_AFTER_MS));
        let mut said = self.no_hit_said;
        if !said.peek().listening {
            said.write().listening = true;
        }
    }

    /// Every kit's markers listened to, one ask a kit, once the last are
    /// answered and nothing is about to change them.
    fn ask_no_hit(&self) {
        let due = self.no_hit_wanted.get().is_some_and(|due| self.now() >= due);
        if !due || self.still_working().0 > 0 || !self.no_hit_asked.borrow().is_empty() {
            return;
        }
        let Some(apart) = self.platform.studio.borrow().apart() else {
            return;
        };
        self.no_hit_wanted.take();
        let kits: Vec<editing::EditGroupId> = {
            let project = self.project.peek();
            let marked = project
                .editing
                .groups()
                .iter()
                .filter(|group| !group.events.is_empty() && matches!(group.preset.name.as_str(), "drums" | "percussion"));
            marked.map(|group| group.id).collect()
        };
        let mut said = self.no_hit_said;
        if kits.is_empty() {
            said.set(no_hit_view::Said::default());
            return;
        }
        let ask = |group: &editing::EditGroupId| {
            let query = editing::EditQuery::NoHit {
                group: *group,
                span: None,
                limit: None,
            };
            (Action::EditRead(query), AskedFor::NoHit(*group))
        };
        let asks = kits.iter().map(ask).collect();
        *self.no_hit_asked.borrow_mut() = kits;
        self.send_asks(&apart, asks);
    }

    /// What was heard under one kit's markers, beside the others'.
    fn no_hit_answered(&self, kit: editing::EditGroupId, answer: Result<Option<serde_json::Value>, actions::Refusal>) {
        self.no_hit_asked.borrow_mut().retain(|asked| *asked != kit);
        let refused = answer.as_ref().err().map(ToString::to_string);
        let mut said = self.no_hit_said;
        let mut said = said.write();
        let kits = self.project.peek().editing.clone();
        let mut heard: Vec<_> = said
            .heard
            .iter()
            .filter(|(id, _)| *id != kit && kits.group(*id).is_some())
            .cloned()
            .collect();
        if let Some(editing::EditAnswer::NoHit(found)) = answered(answer) {
            heard.push((kit, found));
        }
        said.heard = Rc::new(heard);
        said.refused = refused;
        said.listening = !self.no_hit_asked.borrow().is_empty() || self.no_hit_wanted.get().is_some();
    }

    /// The song has changed: its mix is checked again once it has stopped
    /// ([`ask_mix_check`](Self::ask_mix_check)).
    pub(crate) fn check_mix(&self) {
        self.mix_check_wanted.set(Some(self.now() + PREVIEW_AFTER_MS));
    }

    /// The mix checked, when its moment has come and nothing is about to
    /// change it.
    fn ask_mix_check(&self) {
        let due = self.mix_check_wanted.get().is_some_and(|due| self.now() >= due);
        if due && self.still_working().0 == 0 {
            self.mix_check_wanted.take();
            self.ask_mix(None);
        }
    }

    /// The mix checked and `span` of it listened to.
    pub(crate) fn listen_to_mix(&self, span: render::Span) {
        let mut said = self.mix_check_said;
        said.write().listening = Some(span);
        self.ask_mix(Some(span));
    }

    fn ask_mix(&self, listen: Option<render::Span>) {
        let Some(apart) = self.platform.studio.borrow().apart() else {
            self.mix_checked(listen, Err("the engine isn't here to check it".to_owned()));
            return;
        };
        let query = mix_check::MixCheckQuery::CheckMix {
            tracks: std::collections::BTreeSet::default(),
            listen,
            intended: true,
        };
        self.send_asks(&apart, vec![(Action::MixCheck(query), AskedFor::MixCheck(listen))]);
    }

    fn mix_checked(&self, listened: Option<render::Span>, report: Result<mix_checking::Report, String>) {
        let mut said = self.mix_check_said;
        let mut said = said.write();
        match report {
            Ok(report) => said.take(listened, report),
            Err(why) => {
                if listened.is_some() {
                    said.listening = None;
                }
                said.refused = Some(why);
            }
        }
    }

    /// What an edit of the `named` items made is selected with them, as its
    /// key does: the next edit reaches all of it (Put Back joins the pieces).
    fn select_made(&self, named: &[item::ItemId], answer: serde_json::Value) {
        let Ok(report) = serde_json::from_value::<item_editing::Report>(answer) else {
            return;
        };
        let items = {
            let studio = self.platform.studio.borrow();
            let project = studio.project();
            let selected = &studio.timeline().presence.items;
            with_made(named, report.made, selected, |id| project.items.get(id).is_some())
        };
        if let Some((items, how)) = items {
            self.run(timeline::TimelineAction::SelectItems { items, how }.into());
        }
    }

    fn touch_control(&self, address: parameters::Address) {
        let project = self.project.peek();
        if self.transport.peek().playing
            && project.mode_for(&address) == automation::Mode::Read
            && project.automation.on(&address).is_some_and(|lane| project.plays(lane))
        {
            let mut until = self.status.read_until;
            if until.peek().is_none_or(|end| end < self.now() + 1800.) {
                until.set(Some(self.now() + 2400.));
            }
        }
        self.platform.studio.borrow_mut().touched_control = Some(address);
    }

    /// The rides this window's hand finished, each written as its own step
    /// here: this person's undo takes it back.
    fn write_passes(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let by = self.platform.studio.borrow().who().author;
        if let Some(address) = hub.borrow().engine().take_editor_touch() {
            self.touch_control(address);
        }
        let passes = hub.borrow().engine().take_passes(by);
        for step in passes {
            let step = timeline_view_model::riding::seen(&self.project.peek(), step);
            self.run_actions(step.into_iter().filter_map(named).collect());
        }
    }

    /// Undo in the middle of a ride takes back the ride. One let go of just
    /// now becomes a step first, the one this undo takes back.
    fn undo_takes_back_a_ride(&self) -> bool {
        let Some(hub) = &self.platform.hub else { return false };
        self.write_passes();
        let by = self.platform.studio.borrow().who().author;
        let taken = hub.borrow().engine().take_back_rides(by);
        if taken {
            self.follow_rides();
            let mut line = self.told;
            line.set(Some("Took back the automation being written.".into()));
        }
        taken
    }

    /// What's being ridden, for the lanes and the faders that show it. Where
    /// the lanes are put away, only the ridden one comes out.
    fn follow_rides(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let mut riding = self.riding;
        let all = self.timeline.peek().view.automation;
        // Asked every frame: nothing is copied, or told, till a hand moves.
        if !hub.borrow().engine().rides_on(&riding.peek().under_way) {
            if all && !riding.peek().alone.is_empty() {
                riding.write().keep_alone(all);
            }
            return;
        }
        let mut now = riding.write();
        if let Some(made) = hub.borrow().engine().riding(&mut now.under_way) {
            now.made = made;
        }
        now.keep_alone(all);
    }

    /// The engine's answers to what it was asked apart, taken in: a comp's
    /// best proposed is applied as one step, a refusal said.
    #[tracing::instrument(skip_all, name = "ui.engine_answers")]
    fn take_engine_answers(&self) {
        self.follow_open_song();
        let mut answers = Vec::new();
        for queue in [&self.engine_asks, &self.saves, &self.computing, &self.measurements, &self.searches] {
            answers.extend(queue.borrow().iter().flat_map(EngineAsks::answers));
        }
        // Of a song no longer open, or stopped: nobody's now.
        answers.retain(|(ran, _, _)| ran.song == self.asked_on.get() && !ran.long.as_ref().is_some_and(|long| long.stopped()));
        for (ran, asked, source) in answers {
            // What comes of it is its asker's, an agent's too, not this
            // window's person's.
            self.from(source, || self.take_engine_answer(ran, asked));
        }
    }

    /// `asked` is waited for no more.
    fn answered_one(&self, asked: &AskedFor) {
        let less = |mut count: Signal<usize>| {
            let left = count.peek().saturating_sub(1);
            count.set(left);
        };
        if asked.is_waited_for() {
            less(self.engine_busy);
        }
        if let AskedFor::Notes = asked {
            let mut hearing = self.tuning_hearing;
            let left = hearing.peek().saturating_sub(1);
            hearing.set(left);
        }
    }

    /// One answer of [`take_engine_answers`](Self::take_engine_answers).
    fn take_engine_answer(&self, ran: crate::studio::RanApart, asked: AskedFor) {
        self.answered_one(&asked);
        let long = ran.long.as_ref().and_then(|long| self.is_over(long));
        if ran.long.is_none() && asked.changes_the_song() {
            self.working.set(self.working.get().saturating_sub(1));
        }
        if let AskedFor::Preview(number) = asked {
            // Refused, there's nothing to show: the bar says so by
            // saying nothing.
            let said = answered(ran.answer).and_then(|answer| {
                if let editing::EditAnswer::Preview(said) = answer {
                    Some(Rc::new(said))
                } else {
                    None
                }
            });
            let mut reads = self.audio_reads;
            reads.write().preview = Some((number, said));
            return;
        }
        if let AskedFor::Judged(number) = asked {
            let said = answered(ran.answer).and_then(|answer| {
                if let editing::EditAnswer::Judge(said) = answer {
                    Some(Rc::new(said))
                } else {
                    None
                }
            });
            let mut reads = self.audio_reads;
            reads.write().judged = Some((number, said));
            return;
        }
        if let AskedFor::Levels(item) = asked {
            let said = ran.answer.ok().flatten().and_then(|value| serde_json::from_value(value).ok());
            let mut reads = self.audio_reads;
            reads.write().levels = Some((item, said));
            return;
        }
        if let AskedFor::NoHit(kit) = asked {
            self.no_hit_answered(kit, ran.answer);
            return;
        }
        if let AskedFor::MixCheck(listened) = asked {
            let report = ran
                .answer
                .map_err(|why| why.to_string())
                .and_then(|value| serde_json::from_value(value.unwrap_or_default()).map_err(|why| why.to_string()));
            self.mix_checked(listened, report);
            return;
        }
        if let AskedFor::CleanUp(number) = asked {
            let report = ran.answer.map_err(|why| why.to_string()).and_then(|value| {
                serde_json::from_value(value.unwrap_or_default())
                    .map(Rc::new)
                    .map_err(|why| why.to_string())
            });
            let mut said = self.clean_up_said;
            said.set(clean_up_view::Said {
                number,
                report: Some(report),
            });
            return;
        }
        if let Some(before) = ran.stepped_from {
            self.platform
                .studio
                .borrow_mut()
                .stepped_apart(ran.song, before, ran.way, ran.called);
        }
        if matches!(asked, AskedFor::Reverse(_)) {
            self.platform.studio.borrow().host().finish_reversal();
        }
        if let AskedFor::Reverse(key) = &asked
            && let Some(queue) = self.engine_asks.borrow().as_ref()
            && let Some(lag) = &queue.lag
        {
            let studio = self.platform.studio.borrow();
            if let Some(apart) = studio.apart() {
                lag.observe(key.number, apart, studio.version());
            }
        }
        if matches!(asked, AskedFor::Save(_) | AskedFor::SaveAs(_)) {
            let mut saving = self.status.saving;
            let left = self.save_count.get().saturating_sub(1);
            self.save_count.set(left);
            if left == 0 {
                self.saving_since.set(None);
                saving.set(false);
            }
            // Saved elsewhere, the song is in that folder from here on.
            if matches!(asked, AskedFor::SaveAs(_))
                && ran.answer.is_ok()
                && let (Some(places), Some(hub)) = (&self.platform.home, &self.platform.hub)
            {
                places.holds_the_open_song(&hub.borrow());
            }
            let mut failure = self.status.save_error;
            failure.set(ran.answer.err().map(|why| why.to_string()));
            return;
        }
        match (ran.answer, asked) {
            (Ok(Some(value)), AskedFor::Sung { item, source, song, tries }) => {
                if let Ok(vocal_tuning::TuningAnswer::Curve(curve)) = serde_json::from_value(value) {
                    let mut heard = self.tuning_heard;
                    // Another take was chosen here, and the engine hadn't
                    // heard of it yet: asked again.
                    if curve.source != source.0 && heard.peek().song() == song && tries < 50 {
                        self.ask_sung(item, tries + 1);
                    }
                    heard
                        .write()
                        .take_in(song, media::MediaId(curve.source.clone()), Rc::new((&curve).into()));
                }
            }
            (Ok(Some(value)), AskedFor::BestComp(folder)) => {
                if let Ok(comping::CompAnalysisAnswer::Best { choices, reasons, .. }) = serde_json::from_value(value) {
                    self.apply_best_comp(long.map(|long| long.on), folder, choices, reasons);
                }
            }
            (Ok(Some(value)), AskedFor::Cursor) => {
                if let Some(at) = value.get("at").and_then(serde_json::Value::as_f64) {
                    self.run(timeline::TimelineAction::SetEditCursor { at }.into());
                }
            }
            // Another song opened while the engine listened.
            (Ok(_), AskedFor::Staging(song, _)) if song != self.song_file() => {
                let mut refused = self.refused;
                refused.set(Some("Another song is open now: no gain was staged".into()));
            }
            (Ok(Some(value)), AskedFor::Staging(_, preview)) => {
                // Set here, not in the engine: one step this window undoes.
                if let Ok(staged) = serde_json::from_value::<gain_staging::Staged>(value) {
                    if preview {
                        self.level_preview.clone().set(Some(staged));
                        return;
                    }
                    if staged.control == gain_staging::Where::LockShortTerm && staged.moves.iter().any(|m| m.held.is_some()) {
                        let mut refused = self.refused;
                        refused.set(Some(gain_staging::Refused::Unreachable.to_string()));
                        return;
                    }
                    if let Some(peak) = staged.peak_that_held_all() {
                        let mut refused = self.refused;
                        let most = staged.target.max_true_peak;
                        refused.set(Some(format!("Not raised: it peaks at {peak:.1} dB, over {most:.1}")));
                    } else if staged.none_in_reach() {
                        let mut refused = self.refused;
                        refused.set(Some("A trim isn't on what other tracks send here: stage the fader".into()));
                    }
                    let made = studio_engine::gain_staged(&staged, &self.platform.studio.borrow().project());
                    self.run_actions(made.into_iter().filter_map(named).collect());
                }
            }
            (Ok(Some(value)), AskedFor::MissingMedia) => {
                if let Ok(finding) = serde_json::from_value(value) {
                    self.media_looked_for(finding);
                }
            }
            (Ok(Some(value)), AskedFor::Pieces(named)) => self.select_made(&named, value),
            (Ok(Some(value)), AskedFor::Notes) => {
                if let Some(why) = unheard(&value) {
                    let mut refused = self.refused;
                    refused.set(Some(why));
                }
            }
            (Ok(_), _) => {}
            (Err(why), _) if why.is_a_stop() => {}
            (Err(why), _) => {
                let mut refused = self.refused;
                refused.set(Some(self.words(&why)));
            }
        }
        self.redraw();
    }

    /// What the engine came to looking for a song's media as it opened,
    /// shown once.
    fn take_media_finding(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let Some((look, finding)) = hub.borrow().engine().media_finding_after(self.media_look.get()) else {
            return;
        };
        self.media_look.set(look);
        // They're on the computer the song is on.
        if hub.borrow().engine().is_elsewhere() {
            return;
        }
        let mut shown = self.missing_media;
        shown.set((!finding.is_empty()).then_some(finding));
    }

    /// Which of the song's effects the engine can't run.
    fn follow_effects(&self) {
        let Some(off) = self.platform.hub.as_ref().and_then(|hub| hub.borrow().engine().effects_off()) else {
            return;
        };
        let mut missing = self.unavailable_slots;
        let ids: Vec<_> = off.iter().filter_map(studio_engine::EffectOff::slot).collect();
        if *missing.peek() != ids {
            missing.set(ids);
        }
        let now = crate::effects_not_running::of_the_song(&self.project.peek(), &off);
        let mut shown = self.effects_not_running;
        if *shown.peek() != now {
            shown.set(now);
        }
        let mut shown = self.effects_off;
        if *shown.peek() != off {
            shown.set(off);
        }
    }

    /// How the song imported differs from its file.
    fn follow_import(&self) {
        let Some(now) = self.platform.hub.as_ref().map(|hub| hub.borrow().engine().not_imported()) else {
            return;
        };
        let mut shown = self.not_imported;
        if *shown.peek() != now {
            shown.set(now);
        }
    }

    /// Whether the song's edits are safe on disk: said while they can't be
    /// written, as is what the engine did by itself (a recording stopped);
    /// and a song with no folder of its own given one once it's edited.
    fn follow_kept(&self, now: f64) {
        let Some(hub) = &self.platform.hub else { return };
        let engine = hub.borrow().engine().clone();
        if let std::task::Poll::Ready(why) = engine.unwritten() {
            let mut shown = self.unwritten;
            if *shown.peek() != why {
                shown.set(why);
            }
        }
        engine.look_outside();
        let playing = self.transport.peek().playing;
        // While it's being changed it says nothing: as it was, till then.
        if let Some((_, said)) = engine.song_stands() {
            let version = self.platform.studio.borrow().version();
            self.status.came_back.follow(said, version, playing);
        }
        // The first window's to say and to do; a headless one leaves
        // nothing behind.
        let Some(places) = self.platform.home.as_ref().filter(|_| self.platform.kind != "headless") else {
            return;
        };
        // One at a time: the next once this one is closed.
        let mut line = self.told;
        if line.peek().is_none()
            && let Some(told) = engine.take_told()
        {
            line.set(Some(told));
        }
        // What's opening may be taking the place of the song looked at.
        if hub.borrow().opening_in_window() {
            return;
        }
        let mut keeping = self.keeping.borrow_mut();
        if let Some(going) = &keeping.going {
            let Some(over) = going.over() else { return };
            let (document, folder) = (going.document, going.folder.clone());
            keeping.going = None;
            match over {
                Ok(None) => {}
                Ok(Some(folder)) => {
                    keeping.failed = None;
                    engine.tell(format!("This song is kept in {} from now on.", folder.display()));
                }
                Err(why) => {
                    keeping.failed = Some((document, folder, now + KEEP_AGAIN_MS));
                    engine.tell(format!("This song has no folder of its own, and couldn't be saved in one: {why}"));
                }
            }
            return;
        }
        // Only untitled songs need a home. The folder has its own published
        // snapshot. Asking for the document id first would take the writer's
        // lock while a named song is being saved.
        if engine.session_folder().is_some() {
            return;
        }
        let document = engine.document();
        if keeping
            .failed
            .as_ref()
            .is_some_and(|(of, _, again)| *of == document && now < *again)
        {
            return;
        }
        let Some(folder) = engine.untitled_home() else { return };
        // The same folder again, for the same song.
        let folder = match keeping.failed.take() {
            Some((of, before, _)) if of == document => before,
            _ => folder,
        };
        match crate::launcher::keep_untitled(&engine, places, document, folder.clone()) {
            Ok(going) => keeping.going = Some(going),
            Err(why) => {
                keeping.failed = Some((document, folder, now + KEEP_AGAIN_MS));
                engine.tell(format!("This song has no folder of its own, and couldn't be saved in one: {why}"));
            }
        }
    }

    /// The folder the open song names its media from: its own, or the one
    /// of the project file it was opened from.
    fn media_folder(&self) -> Option<std::path::PathBuf> {
        let hub = self.platform.hub.as_ref()?.borrow();
        hub.session_folder()
            .or_else(|| Some(hub.engine().imported_from()?.parent()?.to_path_buf()))
    }

    /// The open song's name, as its tab shows it.
    pub(crate) fn follow_song_name(&self) {
        let Some(hub) = &self.platform.hub else { return };
        // One on another computer has no folder here: that one says its name.
        let there = crate::machines::song_there();
        // Looked up once a song: even checking a folder's metadata can block
        // a frame on a busy volume.
        let name = {
            let hub = hub.borrow();
            let folder = hub.session_folder().filter(|_| there.is_none());
            if folder.is_some() && *self.song_named.borrow() == folder {
                return;
            }
            self.song_named.borrow_mut().clone_from(&folder);
            match folder {
                Some(folder) => Some(studio_engine::song_name(&folder)),
                None => there.or_else(|| {
                    let file = hub.engine().imported_from()?;
                    Some(file.file_stem()?.to_string_lossy().into_owned())
                }),
            }
        };
        let mut shown = self.song_name;
        if *shown.peek() != name {
            shown.set(name);
        }
    }

    /// Tracks brought to a loudness: the engine listens, off this thread,
    /// and what it proposes is set as this window's own step.
    pub fn stage_gains(&self, wanted: gain_staging::MatchLoudness) {
        let measured = gain_staging::MatchLoudness { dry_run: true, ..wanted };
        self.ask_apart(vec![(
            gain_staging::GainStagingAction::MatchLoudness(measured).into(),
            AskedFor::Staging(self.song_file(), wanted.dry_run),
        )]);
    }

    /// Where the open song is: its session's folder and the file it came
    /// from. Another song is another of them.
    fn song_file(&self) -> (Option<std::path::PathBuf>, Option<std::path::PathBuf>) {
        let hub = self.platform.hub.as_ref().map(|hub| hub.borrow());
        hub.map(|hub| (hub.session_folder(), hub.engine().imported_from()))
            .unwrap_or_default()
    }

    /// The song's missing files looked for, in `folder` or beside the song,
    /// off this thread: what is found is played as this window's own step
    /// ([`media_looked_for`](Self::media_looked_for)), so it undoes here.
    pub fn look_for_media(&self, folder: Option<&std::path::Path>) {
        let folder = folder.map(|folder| folder.display().to_string());
        self.ask_apart(vec![(
            Action::MediaFinding(media_finding::MediaFindingAction::FindMissing { folder, dry_run: true }),
            AskedFor::MissingMedia,
        )]);
    }

    /// The answer to [`look_for_media`](Self::look_for_media).
    fn media_looked_for(&self, finding: media_finding::Finding) {
        let actions = studio_engine::relinked(&self.platform.studio.borrow().project(), &finding.found);
        if !actions.is_empty() {
            self.run_actions(actions.into_iter().filter_map(named).collect());
        }
        let mut shown = self.missing_media;
        shown.set((!finding.is_empty()).then_some(finding));
    }

    /// The folder the chooser starts in: the one over the song's, where the
    /// songs beside it are; else where songs are kept; else the disk.
    #[must_use]
    pub fn folder_to_start_in(&self) -> std::path::PathBuf {
        let hub = self.platform.hub.as_ref();
        let song = hub.and_then(|hub| {
            hub.borrow()
                .engine()
                .imported_from()
                .and_then(|file| file.parent().map(std::path::Path::to_path_buf))
                .or_else(|| hub.borrow().session_folder())
        });
        song.and_then(|folder| folder.parent().map(std::path::Path::to_path_buf))
            .or_else(|| self.platform.home.as_ref().map(|home| home.home.songs.clone()))
            .filter(|folder| folder.is_dir())
            .or_else(std::env::home_dir)
            .unwrap_or_else(|| std::path::PathBuf::from("/"))
    }

    /// The song has no folder of its own yet: the chooser opened on where to
    /// make one, called as the project file it came from.
    fn choose_first_save(&self) {
        let from = self.platform.hub.as_ref().and_then(|hub| hub.borrow().engine().imported_from());
        let name = from
            .as_deref()
            .and_then(std::path::Path::file_stem)
            .map_or_else(|| "Untitled".to_owned(), |stem| stem.to_string_lossy().into_owned());
        let songs = self
            .platform
            .home
            .as_ref()
            .map(|home| home.home.songs.clone())
            // A fresh profile has no Songs folder yet. The first save
            // creates it along with the song, where Add songs looks.
            .filter(|songs| !songs.exists() || songs.is_dir())
            // Nor made while its drive is away.
            .filter(|songs| !launcher_home::drive::is_away(songs));
        let mut picking = self.picking;
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::FirstSave { name },
            at: songs.unwrap_or_else(|| self.folder_to_start_in()),
        }));
    }

    pub(crate) fn choose_project(&self) {
        let near = self.folder_to_start_in();
        // Nothing open and no songs kept yet: the person's own folder.
        let at = match std::env::home_dir() {
            Some(home) if near.parent().is_none() => home,
            _ => near,
        };
        let mut picking = self.picking;
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::OpenProject,
            at,
        }));
    }

    /// Another copy of the song, looked for beside it.
    pub(crate) fn choose_copy(&self) {
        let song = self.platform.hub.as_ref().and_then(|hub| hub.borrow().session_folder());
        let Some(song) = song else {
            let mut refused = self.refused;
            refused.set(Some("Save the song first: a copy is brought into a saved one".into()));
            return;
        };
        let mut picking = self.picking;
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::Copy,
            at: song.parent().map(std::path::Path::to_path_buf).unwrap_or(song),
        }));
    }

    /// The folder chosen, used for what it was chosen for.
    pub fn folder_picked(&self, what: &crate::folder_pick::For, folder: &std::path::Path) {
        match what {
            crate::folder_pick::For::Copy => crate::copy_merge::look(self, folder),
            crate::folder_pick::For::OpenProject => {
                crate::launcher::press_open(self, &folder.display().to_string());
            }
            crate::folder_pick::For::BassPresets(chosen)
            | crate::folder_pick::For::Browser(chosen)
            | crate::folder_pick::For::Masters(chosen)
            | crate::folder_pick::For::Package(chosen)
            | crate::folder_pick::For::Recovery(chosen) => chosen.call(folder.to_owned()),
            crate::folder_pick::For::MissingMedia => self.look_for_media(Some(folder)),
            crate::folder_pick::For::NewSong { .. } => crate::launcher::press_new_in(self, folder),
            crate::folder_pick::For::FirstSave { .. } => {
                // Use the same folder lock and recent-project registration as
                // an automatic first save. Finish before the next File > Open.
                if let (Some(places), Some(hub)) = (&self.platform.home, &self.platform.hub) {
                    let engine = hub.borrow().engine().clone();
                    let saved = places
                        .locks
                        .take(folder)
                        .and_then(|()| engine.keep_untitled(folder).map_err(|why| why.to_string()));
                    let mut refused = self.refused;
                    refused.set(saved.err().map(|why| format!("Save failed: {why}")));
                    return;
                }
                self.run_action(
                    project_file::ProjectFileAction::SaveSession {
                        to: Some(folder.display().to_string()),
                    }
                    .into(),
                );
            }
        }
    }

    /// The pointer over the arrangement, as the arrangement says it is
    /// (time and track, scroll honoured), or none when it left. Changes our
    /// presence and the pointer's own signal; nothing else.
    pub fn pointer_at(&self, at: Option<timeline_view_model::gesture::PointerAt>) {
        self.point(at.map(|at| Pointer {
            seconds: at.seconds,
            track: at.track,
            tool: Tool::Pointer,
            down: at.across,
        }));
    }

    /// The tool our pointer would take up and what we're in the middle of
    /// in the arrangement: our presence, nothing redrawn here.
    pub fn hold(&self, tool: Tool, gesture: Option<timeline::Gesture>) {
        self.platform.studio.borrow_mut().hold(tool, gesture);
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
    /// Do a setlist's action (`perform.*`: a song or setlist switched to,
    /// one opened or closed) through the hub; refused, the bottom line says why.
    /// The engine's switch runs apart from the frames (a song not made
    /// ready ahead opens its session, the load laid over the window).
    pub fn perform(&self, action: setlist::PerformAction) {
        let Some(hub) = &self.platform.hub else {
            // Its refusal is shown on the window's line (try_perform's).
            let _ = self.try_perform(action);
            return;
        };
        let mut refused = self.refused;
        let started = hub.borrow_mut().perform_apart(action, self.now());
        match started {
            Ok(()) if refused.peek().is_some() => refused.set(None),
            Ok(()) => {}
            Err(why) => refused.set(Some(why.to_string())),
        }
        self.follow_sets(self.now());
        self.redraw();
    }

    /// [`Screen::perform`], answering what happened: a request from
    /// outside the process gets the set's refusal, not only the window.
    pub fn try_perform(&self, action: setlist::PerformAction) -> Result<(), actions::Refusal> {
        let mut refused = self.refused;
        let Some(hub) = &self.platform.hub else {
            refused.set(Some("setlists are played by the studio hosting the session".into()));
            return Err(actions::Refusal::Action(actions::ActionError::NotServed {
                name: Action::Perform(action).name().to_string(),
            }));
        };
        let now = self.now();
        let done = hub.borrow_mut().perform_typed(action, now);
        match &done {
            Ok(()) => {
                if refused.peek().is_some() {
                    refused.set(None);
                }
            }
            Err(why) => refused.set(Some(why.to_string())),
        }
        self.follow_sets(now);
        self.redraw();
        done
    }

    /// The windows follow the engine's song, and the setlist bar what the
    /// hub has open, when either changed.
    #[tracing::instrument(skip_all, name = "ui.follow_sets")]
    fn follow_sets(&self, now: f64) {
        let Some(hub) = &self.platform.hub else { return };
        let followed = hub.borrow_mut().follow(now);
        let revision = hub.borrow().sets_revision();
        if !followed && self.sets_seen.get() == Some(revision) {
            return;
        }
        self.sets_seen.set(Some(revision));
        let (listed, bar, left_at) = {
            let mut hub = hub.borrow_mut();
            let left_at = hub.sets().shown().map(|open| open.left_at.clone()).unwrap_or_default();
            (hub.listed(), hub.bar(), left_at)
        };
        let (set, outlines) = bar.unwrap_or_default();
        // Each written only when it changed, and never while something up
        // the stack is reading it (a press handler that asked for this
        // switch): one that's busy is written on the next frame.
        let all = put(self.setlists, listed) & put(self.set, set) & put(self.outlines, outlines) & put(self.left_at, left_at);
        if !all {
            self.sets_seen.set(None);
        }
        if followed {
            self.redraw();
        }
    }

    /// The window's screen for `platform`: the one made already (the
    /// shell's title bar asks before the window's body does), else made now.
    pub fn of(platform: &Platform) -> Screen {
        if let Some(screen) = platform.screen.borrow().as_ref() {
            return screen.clone();
        }
        // Its signals belong to the window's root, not to whichever part
        // made it first: a part that mounts again (a hot-patch, a remount)
        // finds this same screen, its signals still there.
        // The host owns the slot. Keeping that slot in the Screen it holds
        // would keep the Studio, hub and engine alive after the window closes.
        let window = Platform {
            screen: Default::default(),
            ..platform.clone()
        };
        let screen = dioxus::dioxus_vdom::Runtime::current().in_scope(ScopeId::ROOT, || Screen::new(window));
        *platform.screen.borrow_mut() = Some(screen.clone());
        screen
    }

    /// How tall the setlist's row in the window is: none when it's in the
    /// title bar or no setlist is open.
    pub fn setlist_bar_height(&self) -> f32 {
        let shown = self.setlists.read().iter().any(|listed| listed.shown);
        let session_phone = cfg!(feature = "phone") && crate::launch::product() == crate::launch::Product::Session;
        if shown && !self.in_title_bar.get() && !session_phone {
            setlist_bar::HEIGHT as f32
        } else {
            0.0
        }
    }

    /// How wide the navigator is (0: shut).
    pub fn navigator_width(&self) -> f32 {
        let open = (self.navigator)() && !self.set.read().songs.is_empty();
        if open { setlist_bar::NAVIGATOR_WIDTH as f32 } else { 0.0 }
    }

    pub fn tick(&self) {
        let _span = tracing::info_span!("ui.tick").entered();
        let frame = self.frames.get() + 1;
        self.frames.set(frame);
        let now = self.now();
        self.progress(now);
        let stopped = |nudging: &Nudging| nudging.over || now - nudging.last >= NUDGE_STOPPED_MS;
        if self.nudging.borrow().as_ref().is_some_and(stopped) {
            self.end_nudging(false);
        }
        // No arrangement took the new track to name: one shown later doesn't
        // open its name, and take the keys.
        if self.new_track.peek().is_some() && now - self.new_track_at.get() >= NEW_TRACK_MS {
            let mut waiting = self.new_track;
            waiting.set(None);
        }
        // The song shown's view as it is, before a switch swaps its copy.
        self.song_views
            .borrow_mut()
            .remember(crate::keys::zoom::Framed::of(&self.platform.studio.borrow().timeline().view));
        // An open inside the windows, a step on (the windows follow below
        // once the engine has it); why it failed said in the window.
        let opened = {
            let _span = tracing::info_span!("ui.step_opening").entered();
            self.platform.hub.as_ref().and_then(|hub| hub.borrow_mut().step_opening(now))
        };
        // The song file this was started on, another song's folder around it.
        if let Some(file) = self.platform.home.as_ref().and_then(|places| places.asks.take()) {
            let mut asked = self.status.own_song;
            asked.set(crate::own_song::asked(&file));
        }
        let mut closed_there = self.status.closed_there;
        if let Some(hub) = &self.platform.hub {
            let hub = hub.borrow();
            let changed = hub.joined().and_then(|joined| joined.changed(closed_there.peek().as_ref()));
            if let Some(closed) = changed {
                closed_there.set(closed);
            }
        }
        let stepped = match (&self.platform.hub, &self.platform.home) {
            (Some(hub), Some(places)) => crate::machines::step(&mut hub.borrow_mut(), places, now, opened.as_ref()),
            _ => Ok(false),
        };
        // A song opened from elsewhere is shown, not left behind Home. (A
        // phone has no other window: its Home goes to the song's pages.)
        if stepped == Ok(true) && !cfg!(feature = "phone") && self.screenset().as_deref() == Some(crate::launcher::LAUNCHER) {
            crate::launcher::recall(self, crate::launcher::PROJECT);
        }
        if matches!(&opened, Some(Err(_)))
            && let Some(offer) = self.platform.hub.as_ref().and_then(|hub| hub.borrow_mut().refused_song())
        {
            let mut unreadable = self.status.came_back.unreadable;
            unreadable.set(Some(offer));
        } else if let Err(why) = opened.unwrap_or(Ok(())).and(stepped.map(drop)) {
            let mut refused = self.refused;
            refused.set(Some(why));
        }
        // What a surface's buttons ask of a window, run as its menus run it.
        let asked = self.platform.hub.as_ref().map(|hub| hub.borrow().engine().asked_of_the_window());
        for action in asked.into_iter().flatten() {
            self.run_action(action);
        }
        // Before the answers: an edit that lands is drawn first, and what
        // the Clean Up window wants of the song after it asked then.
        self.ask_clean_up();
        self.ask_no_hit();
        self.ask_mix_check();
        // What the engine is done with is the song's that is open still.
        self.take_engine_answers();
        // First: the engine moved to another song (or session), every
        // window follows before any takes in what arrived.
        self.follow_sets(now);
        #[cfg(feature = "window")]
        crate::kept_view::follow(self, now);
        self.follow_song_view();
        self.turn_page();
        crate::own_windows::follow(self, now);
        let song = self.platform.studio.borrow().songs();
        let mut heard = self.tuning_heard;
        if heard.peek().song() != song {
            heard.set(tuning_editor_view::Heard::of(song));
        }
        if let Some(hub) = &self.platform.hub {
            let mut hub = hub.borrow_mut();
            {
                let _span = tracing::info_span!("engine.receive").entered();
                hub.receive(now);
            }
            if self.platform.keeps_time {
                let _span = tracing::info_span!("engine.keep_time").entered();
                hub.keep_time(now);
            }
            // New peaks, told at most every 150 ms (old Studio's re-cut): a
            // session opening holds a file's peaks after another, and each
            // told draws the arrangement again. The last of a burst is told
            // on a later frame.
            let version = {
                let _span = tracing::info_span!("engine.peaks_version").entered();
                media::PeakStore::version(&*hub.engine().peaks)
            };
            let mut peaks = self.peaks;
            if *peaks.peek() != version && now - self.peaks_told.get() >= PEAKS_EVERY_MS {
                self.peaks_told.set(now);
                peaks.set(version);
            }
            // The picture heard now (video_outlet's rule); a different
            // frame only redraws the panel.
            let engine = hub.engine();
            let frame = if self.has_video.get() {
                engine.picture_at(engine.heard_frame())
            } else {
                None
            };
            let mut picture = self.picture;
            if picture.peek().as_ref().map(|shown| shown.frame) != frame {
                picture.set(frame.and_then(|frame| video_view::picture_of(&engine.video_pool(), frame)));
            }
            // The stage: the engine's lights as they leave it (the bytes DMX
            // out sends), read through the patch; a changed one redraws it.
            let lights = {
                let _span = tracing::info_span!("engine.lights").entered();
                engine.lights()
            };
            let project = self.project.peek();
            // The paired venue's rig (features/lighting/WIRING.md), else
            // the session's own.
            let venue = self
                .venue
                .borrow_mut()
                .of(show_import::pairing::link(&project), &project.show.profile, now, || {
                    show_import::pairing::venue(&project)
                });
            // Drawn again only when the lights, the venue or the project
            // moved: reading every fixture a frame was 40% of an idle
            // stage desk's thread.
            let drawn_from = (
                lights,
                venue.as_ref().map(|venue| std::sync::Arc::as_ptr(venue) as usize),
                self.project_version.borrow().clone(),
            );
            if !drawn_from_again(&self.stage_from, drawn_from) {
                let (patch, fixtures) = venue
                    .as_ref()
                    .map_or((&project.patch, &project.fixtures), |venue| (&venue.patch, &venue.fixtures));
                let stage = stage_picture::picture(patch, fixtures, |universe| {
                    lights.as_ref().and_then(|lights| lights.universe(universe))
                });
                let mut shown = self.stage;
                if shown.peek().as_ref() != Some(&stage) {
                    shown.set(Some(stage));
                }
            }
        }
        if frame % MEDIA_EVERY_FRAMES == 1 {
            self.follow_media();
            self.follow_effects();
            self.follow_import();
        }
        if let Some(command) = self.settings_command.take() {
            self.run_command(command);
        }
        if now - self.theme_looked.get() >= THEME_EVERY_MS {
            self.theme_looked.set(now);
            self.follow_theme_files();
        }
        let studio = &self.platform.studio;
        self.status.copy_merge.follow(|| studio.borrow().version(), now);
        let slow = self.installed_looks.changed.take() || now - self.kept_looked.get() >= KEPT_EVERY_MS;
        let working = self.working.get() != 0 || !self.long.peek().is_empty();
        if slow || working || now - self.status_checked.get() >= 150. {
            self.status_checked.set(now);
            self.say_agents();
            self.status.sample(self, slow);
            let mut until = self.status.read_until;
            if until.peek().is_some_and(|end| end <= now) {
                until.set(None);
            }
        }
        if slow {
            self.kept_looked.set(now);
            self.follow_kept(now);
            if let Some(hub) = &self.platform.hub {
                let settings = hub.borrow().engine().device_settings();
                let display = settings.display;
                if *self.edit_defaults.borrow() != settings.editing {
                    self.platform
                        .studio
                        .borrow_mut()
                        .edit_defaults(&settings.editing, Some(&self.edit_defaults.borrow()));
                    self.edit_defaults.replace(settings.editing);
                    self.redraw();
                }
                self.follow_midi_presets(settings.midi_presets);
                if *self.monitor.peek() != settings.output.monitor {
                    let mut monitor = self.monitor;
                    monitor.set(settings.output.monitor);
                }
                if self.effect_looks.peek().0 != settings.effect_looks {
                    let mut looks = self.effect_looks;
                    looks.set(effect_panel::Looks(settings.effect_looks));
                }
                self.zooming.0.set(crate::settings::zoom(display));
                self.pointer_line.set(display.pointer_line);
                if *self.mixer_master.peek() != display.mixer_master {
                    self.mixer_master.clone().set(display.mixer_master);
                }
                self.meter_hz.set(mixer_view_model::meters::rate(display.meter_hz));
            }
        }
        // Requests from outside the process for this window (an agent's
        // tools), taken in as presses are.
        if let Some(slot) = &self.platform.control {
            let _span = tracing::info_span!("ui.control").entered();
            slot.serve(self, &self.platform);
        }
        // One deferred action a frame, after the engine has had this frame's block.
        self.take_engine_answers();
        self.take_media_finding();
        self.write_passes();
        self.follow_rides();
        let next = self.deferred.borrow_mut().pop_front();
        if let Some(action) = next {
            let _span = tracing::info_span!("ui.deferred").entered();
            // Part of what was noted when it was asked for.
            let _noted = self.macros.part_of_one();
            self.run_action(action);
        }
        let receiving = (!cfg!(target_arch = "wasm32") && tracing::enabled!(target: "studio::edits", tracing::Level::DEBUG))
            .then(std::time::Instant::now);
        let arrived = {
            let _span = tracing::info_span!("session.receive").entered();
            self.platform.studio.borrow_mut().receive(now)
        };
        let remote = receiving.filter(|_| arrived.changed).map(crate::meter::EditTime::started);
        if let Some(batch) = remote {
            batch.mark("received batch");
        }
        self.meter.borrow_mut().took_in(arrived.frames);
        if frame.is_multiple_of(PRESENCE_EVERY_FRAMES) {
            let _span = tracing::info_span!("ui.presence").entered();
            self.say_open();
            let geometry = self.geometry.borrow().clone();
            let mut studio = self.platform.studio.borrow_mut();
            let rows = studio.timeline().view.rows;
            let lanes = geometry
                .as_deref()
                .and_then(|geometry| crate::keys::zoom::Lanes::of(geometry, rows));
            studio.is_drawn(lanes.map_or(0.0, |lanes| lanes.width));
            studio.is_in_midi(self.midi_doing.borrow().clone());
            studio.send_presence(now);
        }
        let beat = self.heartbeat_at.get().unwrap_or(now);
        self.heartbeat_at.set(Some(beat));
        if now - beat >= HEARTBEAT_EVERY_MS {
            self.heartbeat_at.set(Some(now));
            self.follow_song_name();
            let _span = tracing::info_span!("ui.heartbeat").entered();
            self.platform.studio.borrow_mut().heartbeat(now);
            if let Some(hub) = &self.platform.hub {
                hub.borrow_mut().heartbeat(now);
            }
        }
        // The made-up people move (on the clock, not on frames shown: a
        // window with nothing else moving shows them moving), and now and
        // then make an edit.
        if let Some(fakes) = &self.fakes {
            let _span = tracing::info_span!("ui.fakes").entered();
            let stepped = {
                let project = self.project.peek();
                let studio = self.platform.studio.borrow();
                fakes.borrow_mut().step(now / 1_000.0, &project, &studio.timeline().view)
            };
            if let Some((_, Some(edit))) = stepped {
                self.run(edit);
            }
        }
        self.redraw();
        if let Some(batch) = remote {
            batch.mark("refreshed batch");
            if self.platform.presents {
                self.meter.borrow_mut().edited(batch);
            }
        }
        self.follow_transport();
        self.follow_keyboard();
        self.follow_link();
        self.follow_levels(now);
        if frame.is_multiple_of(LIVE_EVERY_FRAMES) {
            self.follow_live();
        }
        if frame.is_multiple_of(PRESETS_EVERY_FRAMES) {
            self.follow_presets();
            self.follow_keymap();
        }
        let report = if self.platform.presents {
            self.meter.borrow_mut().due(now * 1_000.0)
        } else {
            self.meter.borrow_mut().frame(now * 1_000.0)
        };
        self.show(report);
    }

    /// The window presented a frame (the host says so: a redraw), and what
    /// the last one cost when the host's shell timed it.
    pub fn presented(&self, cost: Option<crate::meter::Cost>) {
        let presented = (self.platform.now_ms)();
        // Opt-in bench stream, before the idle-window filter. A blocked
        // gesture can otherwise disappear as a pause between frames.
        tracing::trace!(target: "studio::frames", frame_ms = presented, "redraw");
        self.freezes.borrow_mut().presented(presented);
        self.meter.borrow_mut().redraw_requested(cost, !self.project_behind.get());
        // A scripted run moves the view a step for each frame presented.
        let play = self.bench.borrow_mut().as_mut().is_some_and(crate::benchrun::Run::starts_playing);
        if play {
            self.run_action(transport::TransportAction::Play.into());
        }
        if let Some(run) = self.bench.borrow_mut().as_mut() {
            let folder = self.platform.hub.as_ref().and_then(|hub| hub.borrow().session_folder());
            run.presented(&self.driver, cost.map(|cost| cost.encode), folder.as_deref());
        }
        let now = self.now();
        if let Some(cost) = cost {
            self.meter.borrow_mut().cost(cost);
        }
        let report = self.meter.borrow_mut().frame(now * 1_000.0);
        self.show(report);
    }

    /// A report made: to the metrics and the bottom line, with what the
    /// arrangement did meanwhile.
    fn show(&self, report: Option<Perf>) {
        if let Some(mut report) = report {
            report.arrangement = Some(self.arrangement.report());
            report.mixer = Some(self.mixer.report());
            report.midi = Some(self.midi.report());
            report.audio = Some(self.audio.report());
            report.report();
            let mut perf = self.perf;
            perf.set(Some(report));
        }
    }

    /// The audio editor is shut: a kit heard as it was recorded, to compare
    /// there, plays its edit again.
    pub fn stop_comparing(&self) {
        let lanes = self.project.peek().no_longer_compared();
        if !lanes.is_empty() {
            self.run_audio_edit(audio_editor_view::Edit::Lanes(lanes));
        }
    }

    /// The Signal panel shows the chain of the track `shown` now (none: it's gone).
    pub fn show_chain(&self, shown: Option<track::TrackId>) {
        self.taps.borrow_mut().want(shown);
    }

    /// The Signal panel's tap put on its chain and read (with an engine here).
    #[tracing::instrument(skip_all, name = "ui.follow_live")]
    fn follow_live(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let read = {
            let engine = hub.borrow().engine().clone();
            self.taps
                .borrow_mut()
                .follow(&engine, &self.project.peek(), !self.platform.presents)
        };
        let mut live = self.live;
        if *live.peek() != read {
            live.set(read);
        }
        let mut beat = self.live_beat;
        beat += 1;
    }

    /// A button press or a width entered as one value has no drag to release.
    fn rides_strip_control(&self, action: &project::ProjectAction) -> bool {
        if !self.transport.peek().playing {
            return false;
        }
        let (id, name, value) = match action {
            project::ProjectAction::Mixer(mixer::MixerAction::SetMute { id, muted }) => (*id, parameters::strip::MUTE, f64::from(*muted)),
            project::ProjectAction::Mixer(mixer::MixerAction::SetWidth { id, width }) => (*id, parameters::strip::WIDTH, *width),
            _ => return false,
        };
        let holder = match id {
            mixer::StripId::Track(track) => parameters::Holder::Track(track.0),
            mixer::StripId::Master(_) => parameters::Holder::Master,
        };
        let address = parameters::Address::new(holder, name);
        if !mixer_view_model::modes::is_written(&self.project.peek(), &address) {
            return false;
        }
        self.run_on_engine(Action::AutomationWriting(WritingAction::UntouchedValue {
            address,
            value,
            at: None,
        }))
        .is_ok()
    }

    /// A send's level or pan picked or typed while the song plays: on its
    /// envelope when its track writes, as a wheel's or a key's is. False
    /// for a change like any other, and with no engine here.
    pub(crate) fn rides_a_send(&self, action: &project::ProjectAction) -> bool {
        if !self.transport.peek().playing {
            return false;
        }
        let at = f64::from(*self.playhead.peek());
        let ride = mixer_view_model::sends::ridden(&self.project.peek(), action, at);
        ride.is_some_and(|(address, value)| {
            let ride = WritingAction::UntouchedValue { address, value, at: None };
            self.run_on_engine(Action::AutomationWriting(ride)).is_ok()
        })
    }

    /// `action` run by the engine (its own span, with where it came from):
    /// what this window's copy doesn't do. Not served without an engine.
    pub(crate) fn run_on_engine(&self, action: Action) -> Result<Option<serde_json::Value>, actions::Refusal> {
        let Some(hub) = &self.platform.hub else {
            return Err(actions::Refusal::Action(actions::ActionError::NotServed {
                name: action.name().to_string(),
            }));
        };
        let by = self.platform.studio.borrow().who().author;
        let source = self.platform.studio.borrow().source.get();
        let span = tracing::info_span!("action.run", action = %action.name(), source = source.word(), on = "engine", outcome = tracing::field::Empty);
        let _entered = span.enter();
        let done = hub.borrow().engine().run(Request { by, action });
        span.record("outcome", if done.is_ok() { "done" } else { "refused" });
        done
    }

    /// A change to your keys or mouse map, as the engine keeps it on this
    /// device (`key_bindings.*`), the keymap made again from it straight
    /// away; a refusal on the window's line.
    pub fn change_keys(&self, change: key_bindings::KeyAction) {
        let Some(hub) = &self.platform.hub else { return };
        let by = self.platform.studio.borrow().who().author;
        let action = Action::KeyBindings(change);
        let source = self.platform.studio.borrow().source.get();
        let _span = tracing::info_span!("action.run", action = %action.name(), source = source.word()).entered();
        let done = hub.borrow().engine().run(Request { by, action });
        if let Err(why) = done {
            let mut refused = self.refused;
            refused.set(Some(why.to_string()));
        }
        self.follow_keymap();
    }

    /// Your tools read again when a file in the Tools folder changed.
    fn follow_your_tools(&self) {
        let Some((ids, files)) = self.key_files.borrow_mut().refresh() else {
            return;
        };
        *self.your_tool_ids.borrow_mut() = ids;
        {
            let mut held = self.your_tools.0.borrow_mut();
            *held = (held.0 + 1, crate::your_tools::maker(files));
        }
        let mut version = self.keys_version;
        version += 1;
    }

    /// An action a tool of yours asked for by name, run as this window's
    /// person (`live`: a preview's, run only when it's a window's own);
    /// what's refused said on the window's line.
    pub fn run_call(&self, call: action_call::Call, live: bool) {
        let refused = match actions::Action::from_call(call) {
            Ok(action) => match crate::your_tools::refused(&action, live) {
                None => return self.from(crate::studio::Source::YourTool, || self.run_action(action)),
                Some(why) => why,
            },
            Err(why) => why.to_string(),
        };
        tracing::warn!(%refused, "tools: a call of a tool of yours refused");
        let mut line = self.refused;
        line.set(Some(refused));
    }

    /// How many tracks what's been copied or cut is from (none: a paste has
    /// nothing to put down).
    fn holds_from(&self) -> usize {
        self.held_items.borrow().0.tracks()
    }

    /// Every surface's mouse bindings now, your changes in them.
    pub fn mouse_rows(&self) -> Vec<key_bindings::MouseBinding> {
        crate::keys::mouse_rows(&self.mouse.0.borrow().1, &self.values.0.borrow().1, &self.midi_mouse.0.borrow().1)
    }

    /// The keymap in use (the Action List lists it).
    pub fn keymap(&self) -> std::cell::Ref<'_, key_bindings::KeyBindings> {
        self.keys.borrow()
    }

    /// Your changes to the keys and the mouse map on this device: what the
    /// Action List marks as yours.
    pub fn your_changes(&self) -> key_bindings::KeyBindings {
        self.platform
            .hub
            .as_ref()
            .map(|hub| hub.borrow().engine().device_settings().key_bindings)
            .unwrap_or_default()
    }

    /// The MIDI panels kept on this device in this window's editor, and one
    /// kept (or forgotten) in this window kept on the device.
    fn follow_midi_presets(&self, device: Vec<midi_editor::MidiPreset>) {
        if *self.midi_presets.borrow() != device {
            self.platform.studio.borrow_mut().take_midi_presets(device.clone());
            self.midi_presets.replace(device);
            self.redraw();
            return;
        }
        let ours = self.platform.studio.borrow().midi_view().presets.clone();
        if let Some(hub) = self.platform.hub.as_ref().filter(|_| ours != device) {
            let change = device_settings::DeviceAction::MidiPresets(ours.clone());
            match hub.borrow().engine().change_settings(change) {
                Ok(_) => _ = self.midi_presets.replace(ours),
                Err(why) => tracing::warn!(%why, "the MIDI panels kept couldn't be kept on this device"),
            }
        }
    }

    /// The keymap made again when what it's made from changed: your
    /// changes on this device (`key_bindings.bind` and the rest, kept by the
    /// engine), or a file in your Keymaps folder.
    #[tracing::instrument(skip_all, name = "ui.follow_keymap")]
    pub(crate) fn follow_keymap(&self) {
        self.follow_your_tools();
        let device = self
            .platform
            .hub
            .as_ref()
            .map(|hub| hub.borrow().engine().device_settings().key_bindings)
            .unwrap_or_default();
        let files = self.key_files.borrow().changed;
        let now = (device.yours().cloned(), files, device.mouse().to_vec(), device.reaper);
        if *self.keys_from.borrow() == now {
            return;
        }
        *self.keys.borrow_mut() = self.key_files.borrow().profiles.configured(now.0.as_ref(), now.3.as_ref());
        // A value control's place is the value map's, a `midi.` place the
        // MIDI editor's; every other the arrangement's.
        let mut gestures = now
            .3
            .as_ref()
            .map(|set| factory_settings::reaper_mouse::layout(set, &now.2))
            .unwrap_or_default();
        gestures.extend(now.2.iter().cloned());
        let (values, rest): (Vec<_>, Vec<_>) = gestures
            .into_iter()
            .partition(|change| value_drag::ValueBindings::owns(&change.place));
        let (midi, lanes): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|change| midi_editor_view::model::mouse::MidiBindings::owns(&change.place));
        let (mut mouse, unapplied) = timeline_view_model::bindings::Bindings::default().with(&lanes);
        if let Some(set) = &now.3 {
            mouse.wheel = factory_settings::reaper::wheels(set);
            use timeline_view_model::bindings::{Does, Held, Place};
            mouse.copy_while_dragging = if mouse.does(Place::Item, Held::ALT) == Some(Does::CopyItem) {
                Held::ALT
            } else {
                Held::CTRL
            };
        }
        let (value_map, value_unapplied) = value_drag::ValueBindings::default().with(&values);
        let (midi_map, midi_unapplied) = midi_editor_view::model::mouse::MidiBindings::default().with(&midi);
        let unapplied = unapplied
            .into_iter()
            .map(|u| (u.change, u.why))
            .chain(value_unapplied.into_iter().map(|u| (u.change, u.why)))
            .chain(midi_unapplied.into_iter().map(|u| (u.change, u.why)));
        for (change, why) in unapplied {
            tracing::warn!(place = %change.place, asked = %change.does, why, "keys: a mouse binding of yours didn't apply");
        }
        {
            let mut map = self.mouse.0.borrow_mut();
            *map = (map.0 + 1, mouse);
        }
        {
            let mut map = self.values.0.borrow_mut();
            *map = (map.0 + 1, value_map);
        }
        {
            let mut map = self.midi_mouse.0.borrow_mut();
            *map = (map.0 + 1, midi_map);
        }
        *self.keys_from.borrow_mut() = now;
        let mut version = self.keys_version;
        version += 1;
    }

    /// The engine's presets, set when they changed (a save here or in
    /// another window).
    #[tracing::instrument(skip_all, name = "ui.follow_presets")]
    fn follow_presets(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let now = hub.borrow().engine().presets();
        let mut presets = self.presets;
        if *presets.peek() != now {
            presets.set(now);
        }
    }

    /// The meters, from the engine's, at the meter update rate (on this
    /// frame or a later one, never twice in one), each level falling from
    /// what was shown: set only when a meter moved, so meters at rest
    /// draw nothing.
    #[tracing::instrument(skip_all, name = "ui.follow_levels")]
    fn follow_levels(&self, now_ms: f64) {
        let Some(meters) = &self.meters else { return };
        let (mut pace, last) = self.meter_pace.get();
        let due = pace.due(now_ms, self.meter_hz.get());
        self.meter_pace.set((pace, if due { now_ms } else { last }));
        if !due {
            return;
        }
        let (afresh, mut known) = (meters.measured_afresh(), self.measured_afresh);
        if *known.peek() != afresh {
            known.set(afresh);
        }
        let now = meters.levels();
        let read: Vec<(mixer::StripId, mixer::Levels)> = std::iter::once((mixer::StripId::MASTER, now.master))
            .chain(now.tracks.into_iter().map(|(id, levels)| (mixer::StripId::Track(id), levels)))
            .collect();
        let mut levels = self.levels;
        let shown = mixer_view_model::meters::shown_all(&levels.peek(), &read, ((now_ms - last) / 1_000.0).max(0.0));
        if *levels.peek() != shown {
            levels.set(shown);
        }
    }

    /// The playhead and the transport bar, from the engine's transport.
    /// The transport link as the engine reads it, what the setlist hears
    /// and the song Ableton is in: the mode selector's, told when changed.
    #[tracing::instrument(skip_all, name = "ui.follow_link")]
    fn follow_link(&self) {
        let Some(hub) = &self.platform.hub else { return };
        let (following, hearing, song, offset) = {
            let hub = hub.borrow();
            let engine = hub.engine();
            let following = engine.following();
            let offset = engine.follow_offset_ms();
            let hearing = engine.hearing();
            let (compared, mut shown) = (engine.compared(), self.compared);
            if *shown.peek() != compared {
                shown.set(compared);
            }
            // None: the engine is at work on its mix; the next look says.
            if let Some(mut heard) = engine.mastering_heard() {
                // To a tenth: what's shown.
                heard.louder_db = heard.louder_db.map(|db| (db * 10.0).round() / 10.0);
                let mut mastering = self.mastering;
                if *mastering.peek() != heard {
                    mastering.set(heard);
                }
            }
            let song = match following.place {
                Some(transport_link::Place::Song { entry, .. }) => engine.link_song(entry),
                _ => None,
            };
            (following, hearing, song, offset)
        };
        let (mut link, mut heard, mut link_song, mut link_offset) = (self.link, self.hearing, self.link_song, self.link_offset);
        if *link_offset.peek() != offset {
            link_offset.set(offset);
        }
        if *link.peek() != following {
            link.set(following);
        }
        if *heard.peek() != hearing {
            heard.set(hearing);
        }
        if *link_song.peek() != song {
            link_song.set(song);
        }
    }

    /// The follow offset set to `ms` (a nudge's), as the mode menu's
    /// offset buttons set it: saved with the setlist's follow table.
    /// Where this engine's sound goes now: its output, the master's
    /// outputs, the reference monitor, whether it follows (Ignition's
    /// audio face).
    pub fn audio_now(&self) -> crate::audio_face::Audio {
        let Some(hub) = &self.platform.hub else {
            return crate::audio_face::Audio::default();
        };
        let hub = hub.borrow();
        let engine = hub.engine();
        let outputs = self
            .project
            .peek()
            .mixer
            .settings()
            .master_outputs
            .first()
            .map(|out| (out.outputs.start + 1, out.outputs.start + out.outputs.count.max(1)));
        crate::audio_face::Audio {
            device: engine.device_name(),
            outputs,
            monitor: engine.device_settings().output.reference_monitor.on,
            following: crate::link_mode::follows(&self.link.peek()),
        }
    }

    /// What the title bar's status icons say: the sound card, its
    /// devices, the MIDI inputs, and who else is in the session.
    pub fn status_now(&self) -> crate::status_icons::Reading {
        let others = self
            .people
            .peek()
            .iter()
            .filter(|someone| !someone.is_me)
            .map(|someone| (someone.name.clone(), someone.seat.clone()))
            .collect();
        match &self.platform.hub {
            Some(hub) => crate::status_icons::Reading {
                dropping: self.status.dropping(),
                ..crate::status_icons::reading_for(hub.borrow().engine(), others, &self.project.peek())
            },
            None => crate::status_icons::Reading {
                others,
                ..Default::default()
            },
        }
    }

    /// Where Settings reads and changes the engine: this window's hub, as
    /// this window's person. None with no engine.
    pub fn settings_source(&self) -> Option<crate::settings::Source> {
        let hub = self.platform.hub.clone()?;
        Some(crate::settings::Source {
            hub,
            by: self.platform.studio.borrow().who().author,
            zooming: self.zooming.clone(),
            pointer_line: self.pointer_line.clone(),
            meter_hz: self.meter_hz.clone(),
            looks: self.installed_looks.clone(),
            command: self.settings_command.clone(),
        })
    }

    /// A change asked in the audio panel, run as the engine's action.
    pub fn change_audio(&self, change: crate::status_icons::AudioChange) {
        self.run_action(change.action());
    }

    pub fn set_follow_offset(&self, ms: f64) {
        let Some(hub) = &self.platform.hub else { return };
        let by = self.platform.studio.borrow().who().author;
        let done = hub.borrow().engine().run(Request {
            by,
            action: Action::TransportLink(transport_link::LinkAction::SetFollowOffset { ms }),
        });
        if let Err(why) = done {
            let mut refused = self.refused;
            refused.set(Some(why.to_string()));
        }
        self.follow_link();
    }

    /// A pick of the mode selector's: the link's actions on the engine,
    /// then how songs are heard (reference mode).
    /// Whether the room is blind to the lights (`dmx_output.set_blind`).
    pub fn dmx_blind(&self) -> bool {
        self.platform.hub.as_ref().is_some_and(|hub| hub.borrow().engine().dmx_blind())
    }

    pub fn choose_link_mode(&self, choice: crate::link_mode::Choice) {
        self.choose_link_mode_with(choice, None);
    }

    /// A choice with the password Remote Ableton asks for (wrong or none:
    /// refused, following stays).
    pub fn choose_link_mode_with(&self, choice: crate::link_mode::Choice, password: Option<&str>) {
        let Some(hub) = &self.platform.hub else { return };
        let (changes, hearing) = crate::link_mode::actions(choice, *self.link_offset.peek(), password);
        let by = self.platform.studio.borrow().who().author;
        let mut refused = self.refused;
        for change in changes {
            let done = hub.borrow().engine().run(Request {
                by,
                action: Action::TransportLink(change),
            });
            if let Err(why) = done {
                refused.set(Some(why.to_string()));
                return;
            }
        }
        // Reference mode: the engine's (the setlist's too, when one is open).
        if let Some(by) = hearing {
            let done = hub.borrow().engine().hear(by);
            if let Err(why) = done {
                refused.set(Some(why.to_string()));
            }
        }
        self.follow_link();
    }

    #[tracing::instrument(skip_all, name = "ui.follow_transport")]
    pub(crate) fn follow_transport(&self) {
        let (state, asked, now) = {
            let studio = self.platform.studio.borrow();
            let transport = studio.transport();
            let state = transport.state();
            let elsewhere = self.platform.hub.as_ref().is_some_and(|hub| hub.borrow().engine().is_elsewhere());
            let asked = if elsewhere { transport.sent() } else { state };
            (state, asked, transport.now())
        };
        // What the speakers play is what the device was handed its output
        // latency ago: the cursor is drawn there, where the sound is (as a
        // video's picture is, `Engine::heard_frame`).
        let late = self
            .platform
            .hub
            .as_ref()
            .map_or(0, |hub| hub.borrow().engine().device_status().latency.output_frames);
        let seconds = playhead_seconds(&state, heard(now, late));
        let mut playhead = self.playhead;
        if (*playhead.peek() - seconds).abs() > 0.000_5 {
            playhead.set(seconds);
        }
        let recording = self.platform.studio.borrow().recording();
        let armed = self.project.peek().mixer.strips().filter(|(_, strip)| strip.armed).count();
        let shown = Shown {
            playing: state.playing,
            looping: state.looping,
            asked_playing: asked.playing,
            asked_looping: asked.looping,
            recording,
            armed,
            metronome: state.metronome,
            bpm: state.bpm,
            numerator: state.meter.numerator,
            denominator: state.meter.denominator,
            rate: state.rate.hz(),
            play_rate: state.play_rate,
            preserve_pitch: state.preserve_pitch,
            loop_range: self.platform.studio.borrow().loop_range(),
        };
        let mut transport = self.transport;
        // Where a playback starts: what Play pressed again goes back to.
        let song = self.set.peek().current;
        if shown.playing && !transport.peek().playing {
            self.played_from.set(f64::from(seconds));
        } else if shown.playing && song != self.played_in.get() {
            // The set went on: the song's own start, not a place in the last.
            let started = self.platform.hub.as_ref().and_then(|hub| hub.borrow().engine().started_at());
            self.played_from.set(started.unwrap_or(0.0));
        }
        self.played_in.set(song);
        if *transport.peek() != shown {
            transport.set(shown);
        }
    }
}

/// How far a note being recorded grows at a time while it's held, seconds.
const HELD_GROWS: f64 = 0.05;

/// What's drawn of everyone else: who, and what they're doing.
fn drawn(others: &[Device]) -> Vec<(Author, Presence)> {
    others.iter().map(|device| (device.author, device.presence.clone())).collect()
}

/// `signal` holding `value`: written when it differs. False, and left as
/// it is, while it's borrowed (a reader up the stack): it's written on a
/// later frame instead of panicking (`AlreadyBorrowed`).
fn put<T: PartialEq + 'static>(mut signal: Signal<T>, value: T) -> bool {
    match signal.try_peek() {
        Ok(now) if *now == value => return true,
        Ok(_) => {}
        Err(_) => return false,
    }
    match signal.try_write() {
        Ok(mut held) => {
            *held = value;
            true
        }
        Err(_) => false,
    }
}

/// Where the playhead is, in seconds, on frame `now` of the engine's clock.
pub fn playhead_seconds(state: &TransportState, now: u64) -> f32 {
    state.rate.seconds(state.position_at(now)).0 as f32
}

/// The engine clock's frame being heard at clock frame `now`, `late`
/// frames of output latency after it was handed to the device.
#[must_use]
pub fn heard(now: u64, late: u32) -> u64 {
    now.saturating_sub(u64::from(late))
}

// ── the window ──────────────────────────────────────────────────────────

/// How often [`looks_ahead`] looks whether a song has opened.
const OPENED_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// How often it looks whether an effect's looks are read.
const LOOK_READ_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// Where this build's effects are played, for those with a drawing for it.
const PLACE: Option<effect_face::Place> = if cfg!(feature = "phone") {
    Some(effect_face::Place::Tablet)
} else {
    None
};

/// Once the song is open and nothing else is opening, what its effects are
/// drawn with is read and made, off this thread: the first one opened is
/// there at once. Effects it hasn't are read when they're opened.
async fn looks_ahead(screen: Screen, library: effect_panel::window::PanelLibrary) {
    let used = loop {
        futures_timer::Delay::new(OPENED_EVERY).await;
        let opening = screen.platform.hub.as_ref().is_none_or(|hub| hub.borrow().opening_in_window());
        if opening {
            continue;
        }
        let used = drawn_effects(&screen.project.peek());
        if !used.is_empty() {
            break used;
        }
    };
    for (effect, _) in &used {
        library.want(effect);
    }
    for (effect, face) in &used {
        while library.is_loading(effect) {
            futures_timer::Delay::new(LOOK_READ_EVERY).await;
        }
        let looks = screen.effect_looks.peek().clone();
        library.make_ahead(&looks, effect, face.as_deref(), PLACE);
    }
}

/// The effects of the song we draw, each once with every look its blocks
/// were set to show.
fn drawn_effects(project: &ProjectState) -> std::collections::BTreeSet<(String, Option<String>)> {
    let lanes = project.effects.chains().iter().flat_map(|owned| &owned.chain.lanes);
    lanes
        .flat_map(|lane| &lane.blocks)
        .filter_map(|block| {
            Some((
                block.kind.processor().to_string().strip_prefix("fts:")?.to_owned(),
                block.face.clone(),
            ))
        })
        .collect()
}

/// The window's root. Its body reads no signal, so nothing that changes
/// re-renders it.
#[component]
pub fn App() -> Element {
    let platform: Platform = use_context();
    let screen = use_hook(|| Screen::of(&platform));
    use_context_provider(|| screen.clone());
    let toggling = screen.clone();
    let toggle = use_callback(move |()| toggling.run_command(key_bindings::Command::ToggleMixerMaster));
    use_context_provider(|| mixer_view::MasterSwitch {
        shown: screen.mixer_master,
        toggle,
    });
    let mut prints = screen.print_path;
    let show = use_callback(move |id| prints.set(Some(id)));
    use_context_provider(|| timeline_view::PrintPath(show));
    let mut recorded_tempo = use_signal(|| false);
    let listen = use_callback(move |()| recorded_tempo.set(true));
    use_context_provider(|| timeline_view::RecordedTempo(listen));
    let (runs, bound, held) = (screen.clone(), screen.clone(), screen.clone());
    let run = use_callback(move |(command, here)| runs.run_command_at(command, here));
    let keys = use_callback(move |command: key_bindings::Command| {
        let keymap = bound.keymap();
        let keys = keymap.keys_for(command.name());
        keys.first().map(|keys| action_list::key_words(keys))
    });
    let holds = use_callback(move |()| held.holds_from());
    use_context_provider(|| timeline_view::MenuCommands { run, keys, holds });
    let mut picking = screen.picking;
    let open = use_callback(move |chosen| {
        picking.set(Some(crate::folder_pick::Pick {
            what: crate::folder_pick::For::BassPresets(chosen),
            at: std::env::home_dir().unwrap_or_else(|| std::path::PathBuf::from("/")),
        }))
    });
    use_context_provider(|| signal_view::BassLibrary {
        open,
        scan: crate::replace::bass_channel_state::disk::scan,
        balance: crate::replace::bass_channel_state::disk::balance,
    });
    // The desktop's main window: its live document, for an agent's pointer.
    #[cfg(feature = "window")]
    use_hook(|| {
        if let Some(live) = try_consume_context::<app_shell_native::shot::LiveDocument>() {
            screen.window_pointer.attach(live.document());
        }
    });
    // Every view draws in the window's look.
    use_context_provider(|| theme::current::CurrentLook(screen.look));
    // Every effect panel draws from the faces library, and opens with the
    // look this person chose for its effect.
    let later = crate::launch::product() == crate::launch::Product::Session && !cfg!(target_arch = "wasm32");
    let library = if later { crate::faces::library } else { crate::faces::library_read };
    let faces = effect_panel::window::use_faces_from(library, later);
    let (opened, library) = (screen.clone(), faces.library.clone());
    use_future(move || {
        let (opened, library) = (opened.clone(), library.clone());
        async move {
            if later {
                looks_ahead(opened, library).await;
            }
        }
    });
    use_hook(|| screen.installed_looks.library.set(faces.library.clone()).ok());
    use_context_provider(|| effect_panel::window::OpensWith(screen.effect_looks));
    use_context_provider(|| effect_panel::window::At(PLACE));
    let envelope_request = use_signal(|| None::<effect_panel::window::EnvelopeRequest>);
    use_context_provider(|| effect_panel::window::EnvelopeHost(envelope_request));
    let window = screen.clone();
    let last = use_callback(move |()| {
        let address = window.platform.studio.borrow().touched_control.clone();
        address
            .map(|address| {
                let song = window.project.peek();
                let parameter = parameter_at(&song, &address);
                mixer_view_model::passes::envelope_rows(&song, address, parameter.as_ref())
            })
            .unwrap_or_default()
    });
    use_context_provider(|| timeline_view::LastTouchedMenu(last));
    let writing = screen.clone();
    let window = screen.clone();
    let previews = use_callback(move |strip| {
        let owner = match strip {
            mixer::StripId::Track(id) => automation::ModeOwner::Track(id),
            mixer::StripId::Master(_) => automation::ModeOwner::Master,
        };
        let Some(hub) = &window.platform.hub else { return Vec::new() };
        let song = window.project.peek();
        hub.borrow()
            .engine()
            .previews()
            .into_iter()
            .filter(|a| song.mode_owner(a) == Some(owner))
            .map(|address| {
                let label = timeline_view_model::envelope_name(&song, &address);
                mixer_view_model::list::Row::Pick {
                    label: format!("Punch preview · {label}"),
                    checked: false,
                    edit: mixer_view_model::inserts::Ask::PunchPreview(address),
                }
            })
            .collect()
    });
    let punch = use_callback(move |ask| {
        if let mixer_view_model::inserts::Ask::PunchPreview(address) = ask {
            let _ = writing.run_on_engine(Action::AutomationWriting(WritingAction::PunchPreview { address, at: None }));
        }
    });
    use_context_provider(|| timeline_view::PreviewMenu { previews, punch });
    let window = screen.clone();
    let parameters = use_callback(move |strip| {
        let owner = match strip {
            mixer::StripId::Track(id) => effect_chains::Owner::Track(id),
            mixer::StripId::Master(_) => effect_chains::Owner::Master,
        };
        let mut rows = Vec::new();
        let song = window.project.peek();
        let Some(hub) = &window.platform.hub else { return rows };
        let built_ins = hub.borrow().engine().built_ins();
        for fx in mixer_view_model::fx_rows(&song, owner) {
            let Some((_, _, block)) = song.effects.block(fx.slot.0) else {
                continue;
            };
            let Some(listed) = studio_engine::rig::parameters_of(block, &built_ins) else {
                continue;
            };
            for parameter in listed.into_iter().filter(|p| p.automatable) {
                let address = parameters::Address::new(parameters::Holder::Slot(fx.slot.0), parameter.id.clone());
                let unwritten = song.unwritten(&address, Some(&parameter));
                if let Some(action) = timeline_view_model::envelope::reveal(&song, address, unwritten) {
                    rows.push((format!("{} / {}", fx.name, parameter.name), action));
                }
            }
        }
        rows
    });
    use_context_provider(|| timeline_view::StripParameters(parameters));
    // And the song's tempo: their pictures' beat grids, synced times and a
    // note value typed on a time follow it (read in an effect, not here).
    let transport = screen.transport;
    effect_panel::window::use_tempo(move || Some(transport.read().bpm));
    // The progress bar counts its own parts into the window's counts.
    use_context_provider(|| screen.renders.progress.clone());
    use_context_provider(|| screen.renders.lanes.clone());
    use_context_provider(|| screen.zooming.clone());
    use_context_provider(|| screen.mouse.clone());
    use_context_provider(|| screen.values.clone());
    use_context_provider(|| screen.midi_mouse.clone());
    use_context_provider(|| screen.hit_selection);
    use_context_provider(|| screen.hit_quantize);
    use_context_provider(|| screen.your_tools.clone());
    use_context_provider(|| timeline_view::LookProfile(Signal::new(None)));
    use_context_provider({
        let screen = screen.clone();
        move || timeline_view_model::tools::Calls(Rc::new(move |call, live| screen.run_call(call, live)))
    });
    use_context_provider(|| browser::BrowseFocus(screen.browse_focus));
    use_context_provider(|| browser::BrowseStep(screen.browse_step));
    use_context_provider(|| browser::BrowseSet(screen.browse_set));
    // Every strip's meter signal, for every view in the window that shows
    // meters (the track panel's, the mixer's), fed below from the engine.
    use_context_provider(mixer_store::Meters::new);
    // A window on the display's clock makes the arrangement's items apart
    // from its frames; one on its own clock (headless) in place.
    use_context_provider(|| timeline_view::builder::Apart(platform.kind == "desktop"));
    use_context_provider(|| platform.studio.borrow().layout.clone());
    Renders::count(&screen.renders.root);
    screen.meter.borrow_mut().rendered();

    // A socket request wakes only its window, even between display ticks.
    // Leave presence, playback and deferred actions on their own clock.
    let serving = screen.clone();
    use_future(move || {
        let screen = serving.clone();
        async move {
            if screen.platform.kind == "desktop"
                && let Some(slot) = &screen.platform.control
            {
                loop {
                    slot.inbox.ready(slot.window).await;
                    slot.serve(&screen, &screen.platform);
                }
            }
        }
    });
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

    // Ignition's busk and the lights' link, for the window whatever it
    // shows: a phone can drive the lights with no Ignition tab open.
    crate::lights_busk::use_window_ignition(screen.clone());
    // `studio gallery`: the states a page asks for (ruler, menus, panels), from STUDIO_LAUNCHER_FOLLOW.
    crate::gallery::states::use_follow(&screen);

    let starting = screen.studio().borrow().workspace().clone();
    // Owned by the root: the title bar's tabs and pill read them from
    // outside `App` (app-shell's top bar), so `App`'s scope would leave
    // them dropped under a reader, and warn on every render (#1402).
    let sets = use_hook(move || Signal::new_in_scope(screensets(&starting), ScopeId::ROOT));
    let class = use_window_class(sets);
    let dock = use_dock_provider(sets, class, catalog());
    let song = screen.project;
    use_context_provider(move || dock::host::PanelTitles::new(move |panel| effect_title(song, panel)));
    use_hook({
        let screen = screen.clone();
        move || screen.attach(dock)
    });
    #[cfg(feature = "window")]
    looks::use_measured(&screen);

    // ⌘, and ⌘⇧,: Settings.
    let open_settings = use_open_settings_on(&screen);
    screen.open_settings.set(Some(open_settings));
    // Every press in the window, for an open menu to shut on.
    let mut presses = use_signal(|| 0_u64);
    use_context_provider(|| components::WindowPresses(presses));
    // What a button in a panel drops over the whole window, and how big that is.
    use_context_provider(components::WindowMenu::new);
    let viewport: Option<Viewport> = try_use_context();
    let given: WindowSize = try_use_context().unwrap_or_default();
    let room = use_memo(move || viewport.map_or((f64::from(given.0), f64::from(given.1)), |size| (size.0)()));
    use_context_provider(|| components::WindowRoom(room.into()));
    let small = use_small_window();
    let sized = screen.clone();
    use_effect(move || sized.window_is(small()));
    let over = use_context_provider(|| screen.over.clone());
    // The window's body, focused again when a menu that had the keys goes.
    let mut body = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut panels = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let keys_home = use_callback(move |()| {
        if let Some(body) = body.peek().clone() {
            spawn(async move {
                let _ = body.set_focus(true).await;
            });
        }
    });
    use_context_provider(|| components::WindowKeys(keys_home));
    let lost_keys = try_use_context::<crate::dialogs::KeysHome>();
    #[cfg(feature = "window")]
    let close_prompt = rsx! {crate::closing::ConfirmClose {}};
    #[cfg(not(feature = "window"))]
    let close_prompt = rsx! {};

    rsx! {
        // The mixer's controls are written in Tailwind classes: its compiled sheet.
        style { {mixer_view::TAILWIND_CSS} }
        theme::current::Accent {}
        window_parts::Parts {}
        // The meters' one feed, for the whole window: a leaf, so a meter
        // moving renders only what shows that meter.
        mixer_store::MeterFeed { levels: screen.levels }
        div {
            style: "position:absolute; inset:0; display:flex; flex-direction:column; background:#09090b; color:#e4e4e7; \
                    font-family:system-ui, sans-serif; font-size:13px; overflow:hidden;",
            tabindex: "0",
            // The window takes keys from the start, before anything in it is
            // clicked (a key otherwise goes nowhere until a click focuses it).
            onmounted: move |evt: MountedEvent| {
                body.set(Some(evt.data()));
                if let Some(lost) = &lost_keys {
                    lost.is(evt.data());
                }
                async move {
                    // A host that can't focus leaves keys to the first click.
                    let _ = evt.set_focus(true).await;
                }
            },
            onmousedown: move |_| {
                presses += 1;
                over.pressed();
            },
            // Keys: the profile's (space plays, Ctrl+Z undoes, + zooms…),
            // taken here; the window's own catch (`Hosted`) is for keys
            // pressed on its bars, outside this body.
            onkeydown: {
                let screen = screen.clone();
                move |e: KeyboardEvent| {
                    key_down(&screen, &e);
                    e.stop_propagation();
                }
            },
            // A held first key let go ends its sequence (which-key's hold).
            onkeyup: {
                let screen = screen.clone();
                move |e: KeyboardEvent| {
                    key_up(&screen, &e);
                    e.stop_propagation();
                }
            },
            SetlistBarHere {}
            crate::called::CallBandHere {}
            crate::players::OnYourOwnHere {}
            div { style: "flex:1 1 0; min-height:0; display:flex; position:relative;",
                if shows_place_rail(crate::launch::product(), screen.platform.home.is_some()) {
                    crate::launcher::PlaceRailHere {}
                }
                NavigatorHere {}
                div {
                    style: "flex:1 1 0; min-width:0; display:flex; position:relative;",
                    onmounted: move |e| panels.set(Some(e.data())),
                    onresize: {
                        let across = screen.panels_across.clone();
                        move |_| {
                            let (across, panels) = (across.clone(), panels.peek().clone());
                            async move {
                                if let Some(panels) = panels
                                    && let Ok(rect) = panels.get_client_rect().await
                                {
                                    across.set(Some((rect.origin.x as f32, rect.size.width as f32)));
                                }
                            }
                        }
                    },
                    DockHost {}
                    WhichKeyPopup {}
                    ParameterEnvelopeMenu {}
                }
            }
            crate::record_space::Confirm {}
            leveling::Preview {}
            KeyLine {}
            // Updating even display:none text submits a frame in Blitz.
            if dev_display() == "block" {
                PerfLine {}
            }
            SignalPedalHere {}
            crate::status::Bar {}
            crate::steps::List {}
            // An open inside the window, over everything while it runs.
            crate::opening::OpeningOver {}
            // The lights link's menu, as the mode selector's.
            crate::lights_link::Menu { chip: screen.lights_chip, open: screen.lights_menu }
            // The status icons' panel (Audio's settings, MIDI, Sync).
            StatusPanelHere {}
            crate::monitor::Window {}
            crate::master_history::Window {}
            crate::prints::Window {}
            crate::render_takes::Window {}
            crate::recorded_tempo::Window {open:recorded_tempo}
            ItemEffectsHere {}
            crate::insert_compare::Window {}
            crate::sound_path::Window {}
            crate::versions::Window {}
            // The Render window, over everything while it's open.
            crate::render_window::RenderHere {}
            crate::settings::ExportWarning {}
            // A folder chosen (missing files, an imported song's first save).
            crate::folder_pick::FolderPickHere {}
            crate::came_back::Ask {}
            crate::copy_merge::Ask {}
            crate::came_back::RefusedSong {}
            crate::own_song::Ask {}
            crate::start_here::StartHere {}
            crate::theme_tools::Ask {}
            crate::closed_there::Over {}
            {close_prompt}
            // The title bar's menus (the clock's units, the tempo's note,
            // the timebase, the count-in's bars).
            crate::title_bar::TitleMenuHere {}
            // The recent sessions, under the title bar's Open.
            // (The + menu and the status icons' menus are the window's, over
            // its bars: `tab_strip::TopMenus`.)
            // The mode selector's menu, over everything at the top right
            // (the bar's slot would clip it).
            crate::link_mode::Menu {
                following: screen.link,
                hearing: screen.hearing,
                song: screen.link_song,
                open: screen.link_menu,
                offset: screen.link_offset,
                on_choose: {
                    let screen = screen.clone();
                    move |choice| screen.choose_link_mode(choice)
                },
                on_unlock: {
                    let screen = screen.clone();
                    move |password: String| screen.choose_link_mode_with(crate::link_mode::Choice::Remote, Some(&password))
                },
            }
            components::WindowMenuHere {}
        }
    }
}

/// The title bar's status panel, over the window at its top right, and
/// Settings where it's a drawer.
#[component]
fn StatusPanelHere() -> Element {
    let screen: Screen = use_context();
    let looking = screen.clone();
    let read = use_callback(move |()| {
        let now = looking.status_now();
        // A phone's Settings are here, and it has one device each way: they
        // are listed at no cost.
        match looking.settings_source().filter(|_| cfg!(feature = "phone")) {
            Some(source) => {
                let crate::status_icons::Reading { outputs, inputs, .. } = source.reading();
                crate::status_icons::Reading { outputs, inputs, ..now }
            }
            None => now,
        }
    });
    let changing = screen.clone();
    let mut drawer = screen.settings_drawer;
    rsx! {
        if let Some(section) = drawer() {
            components::OnTop { on_close: move |()| drawer.set(None) }
            div { style: "position:absolute; inset:0; z-index:50; background:rgba(0,0,0,0.4);", onclick: move |_| drawer.set(None) }
            div {
                "data-settings-drawer": "",
                style: "position:absolute; top:0; right:0; bottom:0; display:flex; width:min(560px, 100%); z-index:51; background:#111214; border-left:1px solid #2a2c31;",
                // A phone's window is no wider than this: nothing beside it to press.
                crate::settings::Settings { on_close: move |()| drawer.set(None), read, on_audio: move |change| changing.change_audio(change), section, view: crate::settings::View { engine:screen.platform.hub.as_ref().map(|hub|hub.borrow().engine().clone()),command:screen.settings_command.clone(), looks: screen.installed_looks.clone(), zooming: screen.zooming.clone(), pointer_line: screen.pointer_line.clone(), meter_hz: screen.meter_hz.clone() } }
            }
        }
    }
}

/// Opening Settings, as this window hosts it: a window of its own on the
/// desktop (an app-shell pop-out, reading the engine through the hub), else
/// a drawer over the window (a phone, a headless window).
/// `None`: on the section it last showed (⌘,); a section: straight to it
/// (⌘⇧, and the audio icon: Audio), the open window too.
pub(crate) fn use_open_settings_on(screen: &Screen) -> EventHandler<Option<crate::settings::Section>> {
    #[cfg(all(feature = "window", not(feature = "phone")))]
    let windows: Option<app_shell::ui::Windows> = try_use_context();
    let screen = screen.clone();
    EventHandler::new(move |asked: Option<crate::settings::Section>| {
        let section = asked.unwrap_or_else(crate::settings::last);
        #[cfg(all(feature = "window", not(feature = "phone")))]
        if let (Some(windows), Some(source)) = (&windows, screen.settings_source()) {
            let id = app_shell::WindowId::new(crate::settings::WINDOW);
            crate::settings::hand_over(source, section);
            // An open window takes its section and its engine only as it
            // mounts: it opens again (after a hot-patch, its engine was gone).
            windows.0.close(&id);
            // Room for the Audio page's four numbers in a row, its lists open.
            windows.0.open(
                &id,
                "Settings",
                Some(app_shell::Rect {
                    x: 72.0,
                    y: 48.0,
                    w: 920.0,
                    h: 620.0,
                }),
            );
            return;
        }
        let mut drawer = screen.settings_drawer;
        drawer.set(Some(section));
    })
}

/// Opening Settings on Audio (the audio icon pressed again, its "Audio
/// settings…").
pub(crate) fn use_open_settings(screen: &Screen) -> EventHandler<()> {
    let open = use_open_settings_on(screen);
    EventHandler::new(move |()| open.call(Some(crate::settings::Section::Audio)))
}

/// The window's screen, handed to what the shell draws outside the
/// window's body (its title bar): equal while it's the same screen.
#[derive(Clone)]
pub struct ScreenHandle(pub Screen);

impl PartialEq for ScreenHandle {
    /// The same screen, not an equal one: a window whose content mounts
    /// again (a hot-patch, a remount) has a new screen, and the title bar
    /// must draw from it, not keep the old one's dropped signals.
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0.geometry, &other.0.geometry)
    }
}

/// The setlist's part of the window's title bar (the shell's, to the right
/// of the window's buttons: `native.rs` puts it there), in the window's
/// look: old Studio's top bar. Nothing when no setlist is open.
#[component]
pub fn SetlistTitleHere(screen: ScreenHandle, #[props(default = true)] songs: bool) -> Element {
    // The bar's content is filled once (app-shell's `use_top_bar_span`), so
    // it can draw once more for a screen whose window content has gone (a
    // remount, a hot-patch) before the new one fills it: nothing then. The
    // body, with its hooks, mounts fresh for the new screen.
    if screen.0.lights_chip.try_peek().is_err() {
        return rsx! {};
    }
    rsx! { SetlistTitleBody { screen, songs } }
}

/// What Ignition's control bar has at its right end beside the live state:
/// the phones' chip, the lights on the song or by hand, where the sound
/// goes and what the window follows. The narrower the window, the fewer.
#[component]
pub fn IgnitionStatus(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    if screen.lights_chip.try_peek().is_err() {
        return rsx! {};
    }
    use_context_provider(|| theme::current::CurrentLook(screen.look));
    let viewport: Option<Viewport> = try_use_context();
    let given: Option<WindowSize> = try_use_context();
    let width = match (viewport, given) {
        (Some(Viewport(size)), _) => size().0,
        (None, Some(WindowSize(w, _))) => f64::from(w),
        (None, None) => f64::from(WindowSize::default().0),
    };
    let reading = screen.clone();
    let read_audio = use_callback(move |()| reading.audio_now());
    let monitoring = screen.clone();
    let on_monitor = move |on: bool| {
        monitoring.run_action(Action::AudioOutput(audio_device::OutputAction::SetReferenceMonitor {
            on: Some(on),
            outputs: None,
            master: false,
        }));
    };
    let syncing = screen.clone();
    let read_manual = use_callback(move |()| syncing.desk_live().manual);
    let turning = screen.clone();
    let on_manual = move |on: bool| {
        let _ = turning.run_playback(playback::PlaybackAction::SetManual { on });
    };
    rsx! {
        if screen.lights_chip.read().is_some() && width >= 1180.0 {
            crate::lights_link::ChipFace { chip: screen.lights_chip, open: screen.lights_menu }
        }
        if width >= 1500.0 {
            crate::audio_face::AudioFace { read: read_audio, on_monitor }
        }
        if width >= 1340.0 {
            crate::lights_sync::LightsSyncFace { read: read_manual, on_manual }
        }
        if width >= 1100.0 {
            crate::link_mode::Face { following: screen.link, hearing: screen.hearing, song: screen.link_song, open: screen.link_menu }
        }
    }
}

/// [`SetlistTitleHere`] for a screen that's still there.
#[component]
fn SetlistTitleBody(screen: ScreenHandle, songs: bool) -> Element {
    let screen = screen.0;
    use_context_provider(|| theme::current::CurrentLook(screen.look));
    let viewport: Option<Viewport> = try_use_context();
    let given: Option<WindowSize> = try_use_context();
    let width = match (viewport, given) {
        (Some(Viewport(size)), _) => size().0,
        (None, Some(WindowSize(w, _))) => f64::from(w),
        (None, None) => f64::from(WindowSize::default().0),
    };
    let mut measured = use_signal(|| None::<f64>);
    let reserved = if screen.in_title_bar.get() {
        0.
    } else {
        2. * window_buttons_width(&screen)
    };
    let bar_width = measured().unwrap_or(width) - reserved;
    let groups = crate::title_bar::groups(bar_width);
    let performing = screen.clone();
    let on_perform = use_callback(move |action: setlist::PerformAction| performing.perform(action));
    // Ignition says where its sound goes, beside the link.
    let ignition = crate::launch::product() == crate::launch::Product::Ignition;
    // A narrow window (a phone held sideways) keeps the setlist bar its room:
    // the audio face goes first, then the phones' chip.
    let chip = screen.lights_chip.read().is_some();
    let fixed = crate::link_mode::FACE_WIDTH
        + crate::status_icons::WIDTH
        + if ignition {
            crate::lights_sync::WIDTH + crate::dmx_blind::WIDTH
        } else {
            0.0
        };
    let Faces { audio, chip } = faces_shown(width, fixed, Faces { audio: ignition, chip });
    let audio_width = if ignition {
        crate::lights_sync::WIDTH + crate::dmx_blind::WIDTH
    } else {
        0.0
    } + if audio { crate::audio_face::WIDTH } else { 0.0 };
    // Not on Home, as the mode selector: the commands are a session's.
    let commands = screen.screenset_read().as_deref() != Some(crate::launcher::LAUNCHER) && !ignition;
    let commands_width = if commands { window_buttons_width(&screen) } else { 0.0 };
    let reading = screen.clone();
    let read_audio = use_callback(move |()| reading.audio_now());
    let monitoring = screen.clone();
    let on_monitor = move |on: bool| {
        monitoring.run_action(Action::AudioOutput(audio_device::OutputAction::SetReferenceMonitor {
            on: Some(on),
            outputs: None,
            master: false,
        }))
    };
    let syncing = screen.clone();
    let read_manual = use_callback(move |()| syncing.desk_live().manual);
    let turning = screen.clone();
    let on_manual = move |on: bool| {
        let _ = turning.run_playback(playback::PlaybackAction::SetManual { on });
    };
    let blinding = screen.clone();
    let read_blind = use_callback(move |()| blinding.dmx_blind());
    let turning_blind = screen.clone();
    let on_blind = move |on: bool| turning_blind.run_action(Action::DmxOutput(dmx_out::OutputAction::SetBlind { on }));
    rsx! {
        TitleDrag {
            style: "position:relative; width:100%; height:100%; display:flex; align-items:stretch; min-width:0;",
            // Left · Play/Pause · Record · Right, in the bar's middle
            // whatever is either side (the owner, 2026-12-15).
            // Browser, Mixer, FX, Editor and the progress bar, at the left.
            if commands {
                div {style:"position:absolute; inset:0; pointer-events:none;",
                    onresize:move|evt| if let Ok(size)=evt.get_content_box_size() && size.width>0. && *measured.peek()!=Some(size.width) {measured.set(Some(size.width));}
                }
            }
            if commands && groups.panels {
                crate::title_bar::TitleLeft { screen: ScreenHandle(screen.clone()) }
            }
            if commands && !(screen.render_sheet.read().open && screen.render_sheet.read().page == render_view::Page::Album) {
                crate::title_bar::TitleMiddle { screen: ScreenHandle(screen.clone()), width: bar_width, groups }
            }
            // Its empty space moves the window (a double press zooms it), as
            // the shell's own title does: the setlist's slot would hold it.
            TitleSpace {
                if songs { setlist_bar::SetlistTitle {
                    setlists: screen.setlists,
                    set: screen.set,
                    outlines: screen.outlines,
                    project: screen.project,
                    playhead: screen.playhead,
                    left_at: screen.left_at,
                    navigator: screen.navigator,
                    width: width - commands_width - crate::link_mode::FACE_WIDTH - audio_width - if chip { crate::lights_link::CHIP_WIDTH } else { 0.0 },
                    on_perform,
                } }
            }
            // The click and count-in, the play rate and the timebase: right-aligned.
            if commands && groups.click {
                crate::title_bar::TitleRight { screen: ScreenHandle(screen.clone()), groups }
            }
            // New and Open where there's no menu bar to hold them (a headless
            // window); a native window's are in its File menu (the owner,
            // 2026-12-15).
            if commands && !screen.in_title_bar.get() {
                WindowButtons { screen: ScreenHandle(screen.clone()) }
            }
            // Whether phones can drive the lights (the pass, how many are on),
            // in Ignition; Session's link is in Settings (the owner, 2026-12-15).
            if chip && ignition {
                crate::lights_link::ChipFace { chip: screen.lights_chip, open: screen.lights_menu }
            }
            if ignition {
                crate::lights_sync::LightsSyncFace { read: read_manual, on_manual }
                crate::dmx_blind::DmxBlindFace { read: read_blind, on_blind }
                if audio {
                    crate::audio_face::AudioFace { read: read_audio, on_monitor }
                }
            }
            // The mode selector, at the bar's right end (old Studio's
            // Stems | Reference switch's place).
            // Not on Home: the mode is a session's. Ignition's whole window
            // is Home, and its following is what the lights hang on.
            if ignition {
                crate::link_mode::Face {
                    following: screen.link,
                    hearing: screen.hearing,
                    song: screen.link_song,
                    open: screen.link_menu,
                }
            }
            // (MIDI, Audio and Sync are at the window's very top right, in
            // the tab strip: always there, whatever this bar shows.)
        }
    }
}

/// A change of the layout on show, or the dock's refusal.
fn apply_to_dock(dock: Dock, intent: DockIntent) -> Result<(), workspace::DockError> {
    dock.edit(|space| intent.apply_to(space))
        .map(drop)
        .map_err(|why| crate::dock_actions::refusal(&why))
}

/// A key down in the window: what's typed, the focused panel's tools and
/// the profile's bindings in that panel's context (`Screen::key`). Every
/// window chord (⌘, Settings, ⌘N, ⌘1–9 screensets) is the keymap's.
pub(crate) fn key_down(screen: &Screen, e: &KeyboardEvent) {
    let mut status = screen.status.open;
    match e.key().to_string().as_str() {
        "F8" if e.modifiers().is_empty() => {
            e.prevent_default();
            if !e.is_auto_repeating() {
                status.toggle();
            }
            return;
        }
        "Escape" if *status.peek() => {
            e.prevent_default();
            status.set(false);
            return;
        }
        _ => {}
    }
    // A rack menu can close under the pointer, or a song's row move, leaving
    // the focus on the window. Space and undo still belong to the page.
    let mut sheet = screen.render_sheet;
    if sheet.peek().open
        && sheet.peek().page == render_view::Page::Album
        && let Some(key) = crate::render_window::AlbumKey::of(e)
    {
        e.prevent_default();
        if !e.is_auto_repeating() {
            let pressed = sheet.peek().album_key.0;
            sheet.write().album_key = (pressed + 1, key);
        }
        return;
    }
    let held = e.modifiers();
    // Home isn't a session: no transport, no which-key; its
    // own fields take the typing.
    // (A panel that said the key is its own, Ignition's arrangement
    // there, takes the profile's keys all the same.) Open and New are
    // asked for here as over a song.
    let at_home = screen.screenset().as_deref() == Some(crate::launcher::LAUNCHER);
    if at_home && !screen.key_claimed() && !opens_a_song(&e.key().to_string(), held) {
        // A phone's session is drawn in Home, its keyboard with it.
        let chord = crate::keys::chord(&e.key().to_string(), held.ctrl(), held.alt(), held.shift(), held.meta());
        if !keyboard_focus::typing() && chord.is_some_and(|chord| screen.play_key(&chord, e.is_auto_repeating())) {
            e.prevent_default();
        }
        return;
    }
    // Typing, then the focused panel's tools (a key one used
    // comes with its default prevented), then the bindings in
    // that panel's context: `Screen::key`.
    let used = !e.default_action_enabled();
    // With Option (Alt) held, macOS types a symbol (Option+V
    // is "√"): the key named by where it is on the keyboard.
    let typed = e.key().to_string();
    let key = if held.alt() {
        crate::keys::under_alt(&e.code().to_string()).unwrap_or(typed)
    } else {
        typed
    };
    let chord = crate::keys::chord(&key, held.ctrl(), held.alt(), held.shift(), held.meta());
    if let Some(chord) = chord
        && screen.key(chord, e.is_auto_repeating(), used)
    {
        e.prevent_default();
    }
}

/// Whether `key` is Open's or New's: Ctrl (⌘ on a Mac) with O or N.
fn opens_a_song(key: &str, held: Modifiers) -> bool {
    let one = held.ctrl() != held.meta() && !held.alt() && !held.shift();
    one && matches!(key, "o" | "O" | "n" | "N")
}

#[cfg(test)]
#[test]
fn on_home_open_and_new_are_keys_and_typing_is_not() {
    assert!(opens_a_song("o", Modifiers::CONTROL) && opens_a_song("n", Modifiers::META));
    for (key, held) in [
        ("o", Modifiers::empty()),
        ("O", Modifiers::SHIFT),
        ("s", Modifiers::CONTROL),
        ("o", Modifiers::CONTROL | Modifiers::ALT),
    ] {
        assert!(!opens_a_song(key, held), "{key} {held:?}");
    }
}

/// A key up in the window: a held first key let go ends its sequence.
pub(crate) fn key_up(screen: &Screen, e: &KeyboardEvent) {
    // A key a panel used while it was down (the zoom tool
    // dragged with `z`) comes with its default prevented.
    // (A panel that said the key is its own, Ignition's arrangement
    // there, takes the profile's keys all the same.)
    let released = crate::keys::released(&e.key().to_string());
    if screen.screenset().as_deref() == Some(crate::launcher::LAUNCHER) && !screen.key_claimed() {
        if let Some(key) = released {
            screen.play_key_up(&key);
        }
        return;
    }
    if let Some(key) = released {
        screen.key_up(&key, !e.default_action_enabled());
    }
}

// The title bar's drag rows are the family's (app-frame).
pub(crate) use app_frame::title::{TitleDrag, TitleSpace};

/// The setlist as a row across the window's top, where there's no title
/// bar of the shell's to put it in (a headless window, the harness): the
/// same as the title bar's, at old Studio's bar height.
#[component]
fn SetlistBarHere() -> Element {
    let screen: Screen = use_context();
    if screen.in_title_bar.get() || screen.setlist_bar_height() == 0.0 {
        return rsx! {};
    }
    rsx! {
        div { style: "flex:none; height:{setlist_bar::HEIGHT}px; display:flex;",
            SetlistTitleHere { screen: ScreenHandle(screen.clone()) }
        }
    }
}

/// The setlist's navigator down the window's left, while its switch is on.
#[component]
fn NavigatorHere() -> Element {
    let screen: Screen = use_context();
    let performing = screen.clone();
    let on_perform = use_callback(move |action: setlist::PerformAction| performing.perform(action));
    let seeking = screen.clone();
    let on_seek = use_callback(move |seconds: f64| seeking.run_action(TransportAction::Seek { seconds }.into()));
    rsx! {
        setlist_bar::Navigator {
            set: screen.set,
            outlines: screen.outlines,
            project: screen.project,
            playhead: screen.playhead,
            left_at: screen.left_at,
            navigator: screen.navigator,
            on_perform,
            on_seek,
        }
    }
}

/// What a key pressed did with the keymap: a binding to run, a held key
/// repeating, held for a sequence (or a sequence cancelled), or nothing.
enum Took {
    Run(key_bindings::Binding),
    Repeated,
    Held,
    Not,
}

/// The panels this window offers, each its own component so its hooks
/// and its re-renders are its own. Every one bare: the screenset puts each
/// panel where it goes, and no tab strip sits over any of them (switching
/// layout is switching screenset, not clicking a tab). The kit's `dock`
/// draws a stack's tab strip only for `Chrome::Tabs`.
fn catalog() -> Catalog {
    let kind =
        |kind: &'static str, title: &'static str, short: &'static str, home: Place, chrome: Chrome, render: fn(InstanceId) -> Element| {
            Kind {
                kind,
                title,
                short,
                home,
                chrome,
                attach: None,
                render,
            }
        };
    Catalog::new(vec![
        kind(
            "transport",
            "Transport",
            "▶",
            Place::Edge(Side::Top),
            Chrome::Bare,
            |_| rsx! { TransportPanel {} },
        ),
        kind(
            "arrangement",
            "Arrangement",
            "ARR",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { ArrangementPanel {} },
        ),
        kind(
            "fx-row",
            "FX",
            "FX",
            Place::Edge(Side::Bottom),
            Chrome::Bare,
            |_| rsx! { SignalPanelHere {} },
        ),
        kind(
            "mixer",
            "Mixer",
            "MIX",
            Place::Edge(Side::Bottom),
            Chrome::Bare,
            |_| rsx! { MixerInDock {} },
        ),
        kind(
            "browser",
            "Browser",
            "BRW",
            Place::Edge(Side::Left),
            Chrome::Bare,
            |_| rsx! { BrowserHere {} },
        ),
        kind(
            "inspector",
            "Inspector",
            "INS",
            Place::Edge(Side::Left),
            Chrome::Bare,
            |_| rsx! { crate::inspector::InspectorPanel {} },
        ),
        kind("video", "Video", "VID", Place::Center, Chrome::Bare, |_| rsx! { VideoPanelHere {} }),
        kind(
            "signal",
            "Signal",
            "SIG",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { SignalPanelHere {} },
        ),
        kind(EDITOR, "Editor", "EDIT", Place::Center, Chrome::Bare, |_| rsx! { EditorPanel {} }),
        kind(
            "chart",
            "Chart",
            "CHT",
            Place::Edge(Side::Right),
            Chrome::Bare,
            |_| rsx! { ChartPanel {} },
        ),
        kind(
            dock::builtin::kind::LYRICS,
            "Lyrics",
            "LYR",
            Place::Edge(Side::Right),
            Chrome::Bare,
            |_| rsx! { LyricsPanel {} },
        ),
        kind(
            NOTES,
            "Notes",
            "NTS",
            Place::Edge(Side::Right),
            Chrome::Bare,
            |_| rsx! { NotesPanelHere {} },
        ),
        kind(
            REVIEW,
            "Review",
            "REV",
            Place::Edge(Side::Right),
            Chrome::Bare,
            |_| rsx! { crate::review::ReviewPanelHere {} },
        ),
        kind("stage", "Stage", "STG", Place::Center, Chrome::Bare, |_| rsx! { StagePanel {} }),
        kind(
            "3d stage",
            "3D stage",
            "3D",
            Place::Center,
            Chrome::Bare,
            |instance| rsx! { crate::stage_pane::StagePane { instance: instance.to_string() } },
        ),
        kind(
            "fixture test",
            "Fixture test",
            "TEST",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { crate::fixture_test_pane::FixtureTestPanel {} },
        ),
        kind(
            "cue editor",
            "Cue editor",
            "CUE",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { CueEditorPanel {} },
        ),
        kind("desk", "Desk", "DESK", Place::Center, Chrome::Bare, |_| rsx! { DeskPanel {} }),
        kind(
            "signal live",
            "Signal Live",
            "LIVE",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { SignalLivePanel {} },
        ),
        kind(
            "surface",
            "Surface",
            "SURF",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { crate::surface_pane::SurfacePanel {} },
        ),
        kind(
            "launcher",
            "Launcher",
            "LNCH",
            Place::Center,
            Chrome::Bare,
            |_| rsx! { crate::launcher::LauncherPanel {} },
        ),
        // The bays and the track manager float over the window, as REAPER's windows do.
        kind(
            key_bindings::command::MEDIA_BAY,
            "Project Media",
            "MEDIA",
            floating(120.0, 90.0, 1040.0, 560.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::MediaBayHere {} } },
        ),
        kind(
            key_bindings::command::FX_BAY,
            "FX Bay",
            "FX",
            floating(160.0, 110.0, 900.0, 540.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::FxBayHere {} } },
        ),
        // One effect's own window, opened from its row over a strip: which one is its panel's state.
        kind(
            EFFECT,
            "Effect",
            "FX",
            Place::Float(EFFECT_MADE),
            Chrome::Bare,
            |panel| rsx! { EffectPanelHere { panel } },
        ),
        kind(
            key_bindings::command::TRACK_MANAGER,
            "Track Manager",
            "TRKS",
            floating(140.0, 100.0, 1080.0, 600.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::TrackManagerHere {} } },
        ),
        kind(
            key_bindings::command::MARK_MANAGER,
            "Markers",
            "MARKS",
            floating(180.0, 110.0, 760.0, 520.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::MarkManagerHere {} } },
        ),
        kind(
            key_bindings::command::TRACK_ORGANIZER,
            "Organize Tracks",
            "ORG",
            floating(180.0, 100.0, 560.0, 480.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::TrackOrganizerHere {} } },
        ),
        kind(
            key_bindings::command::BIG_CLOCK,
            "Clock",
            "CLOCK",
            floating(220.0, 120.0, 520.0, 280.0),
            Chrome::Bare,
            |_| rsx! { crate::bays::BigClockHere {} },
        ),
        kind(
            key_bindings::command::PERFORMER,
            "Performer",
            "SET",
            floating(120.0, 60.0, 1100.0, 720.0),
            Chrome::Bare,
            |_| rsx! { crate::performing::PerformerPanel {} },
        ),
        kind(
            key_bindings::command::SHOW,
            "Show",
            "SHOW",
            floating(160.0, 80.0, 900.0, 680.0),
            Chrome::Bare,
            |_| rsx! { crate::show_page::ShowHere { width: 900.0 } },
        ),
        kind(
            key_bindings::command::TAKES,
            "Takes",
            "TAKES",
            floating(180.0, 100.0, 520.0, 640.0),
            Chrome::Bare,
            |_| rsx! { crate::takes::TakesHere { width: 520.0 } },
        ),
        kind(
            key_bindings::command::ENVELOPE_MANAGER,
            "Envelope Manager",
            "ENVS",
            floating(200.0, 120.0, 720.0, 560.0),
            Chrome::Bare,
            |_| rsx! { crate::bays::EnvelopeManagerHere {} },
        ),
        kind(
            key_bindings::command::COLLECT,
            "Collect",
            "PACK",
            floating(180.0, 100.0, 620.0, 560.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::packaging::PackagingHere {} } },
        ),
        kind(
            key_bindings::command::PLAYERS,
            "Players",
            "PLAYERS",
            floating(180.0, 100.0, 520.0, 480.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::players::PlayersHere {} } },
        ),
        kind(
            key_bindings::command::CLIPS,
            "Clips",
            "CLIPS",
            Place::Edge(Side::Right),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::clips::ClipsHere {} } },
        ),
        kind(
            key_bindings::command::KEYBOARD,
            "Keyboard",
            "KEYS",
            floating(180.0, 420.0, 860.0, 240.0),
            Chrome::Bare,
            |_| rsx! { crate::keyboard::KeyboardHere {} },
        ),
        kind(
            key_bindings::command::SHOW_BUTTONS,
            "Show Buttons",
            "SHOW BUTTONS",
            floating(200.0, 90.0, 620.0, 620.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::show_buttons::ShowButtonsHere {} } },
        ),
        kind(
            key_bindings::command::CLEAN_UP,
            "Clean Up",
            "TIDY",
            floating(180.0, 100.0, 620.0, 560.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::CleanUpHere {} } },
        ),
        kind(
            key_bindings::command::NO_HIT_MARKERS,
            "Drum Markers Without a Hit",
            "HITS",
            floating(180.0, 100.0, 620.0, 420.0),
            Chrome::Bare,
            |_| rsx! { crate::bays::NoHitMarkersHere {} },
        ),
        kind(
            key_bindings::command::MIX_CHECK,
            "Mix Check",
            "CHECK",
            floating(180.0, 100.0, 760.0, 560.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::MixCheckHere {} } },
        ),
        kind(
            key_bindings::command::ROUTING_MATRIX,
            "Routing Matrix",
            "ROUTE",
            floating(180.0, 120.0, 960.0, 560.0),
            Chrome::Bare,
            |_| rsx! { crate::dialogs::Floats { crate::bays::RoutingMatrixHere {} } },
        ),
        kind(
            key_bindings::command::PERFORMANCE,
            "Performance Meter",
            "PERF",
            floating(240.0, 120.0, 320.0, 360.0),
            Chrome::Bare,
            |_| rsx! { crate::performance::PerformancePanel {} },
        ),
        kind(
            key_bindings::command::ACTION_LIST,
            "Action List",
            "ACTS",
            floating(160.0, 90.0, 1000.0, 640.0),
            Chrome::Bare,
            |_| rsx! { crate::action_list::ActionListHere {} },
        ),
    ])
    // Played beside the song: with it in front the window's keys still work.
    .beside(&[key_bindings::command::KEYBOARD])
}

/// The kind of panel an effect's own window is.
const EFFECT: &str = "effect";

/// Whether panel `id` is in a window floating over the layout.
fn floats(space: &dock_model::dockspace::Dockspace, id: &str) -> bool {
    dock_model::dockspace::InstanceId::parse(id).is_some_and(|id| {
        space
            .floats
            .iter()
            .any(|float| float.root.stacks().iter().any(|stack| stack.tabs.contains(&id)))
    })
}

/// A floating window at `x`, `y`, `w` by `h`: where a panel that opens over
/// the window opens.
fn floating(x: f32, y: f32, w: f32, h: f32) -> Place {
    Place::Float(dock_model::dockspace::Rect::new(x, y, w, h))
}

/// Signal Live: on the selected track when its Signal fx holds a profile
/// (a session's rig, opened from the mixer or the arrangement), else
/// Signal on this window's engine: a controller showing the profile
/// unplugged until Load is pressed (`docs/devices-and-modes.md`, section
/// 3), then the rig until Unload (`studio signal` presses Load at launch).
/// Its whole screen, editing through this window; with no engine here (a
/// window joined to another's), why not.
#[component]
fn SignalLivePanel() -> Element {
    let screen: Screen = use_context();
    let selected = screen.timeline.read().presence.tracks.first().copied();
    let track = selected.filter(|track| studio_engine::rig::profile_on(&screen.project.read(), *track).is_some());
    // Load and Unload count up: the screen made again from the hub.
    let pressed = use_signal(|| 0_u32);
    let key = format!("{track:?}-{}", pressed());
    // A single component keeps its hooks even when its key changes. A
    // keyed list replaces the page and its rig context together.
    rsx! { for page in [key] { SignalLiveOn { key: "{page}", track, pressed } } }
}

/// What Signal Live shows in a window.
pub(crate) enum SignalShown {
    /// A session track's rig, or the rig Load started: played.
    Rig {
        live: Rc<Live>,
        loaded_here: bool,
    },
    /// No rig on this engine: the profile unplugged, and why the last Load
    /// failed, if it did.
    Controller {
        live: Rc<Live>,
        failed: Option<String>,
    },
    Unavailable(String),
}

impl SignalShown {
    /// The rig, played or unplugged, if there's one to show.
    pub(crate) fn live(&self) -> Option<Rc<Live>> {
        match self {
            SignalShown::Rig { live, .. } | SignalShown::Controller { live, .. } => Some(live.clone()),
            SignalShown::Unavailable(_) => None,
        }
    }

    /// What the sidebar says of it under the profile, with Load or Unload:
    /// none for a track's rig (it plays where it is).
    pub(crate) fn state(&self) -> Option<signal_live_view::RigState> {
        match self {
            SignalShown::Rig { loaded_here: true, .. } => Some(signal_live_view::RigState::Loaded),
            SignalShown::Controller { failed, .. } => Some(signal_live_view::RigState::Controller { failed: failed.clone() }),
            SignalShown::Rig { loaded_here: false, .. } | SignalShown::Unavailable(_) => None,
        }
    }
}

type Live = signal_live_view::Live;

/// What Signal Live shows on `track` (its rig), or with none: the rig Load
/// started here, else the profile unplugged (a controller).
pub(crate) fn signal_shown(screen: &Screen, track: Option<track::TrackId>) -> SignalShown {
    let Some(hub) = &screen.platform.hub else {
        return SignalShown::Unavailable("Signal Live plays on this computer's engine: this window has none".to_owned());
    };
    let live = |started: crate::signal_live::Started| Rc::new(started.live(screen.platform.studio.clone(), screen.platform.now_ms));
    match track {
        Some(track) => match hub.borrow_mut().signal_live_on(track) {
            Some(started) => SignalShown::Rig {
                live: live(started),
                loaded_here: false,
            },
            None => SignalShown::Unavailable("that track's rig isn't playing".to_owned()),
        },
        None => {
            let playing = hub.borrow().signal_live_playing();
            match playing {
                Some(started) => SignalShown::Rig {
                    live: live(started),
                    loaded_here: true,
                },
                None => {
                    let (profile, failed) = hub.borrow().signal_live_unplugged();
                    SignalShown::Controller {
                        live: Rc::new(Live::unplugged(profile)),
                        failed,
                    }
                }
            }
        }
    }
}

/// The rig loaded here (true) or unloaded, and `pressed` counted on, so
/// what shows it is made again. A failed Load is kept by the rig and said
/// on the screen made again; a failed Unload is refused.
pub(crate) fn signal_load(screen: &Screen, load: bool, mut pressed: Signal<u32>) {
    let Some(hub) = &screen.platform.hub else { return };
    let done = if load {
        hub.borrow_mut().load_signal_live().map(drop)
    } else {
        hub.borrow_mut().unload_signal_live()
    };
    if let (Err(why), false) = (done, load) {
        let mut refused = screen.refused;
        refused.set(Some(why));
    }
    pressed += 1;
}

/// This component is a rig's page: while it's up it hears the pedal.
pub(crate) fn use_signal_page_up(screen: &Screen) {
    use_hook(|| screen.platform.hub.as_ref().map(|hub| Rc::new(hub.borrow().signal_page_up())));
}

/// The rig loaded here with none of its pages up (the arrangement, the
/// mixer): the pedal plays it all the same, rather than all its presses at
/// once when a page is next put up.
#[component]
fn SignalPedalHere() -> Element {
    let screen: Screen = use_context();
    let mut unseen = use_signal(|| None::<signal_live_view::LiveRef>);
    use_future(move || {
        let screen = screen.clone();
        async move {
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(250)).await;
                let Some(hub) = &screen.platform.hub else { return };
                let Ok(started) = hub.try_borrow().map(|hub| hub.signal_live_unseen()) else {
                    continue;
                };
                if started.is_some() != unseen.peek().is_some() {
                    let live = |started: crate::signal_live::Started| {
                        Rc::new(started.live(screen.platform.studio.clone(), screen.platform.now_ms))
                    };
                    unseen.set(started.map(|started| signal_live_view::LiveRef(live(started))));
                }
            }
        }
    });
    match unseen() {
        Some(live) => rsx! { signal_live_view::SignalKept { live } },
        None => rsx! {},
    }
}

#[component]
fn SignalLiveOn(track: Option<track::TrackId>, pressed: Signal<u32>) -> Element {
    let screen: Screen = use_context();
    let shown = use_hook(|| Rc::new(signal_shown(&screen, track)));
    use_signal_page_up(&screen);
    // Load and Unload are the sidebar's, under the profile.
    if let Some(state) = shown.state() {
        let screen = screen.clone();
        use_context_provider(|| signal_live_view::RigHere {
            state,
            on_load: EventHandler::new(move |load| signal_load(&screen, load, pressed)),
        });
    }
    match (&*shown, shown.live()) {
        (SignalShown::Unavailable(why), _) => rsx! {
            div { "data-signal-live": "unavailable", style: "flex:1; display:flex; align-items:center; justify-content:center; padding:24px; text-align:center;",
                "Signal Live didn't start: {why}"
            }
        },
        (now, Some(live)) => rsx! {
            div { "data-signal-live": if matches!(now, SignalShown::Controller { .. }) { "controller" } else { "rig" }, style: "flex:1; display:flex; min-width:0; min-height:0;",
                signal_live_view::SignalLive { live: signal_live_view::LiveRef(live) }
            }
        },
        (SignalShown::Rig { .. } | SignalShown::Controller { .. }, None) => rsx! {},
    }
}

/// What a screenset holds in this window. Old Studio's main window was
/// the progress bar over the arrangement over the mixer, the arrangement
/// taking 0.62 of the height (`apps/studio/src/stage.rs:126` at
/// `6985ad98f`); its screensets brought up a view in it
/// (`apps/studio/src/session.rs:102`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Holds {
    /// The progress bar and the transport's buttons along the top.
    pub transport: bool,
    /// The panel filling the centre.
    pub centre: &'static str,
    /// A panel under it, and the centre's share of the height.
    pub under: Option<(&'static str, f32)>,
    /// The arrangement's track panel this wide (pixels), when not full.
    pub track_panel: Option<f32>,
    /// A panel beside the centre, on its right, and its share of the width.
    pub beside: Option<(&'static str, f32)>,
}

/// The arrangement's share over the mixer: old Studio's.
pub const OVER_THE_MIXER: f32 = 0.62;

/// Every screenset this window shows, by the name the workspace gives it,
/// and what it holds.
pub const LAYOUTS: [(&str, Holds); 20] = [
    // 1: Performance, old Studio's lighting screen: the lighting surface
    // (`surface_pane`, a screen surface: the desk by hand, its masters, the
    // rig live) under the progress bar.
    (
        "Performance",
        Holds {
            transport: true,
            centre: "surface",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // 3: old Studio's main window: the progress bar, the arrangement over the mixer.
    (
        "Session",
        Holds {
            transport: true,
            centre: "arrangement",
            // The mixer starts closed: the arrangement first (the owner, 2026-12-15).
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // At the venue, one window full screen: the progress bar and the
    // transport, the arrangement on the left, the 3D stage on the right.
    (
        crate::studio::VENUE,
        Holds {
            transport: true,
            centre: "arrangement",
            under: None,
            track_panel: Some(THIN_TRACK_PANEL),
            beside: Some(("3d stage", 0.5)),
        },
    ),
    // By name: the browser with room to look around in, and the tracks what
    // it finds goes on.
    (
        crate::studio::BROWSER,
        Holds {
            transport: true,
            centre: "browser",
            under: None,
            track_panel: None,
            beside: Some(("arrangement", 0.5)),
        },
    ),
    // 4: the mixer, under the progress bar.
    (
        "Mix",
        Holds {
            transport: true,
            centre: "mixer",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // 5: the arrangement over the mixer, nothing else (old Studio's Edit was
    // the MIDI editor: here that's the MIDI screenset).
    (
        "Edit",
        Holds {
            transport: false,
            centre: "arrangement",
            under: Some(("mixer", OVER_THE_MIXER)),
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the arrangement with a thin track panel (numbers and names),
    // so more of the timeline shows, over the mixer: what two or more open on.
    (
        crate::studio::COLLABORATE,
        Holds {
            transport: false,
            centre: "arrangement",
            // The mixer starts closed here too (the owner, 2026-12-15).
            under: None,
            track_panel: Some(THIN_TRACK_PANEL),
            beside: None,
        },
    ),
    // 7: the selected track's signal chain over the mixer (pick a track in
    // the mixer), under the progress bar: old Studio's Signal screenset.
    // Played through live: its meters between blocks and its output's
    // spectrum from the engine's taps; the mixer's FX slots open the same
    // faces.
    (
        "Signal",
        Holds {
            transport: true,
            centre: "signal",
            under: Some(("mixer", OVER_THE_MIXER)),
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the arrangement over the MIDI editor, which edits the MIDI
    // item selected in it.
    (
        crate::studio::MIDI,
        Holds {
            transport: false,
            centre: "arrangement",
            under: Some(("midi editor", 0.4)),
            track_panel: None,
            beside: None,
        },
    ),
    // 6: the chart over the arrangement, under the progress bar: old
    // Studio's Charts screenset, the chart edited where the song is.
    (
        "Charts",
        Holds {
            transport: true,
            centre: "chart",
            under: Some(("arrangement", CHART_OVER_THE_ARRANGEMENT)),
            track_panel: Some(THIN_TRACK_PANEL),
            beside: None,
        },
    ),
    // By name: the chart alone, for a performer's tablet or phone on a
    // music stand: it follows the song as it plays.
    (
        crate::studio::MUSIC_STAND,
        Holds {
            transport: false,
            centre: "chart",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: Ignition (the owner, 2026-12-07): the 3D stage, the viewer
    // in a pane of its own process, filling the left and the middle, and
    // the cue list on the right. No arrangement. (The 2D plot is still a
    // panel kind, `stage`, the Stage screenset's.)
    (
        crate::studio::IGNITION,
        Holds {
            transport: false,
            centre: "3d stage",
            under: None,
            track_panel: None,
            beside: Some(("cue editor", CUE_EDITOR_WIDTH)),
        },
    ),
    // By name: the fixture tester, the whole window: one fixture of the
    // rig, close on the stage, channel by channel.
    (
        crate::studio::FIXTURE_TEST,
        Holds {
            transport: false,
            centre: "fixture test",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: Signal Live, the bass rig on this engine, the whole window
    // (`signal-live`'s screen as it was: the profile, the block view, the
    // switches, the tuner, the macros, the browser).
    (
        crate::studio::SIGNAL_LIVE,
        Holds {
            transport: false,
            centre: "signal live",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the mixer alone, a studio project's right-hand window on
    // the stage desk (`crate::stage`).
    (
        crate::studio::MIXER_ALONE,
        Holds {
            transport: false,
            centre: "mixer",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the stage alone, for a lighting operator's second screen.
    (
        crate::studio::STAGE,
        Holds {
            transport: false,
            centre: "stage",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the arrangement alone under the progress bar, for reading a
    // score (#1139): no mixer, so a whole orchestra's staves fit.
    (
        crate::studio::SCORE,
        Holds {
            transport: true,
            centre: "arrangement",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the picture over the arrangement, under the progress bar:
    // what's recorded or placed on video tracks, played in sync.
    (
        crate::studio::VIDEO,
        Holds {
            transport: true,
            centre: "video",
            under: Some(("arrangement", 0.5)),
            track_panel: None,
            beside: None,
        },
    ),
    // By name: Home (#985), the whole window: New project, the recent
    // projects, the setlists.
    (
        crate::launcher::LAUNCHER,
        Holds {
            transport: false,
            centre: "launcher",
            under: None,
            track_panel: None,
            beside: None,
        },
    ),
    // By name: the chart over the lyrics, both following the song: the
    // stage desk's portrait screen (old Studio's chart window,
    // `apps/studio/src/stage.rs:200`).
    (
        crate::studio::CHART_AND_LYRICS,
        Holds {
            transport: false,
            centre: dock::builtin::kind::CHART,
            under: Some((dock::builtin::kind::LYRICS, CHART_OVER_THE_LYRICS)),
            track_panel: None,
            beside: None,
        },
    ),
];

/// The chart's share of the height over the lyrics: old Studio's chart
/// window's (`apps/studio/src/stage.rs:200`).
pub const CHART_OVER_THE_LYRICS: f32 = 0.67;

/// The shipped screensets this window can't show yet, and what old Studio
/// showed in each (`apps/studio/src/session.rs:102`).
pub const NOT_HERE_YET: [(&str, &str); 1] = [("Overview", "the set at a glance")];

/// The cue editor's share of the width beside the stage in Ignition.
pub const CUE_EDITOR_WIDTH: f32 = 0.32;

/// The chart's share of the height over the arrangement in Charts.
pub const CHART_OVER_THE_ARRANGEMENT: f32 = 0.6;

/// The window's size, pixels, when its host says (a headless window's; a
/// desktop one's as it opened). What a panel with no measure of its own
/// (the chart) sizes itself by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowSize(pub u32, pub u32);

/// What the pages lay either side of the song's progress bar, px, together:
/// its estimate of the bar's width before the bar measures itself.
const SONG_BAR_MARGINS: f64 = 56.0;

/// The least the title bar's setlist bar keeps (its switch, switcher and
/// steps), px, before an optional face gives way.
const SET_BAR_LEAST: f64 = 360.0;

/// The title bar's optional faces: shown or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Faces {
    /// Where the sound goes (Ignition's).
    audio: bool,
    /// The phones' link chip.
    chip: bool,
}

/// Which of `wanted` fit in a title bar `width` wide beside `fixed` px of
/// faces that always show, the setlist bar keeping [`SET_BAR_LEAST`]: the
/// audio face gives way first, then the phones' chip.
fn faces_shown(width: f64, fixed: f64, wanted: Faces) -> Faces {
    let room = |faces: Faces| {
        width
            - fixed
            - if faces.audio { crate::audio_face::WIDTH } else { 0.0 }
            - if faces.chip { crate::lights_link::CHIP_WIDTH } else { 0.0 }
    };
    [wanted, Faces { audio: false, ..wanted }, Faces { audio: false, chip: false }]
        .into_iter()
        .find(|faces| room(*faces) >= SET_BAR_LEAST)
        .unwrap_or(Faces { audio: false, chip: false })
}

#[cfg(test)]
mod input_menu_tests {
    /// Each input menu choice is the action an agent sends for it by
    /// `session do`, by its name.
    #[test]
    fn an_input_menu_choice_is_the_action_session_do_sends() {
        let track = track::TrackId(1);
        let named = |choice: input_select::Choice| super::input_action(input_select::action(track, &choice)).name().to_string();
        let keyboard = Some(mixer::Input::Midi {
            device: Some(mixer::VIRTUAL_KEYBOARD),
            channel: Some(1),
        });
        assert_eq!(named(input_select::Choice::Input(keyboard, None)), "mixer.set_input");
        assert_eq!(
            named(input_select::Choice::Monitoring(mixer::Monitoring::Auto)),
            "mixer.set_monitoring"
        );
        assert_eq!(named(input_select::Choice::Device("Galaxy 32".into())), "audio_output.choose_input");
    }
}

#[cfg(test)]
mod wide_tests {
    use super::{FormClass, Screensets, carry_over, holds, layout, wide_layout};
    use dock_model::dockspace::{Shown, Side};
    use dock_model::screenset::Screenset;

    fn on(name: &str) -> Screensets {
        let holds = holds(name).expect("this window shows it");
        Screensets::new(vec![
            Screenset::new(name)
                .with(FormClass::Desk, layout(holds))
                .with(FormClass::Wide, wide_layout(holds)),
        ])
    }

    #[test]
    fn the_mixer_opened_on_a_desk_stays_when_the_window_gets_wide() {
        let mut sets = on("Session");
        sets.current(FormClass::Desk).set_shown(Side::Bottom, Shown::Open);
        sets.current(FormClass::Desk).set_edge_size(Side::Bottom, 512.0);
        carry_over(&mut sets, FormClass::Desk, FormClass::Wide);
        let wide = sets.current(FormClass::Wide).edges.get_mut(Side::Bottom).clone();
        assert_eq!((wide.shown, wide.size), (Shown::Open, 512.0));
        // And back, shut meanwhile.
        sets.current(FormClass::Wide).set_shown(Side::Bottom, Shown::Hidden);
        carry_over(&mut sets, FormClass::Wide, FormClass::Desk);
        assert_eq!(sets.current(FormClass::Desk).edges.get_mut(Side::Bottom).shown, Shown::Hidden);
    }
}

#[cfg(test)]
mod faces_tests {
    use super::{Faces, faces_shown};

    #[test]
    fn a_narrow_title_bar_lets_the_audio_face_go_then_the_chip() {
        let all = Faces { audio: true, chip: true };
        let fixed = 206.0 + 150.0 + 112.0;
        assert_eq!(faces_shown(1440.0, fixed, all), all, "a laptop: every face");
        assert_eq!(faces_shown(1194.0, fixed, all), all, "an iPad: every face");
        assert_eq!(
            faces_shown(1010.0, fixed, all),
            Faces { audio: false, chip: true },
            "narrower: the audio face gives way"
        );
        assert_eq!(
            faces_shown(844.0, fixed, all),
            Faces { audio: false, chip: false },
            "a phone sideways: both"
        );
        assert_eq!(
            faces_shown(844.0, fixed, Faces { audio: false, chip: false }),
            Faces { audio: false, chip: false }
        );
    }
}

impl Default for WindowSize {
    fn default() -> Self {
        WindowSize(1280, 800)
    }
}

/// What screenset `name` holds in this window, if it shows it.
pub fn holds(name: &str) -> Option<Holds> {
    LAYOUTS
        .iter()
        .find(|(each, _)| each.eq_ignore_ascii_case(name.trim()))
        .map(|(_, holds)| *holds)
}

/// The dock's screensets: each of the workspace's that this window shows,
/// with its number key and its layout, the workspace's shown one recalled.
fn screensets(workspace: &workspace::Workspace) -> Screensets {
    let sets = workspace
        .screensets()
        .iter()
        .filter_map(|set| {
            let holds = holds(&set.name)?;
            let made = Screenset::new(set.name.clone())
                .with(FormClass::Desk, layout(holds))
                .with(FormClass::Wide, wide_layout(holds));
            Some(match set.slot {
                Some(slot) => made.in_slot(slot),
                None => made,
            })
        })
        .collect();
    let mut sets = Screensets::new(sets);
    let shown = workspace
        .active()
        .and_then(|active| sets.sets.iter().find(|set| set.name == active.name))
        .map(|set| set.id);
    if let Some(id) = shown {
        sets.recall(id);
    }
    sets
}

pub(crate) type SaveReply = std::sync::mpsc::Sender<Result<Option<serde_json::Value>, actions::Refusal>>;

/// What the window does with an engine's answer.
#[derive(Debug, Clone)]
enum AskedFor {
    /// Nothing: the engine did it.
    Done,
    Reverse(Reversal),
    Save(Option<SaveReply>),
    SaveAs(Option<SaveReply>),
    /// The engine did it to these items: what it made is selected with them.
    Pieces(Vec<item::ItemId>),
    /// The best comp proposed is made, of this editing group.
    BestComp(track::TrackId),
    /// The Clean Up window shows what an edit would do, by its number.
    CleanUp(u64),
    /// The list of drum markers with no hit under them, one kit's.
    NoHit(editing::EditGroupId),
    /// The mix check's page, and the stretch listened to for it.
    MixCheck(Option<render::Span>),
    /// The place found is where the edit cursor goes.
    Cursor,
    /// The files found are played from where they are.
    MissingMedia,
    /// The gains proposed are set, in the song they were asked for
    /// ([`Screen::song_file`]).
    Staging((Option<std::path::PathBuf>, Option<std::path::PathBuf>), bool),
    /// The audio editor draws what a quantise would do, by its number.
    Preview(u64),
    /// Its list of what to hear.
    Judged(u64),
    /// How loud an item is, for its panel.
    Levels(item::ItemId),
    /// The note editor has a take's notes, or was refused them.
    Notes,
    /// The pitch sung in this recording of the window's song, by its number,
    /// for the note editor to draw.
    Sung {
        item: item::ItemId,
        source: media::MediaId,
        song: u64,
        /// How often it's been answered with another recording's.
        tries: u8,
    },
}

impl AskedFor {
    /// What an edit the engine makes itself is asked for.
    fn step_of(action: &Action) -> AskedFor {
        match action {
            Action::Arrange(request) => match named_items(request) {
                [] => AskedFor::Done,
                named => AskedFor::Pieces(named.to_vec()),
            },
            _ => AskedFor::Done,
        }
    }

    /// Whether the window says it's busy until it's answered: not for what
    /// a panel only draws.
    fn is_waited_for(&self) -> bool {
        !matches!(
            self,
            AskedFor::Preview(_)
                | AskedFor::Judged(_)
                | AskedFor::Levels(_)
                | AskedFor::CleanUp(_)
                | AskedFor::NoHit(_)
                | AskedFor::MixCheck(_)
                | AskedFor::Staging(..)
        )
    }

    /// Whether a step of the song's comes of it.
    fn changes_the_song(&self) -> bool {
        match self {
            AskedFor::Save(_) => false,
            AskedFor::SaveAs(_)
            | AskedFor::Done
            | AskedFor::Reverse(_)
            | AskedFor::Pieces(_)
            | AskedFor::BestComp(_)
            | AskedFor::Staging(..) => true,
            AskedFor::CleanUp(_)
            | AskedFor::NoHit(_)
            | AskedFor::MixCheck(_)
            | AskedFor::Cursor
            | AskedFor::MissingMedia
            | AskedFor::Preview(_)
            | AskedFor::Judged(_)
            | AskedFor::Levels(_)
            | AskedFor::Notes
            | AskedFor::Sung { .. } => false,
        }
    }
}

/// The items an edit cuts or changes by name. None for what makes copies:
/// a copy isn't a piece of what it was made from.
fn named_items(request: &item_editing::ArrangeRequest) -> &[item::ItemId] {
    use item_editing::ArrangeRequest as R;
    match request {
        R::SplitItems { on, .. }
        | R::TrimItems { on, .. }
        | R::NudgeItems { on, .. }
        | R::SlipItems { on, .. }
        | R::RemoveItems { on, .. }
        | R::CrossfadeItems { on, .. }
        | R::FadeItems { on, .. }
        | R::JoinPieces { on, .. }
        | R::CloseGaps { on, .. }
        | R::ChangeGain { on, .. }
        | R::SetGain { on, .. }
        | R::ReverseItems { on }
        | R::RestoreItems { on, .. }
        | R::NormalizeItems { on, .. }
        | R::SplitAtAttacks { on, .. }
        | R::StripSilence { on, .. }
        | R::CleanUp { on, .. }
        | R::Tighten { on, .. } => &on.items,
        _ => &[],
    }
}

/// What's selected once an edit of `named` has `made` items, and how: they
/// join what's `selected`, or with nothing selected, the named still there
/// with them. None when it stays as it is: nothing was made, or something
/// else was selected while it was worked out.
pub(crate) fn with_made(
    named: &[item::ItemId],
    made: Vec<item::ItemId>,
    selected: &[item::ItemId],
    there: impl Fn(item::ItemId) -> bool,
) -> Option<(Vec<item::ItemId>, timeline::Pick)> {
    let elsewhere = !selected.is_empty() && !selected.iter().any(|id| named.contains(id));
    if made.is_empty() || elsewhere {
        return None;
    }
    if !selected.is_empty() {
        return Some((made, timeline::Pick::Add));
    }
    let both = named.iter().copied().filter(|id| there(*id)).chain(made).collect();
    Some((both, timeline::Pick::Only))
}

/// How long the Clean Up window has asked for nothing else before the engine
/// listens for it, in milliseconds: a drag is one ask, not one a frame.
const PREVIEW_AFTER_MS: f64 = 250.0;

/// What the Clean Up window wants worked out, and when it's sent.
struct PreviewWanted {
    due: f64,
    number: u64,
    request: item_editing::ArrangeRequest,
}

/// Which takes `tuner.analyse_takes` heard no notes for, in words; none when
/// it heard them all, or found nothing sung.
pub(crate) fn unheard(answer: &serde_json::Value) -> Option<String> {
    let of = |name: &str| {
        answer
            .get(name)
            .and_then(serde_json::Value::as_array)
            .filter(|some| !some.is_empty())
    };
    let takes = |count: usize| {
        if count == 1 {
            "One take".to_owned()
        } else {
            format!("{count} takes")
        }
    };
    if answer.get("another_song").and_then(serde_json::Value::as_bool) == Some(true) {
        return Some("another song was opened before the takes were heard: none of their notes were kept".to_owned());
    }
    if let Some(unreadable) = of("unreadable") {
        let why = unreadable[0].get("why").and_then(serde_json::Value::as_str).unwrap_or_default();
        return Some(format!("{} couldn't be heard: {why}", takes(unreadable.len())));
    }
    let changed = of("changed_meanwhile")?;
    Some(format!(
        "{} changed while being listened to, and kept as changed",
        takes(changed.len())
    ))
}

/// A read's answer; refused, or not one, none and why in the log.
fn answered(answer: Result<Option<serde_json::Value>, actions::Refusal>) -> Option<editing::EditAnswer> {
    match answer {
        Ok(value) => value.and_then(|value| {
            serde_json::from_value(value)
                .inspect_err(|why| tracing::warn!(%why, "the engine's answer isn't one"))
                .ok()
        }),
        Err(why) => {
            tracing::info!(%why, "the engine refused a read");
            None
        }
    }
}

pub(crate) mod item_views;
mod lag;
mod leveling;
pub(crate) mod long;
#[cfg(feature = "window")]
mod looks;
pub(crate) mod pending;
pub(crate) mod strip_meter;

/// A keyboard reversal of one validated pair. The writer and the next
/// key race to claim the queued request. A started write always finishes.
#[derive(Debug, Clone)]
struct Reversal {
    number: u64,
    before: std::sync::Weak<project::ProjectState>,
    after: std::sync::Weak<project::ProjectState>,
    direction: project::HistoryAction,
    claimed: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl Reversal {
    fn new(view: &project::StepView, direction: project::HistoryAction) -> Self {
        Self {
            number: 0,
            before: std::sync::Arc::downgrade(&view.before),
            after: std::sync::Arc::downgrade(&view.after),
            direction,
            claimed: Default::default(),
        }
    }

    fn same_pair(&self, other: &Self) -> bool {
        self.before.ptr_eq(&other.before) && self.after.ptr_eq(&other.after)
    }

    // After a costly reversal, the next key may already be on its way
    // as we claim the tail. Give it one repeat interval to cancel. Any
    // other request ends the wait at once, preserving queue order.
    fn wait_for_opposite(&self, previous: Option<&(Self, std::time::Instant)>, now: std::time::Instant) -> Option<std::time::Duration> {
        let (last, finished) = previous?;
        if !self.same_pair(last) || self.direction == last.direction || self.claimed.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        // Age decides whether this is still a burst. The next key has
        // a full interval from *this* arrival, even at a steady cadence.
        let interval = std::time::Duration::from_millis(650);
        (now.saturating_duration_since(*finished) < interval).then_some(interval)
    }

    fn claim(&self) -> bool {
        !self.claimed.swap(true, std::sync::atomic::Ordering::Relaxed)
    }

    fn enqueue(&self, tail: &mut Option<Self>) {
        if let Some(previous) = tail.take()
            && self.direction != previous.direction
            && self.same_pair(&previous)
            && previous.claim()
        {
            // Both still get answers, so the window drains its busy count
            // in order. Neither touches the document or its undo stack.
            self.claim();
        } else {
            *tail = Some(self.clone());
        }
    }
}

#[test]
fn a_burst_writes_only_the_unmatched_reversal_after_a_started_write() {
    use project::HistoryAction::{Redo, Undo};
    let mut view = project::StepView {
        before: Default::default(),
        after: Default::default(),
        undone: false,
        writing: false,
    };
    let mut tail = None;
    let first = Reversal::new(&view, Undo);
    first.enqueue(&mut tail);
    assert!(first.claim());
    let burst: Vec<_> = (0..20)
        .map(|i| {
            let key = Reversal::new(&view, if i % 2 == 0 { Redo } else { Undo });
            key.enqueue(&mut tail);
            key
        })
        .collect();
    assert_eq!(burst.iter().filter(|key| key.claim()).count(), 0);
    let redo = Reversal::new(&view, Redo);
    let now = std::time::Instant::now();
    let costly = (first, now);
    assert!(redo.wait_for_opposite(None, now).is_none());
    assert!(redo.wait_for_opposite(Some(&costly), now).is_some());
    let next = now + std::time::Duration::from_millis(500);
    assert!(redo.wait_for_opposite(Some(&costly), next).unwrap() > next - now);
    assert!(
        redo.wait_for_opposite(Some(&costly), now + std::time::Duration::from_secs(1))
            .is_none()
    );
    assert!(burst[0].wait_for_opposite(Some(&costly), now).is_none());
    redo.enqueue(&mut tail);
    view.after = Default::default();
    let other = Reversal::new(&view, Undo);
    assert!(other.wait_for_opposite(Some(&costly), now).is_none());
    other.enqueue(&mut tail);
    assert!(redo.claim());
    assert!(other.claim());
}

/// What an engine ask comes back with, what it was asked for, and by whom.
type EngineAnswer = (crate::studio::RanApart, AskedFor, crate::studio::Source);

/// The engine asked apart from the window's frames, in order, on a thread
/// of its own: listening to the audio (hits, a comp's analysis) took the
/// window's thread for as long as it took. Each ask brings the copy it's
/// for: the window may have another song open by the next.
struct EngineAsks {
    asks: std::sync::mpsc::Sender<Ask>,
    answers: std::sync::mpsc::Receiver<EngineAnswer>,
    tail: Option<Reversal>,
    lag: Option<lag::Lag>,
}

/// The last: the edit it is, over once it's in the window's copy.
type Ask = (
    crate::studio::Apart,
    Vec<Action>,
    AskedFor,
    crate::studio::Source,
    Option<studio_engine::Edit>,
);

impl EngineAsks {
    fn start() -> EngineAsks {
        let (asks, asked) = std::sync::mpsc::channel::<Ask>();
        let (answer, answers) = std::sync::mpsc::channel();
        let started = std::thread::Builder::new().name("engine-asks".into()).spawn(move || {
            let mut next = None;
            let mut costly = None;
            // `edit` is over with each turn, however it ends.
            while let Some((apart, mut actions, wanted, source, edit)) = next.take().or_else(|| asked.recv().ok()) {
                if edit.is_some() {
                    apart.at_window.works_here();
                }
                if let AskedFor::Reverse(key) = &wanted
                    && let Some(interval) = key.wait_for_opposite(costly.as_ref(), std::time::Instant::now())
                {
                    next = asked.recv_timeout(interval).ok();
                }
                // Keep the repeat interval across cancelled pairs, even
                // when the worker catches up between adjacent keys.
                if let AskedFor::Reverse(key) = &wanted {
                    if let Some((last, time)) = &mut costly {
                        if key.same_pair(last) {
                            *last = key.clone();
                            *time = std::time::Instant::now();
                        } else {
                            costly = None;
                        }
                    }
                } else {
                    costly = None;
                }
                if apart.stopped() {
                    continue;
                }

                if let AskedFor::Reverse(key) = &wanted
                    && !key.claim()
                {
                    let _ = answer.send((apart.cancelled(), wanted, source));
                    continue;
                }
                let started = std::time::Instant::now();
                let ran = match actions.pop() {
                    Some(action) if actions.is_empty() => apart.run(action),
                    last => {
                        actions.extend(last);
                        apart.run_together(&actions)
                    }
                };
                if let AskedFor::Reverse(key) = &wanted
                    && started.elapsed() > std::time::Duration::from_millis(500)
                    && ran.answer.is_ok()
                    && let (Some(before), Some(after)) = (key.before.upgrade(), key.after.upgrade())
                    && after.items.changed_since(&before.items).len() >= 1000
                {
                    costly = Some((key.clone(), std::time::Instant::now()));
                }
                if let AskedFor::Save(Some(reply)) | AskedFor::SaveAs(Some(reply)) = &wanted {
                    let _ = reply.send(ran.answer.clone());
                }
                // The window may have closed: nobody to tell is fine.
                let _ = answer.send((ran, wanted, source));
            }
        });
        if let Err(why) = started {
            tracing::warn!(%why, "no thread to ask the engine on: its asks go unanswered");
        }
        EngineAsks {
            asks,
            answers,
            tail: None,
            lag: None,
        }
    }

    fn ask(
        &mut self,
        apart: crate::studio::Apart,
        actions: Vec<Action>,
        mut asked: AskedFor,
        source: crate::studio::Source,
        edit: Option<studio_engine::Edit>,
    ) {
        if let AskedFor::Reverse(key) = &mut asked {
            key.number = self.lag.get_or_insert_with(lag::Lag::start).shown();
            key.enqueue(&mut self.tail);
        } else {
            // Never fold across a save, read, or another edit.
            self.tail = None;
        }
        // The thread ends only with this: sending can't fail while it's here.
        let _ = self.asks.send((apart, actions, asked, source, edit));
    }

    fn answers(&self) -> Vec<EngineAnswer> {
        self.answers.try_iter().collect()
    }
}

/// The `.wav` files in `folder`'s `media` folder, each with its length in
/// seconds, sorted by id (`media/<name>`); `None` when there's no such
/// folder. Reads the disk and decodes: never on the window's thread.
fn media_files(folder: &std::path::Path, store: &(impl media::MediaStore + ?Sized)) -> Option<Vec<(String, f64)>> {
    let entries = std::fs::read_dir(folder.join("media")).ok()?;
    let mut files: Vec<(String, f64)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".wav"))
        .filter_map(|name| {
            let id = format!("media/{name}");
            let info = store.load(media::MediaId(id.clone())).ok()?;
            Some((id, info.frames as f64 / f64::from(info.source_rate.max(1))))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Some(files)
}

/// The window's size as it changes, logical px: the native window's, put
/// in context by its host (`native.rs`, from app-shell's measure). A host
/// without one (headless) gives a [`WindowSize`] instead, or nothing.
#[derive(Clone, Copy, PartialEq)]
pub struct Viewport(pub Signal<(f64, f64)>);

/// The dock's form class, followed as the window is resized: an ultrawide
/// ([`FormClass::desk_window`]) shows each screenset's wide layout, any
/// other desk window its desk one. Each class keeps its own working copy
/// (a divider dragged), so turning wide and back loses nothing; where the
/// two are laid out alike, what was open stays open ([`carry_over`]).
fn use_window_class(mut sets: Signal<Screensets>) -> Signal<FormClass> {
    let viewport: Option<Viewport> = try_use_context();
    let given: Option<WindowSize> = try_use_context();
    let measured = move || match (viewport, given) {
        (Some(Viewport(size)), _) => FormClass::desk_window(size().0, size().1),
        (None, Some(WindowSize(w, h))) => FormClass::desk_window(f64::from(w), f64::from(h)),
        (None, None) => FormClass::Desk,
    };
    // In the root's scope, as the screensets are ([`App`]).
    let mut class = use_hook(move || Signal::new_in_scope(measured(), ScopeId::ROOT));
    use_effect(move || {
        let (was, now) = (*class.peek(), measured());
        if was != now {
            carry_over(&mut sets.write(), was, now);
            class.set(now);
        }
    });
    class
}

/// Whether an ultrawide shows a screenset holding `holds` its own way.
fn apart_when_wide(holds: Holds) -> bool {
    holds.centre == "arrangement" && matches!(holds.under, Some(("mixer", _)))
}

/// The window went from `was` to `now`: a screenset both show alike keeps
/// what's on screen (the mixer opened, a divider dragged), where each class
/// starting from its own copy would shut it.
fn carry_over(sets: &mut Screensets, was: FormClass, now: FormClass) {
    let alike = sets
        .active_set()
        .and_then(|set| holds(&set.name))
        .is_some_and(|holds| !apart_when_wide(holds));
    if alike {
        let shown = sets.current(was).clone();
        *sets.current(now) = shown;
    }
}

/// The mixer's width beside the arrangement on an ultrawide, logical px:
/// old Studio's (`apps/studio/src/stage.rs:46`, `MIXER_WIDTH`).
pub const MIXER_BESIDE: f32 = 1070.0;

/// The layout a screenset holding `holds` shows on an ultrawide: where the
/// arrangement is over the mixer, the mixer beside it on its right,
/// [`MIXER_BESIDE`] wide, and the arrangement the full height (old
/// Studio's main window, `apps/studio/src/stage.rs:126-131`); any other
/// screenset as on a desk.
pub fn wide_layout(holds: Holds) -> Dockspace {
    if !apart_when_wide(holds) {
        return layout(holds);
    }
    let mut space = layout(Holds { under: None, ..holds });
    let arrangement = space
        .of_kind("arrangement")
        .next()
        .map(|panel| panel.id)
        .expect("the arrangement is in the centre");
    let (_, stack) = space.locate(arrangement).expect("just opened");
    space
        .open("mixer", Place::Stack(stack, Zone::Split(Side::Right, Share::Second(MIXER_BESIDE))))
        .expect("a split beside the arrangement");
    space
}

/// `kind`'s edge group in `space`: opened on it, or shut when it's open on
/// it already (a group's other panel showing, it's brought to the front).
fn open_or_shut_in_its_group(space: &mut Dockspace, kind: &str) {
    use dock_model::dockspace::{AreaRef, Shown};
    let Some(id) = space.of_kind(kind).next().map(|panel| panel.id) else {
        return;
    };
    let Some((AreaRef::Edge(side), stack)) = space.locate(id) else {
        return;
    };
    let edge = space.edges.get_mut(side);
    let in_front = edge.root.as_ref().is_some_and(|root| {
        root.stacks()
            .iter()
            .any(|each| each.id == stack && each.tabs.get(each.active) == Some(&id))
    });
    if edge.shown == Shown::Open && in_front {
        space.set_shown(side, Shown::Hidden);
    } else {
        let _ = space.activate(id);
        space.set_shown(side, Shown::Open);
    }
}

/// The left group, outermost first: the browser, the inspector.
const LEFT_GROUP: [&str; 2] = ["browser", "inspector"];

/// The left group in a small window: one of its panels at a time.
#[derive(Debug)]
struct Beside {
    small: std::cell::Cell<bool>,
    /// The panel shown or hidden last.
    last: std::cell::Cell<&'static str>,
    /// Both were showing as the window got small, and one made room.
    made_room: std::cell::Cell<bool>,
}

impl Default for Beside {
    fn default() -> Beside {
        Beside {
            small: false.into(),
            last: LEFT_GROUP[0].into(),
            made_room: false.into(),
        }
    }
}

impl Beside {
    fn last(&self, kind: &str) {
        self.last.set(LEFT_GROUP[usize::from(kind == LEFT_GROUP[1])]);
    }
}

/// Which of the left group show.
fn beside(space: &Dockspace) -> [bool; 2] {
    use dock_model::dockspace::{AreaRef, Shown};
    let open = space.edges.get(Side::Left).shown == Shown::Open;
    LEFT_GROUP.map(|kind| {
        open && space
            .of_kind(kind)
            .any(|panel| matches!(space.locate(panel.id), Some((AreaRef::Edge(Side::Left), _))))
    })
}

/// The right side's panels, in two columns: the song's chart over its
/// lyrics over its clips, and at the far right its review notes over the comments on its mix.
const RIGHT_GROUP: [&str; 5] = ["chart", dock::builtin::kind::LYRICS, key_bindings::command::CLIPS, NOTES, REVIEW];
/// How many of them are the inner column's.
const INNER: usize = 3;

/// The notes panel's kind, and the comments'.
const NOTES: &str = "notes";
use key_bindings::command::REVIEW;

/// The far right column's width, and the chart and lyrics column's, logical px.
const NOTES_W: f32 = 320.0;
const CHART_W: f32 = 480.0;

/// `kind` (one of [`RIGHT_GROUP`]) shown at the right, or hidden, each on its
/// own, and the right side laid out again from what's showing. None showing,
/// the edge shuts.
fn show_or_hide_stacked(space: &mut Dockspace, kind: &str) {
    use dock_model::dockspace::{AreaRef, Shown};
    let open = space.edges.get_mut(Side::Right).shown == Shown::Open;
    let here = |space: &Dockspace, kind: &str| {
        space
            .of_kind(kind)
            .map(|panel| panel.id)
            .find(|id| matches!(space.locate(*id), Some((AreaRef::Edge(Side::Right), _))))
    };
    // What shows after the press: the others as they are, this one flipped.
    let showing = |which: &&str| (open && here(space, which).is_some()) != (*which == kind);
    let [inner, far] =
        [&RIGHT_GROUP[..INNER], &RIGHT_GROUP[INNER..]].map(|column| column.iter().copied().filter(showing).collect::<Vec<_>>());
    // Wide enough first, for the two columns (a split the edge has no room
    // for is refused).
    let wide = |column: &[&str], width: f32| if column.is_empty() { 0.0 } else { width };
    space.set_edge_size(Side::Right, wide(&inner, CHART_W) + wide(&far, NOTES_W));
    for which in RIGHT_GROUP {
        while let Some(id) = here(space, which) {
            if space.close(id).is_err() {
                break;
            }
        }
    }
    // Each column's top panel, side by side; then what's under each.
    let far_top = far.first().and_then(|kind| open_at(space, kind, Place::Edge(Side::Right)));
    let beside = far_top.map_or(Place::Edge(Side::Right), |stack| {
        Place::Stack(stack, Zone::Split(Side::Left, Share::Second(NOTES_W)))
    });
    let inner_top = inner.first().and_then(|kind| open_at(space, kind, beside));
    for (column, top) in [(&inner, inner_top), (&far, far_top)] {
        let mut above = top;
        for (at, kind) in column.iter().enumerate().skip(1) {
            let Some(stack) = above else { break };
            // As high as each other: the one above gives up all but its part.
            let part = 1.0 / (column.len() - at + 1) as f32;
            above = open_at(space, kind, Place::Stack(stack, Zone::Split(Side::Bottom, Share::Ratio(part))));
        }
    }
    let shown = !(inner.is_empty() && far.is_empty());
    space.set_shown(Side::Right, if shown { Shown::Open } else { Shown::Hidden });
}

/// `kind` opened at `place`: the stack it landed in.
fn open_at(space: &mut Dockspace, kind: &str, place: Place) -> Option<dock_model::dockspace::StackId> {
    let id = space.open(kind, place).ok()?;
    space.locate(id).map(|(_, stack)| stack)
}

/// `kind` (the browser or the inspector) shown in the left group, or
/// hidden, each on its own (Logic's B and I): shown, beside the other if
/// that's showing (the browser outermost); hidden, the other keeps the
/// group, or the group shuts. The group is as wide as what it shows.
/// `alone`, it takes the other's place.
fn show_or_hide_beside(space: &mut Dockspace, kind: &str, alone: bool) {
    use dock_model::dockspace::{AreaRef, Shown};
    let open = space.edges.get_mut(Side::Left).shown == Shown::Open;
    let here = |space: &Dockspace, kind: &str| {
        space
            .of_kind(kind)
            .map(|panel| panel.id)
            .find(|id| matches!(space.locate(*id), Some((AreaRef::Edge(Side::Left), _))))
    };
    let other = if kind == LEFT_GROUP[0] { LEFT_GROUP[1] } else { LEFT_GROUP[0] };
    let (mine, theirs) = (here(space, kind), here(space, other));
    match (open, mine, theirs) {
        // Showing: hidden, the other keeping the group if it's there.
        (true, Some(id), Some(_)) => {
            let _ = space.close(id);
        }
        (true, Some(_), None) => space.set_shown(Side::Left, Shown::Hidden),
        // The group shut: opened on this alone.
        (false, mine, theirs) => {
            if let Some(id) = theirs {
                let _ = space.close(id);
            }
            if mine.is_none() {
                let _ = space.open(kind, Place::Edge(Side::Left));
            }
            space.set_shown(Side::Left, Shown::Open);
        }
        // Open on the other: this beside it, the browser outermost.
        (true, None, Some(id)) => {
            if let Some((_, stack)) = space.locate(id) {
                let side = if kind == LEFT_GROUP[0] { Side::Left } else { Side::Right };
                let _ = space.open(kind, Place::Stack(stack, Zone::Split(side, Share::Second(INSPECTOR_W))));
                if alone {
                    let _ = space.close(id);
                }
            }
        }
        (true, None, None) => {
            let _ = space.open(kind, Place::Edge(Side::Left));
        }
    }
    let width = match (here(space, LEFT_GROUP[0]).is_some(), here(space, LEFT_GROUP[1]).is_some()) {
        (true, true) => LEFT_GROUP_W,
        (false, true) => INSPECTOR_W,
        _ => LEFT_GROUP_W - INSPECTOR_W,
    };
    space.set_edge_size(Side::Left, width);
}

/// The bottom group under the arrangement, left to right: the editor, the
/// FX, the mixer (Logic's).
const BOTTOM_GROUP: [&str; 3] = ["midi editor", "fx-row", "mixer"];
/// How tall the bottom group opens, and how wide the left one (the
/// browser, then the inspector, [`INSPECTOR_W`] of it, against the
/// arrangement), pixels.
const BOTTOM_GROUP_H: f32 = 340.0;
const LEFT_GROUP_W: f32 = 480.0;
const INSPECTOR_W: f32 = 200.0;

/// The top edge's height where a screenset holds the transport, pixels:
/// the song's progress bar alone, thin (its tempo and meter cards, its
/// section line and section bar, and the transport's buttons hidden for
/// now: `TRANSPORT_BUTTONS`).
const TRANSPORT_WITH_PROGRESS: f32 = 52.0;

/// Whether the transport panel shows its row of big buttons under the
/// progress bar. Off for now: the window's keys and the menus play, stop,
/// loop and record.
const TRANSPORT_BUTTONS: bool = false;

/// A window narrower than this is a laptop's: its panels leave the song more
/// of it, where nobody has said how wide they are.
const SMALL_WINDOW: f64 = 1400.0;

/// Whether this window is a laptop's ([`SMALL_WINDOW`]).
fn use_small_window() -> Memo<bool> {
    let room = try_use_context::<components::WindowRoom>();
    use_memo(move || room.is_some_and(|room| (1.0..SMALL_WINDOW).contains(&(room.0)().0)))
}

/// The thin track panel's width, pixels: the track's number and name.
const THIN_TRACK_PANEL: f32 = 150.0;

/// An arrangement panel's own state, as the dock keeps it per panel: the
/// track panel's width, when it isn't full.
fn track_panel_state(width: f32) -> String {
    format!("tcp={width}")
}

fn track_panel_width(state: &str) -> Option<f32> {
    state
        .split(';')
        .find_map(|part| part.strip_prefix("tcp="))
        .and_then(|width| width.parse().ok())
}

/// The layout a screenset holding `holds` shows: every panel bare.
pub fn layout(holds: Holds) -> Dockspace {
    let mut space = Dockspace::empty();
    if holds.transport {
        space
            .open("transport", Place::Edge(Side::Top))
            .expect("an empty dockspace takes the transport");
        space.set_edge_size(Side::Top, TRANSPORT_WITH_PROGRESS);
        // Hidden until asked for (the title bar's progress switch): an empty
        // session's bar is only black (the owner, 2026-12-15).
        space.set_shown(Side::Top, dock_model::dockspace::Shown::Hidden);
    }
    let centre = space.open(holds.centre, Place::Center).expect("an empty centre takes a panel");
    if let (Some(width), "arrangement") = (holds.track_panel, holds.centre) {
        space.panel_mut(centre).expect("just opened").state = track_panel_state(width);
    }
    if let Some((kind, share)) = holds.under {
        let (_, stack) = space.locate(centre).expect("just opened");
        space
            .open(kind, Place::Stack(stack, Zone::Split(Side::Bottom, Share::Ratio(share))))
            .expect("a split under the centre");
    }
    if let Some((kind, share)) = holds.beside {
        let (_, stack) = space.locate(centre).expect("just opened");
        space
            .open(kind, Place::Stack(stack, Zone::Split(Side::Right, Share::Ratio(1.0 - share))))
            .expect("a split beside the centre");
    }
    // The arrangement alone in the centre (the Session's): its editor, FX
    // and mixer one group along the bottom, the browser then the inspector
    // at the left, both shut until asked for (Logic's, the owner,
    // 2026-12-15). The title bar's buttons and X open them.
    if holds.centre == "arrangement" && holds.under.is_none() && holds.beside.is_none() {
        let mut first = None;
        for kind in BOTTOM_GROUP {
            let panel = space.open(kind, Place::Edge(Side::Bottom)).expect("the bottom group");
            first.get_or_insert(panel);
        }
        if let Some(editor) = first {
            space.activate(editor).expect("just opened");
        }
        space.set_edge_size(Side::Bottom, BOTTOM_GROUP_H);
        // Hidden, not collapsed: no rail of names along the bottom.
        space.set_shown(Side::Bottom, dock_model::dockspace::Shown::Hidden);
        // The browser outermost, the inspector against the arrangement.
        let browser = space.open("browser", Place::Edge(Side::Left)).expect("the left group");
        let (_, stack) = space.locate(browser).expect("just opened");
        space
            .open(
                "inspector",
                Place::Stack(stack, Zone::Split(Side::Right, Share::Second(INSPECTOR_W))),
            )
            .expect("the inspector between the browser and the arrangement");
        space.set_edge_size(Side::Left, LEFT_GROUP_W);
        space.set_shown(Side::Left, dock_model::dockspace::Shown::Hidden);
    }
    // The model opens every stack bare; said here as well, since it's the point.
    let stacks: Vec<_> = space.areas().flat_map(|(_, root)| root.stacks()).map(|stack| stack.id).collect();
    for stack in stacks {
        space.set_chrome(stack, Chrome::Bare).expect("its own stack");
    }
    space
}

/// The song's progress bar as the transport panel draws it: the song on
/// the bar (a part of a show its own stretch and sections, a song of its
/// own its whole session, setlist_bar's model), the playhead, a tap seeks.
/// Home's Chart and Lyrics draw the same one.
#[component]
pub fn SongProgress() -> Element {
    let screen: Screen = use_context();
    let seek = use_callback(move |seconds: f64| screen.run_action(TransportAction::Seek { seconds }.into()));
    let screen: Screen = use_context();
    let (project, set) = (screen.project, screen.set);
    let bar = use_memo(move || {
        let set = set.read();
        let part = set
            .current
            .and_then(|entry| set.songs.iter().find(|song| song.entry == entry))
            .and_then(|song| song.part.map(|part| (part, song.title.clone())));
        setlist_bar::model::on_the_bar(&project.read(), part.as_ref().map(|(part, title)| (*part, title.as_str())))
    });
    // The bar's width before it's measured: the window's, less the page's
    // margins either side of it (a phone's strip, a laptop's top bar).
    let viewport: Option<Viewport> = try_use_context();
    let given: Option<WindowSize> = try_use_context();
    let window = match (viewport, given) {
        (Some(Viewport(size)), _) => Some(size().0),
        (None, Some(WindowSize(wide, _))) => Some(f64::from(wide)),
        (None, None) => None,
    };
    let expected_width = window.map(|wide| (wide - SONG_BAR_MARGINS).max(0.0));
    rsx! {
        ProgressBar { project: bar, playhead: screen.playhead, on_seek: seek, height: "2.25rem".to_owned(), compact: !TRANSPORT_BUTTONS, expected_width }
    }
}

/// The transport panel: the song's progress bar over the transport's
/// buttons, as old Studio pinned them (its shell's `PinnedProgress` over
/// `PinnedTransport`). Reads no signal itself: each half re-renders alone.
#[component]
fn TransportPanel() -> Element {
    rsx! {
        div {
            "data-transport-panel": "",
            style: "width:100%; height:100%; display:flex; flex-direction:column; gap:12px; padding:4px 16px 8px; \
                    box-sizing:border-box; overflow:hidden;",
            div { style: "flex:1 1 auto; min-height:0;", SongProgress {} }
            if TRANSPORT_BUTTONS {
                div { style: "flex:0 0 56px; min-height:0;", TransportButtons {} }
            }
        }
    }
}

/// Whether a window shows the place rail (Home, and the project open):
/// where there's a Home, except in Session, which has no launcher in front
/// (the owner's decision, `docs/apps.md`): its New and Open are in the tool
/// bar, and a rail of the project alone says what the window shows.
fn shows_place_rail(product: crate::launch::Product, home: bool) -> bool {
    home && product != crate::launch::Product::Session
}

/// A button the arrangement's tool bar carries ahead of its zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolbarPress {
    /// A new empty session, opened (Ctrl+N).
    NewSession,
    /// The recent sessions listed, to open one.
    OpenSession,
    /// A new track under the selected one (`command.insert_track`).
    AddTrack,
    /// A transport button: the transport's row of them is hidden (`TRANSPORT_BUTTONS`).
    Transport(Press),
}

/// One of the arrangement's own buttons as drawn: what it does, its label,
/// and whether it's lit.
#[derive(Debug, Clone, PartialEq)]
struct ToolbarButton {
    press: ToolbarPress,
    label: String,
    lit: bool,
}

/// The arrangement's own buttons for what the transport shows: with
/// `sessions` (Session's window, which has no launcher in front) a new
/// session and the recent ones to open; then a new track, play or stop,
/// and record, which counts the armed tracks. `listing`: the Open list is out.
fn toolbar_buttons(shown: Shown, sessions: bool, listing: bool) -> Vec<ToolbarButton> {
    let record = match (shown.recording, shown.armed) {
        (true, _) => "Stop recording".to_owned(),
        (false, 0) => "Record".to_owned(),
        (false, armed) => format!("Record ({armed} armed)"),
    };
    let opening = [
        ToolbarButton {
            press: ToolbarPress::NewSession,
            label: "New".to_owned(),
            lit: false,
        },
        ToolbarButton {
            press: ToolbarPress::OpenSession,
            label: "Open \u{25be}".to_owned(),
            lit: listing,
        },
    ];
    let session = if sessions { opening.to_vec() } else { Vec::new() };
    session
        .into_iter()
        .chain([
            ToolbarButton {
                press: ToolbarPress::AddTrack,
                label: "+ Track".to_owned(),
                lit: false,
            },
            ToolbarButton {
                press: ToolbarPress::Transport(Press::PlayPause),
                label: (if shown.playing { "Stop" } else { "Play" }).to_owned(),
                lit: shown.playing,
            },
            ToolbarButton {
                press: ToolbarPress::Transport(Press::Record),
                label: record,
                lit: shown.recording,
            },
        ])
        .collect()
}

/// The tool bar's id for a button: `data-toolbar` on screen.
fn toolbar_id(press: ToolbarPress) -> &'static str {
    match press {
        ToolbarPress::NewSession => "new-session",
        ToolbarPress::OpenSession => "open-session",
        ToolbarPress::AddTrack => "add-track",
        ToolbarPress::Transport(Press::Record) => "record",
        ToolbarPress::Transport(_) => "play",
    }
}

/// A lit record button's colour: recording.
const RECORDING: &str = "#c83c3c";

/// How wide one of the title bar's command icons is.
const ICON_W: f64 = 36.0;

/// How wide the title bar's commands are, for what the window shows.
fn window_buttons_width(screen: &Screen) -> f64 {
    toolbar_buttons(*screen.transport.peek(), shows_sessions(screen), false)
        .iter()
        .filter(|button| on_the_right(button.press))
        .count() as f64
        * ICON_W
}

/// Whether a command sits at the title bar's right: New and Open. The
/// transport is in its middle; a new track isn't the bar's (the owner,
/// 2026-12-15).
fn on_the_right(press: ToolbarPress) -> bool {
    matches!(press, ToolbarPress::NewSession | ToolbarPress::OpenSession)
}

/// Whether the title bar offers New and Open: Session's window, which has
/// no launcher in front.
fn shows_sessions(screen: &Screen) -> bool {
    crate::launch::product() == crate::launch::Product::Session && screen.platform.home.is_some()
}

/// A command's icon, 16 by 16, stroked in `ink`.
fn command_icon(press: ToolbarPress, playing: bool, ink: &str) -> Element {
    let line = |d: &'static str| rsx! { path { d, fill: "none", stroke: ink, stroke_width: "1.4", stroke_linecap: "round", stroke_linejoin: "round" } };
    match press {
        ToolbarPress::NewSession => rsx! { {line("M4 1.8h5.2L12 4.6v9.6H4zM9 1.8v3h3M8 7.3v4.4M5.8 9.5h4.4")} },
        ToolbarPress::OpenSession => rsx! { {line("M1.8 4.2V12.5h10.8l1.6-5.8H4.2l-2.4 5.8M1.8 4.2h4l1.4 1.5h5.4v1")} },
        ToolbarPress::AddTrack => rsx! { {line("M2 4.5h7M2 8h7M2 11.5h4.5M12 9v5M9.5 11.5h5")} },
        ToolbarPress::Transport(Press::Record) => rsx! { circle { cx: "8", cy: "8", r: "4.6", fill: ink } },
        ToolbarPress::Transport(_) if playing => rsx! { rect { x: "4", y: "4", width: "8", height: "8", rx: "1", fill: ink } },
        ToolbarPress::Transport(_) => rsx! { path { d: "M5 3.4v9.2L12.6 8z", fill: ink } },
    }
}

/// The window's commands as icons in its title bar, as Signal's status
/// icons: New and Open (Session's window), a new track, play or stop, and
/// record, which counts the armed tracks in its title.
#[component]
fn WindowButtons(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let shown = (screen.transport)();
    let mut listing = screen.sessions_menu;
    rsx! {
        for button in
    toolbar_buttons(shown, shows_sessions(&screen), listing())
        .into_iter()
        .filter(|button| on_the_right(button.press)) { {
            let pressing = screen.clone();
            let press = button.press;
                let ink = match( button.lit, press) {
                    (true, ToolbarPress::Transport (Press::Record)) => RECORDING,
                    (true, _) => "#e5e7eb",
                    (false, ToolbarPress::Transport(Press::Record)) if shown.armed > 0 => RECORDING,
                    (false, _) => "#8b9099",
                };
                let bg = if button.lit && press != ToolbarPress::Transport(Press::Record) { "#26292f" } else { "transparent" };
                rsx! {
                    div {
                        key: "{toolbar_id(press)}",
                        "data-toolbar": "{toolbar_id(press)}",
                        title: "{button.label.trim_end_matches(\" \u{25be}\")}",
                        style: "flex:none; width:{ICON_W}px; height:100%; display:flex; align-items:center; justify-content:center; background:{bg}; cursor:pointer;",
                        onpointerdown: move |event| event.stop_propagation(),
                        onclick:move |_| match press {
                    ToolbarPress::NewSession => {
                        listing.set(false);
                        crate::launcher::press_new(&pressing);
                    }
                    ToolbarPress::OpenSession => listing.toggle(),
                    ToolbarPress::AddTrack => pressing.run_named("command.insert_track"),
                    ToolbarPress::Transport(pressed) => pressing.press(pressed),
                },
                        svg { key: "{ink}", width: "17", height: "17", view_box: "0 0 16 16", {command_icon(press, shown.playing, ink)
            }
        }
                    }
                }
            }
        }
    }
}

/// The transport's buttons: what play, stop and loop re-render.
#[component]
fn TransportButtons() -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.transport);
    let Shown {
        playing,
        looping,
        recording,
        armed,
        ..
    } = (screen.transport)();
    let run = move |pressed: Press| {
        let screen = screen.clone();
        move |()| screen.press(pressed)
    };
    rsx! {
        TransportControlBar {
            is_playing: playing,
            is_looping: looping,
            is_recording: recording,
            is_armed: armed > 0,
            armed_track_count: armed,
            on_play_pause: run(Press::PlayPause),
            on_loop_toggle: run(Press::Loop),
            on_record_toggle: run(Press::Record),
            on_arm_toggle: run(Press::Arm),
            on_back: run(Press::Back),
            on_forward: run(Press::Forward),
            show_recording: true,
        }
    }
}

/// What the chain editor and the mixer's strip faces draw from: every
/// built-in processor and the faces each has.
pub(crate) fn signal_parts() -> (face::Registry, signal_view_model::Catalog) {
    (signal_view::builtin::registry(), signal_view::builtin::catalog(Vec::new()))
}

/// The knobs of an effect's face this window's hand holds while the song
/// plays, each its touch on the engine's automation writer.
#[derive(Default)]
struct KnobTouches {
    holds: bool,
    open: Vec<(parameters::Address, automation_writing::Touch)>,
}

impl KnobTouches {
    /// The hand took hold of the face, or let go of it.
    fn hold(&mut self, screen: &Screen, holds: bool) {
        if std::mem::replace(&mut self.holds, holds) != holds {
            screen.platform.studio.borrow_mut().drag(holds);
        }
        if !holds {
            for (_, touch) in self.open.drain(..) {
                let _ = tell(screen, WritingAction::EndTouch { touch, at: None });
            }
        }
    }

    /// `value` for the knob at `address`, written on its envelope as it's
    /// heard: false where it isn't (its track doesn't write, someone else
    /// holds it, no engine here). A wheel's or a key's, with no button held,
    /// ends by itself.
    fn ride(&mut self, screen: &Screen, address: parameters::Address, value: f64) -> bool {
        let Some(hub) = &screen.platform.hub else { return false };
        if !hub.borrow().engine().rides(&address) {
            return false;
        }
        let known = self.open.iter().find(|(held, _)| *held == address).map(|(_, touch)| *touch);
        let touch = known.or_else(|| {
            if !self.holds {
                return None;
            }
            let begin = WritingAction::BeginTouch {
                address: address.clone(),
                at: None,
            };
            let touch = serde_json::from_value(tell(screen, begin)?).ok()?;
            self.open.push((address.clone(), touch));
            Some(touch)
        });
        let ride = match touch {
            Some(touch) => WritingAction::TouchValue { touch, value, at: None },
            None => WritingAction::UntouchedValue { address, value, at: None },
        };
        // A hold whose ride ended under it (another song opened) moves nothing
        // more till it's let go of: least of all what the next song has there.
        screen.run_on_engine(Action::AutomationWriting(ride)).is_ok() || known.is_some()
    }
}

/// What the effect in slot `block` says of its parameters, in their order:
/// nothing for one that isn't ours.
fn parameters_in(project: &ProjectState, block: u64) -> Vec<parameters::Parameter> {
    thread_local! {
        static CATALOG: signal_view_model::Catalog = signal_view::builtin::catalog(Vec::new());
    }
    let known = project
        .effects
        .block(block)
        .map(|(_, _, block)| signal_view_model::processor_of(block));
    known
        .and_then(|id| CATALOG.with(|catalog| Some(catalog.get(&id)?.parameters.clone())))
        .unwrap_or_default()
}

/// What the effect `address` is on says of that parameter.
pub(crate) fn parameter_at(project: &ProjectState, address: &parameters::Address) -> Option<parameters::Parameter> {
    let parameters::Holder::Slot(block) = address.holder else {
        return None;
    };
    let mut known = parameters_in(project, block);
    let place = mixer_view_model::effect_rides::place_of(&known, &address.parameter)?;
    Some(known.swap_remove(place))
}

/// An effect's face's edit: a knob turned while the song plays, on a track
/// that writes, goes on its envelope instead of on the block.
fn turn_signal(screen: &Screen, touches: &std::cell::RefCell<KnobTouches>, edit: signal_view_model::SignalEdit) -> Result<(), String> {
    let edits = match edit {
        signal_view_model::SignalEdit::Effects(action) => vec![action],
        signal_view_model::SignalEdit::Together(actions) => actions,
        edit => return run_signal(screen, edit),
    };
    let project = screen.project.peek().clone();
    let parameters = |block: u64| parameters_in(&project, block);
    let mut ride = |address: parameters::Address, value| {
        screen.touch_control(address.clone());
        screen.transport.peek().playing && touches.borrow_mut().ride(screen, address, value)
    };
    let mut left = mixer_view_model::effect_rides::ridden(&project, edits, &parameters, &mut ride);
    // The song as it is now, not as last drawn: a switch thrown twice between
    // two frames is where it was, and was moved.
    let latest = screen.platform.studio.borrow().latest();
    if latest.current {
        left = mixer_view_model::effect_rides::moving(&latest.project, left, &parameters);
    }
    match left.len() {
        0 => Ok(()),
        1 => run_signal(screen, signal_view_model::SignalEdit::Effects(left.remove(0))),
        _ => run_signal(screen, signal_view_model::SignalEdit::Together(left)),
    }
}

/// What an effect's face does under this window's hand: its edits
/// ([`turn_signal`]), and what's told of its being held. All a hand turns
/// between taking hold and letting go is one undo.
fn use_face_hand(screen: &Screen) -> (Callback<signal_view_model::SignalEdit, Result<(), String>>, Callback<bool>) {
    let touches = use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(KnobTouches::default())));
    let (turning, turned) = (screen.clone(), touches.clone());
    let turn = use_callback(move |edit: signal_view_model::SignalEdit| turn_signal(&turning, &turned, edit));
    let (holding, held) = (screen.clone(), touches.clone());
    let hold = use_callback(move |holds: bool| held.borrow_mut().hold(&holding, holds));
    let leaving = screen.clone();
    use_drop(move || touches.borrow_mut().hold(&leaving, false));
    (turn, hold)
}

/// A chain editor's edit, as the named action it is.
fn run_signal(screen: &Screen, edit: signal_view_model::SignalEdit) -> Result<(), String> {
    screen.answered(|screen| match edit {
        signal_view_model::SignalEdit::Effects(action) => screen.run_action(actions::Action::Effects(action)),
        signal_view_model::SignalEdit::Together(actions) => screen.run_actions(actions.into_iter().map(actions::Action::Effects).collect()),
        signal_view_model::SignalEdit::Presets(action) => screen.run_action(actions::Action::Presets(action)),
        signal_view_model::SignalEdit::Plugin(query) => screen.run_action(actions::Action::PluginQuery(query)),
    })
}

/// The selected track's signal chain (the first track's when none is
/// selected): its lanes, faces, browser and presets; with the engine here,
/// what its taps hear between the blocks (`live`).
#[component]
pub(crate) fn SignalPanelHere() -> Element {
    let screen: Screen = use_context();
    let timeline = screen.timeline.read().clone();
    let track = timeline
        .presence
        .tracks
        .first()
        .copied()
        .or_else(|| screen.project.read().tracks.all().first().map(|track| track.id));
    let wanting = screen.clone();
    use_effect(use_reactive!(|track| wanting.show_chain(track)));
    let leaving = screen.clone();
    use_drop(move || leaving.show_chain(None));
    let live = screen.live;
    let tapped = use_memo(move || live.read().clone().unwrap_or_default());
    let has_engine = screen.platform.hub.is_some();
    if has_engine {
        use_context_provider(|| signal_view::LiveTaps(tapped.into()));
        let reading = screen.clone();
        let of = use_callback(move |block: String| {
            let hub = reading.platform.hub.as_ref()?.borrow();
            hub.engine().effect_feeds(block.parse().ok()?).ok()?
        });
        let beat = screen.live_beat;
        use_context_provider(|| signal_view::ReadFeeds { of, beat: beat.into() });
    }
    let whose = track.map_or(effect_chains::Owner::Master, effect_chains::Owner::Track);
    rsx! { ChainHere {whose} }
}

#[component]
fn ItemEffectsHere() -> Element {
    let screen: Screen = use_context();
    let mut open = screen.item_effects;
    let Some(id) = open() else { return rsx! {} };
    if screen.project.read().items.get(id).is_none() {
        return rsx! {};
    }
    rsx! {
        div { style:"position:fixed;inset:0;z-index:9999;display:flex;align-items:center;justify-content:center;background:#0009;",
            crate::dialogs::Escape {close:move |()|open.set(None)}
            div {style:"width:94%;height:82%;display:flex;flex-direction:column;background:#141417;border:1px solid #414651;border-radius:8px;overflow:hidden;",
                window_parts::Head { title:"Item effects",onclose:move |()|open.set(None) }
                div {style:"min-height:0;flex:1;", ChainHere {whose:effect_chains::Owner::Item(id)} }
            }
        }
    }
}

#[component]
fn ChainHere(whose: effect_chains::Owner) -> Element {
    let screen: Screen = use_context();
    use_context_provider(|| crate::kit::host(&screen));
    let project = screen.project.read().clone();
    let (registry, catalog) = use_hook(signal_parts);
    let (execute, hold) = use_face_hand(&screen);
    use_context_provider(|| signal_view::Holding(hold));
    let browsing = screen.clone();
    let browse = use_callback(move |at: signal_view::BrowseAt| {
        use mixer_view_model::placement::Place;
        let by = |id: &str| id.parse().ok().map(effect_chains::BlockId);
        let place = match &at {
            signal_view::BrowseAt::Before(id) => by(id).map(Place::Before),
            signal_view::BrowseAt::After(id) => by(id).map(Place::After),
            signal_view::BrowseAt::Over(id) => by(id).map(Place::Over),
            signal_view::BrowseAt::Chain(owner) => Some(Place::On(*owner)),
        };
        if let Some(place) = place {
            browsing.browse(place);
        }
    });
    use_context_provider(|| signal_view::BrowseInto(browse));
    let presets: Vec<signal_view::PresetEntry> = {
        let kept = screen.presets.read();
        let entry = |id: &signal::PresetId, name: &str, level| signal_view::PresetEntry {
            id: id.0.clone(),
            name: name.to_owned(),
            level,
        };
        kept.blocks
            .iter()
            .map(|preset| entry(&preset.id, &preset.name, "block"))
            .chain(kept.modules.iter().map(|preset| entry(&preset.id, &preset.name, "module")))
            .chain(kept.layers.iter().map(|preset| entry(&preset.id, &preset.name, "layer")))
            .chain(kept.chains.iter().map(|preset| entry(&preset.id, &preset.name, "chain")))
            .collect()
    };
    rsx! {
        div { style: "position:relative; width:100%; height:100%; overflow:auto; padding:8px; background:#141417;",
            signal_view::ChainEditor {
                chains: project.effects.clone(),
                whose,
                registry,
                catalog,
                form: face_form::FormFactor::Pedal,
                execute,
                presets,
                next_block: project.next_block(),
            }
        }
    }
}

/// Where an effect's window was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OpenedFrom {
    /// Its strip in the mixer: it opens beside it.
    Strip,
    /// Its track's row, a command: it opens where they all do, clear of its
    /// strip.
    Elsewhere,
}

/// A strip among the panels, px from their left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StripAcross {
    pub left: f32,
    pub right: f32,
    /// Where the tracks' strips end; the master is after them.
    pub end: f32,
    /// How wide the panels are together.
    pub wide: f32,
}

/// What an effect's window keeps free on both its sides, beside a strip.
const STRIP_GAP: f32 = 6.0;

impl StripAcross {
    /// How wide a window beside it can be, on the side with more room.
    pub(crate) fn room(self) -> f32 {
        self.left.max(self.wide - self.right) - 2.0 * STRIP_GAP
    }
}

/// The left of an effect's window `rect` that belongs to `strip`: on the
/// strip's right, else on its left, else over the master, else against the
/// side with more room.
pub(crate) fn beside_strip(rect: dock_model::dockspace::Rect, strip: StripAcross, from: OpenedFrom) -> f32 {
    const GAP: f32 = STRIP_GAP;
    let clear = rect.x + rect.w <= strip.left || rect.x >= strip.right;
    if from == OpenedFrom::Elsewhere && clear {
        return rect.x;
    }
    let takes = rect.w + 2.0 * GAP;
    let (before, after) = (strip.left, strip.wide - strip.right);
    if strip.end - strip.right >= takes {
        strip.right + GAP
    } else if before >= takes {
        strip.left - GAP - rect.w
    } else if after >= takes {
        strip.right + GAP
    } else if after >= before {
        strip.wide - GAP - rect.w
    } else {
        GAP
    }
}

/// How big the window of an effect is whose face has a size of its own and
/// is cut off in a smaller one, not drawn smaller: none for the others.
fn own_size(kind: &signal::BlockKind) -> Option<(f32, f32)> {
    let signal::BlockKind::Signal(kind) = kind else { return None };
    match kind.as_str() {
        "bass-channel" => Some((f32::INFINITY, 620.)),
        "layers" => Some(KIT_WINDOW),
        _ => None,
    }
}

/// An effect's window no bigger than what it shows.
fn no_bigger(mut rect: dock_model::dockspace::Rect, kind: &signal::BlockKind) -> dock_model::dockspace::Rect {
    if let Some((width, height)) = own_size(kind) {
        rect.w = rect.w.min(width);
        rect.h = rect.h.min(height);
    }
    rect
}

/// Where a hand put an effect's window.
#[derive(Clone, Copy)]
struct EffectPlace {
    at: dock_model::dockspace::Rect,
    /// Its size is a hand's too, not only where it is.
    is_sized: bool,
}

/// An effect's window that's open.
#[derive(Clone, Copy)]
struct EffectWindow {
    /// Where it is and as big as was asked for, before what it shows and the
    /// main window make it smaller.
    desired: dock_model::dockspace::Rect,
    /// The bounds it was given last: other ones are a hand's.
    applied: dock_model::dockspace::Rect,
    /// None once a hand sized it.
    over: Option<OpenedOver>,
    /// A hand put it where it is.
    is_placed: bool,
}

impl EffectWindow {
    /// Opened `over` the main window for an effect of this `kind`, or where
    /// a hand put it and as big as a hand made it.
    fn opened(over: OpenedOver, by_hand: Option<EffectPlace>, kind: Option<&signal::BlockKind>) -> EffectWindow {
        let mut desired = over.made;
        if let Some(place) = by_hand {
            (desired.x, desired.y) = (place.at.x, place.at.y);
        }
        let sized = by_hand.filter(|place| place.is_sized);
        let mut window = EffectWindow {
            desired: sized.map_or(desired, |place| place.at),
            applied: desired,
            over: sized.is_none().then_some(over),
            is_placed: by_hand.is_some(),
        };
        window.applied = window.shows(kind);
        window
    }

    /// Found at `bounds`, where a hand may have put it.
    fn found_at(&mut self, bounds: dock_model::dockspace::Rect) {
        if bounds == self.applied {
            return;
        }
        self.is_placed = true;
        // Only moved: as big as was asked for still, wherever it's shown
        // smaller.
        if (bounds.w, bounds.h) == (self.applied.w, self.applied.h) {
            (self.desired.x, self.desired.y) = (bounds.x, bounds.y);
        } else {
            (self.desired, self.over) = (bounds, None);
        }
    }

    /// As big as it is for an effect of this `kind`.
    fn shows(&self, kind: Option<&signal::BlockKind>) -> dock_model::dockspace::Rect {
        match (self.over, kind) {
            (Some(over), kind) => over.shows(self.desired, kind),
            (None, Some(kind)) => no_bigger(self.desired, kind),
            (None, None) => self.desired,
        }
    }
}

/// What an effect's window opened over: its size for each effect it shows
/// comes from this till a hand sizes it.
#[derive(Clone, Copy)]
struct OpenedOver {
    /// Where it opened, as big as it's made.
    made: dock_model::dockspace::Rect,
    /// The main window, as big as it was.
    window: (f32, f32),
    /// The room beside its strip then ([`StripAcross::room`]).
    room: Option<f32>,
}

impl OpenedOver {
    /// `rect` as big as the window is for an effect of this `kind`.
    fn shows(&self, rect: dock_model::dockspace::Rect, kind: Option<&signal::BlockKind>) -> dock_model::dockspace::Rect {
        match kind {
            Some(kind) if own_size(kind).is_some() => no_bigger(rect, kind),
            _ => beside_the_song(rect, self.window, self.room),
        }
    }
}

/// An effect's window as it opens in a main window this wide and high, before
/// a hand sizes it: over a small one it takes two thirds of each side at
/// most, for the song to stay in sight, and there less still where its strip
/// leaves less `room` beside it. What it shows keeps its shape.
pub(crate) fn beside_the_song(
    rect: dock_model::dockspace::Rect,
    (width, height): (f32, f32),
    room: Option<f32>,
) -> dock_model::dockspace::Rect {
    const MOST: f32 = 2.0 / 3.0;
    /// Never this much smaller than it's made for its strip's sake.
    const LEAST: f32 = 0.6;
    let (shown_w, shown_h) = (rect.w, rect.h - EFFECT_TITLE);
    // Not measured yet, or no room for a title even.
    if width <= 0.0 || height * MOST <= EFFECT_TITLE || shown_w <= 0.0 || shown_h <= 0.0 {
        return rect;
    }
    let mut size = (width * MOST / shown_w).min((height * MOST - EFFECT_TITLE) / shown_h);
    if size >= 1.0 {
        return rect;
    }
    if let Some(beside) = room.map(|room| room / shown_w).filter(|beside| *beside >= LEAST) {
        size = size.min(beside);
    }
    dock_model::dockspace::Rect {
        w: shown_w * size,
        h: shown_h * size + EFFECT_TITLE,
        ..rect
    }
}

/// The dock stores absolute bounds. A window moved to a smaller screen
/// must still have its title bar and every edge within the dock.
fn fit_effect(mut rect: dock_model::dockspace::Rect, (width, height): (f32, f32)) -> dock_model::dockspace::Rect {
    rect.w = rect.w.min((width - 12.).max(1.));
    rect.h = rect.h.min((height - 12.).max(1.));
    rect.x = rect.x.clamp(6., (width - rect.w - 6.).max(6.));
    rect.y = rect.y.clamp(6., (height - rect.h - 6.).max(6.));
    rect
}

/// The first effect of `owner`'s that's loaded and on this computer.
fn first_playing(chains: &effect_chains::EffectChains, owner: effect_chains::Owner, unavailable: &[u64]) -> Option<effect_chains::BlockId> {
    let lanes = chains.chain(owner)?.lanes.iter();
    lanes
        .flat_map(|lane| &lane.blocks)
        .filter(|block| !block.unloaded)
        .filter_map(|block| block.id.parse().ok())
        .find(|block| !unavailable.contains(block))
        .map(effect_chains::BlockId)
}

#[derive(Clone, Copy)]
struct InsertMeters {
    enabled: Signal<bool>,
    /// Whether there are levels to show: asked before they're wanted, so
    /// nothing is drawn again at every beat for a button.
    any: Memo<bool>,
    readings: Memo<Option<[[f32; 2]; 2]>>,
}

#[component]
fn InsertLevels(id: u64) -> Element {
    let Some(InsertMeters {
        mut enabled,
        any,
        readings,
    }) = try_use_context()
    else {
        return rsx! {};
    };
    let live = use_context::<signal_view::LiveTaps>();
    let taps = live.0.read();
    let comp = taps
        .compressors
        .iter()
        .find(|(slot, _)| *slot == id.to_string())
        .map(|(_, read)| read);
    let peak = |pair: [f32; 2]| {
        let db = pair[0].max(pair[1]);
        if db <= -100. || !db.is_finite() {
            "−∞".to_string()
        } else {
            format!("{db:.1}")
        }
    };
    let label = if let Some(c) = comp {
        format!("In {}  Out {}  GR {:.1} dB", peak(c.input_peak_db), peak(c.output_peak_db), c.gr_db)
    } else {
        if !any() {
            return rsx! {};
        }
        match enabled().then(&*readings).flatten() {
            Some([input, output]) => format!("In {}  Out {} dB", peak(input), peak(output)),
            None => "I/O".into(),
        }
    };
    rsx! {
        if comp.is_some(){
            span{style:"font-size:12px;white-space:nowrap;color:#c7d5e9;",title:"Input and output peaks in dBFS, gain reduction in dB","{label}"}
        }else{
            button{"data-insert-peaks":"{enabled}",style:"height:28px; border:0; border-radius:5px; padding:0 8px; background:#27272a; color:#eee; font-size:12px;white-space:nowrap;",title:"Measure input and output peaks in dBFS",onclick:move |_|enabled.toggle(),"{label}"}
        }
    }
}

#[component]
fn EffectTools(id: u64) -> Element {
    use mixer_view_model::list::Row;
    let screen: Screen = use_context();
    let mut pins = screen.pinned_effects;
    let pinned = pins.read().contains(&id);
    let mut open = use_signal(|| false);
    // Where the list of sources opens: under its button, in the window.
    let mut under = use_signal(|| (0., 0.));
    let mut filter = use_signal(String::new);
    let project = screen.project;
    // The limiter precedes the fader. An imported post-gain can undo
    // its ceiling and prevents album mastering until explicitly reset.
    let reset = screen.clone();
    let chained = screen.clone();
    let track = use_memo(move || match project.read().effects.block(id)? {
        (effect_chains::Owner::Track(track), ..) => Some(track),
        _ => None,
    })();
    let keys = try_use_context::<components::WindowKeys>();
    let post_gain = use_memo(move || {
        let project = project.read();
        let gain = project.mixer.master.gain;
        let (effect_chains::Owner::Master, _, block) = project.effects.block(id)? else {
            return None;
        };
        (gain != 1. && matches!(&block.kind,signal::BlockKind::Signal(kind) if kind=="master-limiter"))
            .then(|| mixer_view_model::db_label(gain))
    });
    let choices = use_memo(move || {
        if open() {
            mixer_view_model::inserts::key_choices(&project.read(), id)
        } else {
            mixer_view_model::key_title(&project.read(), id).map(|title| (title, Vec::new()))
        }
    });
    let visible = use_memo(move || {
        let word = filter().to_lowercase();
        choices().map(|(title, rows)| {
            (
                title,
                rows.into_iter()
                    .filter(|row| row.label().to_lowercase().contains(&word))
                    .collect::<Vec<_>>(),
            )
        })
    });
    let style = "height:28px; border:0; border-radius:5px; padding:0 9px; background:#27272a; color:#eee; font-size:12px;";
    let pick = use_callback(move |edit: mixer_view_model::Edit| {
        screen.run(edit.into());
        open.set(false);
    });
    rsx! {
        InsertLevels{id}
        if let Some(db)=post_gain(){
            button{style:"{style} color:#ffbc71;",title:"The master fader follows the limiter. Reset it to 0 dB for album mastering.",
                onclick:move |_|{
                    // This button disappears on reset. Keep Undo in the window.
                    if let Some(keys)=keys{keys.0.call(());}
                    reset.run_action(mixer::MixerAction::SetVolume{id:mixer::StripId::MASTER,gain:1.0}.into());
                },
                "Master {db} dB · Reset"
            }
        }
        if let Some((title,rows))=visible(){
            button{"data-key-from":"",style:"{style} max-width:160px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;",onclick:move |e|{
                    let (at,inside)=(e.client_coordinates(),e.element_coordinates());
                    under.set((at.x-inside.x,at.y-inside.y+30.));
                    filter.set(String::new());
                    open.toggle();
                },"{title}"}
            if open(){
                // The list is a child of the layer that catches a press
                // beside it. Next to it, in a window that clips what it
                // holds, the layer was above the list for the pointer: no
                // row could be picked and the wheel did nothing.
                div{style:"position:fixed; inset:0; z-index:90;",onmousedown:move |_|open.set(false),
                    components::OnTop{on_close:move |()|open.set(false)}
                    div{"data-key-list":"",style:"position:absolute; left:clamp(0px,{under().0}px,100vw - 255px); top:clamp(0px,{under().1}px,100vh - 284px); width:245px; padding:5px; background:#202024; box-shadow:0 6px 20px #0009;",onmousedown:move |e|e.stop_propagation(),
                        input{style:"{style} width:100%; box-sizing:border-box;", placeholder:"Find source track", value:"{filter}",
                            onmounted:move |e|async move{let _=e.set_focus(true).await;},
                            oninput:move |e|filter.set(e.value()),
                            onkeydown:move |e|{e.stop_propagation();match e.key().to_string().as_str(){
                                "Escape"=>open.set(false),
                                "Enter"=>if let Some((_,rows))=visible() && let Some(edit)=rows.into_iter().find_map(|row|match row{Row::Pick{edit,..}=>Some(edit),_=>None}) {pick.call(edit)},
                                _=>{}
                            }}
                        }
                        div{style:"max-height:240px;overflow:auto;",
                            for row in rows{
                                match row{
                                    Row::Pick{label,checked,edit}=>rsx!{button{"data-key-row":"{label}",style:"{style} display:block; width:100%; box-sizing:border-box; text-align:left;",onclick:move |_|pick.call(edit.clone()),if checked{"✓ "}"{label}"}},
                                    Row::Dim(why)=>rsx!{div{style:"font-size:12px; color:#999; padding:6px;","{why}"}},
                                    _=>rsx!{}
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(track)=track {
            button{"data-effect-chain":"",style:"{style}",title:"The track's whole chain: add effects and put them in order",
                onclick:move |_|{chained.pick_track(track);chained.show_chain_panel();},"Chain"}
        }
        button{style:"{style}",title:"Keep this window open",onclick:move |_|if pinned{pins.write().retain(|other|*other!=id)}else{pins.write().push(id)},if pinned{"Unpin"}else{"Pin"}}
    }
}

/// A drum kit's window: the kit's size, and what the window has around it.
const KIT_WINDOW: (f32, f32) = (
    sound_layers_view::SIZE.0 as f32 + 16.,
    sound_layers_view::SIZE.1 as f32 + 48. + EFFECT_TITLE,
);
/// Where an effect's window opens and as big as it's made, before its strip
/// and the main window have a say.
const EFFECT_MADE: dock_model::dockspace::Rect = dock_model::dockspace::Rect {
    x: 160.,
    y: 12.,
    w: 1120.,
    h: 760.,
};
/// How high the bar is that an effect's window is moved by.
const EFFECT_TITLE: f32 = 30.;

fn effect_owner(tracks: &track::Tracks, owner: Option<effect_chains::Owner>) -> String {
    match owner {
        Some(effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track)) => {
            tracks.get(track).map(|track| track.name.clone()).unwrap_or_default()
        }
        Some(effect_chains::Owner::Master) => "Master".to_owned(),
        Some(effect_chains::Owner::Monitoring) => "Monitoring".to_owned(),
        Some(effect_chains::Owner::Mastering) => "Mastering".to_owned(),
        Some(effect_chains::Owner::Item(_)) => "Item".to_owned(),
        None => String::new(),
    }
}

fn effect_title(song: Signal<ProjectState>, panel: &dock_model::dockspace::Panel) -> Option<String> {
    if panel.kind.as_str() != EFFECT {
        return None;
    }
    let song = song.read();
    let (owner, _, block) = song.effects.block(panel.state.parse().ok()?)?;
    let name = mixer_view_model::inserts::block_name(block);
    let track = effect_owner(&song.tracks, Some(owner));
    Some(if track.is_empty() { name } else { format!("{name} · {track}") })
}

/// One effect's window: the block its panel's state names, while it's there.
#[component]
fn EffectPanelHere(panel: InstanceId) -> Element {
    let screen: Screen = use_context();
    use_context_provider(|| crate::kit::host(&screen));
    let dock = use_dock();
    let mut block = use_signal(|| dock.state(panel).parse::<u64>().unwrap_or_default());
    let (places, windows, fits) = (screen.effect_places.clone(), screen.effect_windows.clone(), screen.clone());
    let body = use_body();
    let song = screen.project;
    // Its panel is given its state just after it's made.
    use_effect(use_reactive!(|body| {
        let _ = dock.sets.read();
        let state = dock.state(panel).parse::<u64>().unwrap_or_default();
        if state != 0
            && let Some(float) = dock
                .space()
                .floats
                .iter()
                .find(|f| f.root.stacks().iter().any(|s| s.tabs.contains(&panel)))
        {
            let kind = song.read().effects.block(state).map(|(_, _, insert)| insert.kind.clone());
            let bounds = float.bounds;
            let mut windows = windows.borrow_mut();
            // One that opened some other way (a layout) stays as it's found.
            let window = windows.entry(panel).or_insert(EffectWindow {
                desired: bounds,
                applied: bounds,
                over: None,
                is_placed: false,
            });
            window.found_at(bounds);
            let shown = window.shows(kind.as_ref());
            let visible = fit_effect(shown, body);
            window.applied = visible;
            // Only where a hand put it: one that was never moved opens
            // beside its strip, wherever that is by then.
            if window.is_placed {
                let (at, is_sized) = (window.desired, window.over.is_none());
                places.borrow_mut().insert(state, EffectPlace { at, is_sized });
            }
            drop(windows);
            if visible != bounds {
                fits.fitted_itself(float.id, bounds, visible);
                dock.edit(|space| space.set_float_bounds(float.id, visible).ok());
            }
        }
        if *block.peek() != state {
            block.set(state);
        }
    }));
    let project = screen.project.read();
    let (chains, tracks) = (project.effects.clone(), project.tracks.clone());
    drop(project);
    // Its knobs where their envelopes have them, as the song plays.
    let (moved, playhead) = (screen.project, screen.playhead);
    let moving = use_memo(move || mixer_view_model::effect_rides::Moving::on(&moved.read(), block()));
    let riding = screen.riding;
    let played = use_memo(move || {
        let moving = moving.read();
        let mut played = if moving.is_empty() {
            Vec::new()
        } else {
            moving.at(f64::from(playhead()))
        };
        mixer_view_model::effect_rides::held(&mut played, block(), &riding.read().under_way);
        played
    });
    let owner = chains.block(block()).map(|(owner, ..)| owner);
    let mut left = screen.effect_bars;
    let bars = use_signal(|| *left.peek());
    use_context_provider(|| signal_view::window::OwnBars(bars));
    use_effect(move || left.set(bars()));
    // Undo can remove the focused button with its insert. Without a focused
    // ancestor the next keystroke goes to the webview, outside the keymap.
    let home = try_use_context::<components::WindowKeys>();
    let present = use_memo(move || moved.read().effects.block(block()).is_some());
    let mut seen = use_signal(|| *present.peek());
    use_effect(move || {
        let was = *seen.peek();
        let now = present();
        if was != now {
            seen.set(now);
            if was
                && !keyboard_focus::typing()
                && let Some(keys) = home
            {
                keys.0.call(());
            }
        }
    });
    let track = effect_owner(&tracks, owner);
    let folders: Vec<String> = match owner {
        Some(effect_chains::Owner::Track(track) | effect_chains::Owner::Input(track)) => {
            tracks.names(track).into_iter().skip(1).map(str::to_owned).collect()
        }
        // A clip is on a track, which says what plays in it.
        Some(effect_chains::Owner::Item(item)) => {
            let on = moved.peek().items.get(item).map(|item| item.track);
            on.map(|track| tracks.names(track).into_iter().map(str::to_owned).collect())
                .unwrap_or_default()
        }
        Some(effect_chains::Owner::Master | effect_chains::Owner::Monitoring | effect_chains::Owner::Mastering) | None => Vec::new(),
    };
    let registry = use_hook(signal_view::builtin::registry);
    let kind = use_memo(move || moved.read().effects.block(block()).map(|(_, _, b)| b.kind.processor().id));
    let catalog = use_memo(move || kind().map_or_else(signal_view_model::Catalog::default, |name| signal_view::builtin::for_panel(&name)));
    let running = screen.clone();
    let execute = use_callback(move |edit: signal_view_model::SignalEdit| run_signal(&running, edit));
    let (turn, hold) = use_face_hand(&screen);
    let undoing = screen.clone();
    let undo = use_callback(move |redo: bool| {
        let step = if redo {
            project::HistoryAction::Redo
        } else {
            project::HistoryAction::Undo
        };
        undoing.run_action(step.into());
    });
    if let Some(listening) = screen.platform.hub.clone() {
        let beat = screen.live_beat;
        let enabled = use_signal(|| false);
        // What the effect shows of itself, its levels in and out with it:
        // measured in its own slot, whosever it is, the graph left alone.
        let reading = listening.clone();
        // While the engine changes its mix, what was read last.
        let mut last = (0, None);
        let fed = use_memo(move || {
            let _ = beat.read();
            match reading.borrow().engine().effect_feeds(block()) {
                Ok(feeds) => last = (block(), feeds),
                Err(_) if last.0 != block() => last = (block(), None),
                Err(_) => {}
            }
            last.1.clone()
        });
        let readings = use_memo(move || {
            let fed = fed.read();
            let pair = |name: &str| {
                let (_, db) = fed.as_ref()?.iter().find(|(fed, _)| fed == name)?;
                Some([*db.first()? as f32, *db.get(1)? as f32])
            };
            Some([pair("input")?, pair("output")?])
        });
        let any = use_memo(move || readings.read().is_some());
        use_context_provider(|| InsertMeters { enabled, any, readings });
        let of = use_callback(move |asked: String| (asked == block().to_string()).then(|| fed.read().clone()).flatten());
        let mut last = (0, signal_view::Live::default());
        let tapped = use_memo(move || {
            let _ = beat.read();
            match crate::live::effect(listening.borrow().engine(), block()) {
                Some(live) => last = (block(), live),
                None if last.0 != block() => last = (block(), signal_view::Live::default()),
                None => {}
            }
            last.1.clone()
        });
        use_context_provider(|| signal_view::LiveTaps(tapped.into()));
        use_context_provider(|| signal_view::ReadFeeds { of, beat: beat.into() });
    }
    rsx! {
        // Listed, though there's one: only a list's keys are heeded, and what
        // one effect's window holds (its other setting) isn't the next one's.
        for id in [block()] {
            signal_view::window::EffectWindow { key: "{id}", library:ReadSignal::from(screen.presets), tools:rsx!{EffectTools{id}}, matched:move |(saved,on_b)|rsx!{crate::versions::EffectMatch{id,saved,on_b}}, chains: chains.clone(), block: id, track: track.clone(), folders: folders.clone(), registry: registry.clone(), catalog: catalog(), execute, turn, hold, played, onshow: move |next: u64| dock.set_state(panel, next.to_string()), undo, missing: screen.unavailable_slots.read().contains(&id) }
        }
    }
}

#[component]
fn VideoPanelHere() -> Element {
    let screen: Screen = use_context();
    rsx! {
        video_view::VideoPanel { picture: screen.picture }
    }
}

/// The least time between two arrangement renders for new peaks, ms.
const PEAKS_EVERY_MS: f64 = 150.0;

/// A held key that hasn't nudged for this long isn't held any more: longer
/// than the wait before a key starts repeating.
const NUDGE_STOPPED_MS: f64 = 1_500.0;

/// The longest another key waits for the nudges before it to land.
const NUDGES_LAND_WITHIN: std::time::Duration = std::time::Duration::from_millis(100);

/// A key held down that nudges.
struct Nudging {
    key: String,
    /// When it last did, ms.
    last: f64,
    /// It's up again, and its last nudges are on their way.
    over: bool,
}

/// How long a new track waits for an arrangement to scroll to it and open
/// its name, ms.
const NEW_TRACK_MS: f64 = 1_000.0;

#[component]
fn ArrangementPanel() -> Element {
    // This panel's own track panel width, from its state in the dock.
    let (dock, me) = (use_dock(), use_panel());
    let small = use_small_window();
    let tcp = track_panel_width(&dock.state(me)).or_else(|| small().then_some(timeline_view::tcp::NARROW));
    rsx! { ArrangementHere { tcp } }
}

/// How often a window looks at the MIDI ports there are, ms.
const MIDI_PORTS_MS: u64 = 1000;

/// What a track's input menu (the track panel's, the mixer strip's)
/// offers, asked as it opens (the card's open inputs, the computer's MIDI
/// inputs, the devices to record from), and where each choice's action
/// runs: this window, as a press runs it.
///
/// And the computer's MIDI ports, looked at once a second, so a track
/// whose port isn't there says so (`mixer_store::MidiPortsHere`): once for
/// the window, whichever of its panels asks first.
pub fn use_input_sources(screen: &Screen) {
    let looking = screen.clone();
    use_hook(|| {
        if try_consume_context::<mixer_store::MidiPortsHere>().is_some() {
            return;
        }
        let look = move || looking.platform.studio.borrow().midi_ports(false);
        let mut listed = Signal::new(look());
        provide_context(mixer_store::MidiPortsHere(listed));
        spawn(async move {
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(MIDI_PORTS_MS)).await;
                let now = look();
                if *listed.peek() != now {
                    listed.set(now);
                }
            }
        });
    });
    let (asking, running) = (screen.clone(), screen.clone());
    let reporting = screen.clone();
    use_context_provider(|| input_select::Sources {
        monitor: Callback::new(move |track| reporting.platform.studio.borrow().monitor_description(track)),
        offered: Callback::new(move |()| {
            let studio = asking.platform.studio.borrow();
            input_select::Offered {
                channels: studio.input_names(),
                midi: studio.midi_ports(true).unwrap_or_default().inputs,
                devices: studio.input_devices(),
            }
        }),
        run: Callback::new(move |sent: input_select::Sent| running.run_action(input_action(sent))),
    });
}

/// What an input menu's choice sends, as the action every front end
/// sends: `mixer.set_input`, `mixer.set_monitoring`,
/// `audio_output.choose_input`.
pub fn input_action(sent: input_select::Sent) -> Action {
    match sent {
        input_select::Sent::Mixer(action) => Action::Mixer(action),
        input_select::Sent::InputDevice(input_device) => Action::AudioOutput(audio_device::OutputAction::ChooseInput { input_device }),
    }
}

/// The arrangement with no dock around it (Home's Session tab): `tcp`
/// is the track panel's width, the look's own when `None`. On a
/// `phone`'s page the window's toolbars, the pointer's line and the key's
/// lane leave their room to the tracks. With `only_tracks` the panel is all
/// there is, as wide as the page, its rows for fingers: record arm among
/// their buttons with `arm`.
#[component]
pub fn ArrangementHere(
    tcp: Option<f32>,
    #[props(default)] phone: bool,
    #[props(default)] only_tracks: bool,
    #[props(default)] arm: bool,
) -> Element {
    let screen: Screen = use_context();
    // Its knobs where the envelopes, or this hand, have them.
    let tracks_alone = use_memo(|| None);
    let rides = use_rides(&screen, tracks_alone);
    use_context_provider(|| timeline_view::arrangement_view::PanelRides(rides.into()));
    let (writer, peers, song) = (screen.riding, screen.others, screen.project);
    let drawing = use_memo(move || with_peer_lines(writer.read().clone(), &peers.read(), &song.peek()));
    use_context_provider(|| timeline_view::arrangement_view::RidingHost(drawing.into()));
    // The arrangement always controls the tracks, even while the mixer
    // controls a return's sends. Keep the same writer and release rules.
    let panel = screen.clone();
    use_context_provider(|| timeline_view::NewTrack(screen.new_track));
    let making = screen.clone();
    let make = use_callback(move |new| making.run_new_track(new));
    use_context_provider(|| timeline_view::MakeTrack(make));
    use_context_provider(move || {
        let hand = std::cell::RefCell::new(FaderTouches::default());
        timeline_view_model::tools::PanelWriter {
            playing: Rc::new(move || rides.peek().clone()),
            touch: Rc::new(move |values| {
                let what = values.map_or(mixer_view::Touching::LetGo, mixer_view::Touching::Held);
                hand.borrow_mut().run(&panel, None, what)
            }),
        }
    });
    Renders::count(&screen.renders.arrangement);
    // Waveforms from the engine's peaks, when it's in this process.
    use_context_provider(|| timeline_view::arrangement_view::PeakZoom(screen.peak_zoom));
    let waves = use_hook(|| {
        screen.peak_store().map(|(store, media)| timeline_view::Waves {
            store,
            version: screen.peaks.into(),
            media: Some(media),
        })
    });
    use_hook(|| waves.map(provide_context));
    // Lighting items' colour strips, when the engine's in this process
    // (their workers are threads of its own).
    use_input_sources(&screen);
    let pictures = use_hook(|| {
        screen.platform.hub.as_ref().map(|hub| {
            let engine = std::sync::Arc::downgrade(hub.borrow().engine());
            timeline_view::ItemPictures(studio_assembly::item_pictures(move || engine.upgrade()?.session_folder()))
        })
    });
    use_hook(|| pictures.map(provide_context));
    let project = screen.project.read().clone();
    let timeline = screen.timeline.read().clone();
    // The Session and the Collaborate windows leave out the key and chord
    // bands, for the lanes' room; the editing ones keep them.
    let choosing = screen.clone();
    let key_and_chords = use_memo(move || !matches!(choosing.screenset_read().as_deref(), Some("Session" | crate::studio::COLLABORATE)))();
    let running = screen.clone();
    let execute = use_callback(move |edit: Edit| {
        running.run(edit);
        Ok(())
    });
    let (pointing, scrolling, opening) = (screen.clone(), screen.scroll, screen.clone());
    // The full track panel's width: the pack's track panel row as it drew it.
    // The look is read either way: `tcp` comes and goes with the window's width.
    let look = theme::current::use_look();
    let row_w = tcp.unwrap_or_else(|| timeline_view::tcp::panel_width(&look));
    // Whether the transport plays: the arrangement's play cursor glides only then.
    let transport = screen.transport;
    let playing = use_memo(move || transport.read().playing);
    let sample_rate = use_memo(move || transport.read().rate);
    // The MIDI item edited where it lies, while there is one.
    let shown = screen.midi_shown;
    let inlined = use_memo(move || shown.read().1.inlined())().filter(|item| project.items.get(*item).is_some());
    let draw_inside = use_callback(move |at: timeline_view::InItem| rsx! { MidiInline { at } });
    let (keyed, over, letting_go) = (screen.clone(), screen.over.clone(), screen.clone());
    let (pressed, released) = (screen.arrangement_pressed.clone(), screen.arrangement_pressed.clone());
    // The list a mixer strip's "+" opens, for a track with no effect yet.
    let adding = screen.clone();
    let add_effect = use_callback(move |asked: timeline_view::AddEffect| {
        let owner = effect_chains::Owner::Track(asked.track);
        let rows = mixer_view_model::inserts::add_menu(&adding.project.read(), owner, &adding.presets.read());
        let picked = adding.clone();
        rsx! {
            mixer_view::components::strip_list::AskList {
                named: "add-effect",
                rows,
                left: asked.at.0,
                top: asked.at.1,
                room: asked.room,
                onpick: move |ask| match ask {
                    mixer_view_model::inserts::Ask::Added(block, edit) => {
                        picked.run(edit.into());
                        picked.pick_track(asked.track);
                        picked.open_effect(block, OpenedFrom::Elsewhere);
                    }
                    mixer_view_model::inserts::Ask::Edit(edit) => picked.run(edit.into()),
                    mixer_view_model::inserts::Ask::Browse(place) => picked.browse(place),
                    _ => {}
                },
                onchosen: move |()| asked.shut.call(()),
            }
        }
    });
    let desk = !phone;
    let frame = try_use_context::<session_touch::Frame>();
    let (report, song) = (screen.comp_report, screen.project);
    let reasons = use_memo(move || {
        let report = report.read();
        report.as_ref().map(|report| (report.group, report.that_hold(&song.read())))
    });
    rsx! {
    div {
        style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex;",
        // A key on its way to the window: the arrangement's bindings first.
        // (An item edited in it has said the key is its own.)
        onkeydown: move |_| {
            if !keyed.key_claimed() {
                keyed.key_in(key_bindings::Context::Main);
            }
        },
        // Pressed, it has the editing keys back from a window left open.
        onmousedown: move |_| {
            over.press_under();
            pressed.set(Some(ArrangementPress { at: timeline_editing::input::Instant::now(), held: true }));
        },
        onmouseup: move |evt| {
            // Pressed elsewhere and let go here: a row out of the browser.
            if !released.get().is_some_and(|press| press.held) {
                let at = evt.client_coordinates();
                if let Some((at, _)) = letting_go.driver.media_at(at.x, at.y) {
                    crate::browse::drop_held(&letting_go, at.track.map_or(mixer_view_model::placement::Place::NewTrack, mixer_view_model::placement::Place::on));
                }
            }
            released.set(released.get().map(|press| ArrangementPress { held: false, ..press }));
        },
        crate::insert_media::Picker {}
        crate::align::Window {}
        // The left rail (the track templates in Organize and Record):
        // none in a mode that shows none there.
        if desk { crate::toolbars::LeftToolbar {} }
        // The arrangement in the rest, its own box for what's drawn
        // over it in its coordinates (the pointer's line).
        div { style: "position:relative; flex:1 1 0; min-width:0; height:100%; display:flex;",
        ArrangementView {
            // A scroll or a zoom moves only the canvas until the view rests (old Studio's).
            sample_rate:sample_rate(),
            multi_tool: (screen.multi_tool)(),
            view_settle_ms: if only_tracks { 0 } else { 120 },
            driver: Some(screen.driver.clone()),
            pointer: Some(screen.agent_pointer.clone()),
            meter: Some(screen.arrangement.clone()),
            project,
            timeline,
            play_position: screen.playhead,
            playing: Some(playing.into()),
            execute,
            on_open: move |what| match (what, frame) {
                // On a phone a track's effects are a page, never a window.
                (timeline_view_model::tools::Opens::Effects(track), Some(frame)) => {
                    opening.pick_track(track);
                    frame.open_fx(mixer::StripId::Track(track));
                }
                _ => opening.open_editor(what),
            },
            inside: inlined.map(|item| timeline_view::Inside { item, draw: draw_inside }),
            on_master_fx: frame.map(|frame| EventHandler::new(move |()| frame.open_fx(mixer::StripId::MASTER))),
            add_effect: desk.then_some(add_effect),
            track_panel_width: tcp,
            rows_for: if phone { RowsFor::Fingers { arm } } else { RowsFor::Mouse },
            only_tracks,
            // The window's title bar carries its commands (`WindowButtons`);
            // the toolbars are the window's (`toolbars.rs`).
            toolbar: false,
            top_bar: desk.then(|| rsx! { crate::toolbars::ToolbarHere { slot: crate::toolbars::Slot::Top } }),
            corner: rsx! {
                if desk {
                    crate::toolbars::ToolbarHere { slot: crate::toolbars::Slot::Track }
                } else {
                    crate::toolbars::PhoneRuler {}
                }
            },
            below_tracks: desk.then(|| rsx! { crate::toolbars::ToolbarHere { slot: crate::toolbars::Slot::Tcp } }),
            bands_open: (screen.ruler_open)(),
            // The loop on the ruler (its band, a drag there sets it).
            loop_range: (screen.transport)().loop_range,
            looping: (screen.transport)().looping,
            people: Some(screen.people.into()),
            found: Some(screen.found_places.into()),
            reasons: Some(reasons.into()),
            on_reasons_shut: move |()| {
                let mut report = screen.comp_report;
                report.set(None);
            },
            key_and_chords: key_and_chords && desk,
            me: screen.me.read().clone(),
            media: screen.media.read().clone(),
            dropping: Some(screen.dropping.into()),
            on_pointer: move |at| pointing.pointer_at(at),
            on_removed: {
                let mut refused=screen.refused;
                move |message| refused.set(Some(message))
            },
            on_gesture: {
                let holding = screen.clone();
                move |(tool, gesture)| holding.hold(tool, gesture)
            },
            on_geometry: {
                let geometry = screen.geometry.clone();
                move |published| {
                    *geometry.borrow_mut() = Some(published)
                }
            },
            on_scroll: move |at: (f64, f64)| {
                let mut scroll = scrolling;
                if *scroll.peek() != at {
                    scroll.set(at);
                }
            },
        }
        if desk { OwnPointer { row_w } } }
        }
        }
}

/// The browser (the shared one, Logic's): Studio's library in it, drawn
/// again as the project or the selection changes.
#[component]
pub(crate) fn BrowserHere(#[props(default)] touch: bool) -> Element {
    let screen: Screen = use_context();
    let library = use_hook({
        let screen = screen.clone();
        move || browser::Libraries(Rc::new(crate::browse::StudioLibrary::of(screen, touch)) as Rc<dyn browser::Library>)
    });
    // Another track picked: the slot it was opened for is behind it.
    let (timeline, project, mut into) = (screen.timeline, screen.project, screen.browse_into);
    let selected = use_memo(move || timeline.read().presence.tracks.clone());
    let mut before = use_signal(|| selected.peek().clone());
    use_effect(move || {
        let now = selected();
        if now == *before.peek() {
            return;
        }
        let owner = now.first().copied().map(effect_chains::Owner::Track);
        before.set(now);
        let aimed = *into.peek();
        if aimed.is_some_and(|place| place.owner(&project.peek()) != owner) {
            into.set(None);
        }
    });
    use_context_provider(|| library);
    // What it reads: the project (the rig, its patch; the track's effects;
    // the mixes kept), the selection, the presets, the setlists, the folders
    // kept in it, and where it was opened for.
    let drawn = use_hook(|| {
        Rc::new(std::cell::RefCell::new((
            0_u64,
            effect_chains::EffectChains::default(),
            mix_snapshot::MixSnapshots::default(),
            Vec::new(),
            signal::Presets::default(),
        )))
    });
    // Each of these moves on only when it changed.
    let lists = (
        *screen.browse_into.read(),
        *screen.browse_kept.read(),
        screen.setlists.read().clone(),
        screen.browse_sounds.read().clone(),
    );
    let mut lists_drawn = use_signal(|| (0_u64, lists.clone()));
    if lists_drawn.peek().1 != lists {
        let next = lists_drawn.peek().0 + 1;
        lists_drawn.set((next, lists));
    }
    let revision = {
        let (project, timeline, presets) = (screen.project.read(), screen.timeline.read(), screen.presets.read());
        let mut drawn = drawn.borrow_mut();
        let (revision, effects, mixes, tracks, kept) = &mut *drawn;
        if *effects != project.effects || *mixes != project.snapshots || *tracks != timeline.presence.tracks || *kept != *presets {
            *revision += 1;
            effects.clone_from(&project.effects);
            mixes.clone_from(&project.snapshots);
            tracks.clone_from(&timeline.presence.tracks);
            kept.clone_from(&presets);
        }
        *revision + (lists_drawn.peek().0 << 32)
    };
    rsx! { browser::Browser { revision, touch, follows: !touch && screen.shown_dock().is_some_and(|dock| dock.shows("inspector"))
        }
    }
}

/// The mixer in a dock, which keeps whether its loudness is folded: until
/// that's been said, it is in a laptop's window.
#[component]
fn MixerInDock() -> Element {
    const FOLDED: [&str; 2] = ["loudness=shown", "loudness=folded"];
    let (dock, me) = (use_dock(), use_panel());
    let small = use_small_window();
    let mut said = use_signal(|| FOLDED.iter().position(|said| *said == dock.state(me)).map(|n| n == 1));
    rsx! {
        MixerPanelHere {
            folded: said().unwrap_or(small()),
            on_fold: move |folded: bool| {
                said.set(Some(folded));
                dock.set_state(me, FOLDED[usize::from(folded)].to_owned());
            },
        }
    }
}

/// The mixer; its master's loudness `folded` where it folds (`on_fold`).
#[component]
pub fn MixerPanelHere(#[props(default)] folded: bool, #[props(default)] on_fold: Option<EventHandler<bool>>) -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.mixer);
    // What the mixer is drawn from and nothing else, each kept until it
    // changes: the project's tracks, mixer, routing, effects and groups (an
    // item moved, a note written, draws no strip again), and the timeline's
    // selected tracks and shut folders (an edit cursor moved neither).
    let (project_now, timeline_now) = (screen.project, screen.timeline);
    let views = screen.item_views.clone();
    // A second press toggles the mute now held by the writer. Keep this
    // out of the document until the pass ends.
    let riding = screen.riding;
    let held_mutes = use_memo(move || {
        riding
            .read()
            .under_way
            .iter()
            .filter_map(|ride| {
                if ride.address.parameter != parameters::ParameterId::from(parameters::strip::MUTE) {
                    return None;
                }
                let id = match ride.address.holder {
                    parameters::Holder::Track(track) => mixer::StripId::Track(track::TrackId(track)),
                    parameters::Holder::Master => mixer::StripId::MASTER,
                    _ => return None,
                };
                Some((id, ride.held? >= 0.5))
            })
            .collect::<Vec<_>>()
    });
    let project = use_memo(move || {
        let project = project_now.read();
        let mut mixer = project.mixer.clone();
        for &(id, muted) in held_mutes.read().iter() {
            if let Ok(next) = mixer.apply(&project.tracks, &mixer::MixerAction::SetMute { id, muted }) {
                mixer = next;
            }
        }
        project::ProjectState {
            tracks: project.tracks.clone(),
            items: views.of(&project.items).mixer(),
            mixer,
            routing: project.routing.clone(),
            effects: project.effects.clone(),
            groups: project.groups.clone(),
            automation: project.automation.modes_alone(),
            snapshots: project.snapshots.clone(),
            ..project::ProjectState::default()
        }
    });
    let timeline = use_memo(move || {
        let timeline = timeline_now.read();
        let mut kept = timeline::Timeline::default();
        kept.presence.tracks.clone_from(&timeline.presence.tracks);
        kept.view.folded.clone_from(&timeline.view.folded);
        kept.view.visibility.clone_from(&timeline.view.visibility);
        kept
    });
    let (project, timeline) = (project.read().clone(), timeline.read().clone());
    let running = screen.clone();
    let execute = use_callback(move |edit: mixer_view_model::Edit| {
        let hidden = !running.timeline.peek().view.automation;
        if let Some(show) = mixer_view_model::passes::reveal(&edit) {
            let master = mixer_view_model::passes::on_master(&running.project.peek(), &edit);
            let tucked = master && !timeline_view_model::envelope::master_shown(&running.project.peek(), &running.timeline.peek().view);
            if master && (show || tucked || hidden) {
                running.run(timeline::TimelineAction::ShowMaster { on: true }.into());
            }
            if hidden {
                running.run(timeline::TimelineAction::ShowAllAutomation { on: true }.into());
            }
            if !show && (hidden || tucked) {
                return Ok(());
            }
        }
        let edit = mixer_view_model::modes::armed(&running.project.peek(), edit);
        running
            .answered(|screen| screen.run(edit.into()))
            .map_err(mixer_view_model::Refusal::Said)
    });
    // Each FX slot's embedded face: its block in the strip form.
    let chains = use_memo(move || screen.project.read().effects.clone());
    let (registry, catalog) = use_hook(signal_parts);
    let (signal_execute, hold) = use_face_hand(&screen);
    use_context_provider(|| signal_view::Holding(hold));
    use_context_provider(|| signal_view::strip::StripFaces {
        chains: chains.into(),
        registry,
        catalog,
        execute: signal_execute,
    });
    let mut guis = mixer_view::controls::use_embedded_fx_guis();
    use_hook(|| signal_view::strip::register_strip_faces(&mut guis));
    // The inserts' presets, and their own windows.
    let (presets, opening) = (screen.presets, screen.clone());
    // Gain staging measures: asked of the engine apart, off this thread.
    let staging = screen.clone();
    let stage = use_callback(move |wanted| staging.stage_gains(wanted));
    let mut meter_at = use_signal(|| None);
    use_context_provider(|| mixer_view::components::mixer::TrackMeter(meter_at));
    let mut replacing = use_signal(|| None::<crate::replace::Choice>);
    let replace_screen = screen.clone();
    let replace = use_callback(move |id: Option<effect_chains::BlockId>| {
        let choice = crate::replace::Choice::for_insert(&replace_screen.project.peek(), id);
        if choice.restore {
            crate::replace::restore(&replace_screen, choice);
        } else {
            replacing.set(Some(choice));
        }
    });
    let unavailable = screen.unavailable_slots;
    let engine = screen.platform.hub.clone();
    let why_not = use_callback(move |block: effect_chains::BlockId| {
        let slots = engine.as_ref()?.borrow().engine().pending_or_missing()?;
        slots.into_iter().find(|(slot, _)| *slot == block.0).map(|(_, why)| why)
    });
    let open = use_callback(move |block: effect_chains::BlockId| {
        if opening.project.peek().effects.block(block.0).is_some_and(|(_, _, b)| b.unloaded) {
            let mut refused = opening.refused;
            refused.set(Some("Offline insert. Restore the original from its replacement’s menu.".into()));
        } else if unavailable.peek().contains(&block.0) && crate::replace::offers(&opening.project.peek(), block) {
            replace.call(Some(block));
        } else {
            opening.open_effect(block, OpenedFrom::Strip);
        }
    });
    let mut freezing = use_signal(|| None::<track::TrackId>);
    let freeze = use_callback(move |id| freezing.set(Some(id)));
    let mut transfer_open = use_signal(|| false);
    let transfer = use_callback(move |()| transfer_open.set(true));
    let versions_screen = screen.clone();
    let versions = use_callback(move |_| versions_screen.run_command(key_bindings::Command::MixVersions));
    let comparing = screen.clone();
    let compare = use_callback(move |owner| comparing.run_action(crate::insert_compare::action(owner, mixer::view::InsertOperation::Show)));
    let mut sound_path = screen.sound_path;
    let trace = use_callback(move |track| sound_path.set(Some(track)));
    let filter = screen.clone();
    let show_only = use_callback(move |(id, vca)| filter.run_action(mixer::MixerViewAction::ShowOnly { track: Some(id), vca }.into()));
    let all = screen.clone();
    let preview = try_consume_context::<timeline_view::PreviewMenu>();
    let mut sheet = screen.render_sheet;
    let render_stems = use_callback(move |tracks| {
        let mut opened = sheet.peek().opened();
        opened.stems = Some(tracks);
        sheet.set(opened);
    });
    let dropping = screen.clone();
    let let_go = use_callback(move |place| crate::browse::drop_held(&dropping, place));
    let browsing = screen.clone();
    let browse = use_callback(move |place| browsing.browse(place));
    use_context_provider(|| mixer_view::components::rack::Preview(crate::insert_compare::curve));
    use_context_provider(|| mixer_view::InsertsHost {
        render_stems: Some(render_stems),
        punch: preview.map(|p| p.punch),
        previews: preview.map(|p| p.previews),
        print_path: try_consume_context::<timeline_view::PrintPath>().map(|v| v.0),
        versions: Some(versions),
        compare: Some(compare),
        trace: Some(trace),
        scope: Some(screen.mixer_scope.into()),
        show_only: Some(show_only),
        refused: screen.refused,
        unavailable: unavailable.into(),
        why_not: Some(why_not),
        song: project_now.into(),
        timeline: timeline_now.into(),
        replace,
        freeze,
        transfer,
        presets: presets.into(),
        open,
        let_go: Some(let_go),
        browse: Some(browse),
        stage,
    });
    // A held fader, heard as it moves and written where its strip's mode writes.
    let (touching, touches) = (
        screen.clone(),
        use_hook(|| std::rc::Rc::new(std::cell::RefCell::new(FaderTouches::default()))),
    );
    // What the faders are: the tracks' own levels, or the sends to one.
    let faders = screen.send_faders;
    use_context_provider(|| mixer_view::FadersShown(faders));
    let sends_to = use_memo(move || faders().filter(|to| project_now.read().tracks.get(*to).is_some()));
    use_mixer_hands(&screen, sends_to);
    let effects_open = screen.opened_by_others(|open| match open {
        session::Open::Effect { block } => Some(effect_chains::BlockId(block)),
        session::Open::Clip { .. } => None,
    });
    use_context_provider(|| mixer_view::EffectsOpen(effects_open.into()));
    let touch = use_callback(move |what: mixer_view::Touching| touches.borrow_mut().run(&touching, *sends_to.peek(), what));
    use_context_provider(|| mixer_view::TouchHost(touch));
    // Every fader an envelope moves, where it is now.
    let rides = use_rides(&screen, sends_to);
    use_context_provider(|| mixer_view::RidesHost(rides.into()));
    crate::learn::use_learning(&screen);
    let published = screen.mixer_geometry.clone();
    // The wheel over the strips: `mixer_view.scroll_mixer`, traced, run back on the panel.
    let scrolling = screen.clone();
    // The master at the right, its inserts' rack as tall as the tracks'.
    let inserts_shown = use_signal(Vec::new);
    use_context_provider(|| mixer_view::InsertsShown(inserts_shown));
    let length = use_memo(move || project_now.read().end());
    let width = mixer_view::components::strip::strip_width(&theme::current::use_look());
    // "Show all" is left of the master and of its loudness.
    let mut layouts = screen.mixer_layouts;
    let key = screen.dock.get().and_then(|dock| dock.sets.read().active_set().map(|set| set.id));
    let layout = layouts.read().get(&key).cloned().unwrap_or_default();
    let change = use_callback(move |next| {
        layouts.write().insert(key, next);
    });
    let menu = rsx! {crate::mixer_layout::LayoutMenu{
        layout:layout.clone(), change,
        tracks:project.tracks.all().iter().map(|t|(t.id,t.name.clone())).collect::<Vec<_>>(),
        views:project.mixer.track_views.iter().map(|v|v.name.clone()).collect::<Vec<_>>(),
    }};
    let pins: Vec<_> = layout.pins.iter().copied().filter(|id| project.tracks.get(*id).is_some()).collect();
    let (master_visible, inset, corner, switch) = mixer_view::components::overview::use_bank_menu(false, Some(menu));
    let master_top = if folded { corner } else { 0. };
    let all_at = (if master_visible { width } else { 0. }) + if folded { 24.0 } else { 142.0 };
    let measuring = screen.long.read().iter().any(long::UnderWay::measures);
    let cancelling = screen.clone();
    // No levels of its own: the window feeds every meter (`App`'s `MeterFeed`).
    rsx! {
        div { style: "position:relative; display:flex; width:100%; height:100%; overflow:hidden;box-sizing:border-box;padding-top:{inset}px;",
        {switch}
        div { style: "flex:1 1 0; min-width:0; height:100%;", MixerPanel {
            project: project.clone(),
            timeline: Some(timeline.clone()),
            levels: None,
            execute,
            layout:layout.clone(),
            on_geometry: move |geometry| *published.borrow_mut() = Some(geometry),
            meter: Some(screen.mixer.clone()),
            remote: Some(screen.mixer_remote.clone()),
            on_scroll: move |action: mixer::MixerViewAction| scrolling.run_action(action.into()),
        } }
        for id in pins {
            div {key:"pin-{id.0}", "data-pinned":"{id.0}",style:"flex:0 0 {width}px;width:{width}px;height:100%;box-sizing:border-box;border-left:1px solid #ffffff24;",
                MixerPanel {project:project.clone(), timeline:Some(timeline.clone()), only:Some(mixer::StripId::Track(id)), layout:layout.clone(), execute, meter:Some(screen.mixer.clone())}
            }
        }
        if master_visible { div { "data-master": "", style: "flex:0 0 {width}px; width:{width}px; height:100%; box-sizing:border-box; padding-top:{master_top}px; border-left:1px solid rgba(255,255,255,0.12);",
            MixerPanel { project, timeline: Some(timeline), levels: None, execute, meter: Some(screen.mixer.clone()), master: true, layout }
        }
        }
        div {style:"height:100%;flex:none;box-sizing:border-box;padding-top:{corner}px;display:flex;",crate::reference::LoudnessHere { length, folded, on_fold, execute }}
        if let Some((track,x))=meter_at() {
            strip_meter::StripMeter { key:"meter-{track.0}",track,left:x+f64::from(width),close:move |()|meter_at.set(None) }
        }
        if measuring {
            button { style:"position:absolute; top:{inset + 2.0}px; right:76px; z-index:6; padding:4px 8px; border:0; background:#202024; color:#d4d4d8; font-size:12px;", title:"Stop measuring", onclick:move |_|cancelling.stop_measuring(),"Measuring gain…  Cancel" }
        }
        if let Some((id,vca))=(screen.mixer_scope)() && let Some(track)=project_now.read().tracks.get(id){
            button{"data-show-all":"mixer",style:"position:absolute;top:{inset + 3.0}px;right:{all_at}px;z-index:6;background:#176cbc;color:white;border-radius:4px;border:none;padding:5px 9px;",
                onclick:move |_|all.run_action(mixer::MixerViewAction::ShowOnly{track:None,vca:false}.into()),
                {format!("{} {}   ×   Show all",if vca{"VCA"}else{"Only"},track.name)}
            }
        }
        if transfer_open() {crate::mix_transfer::Dialog {open:transfer_open}}
        if let Some(choice)=replacing(){crate::replace::Dialog {choice,open:replacing}}
        if let Some(track)=freezing(){crate::freeze::Dialog {track,open:freezing}}
        }
    }
}

/// The editor panel's kind (its name from when it was the MIDI editor's
/// alone: saved layouts hold it).
pub(crate) const EDITOR: &str = "midi editor";

/// How tall the editor is with nothing to edit, px: its one line.
const NO_EDITOR: f32 = 44.0;

/// Two clicks within this are a double click (Blitz's own measure).
const DOUBLE_CLICK: std::time::Duration = std::time::Duration::from_millis(500);

/// A press in the arrangement: when, and whether the button is still down.
#[derive(Clone, Copy)]
pub(crate) struct ArrangementPress {
    at: timeline_editing::input::Instant,
    held: bool,
}

impl ArrangementPress {
    /// How long to wait before asking again whether the hand is done with
    /// it: a double click may still come of it, or it's a drag going on.
    /// None once it's over.
    fn unfinished(self) -> Option<std::time::Duration> {
        let since = self.at.elapsed();
        // A release that never came (the window left with the button down)
        // is over too.
        let held = self.held && since < 20 * DOUBLE_CLICK;
        let left = DOUBLE_CLICK.saturating_sub(since);
        let left = if held { left.max(DOUBLE_CLICK / 5) } else { left };
        (!left.is_zero()).then_some(left)
    }
}

/// What the editor says with nothing to edit.
#[component]
fn NoEditor() -> Element {
    let chrome = theme::current::use_look().chrome;
    rsx! {
        div {
            "data-midi-editor": "none",
            style: "padding:12px; width:100%; height:100%; color:{chrome.text_dim.css()}; background:{chrome.surface_sunken.css()};",
            "Select an audio or MIDI item to edit it here."
        }
    }
}

/// The editor of what's selected: a MIDI item's notes, or an audio item's
/// track, its kit, or the folder opened. Opened with nothing selected it's
/// one line tall, and as tall as it was left from the first item on.
#[component]
pub(crate) fn EditorPanel() -> Element {
    let screen: Screen = use_context();
    let audio = use_memo(move || {
        let (project, timeline) = (screen.project.read(), screen.timeline.read());
        let kind = timeline
            .presence
            .items
            .iter()
            .filter_map(|id| project.items.get(*id))
            .map(|item| item.kind.as_str())
            .find(|kind| [audio_item::KIND, midi_item::KIND].contains(kind));
        match kind {
            Some(kind) => kind == audio_item::KIND,
            None => screen
                .audio_shown
                .read()
                .folder
                .is_some_and(|folder| project.tracks.get(folder).is_some()),
        }
    });
    let nothing = use_memo(move || {
        !audio() && midi_editor_view::opened_all(screen.project.read().items.all(), &screen.timeline.read().presence.items).is_empty()
    });
    // Not small again as the selection comes and goes: the arrangement above
    // it would jump at every click beside a clip.
    let used = use_hook(|| Rc::new(Cell::new(!*nothing.peek())));
    // The click that selects a clip may be the first of a double click: grown
    // at once, the editor would lie over the clip and take the second.
    let mut waited = use_signal(|| 0_u32);
    let _ = waited();
    let pressed = screen.arrangement_pressed.clone();
    let _growing = {
        let (used, pressed) = (used.clone(), pressed.clone());
        use_resource(move || {
            let (small, pressed) = (!nothing() && !used.get(), pressed.clone());
            async move {
                let mut late = false;
                while let Some(left) = pressed.get().filter(|_| small).and_then(ArrangementPress::unfinished) {
                    futures_timer::Delay::new(left).await;
                    late = true;
                }
                if late {
                    waited += 1;
                }
            }
        })
    };
    if !nothing() && pressed.get().and_then(ArrangementPress::unfinished).is_none() {
        used.set(true);
    }
    let small = dock::host::use_fit((!used.get()).then_some(NO_EDITOR));
    // The notes sung on one audio item's track, while they're asked for.
    let notes = use_memo(move || audio() && screen.tuning_shown.read().open && screen.audio_shown.read().folder.is_none());
    if small && !nothing() {
        rsx! { NoEditor {} }
    } else if notes() {
        rsx! { TuningEditorPanel {} }
    } else if audio() {
        rsx! { AudioEditorPanel {} }
    } else {
        rsx! { MidiEditorPanel {} }
    }
}

/// The note editor on the selected audio item's track, its notes the
/// engine's.
#[component]
fn TuningEditorPanel() -> Element {
    let screen: Screen = use_context();
    let (timeline, transport) = (screen.timeline, screen.transport);
    let selected = use_memo(move || timeline.read().presence.items.clone());
    let playing = use_memo(move || transport.read().playing);
    // Quarter notes a line; none, by the editor's own zoom.
    let grid = use_memo(move || match timeline.read().view.grid {
        timeline::Grid::Smart | timeline::Grid::Frames { .. } | timeline::Grid::Samples { .. } | timeline::Grid::Swing { .. } => None,
        timeline::Grid::Dotted { value } => Some(6.0 / f64::from(value.max(1))),
        timeline::Grid::Bar => Some(f64::INFINITY),
        timeline::Grid::Note { value, triplet } => Some(4.0 / f64::from(value.max(1)) * if triplet { 2.0 / 3.0 } else { 1.0 }),
    });
    let asked = screen.tuning_hearing;
    let hearing = use_memo(move || asked() > 0);
    let stores = use_hook(|| screen.peak_store().map(|(peaks, media)| audio_editor_view::Stores { peaks, media }));
    let (running, keyed) = (screen.clone(), screen.clone());
    let execute = use_callback(move |edit| running.run_tuning_edit(edit));
    rsx! {
        div { style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex;",
            onkeydown: move |_| keyed.key_in(key_bindings::Context::Custom(tuning_editor_view::CONTEXT.to_owned())),
            tuning_editor_view::TuningEditor {
                project: screen.project,
                selected,
                view: screen.tuning_shown,
                grid,
                playhead: screen.playhead,
                playing_now: playing,
                heard: screen.tuning_heard,
                hearing,
                stores,
                execute,
                meter: screen.audio.clone(),
                remote: screen.tuning_remote.clone(),
            }
        }
    }
}

/// The audio editor on what's selected, its waveforms from the engine's
/// peaks and media.
#[component]
fn AudioEditorPanel() -> Element {
    let screen: Screen = use_context();
    let (timeline, transport) = (screen.timeline, screen.transport);
    let selected = use_memo(move || timeline.read().presence.items.clone());
    let playing = use_memo(move || transport.read().playing);
    let listening = use_memo(move || (screen.engine_busy)() > 0);
    let stores = use_hook(|| screen.peak_store().map(|(peaks, media)| audio_editor_view::Stores { peaks, media }));
    let (running, keyed) = (screen.clone(), screen.clone());
    let execute = use_callback(move |edit| running.run_audio_edit(edit));
    let leaving = screen.clone();
    use_drop(move || leaving.stop_comparing());
    let shown = screen.tuning_shown;
    let notes = use_callback(move |()| {
        let mut shown = shown;
        shown.with_mut(|shown| shown.open = true);
    });
    rsx! {
        div { style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex;",
            // A key on its way to the window: the audio editor's bindings first.
            onkeydown: move |_| keyed.key_in(key_bindings::Context::Custom(audio_editor_view::CONTEXT.to_owned())),
            audio_editor_view::AudioEditor {
                project: screen.project,
                selected,
                view: screen.audio_shown,
                playhead: screen.playhead,
                playing_now: playing,
                busy: listening(),
                reads: screen.audio_reads,
                stores,
                execute,
                meter: screen.audio.clone(),
                remote: screen.audio_remote.clone(),
                onnotes: move |()| notes.call(()),
            }
        }
    }
}

/// Where every fader and pan an envelope moves is now, and one a hand holds
/// (a latch let go of) where it's held: the tracks' own, or the sends to
/// one track.
fn use_rides(screen: &Screen, sends_to: Memo<Option<track::TrackId>>) -> Memo<Vec<mixer_view_model::rides::Ride>> {
    let others = screen.others;
    let (project, playhead, riding) = (screen.project, screen.playhead, screen.riding);
    let moves = use_memo(move || mixer_view_model::rides::Rides::on(&project.read(), sends_to()));
    use_memo(move || {
        let rides = moves.read().at(f64::from(playhead()));
        let riding = riding.read();
        let local = mixer_view_model::rides::held(rides, &project.peek(), sends_to(), &riding.under_way);
        others.read().iter().fold(local, |rides, (_, p)| {
            mixer_view_model::rides::held(rides, &project.peek(), sends_to(), &p.mixer)
        })
    })
}

/// Project other hands onto this window's own bank, including sends on faders.
pub(crate) fn use_mixer_hands(screen: &Screen, sends_to: Memo<Option<track::TrackId>>) {
    let watching = screen.clone();
    let hands = use_memo(move || {
        let mut hands = Vec::new();
        let others = watching.others.read();
        if !others.iter().any(|(_, presence)| !presence.mixer.is_empty()) {
            return hands;
        }
        let session = watching.studio().borrow().session();
        for (author, presence) in others.iter() {
            let Some(person) = session.person(author.person) else { continue };
            for ride in mixer_view_model::rides::held(Vec::new(), &watching.project.read(), sends_to(), &presence.mixer) {
                hands.push(mixer_view::PeerHand {
                    ride,
                    name: person.name.clone(),
                    hue: session.hue_of(author.person),
                });
            }
        }
        hands
    });
    let mut refused = screen.refused;
    let warn = use_callback(move |name: String| refused.set(Some(format!("{name} is holding this control."))));
    use_context_provider(|| mixer_view::Hands {
        others: hands.into(),
        warn,
    });
}

/// The phone already sends audible edits within a single history drag.
pub(crate) fn use_phone_hands(screen: &Screen) {
    let bus = use_signal(|| None);
    use_context_provider(|| mixer_view::FadersShown(bus));
    use_mixer_hands(screen, use_memo(move || bus()));
    let showing = screen.clone();
    let notify = use_callback(move |what| {
        let values = match what {
            mixer_view::Touching::Held(held) => held,
            mixer_view::Touching::LetGo => Vec::new(),
        };
        publish_hand(&showing, *bus.peek(), &values);
        Vec::new()
    });
    use_context_provider(|| mixer_view::TouchHost(notify));
}

/// Only the tail of a pass travels. The whole pass stays with the writer.
fn publish_hand(screen: &Screen, to: Option<track::TrackId>, held: &[(mixer::StripId, mixer_view_model::hit::Drag, f64)]) {
    let riding = screen.riding.peek();
    let project = screen.project.peek();
    let controls = held
        .iter()
        .filter_map(|&(id, drag, value)| {
            let address = mixer_view_model::faders::held_address(&project, to, id, drag)?;
            let live = riding.under_way.iter().find(|one| one.address == address && one.pass.is_some());
            let mut values = Vec::new();
            let pass = live.and_then(|one| {
                let start = one.values.len().saturating_sub(96);
                values.extend_from_slice(&one.values[start..]);
                // A rolling tail replaces the old line even when their sizes agree.
                one.pass.map(|n| n.wrapping_add(start as u64))
            });
            Some(automation_writing::UnderWay {
                address,
                held: Some(value),
                pass,
                values,
            })
        })
        .collect();
    screen.studio().borrow_mut().hold_mixer(controls);
}

fn with_peer_lines(
    mut riding: timeline_view_model::riding::Riding,
    others: &[(Author, Presence)],
    song: &project::ProjectState,
) -> timeline_view_model::riding::Riding {
    for (_, presence) in others {
        for hand in &presence.mixer {
            if hand.pass.is_none() || hand.values.is_empty() || riding.under_way.iter().any(|one| one.address == hand.address) {
                continue;
            }
            if song.automation.on(&hand.address).is_none() {
                let id = automation::EnvelopeId(
                    song.automation
                        .envelopes()
                        .iter()
                        .map(|e| e.id.0)
                        .max()
                        .unwrap_or(0)
                        .saturating_add(1 + riding.made.len() as u64),
                );
                riding.made.push(automation::Envelope::new(id, hand.address.clone()));
            }
            riding.under_way.push(hand.clone());
        }
    }
    riding
}

/// The faders and pans this window's hand holds while the song plays, each
/// its touch on the engine's automation writer.
#[derive(Default)]
struct FaderTouches {
    open: Vec<(parameters::Address, automation_writing::Touch)>,
    /// The strips on whose envelopes this hand's drag has been written: a
    /// stop under it doesn't make it their own level when it's let go.
    wrote: Vec<mixer::StripId>,
}

impl FaderTouches {
    /// What the hand did, told to the engine; the strips it holds on whose
    /// envelopes it's being written (they are in a writing mode). Only
    /// while it plays: stopped, a level is set once, when it's let go.
    ///
    /// `sends_to`: the faders are the sends to that track.
    fn run(&mut self, screen: &Screen, sends_to: Option<track::TrackId>, what: mixer_view::Touching) -> Vec<mixer::StripId> {
        match &what {
            mixer_view::Touching::Held(held) => {
                for &(id, drag, _) in held {
                    let Some(address) = mixer_view_model::faders::held_address(&screen.project.peek(), sends_to, id, drag) else {
                        continue;
                    };
                    if let Some((author, _)) = screen
                        .others
                        .peek()
                        .iter()
                        .find(|(_, p)| p.mixer.iter().any(|h| h.address == address))
                    {
                        if let Some(person) = screen.studio().borrow().session().person(author.person) {
                            screen
                                .refused
                                .clone()
                                .set(Some(format!("{} is holding this control.", person.name)));
                        }
                        return held.iter().map(|h| h.0).collect();
                    }
                }
                publish_hand(screen, sends_to, held);
            }
            mixer_view::Touching::LetGo => publish_hand(screen, sends_to, &[]),
        }
        if let mixer_view::Touching::Held(held) = &what
            && let Some(&(id, drag, _)) = held.first()
            && let Some(address) = mixer_view_model::faders::address(&screen.project.peek(), sends_to, id, drag)
        {
            screen.touch_control(address);
        }
        let held = match what {
            mixer_view::Touching::Held(held) if screen.transport.peek().playing => held,
            mixer_view::Touching::Held(_) | mixer_view::Touching::LetGo => {
                // A plain level change goes to the engine first. Queue the
                // release behind it so the glide sees that level and the
                // window never waits for the writer's delivery lock. End a
                // recorded ride here, at the hand's actual release time.
                let releases = self.open.drain(..).map(|(_, touch)| WritingAction::EndTouch { touch, at: None });
                if self.wrote.is_empty() && releases.len() > 0 && matches!(what, mixer_view::Touching::LetGo) {
                    screen.ask_apart(releases.map(|end| (Action::AutomationWriting(end), AskedFor::Done)).collect());
                } else {
                    for end in releases {
                        let _ = tell(screen, end);
                    }
                }
                if matches!(what, mixer_view::Touching::LetGo) {
                    self.wrote.clear();
                }
                return self.wrote.clone();
            }
        };
        for (id, drag, value) in held {
            let held = mixer_view_model::faders::address(&screen.project.peek(), sends_to, id, drag);
            let Some(address) = held else { continue };
            let known = self.open.iter().find(|(held, _)| *held == address).map(|(_, touch)| *touch);
            let touch = known.or_else(|| {
                let answer = tell(
                    screen,
                    WritingAction::BeginTouch {
                        address: address.clone(),
                        at: None,
                    },
                )?;
                let touch = serde_json::from_value(answer).ok()?;
                self.open.push((address.clone(), touch));
                Some(touch)
            });
            let Some(touch) = touch else { continue };
            let _ = tell(screen, WritingAction::TouchValue { touch, value, at: None });
            if !self.wrote.contains(&id) && mixer_view_model::modes::is_written(&screen.project.peek(), &address) {
                self.wrote.push(id);
            }
        }
        self.wrote.clone()
    }
}

/// One writing action run on the engine: its answer, or nothing (no engine
/// here, or someone else's hand is on the control).
fn tell(screen: &Screen, action: WritingAction) -> Option<serde_json::Value> {
    screen.run_on_engine(Action::AutomationWriting(action)).ok().flatten()
}

/// The MIDI editor on the first MIDI item this person has selected: its
/// actions through the one `execute`, its pointer our presence, and
/// everyone else's pointers over the same track and selected notes drawn in
/// it.
#[component]
fn MidiEditorPanel() -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.midi_editor);
    // Everyone else's pointer over this item's track, at its tick: a memo,
    // so a pointer anywhere else draws nothing here.
    let watching = screen.clone();
    let others = use_memo(move || {
        let project = watching.project.read();
        let timeline = watching.timeline.read();
        let open = midi_editor_view::opened_all(project.items.all(), &timeline.presence.items);
        let shown = watching.midi_shown.read();
        let Some(item) = midi_editor_view::in_front(&open, &shown.1) else {
            return Vec::new();
        };
        let timebase = project.timebases.resolve(item.timebase, item.track);
        let session = watching.studio().borrow().session().clone();
        (watching.others)()
            .iter()
            .filter_map(|(author, presence)| {
                let ticks = presence
                    .pointer
                    .filter(|pointer| pointer.track == Some(item.track))
                    .and_then(|pointer| midi_editor_view::model::measure::ticks_at(item, &project.tempo, timebase, pointer.seconds));
                let notes = if presence.midi.item == Some(item.id) {
                    presence.midi.notes.clone()
                } else {
                    std::collections::BTreeSet::new()
                };
                let doing = presence.in_midi.as_ref().filter(|midi| midi.item == item.id);
                let drafts: Vec<_> = doing.into_iter().flat_map(|midi| midi.drafts.iter().map(drafted)).collect();
                if ticks.is_none() && notes.is_empty() && drafts.is_empty() {
                    return None;
                }
                let person = session.person(author.person);
                let name = person.map_or_else(String::new, |person| person.name.clone());
                Some(midi_editor_view::Other {
                    initials: timeline_view_model::people::initials(&name),
                    name,
                    hue: session.hue_of(author.person),
                    active: true,
                    ticks,
                    pitch: doing.and_then(|midi| midi.pitch),
                    notes,
                    tool: doing
                        .map(|midi| midi.tool.clone())
                        .filter(|tool| tool != midi_editor::MidiTool::Pointer.name()),
                    drafts,
                })
            })
            .collect::<Vec<_>>()
    })();
    // The part of the item whoever this person follows sees: read again as
    // anyone does something, and as following begins or ends.
    let watching = screen.clone();
    let follows = use_memo(move || {
        let _ = (watching.others.read(), watching.people.read(), watching.me.read());
        let project = watching.project.read();
        let timeline = watching.timeline.read();
        let open = midi_editor_view::opened_all(project.items.all(), &timeline.presence.items);
        let shown = watching.midi_shown.read();
        let item = midi_editor_view::in_front(&open, &shown.1)?.id;
        let looks = watching.studio().borrow().followed_in_midi(item)?;
        Some(midi_editor_view::Shows {
            from: looks.from,
            to: looks.to,
            top: looks.top,
            rows: looks.rows,
        })
    })();
    let leaving = screen.midi_doing.clone();
    use_drop(move || *leaving.borrow_mut() = None);
    let running = screen.clone();
    let execute = use_callback(move |edit: midi_editor_view::Edit| running.run_midi_edit(edit));
    // The song's chords and markers: the chart read once a change of the song.
    let song = screen.project;
    let bands = use_memo(move || timeline_view_model::song_lanes::roll_bands(&song.read()))();
    let project = screen.project.read().clone();
    let timeline = screen.timeline.read().clone();
    let (selection, view) = (screen.midi_shown)();
    let open = midi_editor_view::opened_named(project.items.all(), &timeline.presence.items, |id| {
        let colour = project.mixer.look(id).color;
        Some((project.tracks.get(id)?.name.clone(), colour.map(midi_editor_view::rgb_of)))
    });
    let items: Vec<&item::Item> = open.iter().map(|open| &open.item).collect();
    let Some(item) = midi_editor_view::in_front(&items, &view).cloned() else {
        *screen.midi_doing.borrow_mut() = None;
        return rsx! { NoEditor {} };
    };
    let ids = screen.midi_ids();
    let incoming = coming_onto(item.track);
    let named = project
        .note_maps
        .resolve(item.id, item.track, None)
        .map(|(owner, map)| (owner, map.clone()));
    let track = project.tracks.get(item.track).map(|track| track.name.clone()).unwrap_or_default();
    let programs = project.note_maps.programs(item.track).to_vec();
    let selection = midi_editor_view::Selected::of(&selection, item.id);
    let (pointing, placed) = (screen.clone(), item.clone());
    let (doing, front) = (screen.clone(), item.id);
    let keyed = screen.clone();
    let published = screen.midi_geometry.clone();
    rsx! {
        div { style: "position:relative; width:100%; height:100%; min-width:0; min-height:0; display:flex;",
            // A key on its way to the window: the MIDI editor's bindings first.
            onkeydown: move |_| keyed.key_in(key_bindings::Context::Midi),
            midi_editor_view::MidiEditor {
                item,
                tempo: project.tempo.clone(),
                selection,
                view,
                execute,
                others,
                incoming,
                ids,
                named,
                track,
                programs,
                open,
                bands,
                on_pointer: move |at| pointing.midi_pointer(&placed, at),
                on_geometry: move |geometry| *published.borrow_mut() = Some(geometry),
                on_doing: move |what| doing.midi_does(front, Some(what)),
                follows,
                meter: Some(screen.midi.clone()),
                remote: Some(screen.midi_remote.clone()),
                multi_tool: (screen.multi_tool)(),
            }
        }
    }
}

/// A note in someone else's hand, as the editor draws it.
fn drafted(draft: &session::in_midi::Draft) -> midi_editor_view::Draft {
    midi_editor_view::Draft {
        start: draft.start,
        length: draft.length,
        pitch: draft.pitch,
    }
}

/// The notes being recorded on `track`.
fn coming_onto(track: track::TrackId) -> Vec<midi_editor_view::Incoming> {
    let screen: Screen = use_context();
    let incoming = screen.incoming.read();
    incoming.iter().filter(|(on, _)| *on == track).map(|(_, note)| *note).collect()
}

/// The MIDI item edited where it lies in the arrangement: the MIDI
/// editor's own component, in the box the arrangement has for it.
#[component]
fn MidiInline(at: timeline_view::InItem) -> Element {
    let screen: Screen = use_context();
    let running = screen.clone();
    let execute = use_callback(move |edit: midi_editor_view::Edit| running.run_midi_edit(edit));
    let leaving = screen.midi_doing.clone();
    use_drop(move || *leaving.borrow_mut() = None);
    let project = screen.project.read().clone();
    let (selection, view) = (screen.midi_shown)();
    let Some(item) = view.inlined().and_then(|id| project.items.get(id).cloned()) else {
        return rsx! {};
    };
    let timebase = project.timebases.resolve(item.timebase, item.track);
    let drawn = (at.from, at.seconds_per_pixel);
    let Some(inline) = midi_editor_view::Inline::of((&item, &project.tempo, timebase), drawn, (at.width, at.height), at.strip) else {
        return rsx! {};
    };
    let ids = screen.midi_ids();
    let incoming = coming_onto(item.track);
    let selection = midi_editor_view::Selected::of(&selection, item.id);
    let named = project
        .note_maps
        .resolve(item.id, item.track, None)
        .map(|(owner, map)| (owner, map.clone()));
    let programs = project.note_maps.programs(item.track).to_vec();
    let (keyed, picking, id) = (screen.clone(), screen.clone(), item.id);
    let (pointing, placed) = (screen.clone(), item.clone());
    let doing = screen.clone();
    rsx! {
        div { style: "position:relative; width:100%; height:100%; display:flex;",
            onkeydown: move |_| keyed.key_in(key_bindings::Context::Midi),
            // Its keys are the selected item's: pressed, it's that.
            onmousedown: move |_| {
                picking.over.press_under();
                if !picking.timeline.peek().presence.items.contains(&id) {
                    picking.run(Edit::Timeline(timeline::TimelineAction::SelectItems { items: vec![id], how: timeline::Pick::Only }));
                }
            },
            midi_editor_view::MidiEditor {
                item,
                tempo: project.tempo.clone(),
                selection,
                view,
                execute,
                incoming,
                ids,
                named,
                programs,
                inline: Some(inline),
                on_pointer: move |at| pointing.midi_pointer(&placed, at),
                on_doing: move |what| doing.midi_does(id, Some(what)),
                meter: Some(screen.midi.clone()),
            }
        }
    }
}

/// Where a time is across the arrangement panel, in pixels: past the
/// track panel, at the zoom, less the scroll. `None` when it's scrolled
/// out of sight (under the track panel).
fn x_of(timeline: &Timeline, seconds: f64, row_w: f32, (scrolled_left, zoom): (f64, f64)) -> Option<f64> {
    // The zoom the lanes are drawn at; before they've said, the document's.
    let zoom = if zoom > 0.0 { zoom } else { timeline.view.zoom };
    let x = f64::from(row_w) + seconds * zoom - scrolled_left;
    (x >= f64::from(row_w)).then_some(x)
}

/// Our pointer's hairline: the one thing a moving pointer re-renders.
#[component]
fn OwnPointer(row_w: f32) -> Element {
    let screen: Screen = use_context();
    Renders::count(&screen.renders.pointer);
    let drawn = (screen.scroll)();
    // Off unless asked for in Settings (the owner, 2026-12-15).
    let shown = (screen.pointer)()
        .filter(|_| screen.pointer_line.get())
        .and_then(|pointer| x_of(&screen.timeline.peek(), pointer.seconds, row_w, drawn));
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

#[component]
fn ParameterEnvelopeMenu() -> Element {
    let screen: Screen = use_context();
    let effect_panel::window::EnvelopeHost(mut menu) = use_context();
    let Some(request) = menu() else { return rsx! {} };
    let song = screen.project.read();
    let Some((_, _, block)) = song.effects.block(request.slot) else {
        return rsx! {};
    };
    let processor = signal_view_model::processor_of(block);
    let catalog = signal_view::builtin::catalog(Vec::new());
    let Some(descriptor) = catalog.get(&processor) else {
        return rsx! {};
    };
    let Some((address, parameter)) =
        mixer_view_model::effect_rides::panel_parameter(&song, request.slot, &request.key, &descriptor.parameters)
    else {
        return rsx! {};
    };
    let rows = mixer_view_model::passes::envelope_rows(&song, address, Some(parameter));
    let (x, y) = (request.x, request.y);
    use mixer_view_model::list::Row;
    rsx! {
        div {style:"position:fixed;inset:0;z-index:1000;",onmousedown:move |_|menu.set(None),
            components::OnTop {on_close:move |()|menu.set(None)}
            div {style:"position:fixed;left:clamp(0px,{x}px,100vw - 206px);top:clamp(0px,{y}px,100vh - 190px);width:200px;display:flex;flex-direction:column;padding:5px;background:#25282d;color:#ebedf0;border:1px solid #474c54;font-size:13px;",onmousedown:move |e|e.stop_propagation(),
                span {style:"padding:5px;color:#9ab5c9;","{parameter.name}"}
                for row in rows {
                    match row {
                        Row::Pick{label,checked,edit}=>rsx!{
                            button {style:"padding:5px;color:inherit;background:transparent;text-align:left;",onclick:{
                                let screen=screen.clone();
                                move |_|{
                                    menu.set(None);
                                    if mixer_view_model::passes::reveal(&edit)==Some(true){
                                        if mixer_view_model::passes::on_master(&screen.project.peek(),&edit){screen.run(timeline::TimelineAction::ShowMaster{on:true}.into());}
                                        screen.run(timeline::TimelineAction::ShowAllAutomation{on:true}.into());
                                    }
                                    screen.run(edit.clone().into());
                                }
                            },if checked {"✓ "}"{label}"}
                        },
                        Row::Dim(label)=>rsx!{span {style:"padding:5px;color:#9aa1ab;","{label}"}},
                        _=>rsx!{},
                    }
                }
            }
        }
    }
}

/// Everyone else's pointers, each in their colour, with their name.
/// While a sequence waits for its next key, which-key: what can follow
/// it, floating over the panels' bottom-right corner (it takes no layout
/// space, so nothing moves). Always there, hidden when nothing waits:
/// nodes that come and go are what Blitz walks a stale path through.
#[component]
fn WhichKeyPopup() -> Element {
    let screen: Screen = use_context();
    let look = theme::current::use_look();
    let (chrome, space) = (&look.chrome, look.spacing);
    let look = which_key::Look {
        surface: chrome.surface_raised.css(),
        border: chrome.border.css(),
        text: chrome.text.css(),
        faint: chrome.text_faint.css(),
        accent: chrome.accent.css(),
        font: look.type_.ui.clone(),
        size: look.type_.body,
        radius: look.radii.panel,
        unit: space.unit,
        gap: space.gap,
        pad: space.pad,
    };
    rsx! { which_key::Panel { showing: (screen.which_key)(), look } }
}

/// Whether a window shows the developer's lines, given with it (a test's);
/// without it, as the program was started.
#[derive(Clone, Copy)]
pub struct DevLines(pub bool);

/// The developer's lines at the window's foot (the last key, the frame
/// rate): shown only with `STUDIO_DEV_LINES=1` ([`DevLines`]).
fn dev_display() -> &'static str {
    // layout:allow(static) read once: whether this run shows the developer's lines
    static SHOWN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let shown = try_consume_context::<DevLines>().map_or_else(
        || *SHOWN.get_or_init(|| std::env::var("STUDIO_DEV_LINES").is_ok_and(|v| v == "1")),
        |lines| lines.0,
    );
    if shown { "block" } else { "none" }
}

/// What the last key did: always one line high, so it showing (or not)
/// never moves the panels.
#[component]
fn KeyLine() -> Element {
    let screen: Screen = use_context();
    let line = (screen.key_line)();
    let text = line.as_deref().unwrap_or("\u{a0}");
    rsx! {
        div {
            "data-testid": "key-line",
            style: "display:{dev_display()}; flex:0 0 auto; height:15px; line-height:15px; padding:2px 8px; color:#a1a1aa; font-size:11px; \
                    font-family:ui-monospace, monospace; border-top:1px solid #2b2b31; white-space:nowrap; overflow:hidden;",
            "{text}"
        }
    }
}

pub(crate) fn wait_for_disk(action: &Action) -> bool {
    // In-place save has its own writer barrier. Save As must also work
    // when the original drive has failed. Reads can use the live copy.
    !matches!(action, Action::Read(_) | Action::ProjectFile(_))
}

/// Whether `action` only moves what the arrangement shows of the song.
fn moves_the_view(action: &Action) -> bool {
    use timeline::TimelineAction::{ScrollTo, ScrollTracks, SetRows, SetZoom};
    matches!(
        action,
        Action::Timeline(ScrollTo { .. } | ScrollTracks { .. } | SetRows { .. } | SetZoom { .. })
    )
}

pub(crate) fn needs_written_song(action: &Action) -> bool {
    use render::ListenAction;
    matches!(
        action,
        Action::ProjectFile(project_file::ProjectFileAction::SaveSession { .. })
            | Action::ProjectExport(_)
            | Action::Listen(ListenAction::RenderMix(_) | ListenAction::StartRender(_) | ListenAction::StartBounce(_))
    )
}

#[test]
fn saving_waits_for_written_history_but_undo_does_not() {
    let save = project_file::ProjectFileAction::SaveSession { to: None }.into();
    assert!(needs_written_song(&save));
    assert!(!needs_written_song(&Action::History(project::HistoryAction::Undo)));
}

fn work_progress(started: Option<f64>, busy: bool, now: f64) -> (Option<f64>, bool) {
    if !busy {
        return (None, false);
    }
    let start = started.unwrap_or(now);
    (Some(start), now - start >= 50.)
}

#[test]
fn progress_changes_only_for_work_lasting_fifty_milliseconds() {
    let mut start = None;
    let mut changes = 0;
    let mut shown = false;
    for now in 0..=200 {
        let next = work_progress(start, now < 150, f64::from(now));
        start = next.0;
        changes += usize::from(next.1 != shown);
        shown = next.1;
        assert_eq!(shown, (50..150).contains(&now));
    }
    assert_eq!(changes, 2);
    assert_eq!(start, None);
}

#[component]
pub(crate) fn RefusedLine() -> Element {
    let screen: Screen = use_context();
    let refused = (screen.refused)();
    let kept = (screen.kept)();
    let (display, text) = match (&refused, kept) {
        (Some(why), _) => ("block", format!("Refused: {why}")),
        (None, Some(kept)) => ("block", kept),
        (None, None) => ("none", String::new()),
    };
    let (mut dismissed, mut read) = (screen.refused, screen.kept);
    rsx! {
        if let Some(progress) = (screen.show_work)() {
            div {
                role: "status",
                style: "flex:none; padding:6px 10px; color:inherit; font-size:12px;",
                "{progress}"
            }
        }
        div {
            "data-testid": "refused",
            title: "Click to dismiss",
            style: "display:{display}; flex:none; padding:6px 10px; \
                    color:inherit; font-size:12px; cursor:pointer;",
            onclick: move |_| {
                dismissed.set(None);
                read.set(None);
            },
            "{text}"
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

/// The song's chart: the engraved master rhythm chart its chart item holds,
/// following the playhead, edited here in the chart view's input modes
/// (each edit the named `chart` action), a press on a bar going there. On
/// a narrow window (a phone's Music Stand) the chart is laid out again at
/// the window's width. Sized by the window and the screenset it's in.
#[component]
fn ChartPanel() -> Element {
    let screen: Screen = use_context();
    let (w, h) = use_body();
    let holds = screen
        .screenset()
        .and_then(|name| holds(&name))
        .filter(|holds| holds.centre == "chart");
    let share = holds.and_then(|holds| holds.under).map_or(1.0, |(_, share)| share);
    let top = if holds.is_some_and(|holds| holds.transport) {
        TRANSPORT_WITH_PROGRESS
    } else {
        0.0
    } + screen.setlist_bar_height();
    let (width, height) = ((w - screen.navigator_width()).max(120.0), ((h - top) * share).max(120.0));
    // On the stage desk's chart screen the page fills the pane's width (old
    // Studio's), and the pane's height is its place in the dock's split.
    let stage = screen
        .screenset()
        .is_some_and(|name| name.eq_ignore_ascii_case(crate::studio::CHART_AND_LYRICS));
    let height = if stage { "100%".to_owned() } else { format!("{height}px") };
    rsx! { ChartSheet { width, height: Some(height), stand: stage } }
}

/// The keymap's context of the chart shown (`chart.styx`).
pub const CHART: &str = "chart";

/// The chart of the song open, as the project holds it, following the
/// playhead, edited in place, a press on a bar going there: the session's
/// chart pane and Home's Chart tab alike. `height`: the pane's (a CSS
/// length), else as tall as the page.
#[component]
pub fn ChartSheet(
    width: f32,
    height: Option<String>,
    stand: bool,
    /// Home's chart: no status line, and the paper edge to edge.
    #[props(default)]
    bare: bool,
) -> Element {
    let screen: Screen = use_context();
    let height = height.map(|height| format!(" height:{height};")).unwrap_or_default();
    let reading = screen.clone();
    let naming = screen.clone();
    // The song by its title: the setlist's song open, as its bar names it.
    let song = use_memo(move || song_title(&naming.set.read()));
    // Read again only when the song changes, not each frame it plays.
    let read = use_memo(move || {
        let project = reading.project.read();
        let song = song();
        let named = if song.is_empty() { chart_editing::UNTITLED } else { song.as_str() };
        (
            chart_editing::page(&project, named),
            chart_editing::chart_source(&project, named)
                .map(|text| launcher_home::titled(&text, &song))
                .unwrap_or_default(),
        )
    });
    let playhead = f64::from((screen.playhead)());
    let running = screen.clone();
    let execute = use_callback(move |action: chart::ChartAction| running.run_chart(action));
    let seeking = screen.clone();
    let keyed = screen.clone();
    let (page, text) = read();
    rsx! {
        div { style: "width:{width}px;{height} display:flex;",
            // A key on its way to the window: the chart's bindings first
            // while it's editing (an input mode, something selected).
            onkeydown: move |_| {
                if keyed.chart_keys.is_editing() {
                    keyed.key_in(key_bindings::Context::Custom(CHART.to_owned()));
                }
            },
            notation_view::EngravedPage {
                keys: Some(screen.chart_keys.clone()),
                stand,
                quiet: bare,
                bleed: bare,
                song: song(),
                text,
                page,
                execute,
                width,
                playhead,
                onseek: move |seconds: f64| seeking.run_action(TransportAction::Seek { seconds }.into()),
            }
        }
    }
}

/// The title of the setlist's song open, as the setlist bar names it; empty
/// with no setlist open.
pub fn song_title(set: &setlist_bar::model::Set) -> String {
    let current = set.current.as_ref();
    set.songs
        .iter()
        .find(|song| Some(&song.entry) == current)
        .map(|song| song.title.trim().to_owned())
        .unwrap_or_default()
}

/// The window's body as it is now, logical px: a native window's as it's
/// resized or made fullscreen (less the shell's title bar, app-shell's
/// `TOP_BAR_H`), else the size the host gave (headless), else the default.
pub(crate) fn use_body() -> (f32, f32) {
    let viewport: Option<Viewport> = try_use_context();
    let given: Option<WindowSize> = try_use_context();
    match (viewport, given) {
        (Some(Viewport(size)), _) => {
            let (w, h) = size();
            (w as f32, (h as f32 - SHELL_TOP_BAR - STATUS_LINE).max(0.0))
        }
        (None, given) => {
            let WindowSize(w, h) = given.unwrap_or_default();
            (w as f32, (h as f32 - STATUS_LINE).max(0.))
        }
    }
}

/// What's over a native window's body, px: the title strip of tabs (the
/// shell's top bar, a Mac's own 28) and the control bar under it (Logic's).
const SHELL_TOP_BAR: f32 = (crate::tab_strip::STRIP_H + crate::tab_strip::CONTROL_BAR_H) as f32;

/// The line along the window's bottom, px.
const STATUS_LINE: f32 = 22.0;

/// The song's lyrics, as its chart has them (each bar's words, at each time
/// the bar plays), lit at the playhead; under the chart in Chart and Lyrics.
/// A press on a line of the Performer's prompter plays from there.
/// The song's review notes (its points of interest), each gesture its
/// own action; a press on a note's time puts the playhead there.
#[component]
fn NotesPanelHere() -> Element {
    let screen: Screen = use_context();
    let points = screen.project.read().points_of_interest.clone();
    let taken: Vec<marker::MarkId> = {
        let project = screen.project.read();
        project
            .marks
            .markers()
            .iter()
            .map(|marker| marker.id)
            .chain(project.marks.regions().iter().map(|region| region.id))
            .chain(points.points().iter().map(|point| point.id))
            .collect()
    };
    let playhead = f64::from((screen.playhead)());
    let (acting, going) = (screen.clone(), screen.clone());
    rsx! {
        notes_view::NotesPanel {
            points,
            playhead,
            taken,
            on_action: move |action: marker::PointOfInterestAction| acting.run_action(Action::PointsOfInterest(action)),
            on_go: move |seconds: f64| going.run_action(transport::TransportAction::Seek { seconds }.into()),
        }
    }
}

#[component]
fn LyricsPanel() -> Element {
    let screen: Screen = use_context();
    let (w, h) = use_body();
    let under = screen
        .screenset()
        .and_then(|name| holds(&name))
        .and_then(|holds| holds.under)
        .filter(|(kind, _)| *kind == dock::builtin::kind::LYRICS);
    let share = under.map_or(1.0, |(_, share)| 1.0 - share);
    let (width, height) = (
        (w - screen.navigator_width()).max(120.0),
        ((h - screen.setlist_bar_height()) * share).max(80.0),
    );
    rsx! { LyricsSheet { width, height } }
}

/// The lyrics of the song open, as its chart has them, lit at the
/// playhead, a press on a line playing from there: under the session's
/// chart and on Home's Lyrics tab alike.
#[component]
pub fn LyricsSheet(width: f32, height: f32) -> Element {
    let screen: Screen = use_context();
    let reading = screen.clone();
    // Read again only when the song changes, not each frame it plays.
    let words = use_memo(move || lyrics_of(&chart_editing::page(&reading.project.read(), chart_editing::UNTITLED)));
    let at = f64::from((screen.playhead)());
    let seeking = screen.clone();
    rsx! {
        div { "data-lyrics-panel": "", style: "position:relative; width:100%; height:100%;",
            lyrics_view::view::LyricsView {
                words: words(),
                at,
                start_size: Some((f64::from(width), f64::from(height))),
                empty: "No lyrics in this song's chart.".to_owned(),
                on_seek: move |seconds: f64| seeking.run_action(TransportAction::Seek { seconds }.into()),
            }
        }
    }
}

/// The lyrics a chart's page holds: each bar's words a line, at each time
/// the bar plays (a word broken over a bar line, `Si-` then `lent`, kept
/// one line), against the page's sections as they play.
pub fn lyrics_of(page: &chart::ChartPage) -> lyrics_view::view::Words {
    let mut stamps: Vec<(f64, String)> = page
        .sections
        .iter()
        .flat_map(|section| section.bars.iter())
        .filter_map(|bar| bar.lyric.as_ref().map(|words| (bar, words)))
        .flat_map(|(bar, words)| bar.plays.iter().map(move |(start, _)| (*start, words.clone())))
        .collect();
    stamps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let lines = stamps.into_iter().fold(Vec::<(f64, String)>::new(), |mut lines, (at, words)| {
        match lines.last_mut() {
            Some((_, broken)) if broken.ends_with('-') => broken.push_str(&words),
            _ => lines.push((at, words)),
        }
        lines
    });
    let sections = page
        .sections
        .iter()
        .filter_map(|section| {
            let plays = section.bars.iter().flat_map(|bar| bar.plays.iter());
            let (start, end) = plays.fold((f64::INFINITY, f64::NEG_INFINITY), |(start, end), (s, e)| {
                (start.min(*s), end.max(*e))
            });
            (start < end).then(|| (section.name.clone(), start, end, None))
        })
        .collect();
    lyrics_view::view::Words::from_page(lines, sections, page.title.clone(), None)
}

/// The stage: every fixture lit as the engine is sending it now. Sized by
/// the window and the screenset it's in.
#[component]
pub(crate) fn StagePanel() -> Element {
    let screen: Screen = use_context();
    let WindowSize(w, h) = try_use_context().unwrap_or_default();
    let holds = screen
        .screenset()
        .and_then(|name| holds(&name))
        .filter(|holds| holds.centre == "stage" || holds.centre == "3d stage");
    let tall = holds.and_then(|holds| holds.under).map_or(1.0, |(_, share)| share);
    let wide = holds.and_then(|holds| holds.beside).map_or(1.0, |(_, share)| 1.0 - share);
    let (width, height) = (
        ((w as f32 - screen.navigator_width()) * wide).max(120.0),
        ((h as f32 - screen.setlist_bar_height()) * tall).max(120.0),
    );
    let look = ::theme::current::use_look();
    let look = stage_view::StageLook {
        ground: look.chrome.surface_deep.css(),
        deck: look.chrome.surface_sunken.css(),
        rule: look.chrome.border.css(),
        ink: look.chrome.text_bright.css(),
        faint: look.chrome.text_faint.css(),
    };
    rsx! { stage_view::StageView { picture: (screen.stage)(), width, height, look } }
}

/// The cue editor on the lighting item selected (else the song's first),
/// the playhead marking the clips playing; each change the named actions.
#[component]
fn CueEditorPanel() -> Element {
    let screen: Screen = use_context();
    let playhead = f64::from((screen.playhead)());
    // Read in place: drawn again as the playhead moves, a copy of the
    // whole project and timeline a frame was a third of a playing thread.
    let editor = {
        let (project, timeline) = (screen.project.read(), screen.timeline.read());
        let lighting = |id: &item::ItemId| project.items.get(*id).is_some_and(|item| item.kind == lighting_item::KIND);
        let item = timeline.presence.items.iter().copied().find(|id| lighting(id)).or_else(|| {
            project
                .items
                .all()
                .iter()
                .find(|item| item.kind == lighting_item::KIND)
                .map(|item| item.id)
        });
        item.and_then(|item| lighting_item_view::model::editor(&project, item, playhead))
    };
    let hand = screen.platform.hub.as_ref().and_then(|hub| hub.borrow().engine().hand());
    let editor = editor.map(|editor| lighting_item_view::model::Editor { hand, ..editor });
    let look = ::theme::current::use_look();
    let look = lighting_item_view::EditorLook {
        ground: look.chrome.surface_sunken.css(),
        ink: look.chrome.text_bright.css(),
        faint: look.chrome.text_faint.css(),
        rule: look.chrome.border.css(),
        accent: look.chrome.accent.css(),
    };
    let running = screen.clone();
    let execute = use_callback(move |change: lighting_item_view::model::Change| running.run_lighting(change));
    let clips = screen.opened_by_others(|open| match open {
        session::Open::Clip { item, clip } => Some((item, clip)),
        session::Open::Effect { .. } => None,
    });
    let here = editor.as_ref().map(|editor| editor.item);
    let others: Vec<_> = clips()
        .into_iter()
        .filter(|((item, _), _)| Some(*item) == here)
        .map(|((_, clip), who)| (lighting_item::ClipId(clip), who))
        .collect();
    let picked = screen.picked_clip.clone();
    // Another item's clips, or the editor put away: nothing picked.
    if picked.get().is_some_and(|(item, _)| Some(item) != here) {
        picked.set(None);
    }
    use_drop({
        let picked = picked.clone();
        move || picked.set(None)
    });
    let on_picked = move |clip: lighting_item::ClipId| picked.set(here.map(|item| (item, clip.0)));
    rsx! { lighting_item_view::CueEditor { editor, look, execute, others, on_picked } }
}

/// The show's desk, live (#1149): each column's entries, what's selected
/// or held, whose it is and whether it's locked, as the engine has it
/// (read again as the playhead moves, a hold ending at a clip, and after
/// each press); each press the `playback.*` action a hand's is.
#[component]
fn DeskPanel() -> Element {
    let screen: Screen = use_context();
    let desk = screen.project.read().show.desk.clone();
    let _moved = (screen.playhead)();
    let board = desk_view::model::board(&desk, &screen.desk_live());
    let look = ::theme::current::use_look();
    let look = desk_view::DeskLook {
        ground: look.chrome.surface_sunken.css(),
        card: look.chrome.surface_raised.css(),
        ink: look.chrome.text_bright.css(),
        faint: look.chrome.text_faint.css(),
        rule: look.chrome.border.css(),
        accent: look.chrome.accent.css(),
        on_accent: look.chrome.surface_deep.css(),
    };
    let running = screen.clone();
    let press = use_callback(move |action: playback::PlaybackAction| running.run_playback(action));
    rsx! { desk_view::DeskView { board, look, press } }
}

#[cfg(test)]
mod lyrics_tests {
    use chart::{ChartPage, PageBar, PageSection};

    fn bar(number: u32, lyric: Option<&str>, at: f64) -> PageBar {
        PageBar {
            number,
            meter: (4, 4),
            lyric: lyric.map(str::to_owned),
            plays: vec![(at, at + 2.0)],
            ..PageBar::default()
        }
    }

    /// Each bar's words a line, at the time it plays; a word broken over
    /// the bar line one line; the sections as they play.
    #[test]
    fn the_lyrics_are_the_charts_words_at_the_times_their_bars_play() {
        let page = ChartPage {
            title: "Silent Night".into(),
            sections: vec![
                PageSection {
                    name: "Verse 1".into(),
                    bars: vec![bar(1, Some("Si-"), 0.0), bar(2, Some("lent night"), 2.0), bar(3, None, 4.0)],
                },
                PageSection {
                    name: "Verse 2".into(),
                    bars: vec![bar(4, Some("Ho-ly night"), 6.0)],
                },
            ],
            ..ChartPage::default()
        };
        let words = super::lyrics_of(&page);
        assert!(!words.is_empty());
        assert_eq!(words.line_lit(3.0), Some(0), "Si-lent night: one line from bar 1");
        assert_eq!(words.line_lit(6.5), Some(1), "Ho-ly night, the next");
        assert_eq!((words.section_at(1.0), words.section_at(7.0)), (Some(0), Some(1)));
        assert!(super::lyrics_of(&ChartPage::default()).is_empty(), "no chart, no words");
    }
}

#[cfg(test)]
mod playhead_tests {
    use super::{heard, playhead_seconds};
    use time::{SampleRate, Samples};
    use transport::TransportState;

    /// Playing from 28.2352 s since clock frame 1,000, a device 0.68 s deep:
    /// what's heard at clock frame 1,000 + 1 s is the song at 28.2352 + 1 −
    /// 0.68 s, and that's where the cursor is drawn.
    #[test]
    fn the_cursor_is_where_the_sound_is_not_where_the_device_was_handed_it() {
        let rate = SampleRate::constant(48_000);
        let state = TransportState {
            playing: true,
            anchor: Samples((28.2352f64 * 48_000.0).round() as i64),
            anchor_clock: 1_000,
            ..TransportState::new(rate, 85.001)
        };
        let late = 32_640; // 0.68 s
        let now = 1_000 + 48_000;
        let drawn = f64::from(playhead_seconds(&state, heard(now, late)));
        assert!((drawn - (28.2352 + 1.0 - 0.68)).abs() < 1e-3, "{drawn}");
        assert_eq!(heard(now, 0), now, "no latency: the frame handed is the one heard");
        assert_eq!(heard(10, 480), 0, "never before the clock's start");
    }

    /// The stage is drawn again only when what it's drawn from moved: the
    /// same lights, venue and project a frame later draw nothing.
    #[test]
    fn the_stage_is_drawn_again_only_when_what_it_is_drawn_from_moves() {
        let last = std::cell::RefCell::new(None);
        let lit = |level: u8| (Some([level; 4]), Some(7_usize), Some(vec![1_u8]));
        assert!(!super::drawn_from_again(&last, lit(0)), "the first frame draws");
        assert!(super::drawn_from_again(&last, lit(0)), "the same again draws nothing");
        assert!(!super::drawn_from_again(&last, lit(255)), "the lights moved");
        assert!(
            !super::drawn_from_again(&last, (Some([255_u8; 4]), None::<usize>, Some(vec![1_u8]))),
            "unpaired"
        );
        assert!(
            !super::drawn_from_again(&last, (Some([255_u8; 4]), None::<usize>, Some(vec![2_u8]))),
            "the project moved"
        );
    }
}

#[cfg(test)]
mod toolbar_tests {
    use super::{Press, Shown, ToolbarPress, toolbar_buttons, toolbar_id};

    #[test]
    fn session_has_no_place_rail_and_the_others_have_it_with_a_home() {
        use crate::launch::Product;
        assert!(!super::shows_place_rail(Product::Session, true), "no launcher in front of Session");
        assert!(super::shows_place_rail(Product::Studio, true));
        assert!(!super::shows_place_rail(Product::Studio, false), "no Home, no rail");
    }

    fn labels(shown: Shown) -> Vec<(String, bool)> {
        toolbar_buttons(shown, false, false)
            .into_iter()
            .map(|button| (button.label, button.lit))
            .collect()
    }

    /// Stopped with nothing armed: add a track, play, record. Two armed:
    /// record says so. Playing: stop, lit. Recording: stop recording, lit.
    #[test]
    fn the_arrangement_adds_a_track_plays_and_records() {
        let idle = Shown::default();
        assert_eq!(
            labels(idle),
            [("+ Track".into(), false), ("Play".into(), false), ("Record".into(), false)]
        );
        assert_eq!(labels(Shown { armed: 2, ..idle })[2], ("Record (2 armed)".into(), false));
        assert_eq!(labels(Shown { playing: true, ..idle })[1], ("Stop".into(), true));
        assert_eq!(
            labels(Shown {
                playing: true,
                recording: true,
                armed: 1,
                ..idle
            })[2],
            ("Stop recording".into(), true)
        );
        let ids: Vec<_> = toolbar_buttons(idle, false, false)
            .into_iter()
            .map(|button| toolbar_id(button.press))
            .collect();
        assert_eq!(ids, ["add-track", "play", "record"]);
        assert_eq!(toolbar_buttons(idle, false, false)[2].press, ToolbarPress::Transport(Press::Record));
        // Session's window: New and Open first, Open lit while its list is out.
        let session: Vec<_> = toolbar_buttons(idle, true, true)
            .into_iter()
            .map(|button| (toolbar_id(button.press), button.lit))
            .collect();
        assert_eq!(session[..3], [("new-session", false), ("open-session", true), ("add-track", false)]);
    }
}

#[cfg(test)]
mod right_group_tests {
    use super::*;
    use dock_model::dockspace::{AreaRef, Shown};

    fn on_the_right(space: &Dockspace, kind: &str) -> bool {
        space
            .of_kind(kind)
            .any(|panel| matches!(space.locate(panel.id), Some((AreaRef::Edge(Side::Right), _))))
    }

    #[test]
    fn the_notes_sit_far_right_and_the_chart_over_the_lyrics_left_of_them() {
        let mut space = layout(holds("Session").expect("the Session screenset"));
        for kind in [NOTES, RIGHT_GROUP[0], REVIEW, RIGHT_GROUP[1], RIGHT_GROUP[2]] {
            show_or_hide_stacked(&mut space, kind);
            assert!(on_the_right(&space, kind), "{kind} opened at the right");
        }
        assert!(RIGHT_GROUP.iter().all(|kind| on_the_right(&space, kind)), "all five showing");
        show_or_hide_stacked(&mut space, RIGHT_GROUP[2]);
        assert!(!on_the_right(&space, RIGHT_GROUP[2]), "the clips shut, the rest stays");
        show_or_hide_stacked(&mut space, REVIEW);
        assert!(
            !on_the_right(&space, REVIEW) && on_the_right(&space, NOTES),
            "the comments shut, the notes stay"
        );
        assert_eq!(space.edges.get_mut(Side::Right).shown, Shown::Open);
        // Each shut on its own: the others stay; the last one shuts the edge.
        show_or_hide_stacked(&mut space, RIGHT_GROUP[0]);
        assert!(!on_the_right(&space, RIGHT_GROUP[0]) && on_the_right(&space, RIGHT_GROUP[1]) && on_the_right(&space, NOTES));
        show_or_hide_stacked(&mut space, RIGHT_GROUP[1]);
        show_or_hide_stacked(&mut space, NOTES);
        assert_eq!(space.edges.get_mut(Side::Right).shown, Shown::Hidden);
    }
}

/// Blitz routes keys only to the focused node. Return them when the
/// dialog subtree disappears, including Escape, Apply and external close.
pub(crate) fn use_dialog_keys() {
    let home = try_use_context::<components::WindowKeys>();
    use_drop(move || {
        if let Some(home) = home {
            home.0.call(());
        }
    });
}

/// Weak references keep a discarded step out of the window's memory.
/// Never reuse a pending key on another writer's step.
#[derive(Default)]
struct Presentation {
    requested: std::sync::Weak<project::ProjectState>,
    shown: std::sync::Weak<project::ProjectState>,
    awaiting_read: bool,
}

impl Presentation {
    fn reverse(&mut self, view: &project::StepView, direction: project::HistoryAction, working: usize) -> bool {
        use std::sync::Arc;
        let previous = self.requested.upgrade();
        let undone = match previous {
            Some(state) if Arc::ptr_eq(&state, &view.before) => true,
            Some(state) if Arc::ptr_eq(&state, &view.after) => false,
            _ if working == 0 || (working == 1 && view.writing) => view.undone,
            _ => return false,
        };
        if undone != (direction == project::HistoryAction::Redo) {
            return false;
        }
        self.requested = Arc::downgrade(if undone { &view.after } else { &view.before });
        true
    }

    // A reader can lag by several frames after a burst. A completed
    // intermediate write must not replace the last key on frame two.
    fn accept_read(&mut self, current: bool) -> bool {
        if current {
            self.awaiting_read = false;
        }
        !self.awaiting_read
    }

    fn stop_showing(&mut self) {
        self.requested = std::sync::Weak::new();
        self.shown = std::sync::Weak::new();
    }

    fn show(&mut self, view: Option<project::StepView>) -> Option<(std::sync::Arc<project::ProjectState>, bool)> {
        use std::sync::Arc;
        let Some(view) = view else {
            self.stop_showing();
            return None;
        };
        let state = match self.requested.upgrade() {
            Some(state) if Arc::ptr_eq(&state, &view.before) || Arc::ptr_eq(&state, &view.after) => state,
            _ if view.writing => {
                if view.undone {
                    view.before
                } else {
                    view.after
                }
            }
            _ => {
                self.stop_showing();
                return None;
            }
        };
        let fresh = !self.shown.ptr_eq(&Arc::downgrade(&state));
        self.awaiting_read = true;
        self.shown = Arc::downgrade(&state);
        Some((state, fresh))
    }
}

#[test]
fn presentation_keeps_the_last_key_ahead_of_the_writer() {
    use project::{
        HistoryAction::{Redo, Undo},
        StepView,
    };
    use std::sync::Arc;
    let mut view = StepView {
        before: Arc::default(),
        after: Arc::default(),
        writing: true,
        undone: false,
    };
    let mut display = Presentation::default();
    assert!(display.show(Some(view.clone())).unwrap().1);
    assert!(!display.show(Some(view.clone())).unwrap().1);
    for count in 1..=10 {
        assert!(display.reverse(&view, Undo, 2 * count - 1));
        assert!(!display.reverse(&view, Undo, 2 * count));
        assert!(Arc::ptr_eq(&display.show(Some(view.clone())).unwrap().0, &view.before));
        assert!(display.reverse(&view, Redo, 2 * count));
        assert!(Arc::ptr_eq(&display.show(Some(view.clone())).unwrap().0, &view.after));
    }
    view.undone = true;
    assert!(Arc::ptr_eq(&display.show(Some(view.clone())).unwrap().0, &view.after));
    view.writing = false;
    for _ in 0..3 {
        assert!(display.show(None).is_none());
        assert!(!display.accept_read(false));
    }
    assert!(display.accept_read(true));
    assert!(display.accept_read(false));
    assert!(display.show(Some(view.clone())).is_none());
    assert!(!display.reverse(&view, Redo, 1));
    assert!(display.reverse(&view, Redo, 0));
}

type Audition = (crate::studio::Apart, std::sync::Arc<project::ProjectState>);

/// Playback never queues behind document encoding. A burst has only one
/// pending presentation, and never waits on player preparation.
struct Auditions {
    next: std::sync::Arc<std::sync::Mutex<Option<Audition>>>,
    wake: std::sync::mpsc::SyncSender<()>,
}

impl Auditions {
    fn start() -> Self {
        let (wake, wait) = std::sync::mpsc::sync_channel(1);
        let next = std::sync::Arc::new(std::sync::Mutex::new(None::<Audition>));
        let pending = next.clone();
        if let Err(error) = std::thread::Builder::new().name("edit playback".into()).spawn(move || {
            while wait.recv().is_ok() {
                let request = pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
                if let Some((apart, state)) = request {
                    apart.hear(state);
                }
            }
        }) {
            tracing::warn!(%error, "edits will play on document confirmation");
        }
        Self { next, wake }
    }

    fn send(&self, apart: crate::studio::Apart, state: std::sync::Arc<project::ProjectState>) {
        *self.next.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some((apart, state));
        let _ = self.wake.try_send(());
    }
}

#[cfg(test)]
#[test]
fn peer_pass_is_an_overlay_until_release() {
    let address = parameters::Address::new(parameters::Holder::Track(1), parameters::strip::PAN);
    let mut presence = Presence::default();
    presence.mixer.push(automation_writing::UnderWay {
        address: address.clone(),
        pass: Some(8),
        held: Some(-0.25),
        values: vec![(0., 0.), (1., -0.25)],
    });
    let song = project::ProjectState::from_parts([track::Track::new(track::TrackId(1), "Keys")], []);
    let local = timeline_view_model::riding::Riding::default();
    let mut line = timeline_view_model::riding::Line::default();
    let overlay = with_peer_lines(local.clone(), &[(Author::LOCAL, presence)], &song);
    assert!(overlay.lanes().shown(&song).on(&address).is_some());
    assert!(overlay.line(&address, &mut line).is_some());
    assert_eq!(line.points.len(), 2);
    assert!(with_peer_lines(local, &[], &song).line(&address, &mut line).is_none());
    assert!(song.automation.on(&address).is_none());
}
