//! Studio, the app: one window holding the transport, the arrangement and
//! the mixer, editing one project with everyone else in the session.
//!
//! - [`studio::Studio`]: one person's state, outside reactive state: their
//!   copy of the project, their presence and view, everyone else's
//!   presence, and the one [`studio::Studio::execute`] every edit goes to.
//! - [`hub::Hub`]: the engine in the session, following the project.
//! - `session_link` (a library, moved out of here so the view bench joins
//!   a session without the app): what copies send each other, and the
//!   version exchange that repairs whatever was lost.
//! - [`devices`]: the MIDI ports opened, the control surfaces and the
//!   transport link ticked every few milliseconds.
//! - [`library`]: where the songs and setlists are, and who one is: the
//!   app's one configuration read, handed to the engine.
//! - [`signal_live`]: the bass rig on this engine, the "Signal Live" screenset.
//! - [`screen`]: the window, drawn from signals that each change only when
//!   their value does, and [`meter`]: how it's performing.

/// Whether the engine makes a set's songs ready ahead (each one's
/// references decoded whole, its lights built). Off on a phone: only the
/// song playing in memory; a set's worth made ready grew the phone by
/// gigabytes and iOS stopped it (TestFlight 1796931749).
pub const PREPARE_SET: bool = !cfg!(feature = "phone");

/// Start an engine with Studio's features registered on it
/// (`studio_assembly::engine_parts`): every engine Studio makes.
pub fn start_engine(config: studio_engine::Config) -> Result<studio_engine::Engine, audio_device::DeviceError> {
    engine_with_effects(config, studio_assembly::built_in_effects())
}

fn engine_with_effects(
    config: studio_engine::Config,
    effects: effect_making::BuiltInsRef,
) -> Result<studio_engine::Engine, audio_device::DeviceError> {
    let engine = studio_engine::start_with_effects(config, effects)?;
    for part in studio_assembly::engine_parts() {
        engine.register(part);
    }
    engine.register_import(studio_assembly::import());
    engine
        .register_video(studio_assembly::video())
        .map_err(|why| audio_device::DeviceError::Driver(format!("the video reader couldn't start: {why}")))?;
    Ok(engine)
}

/// The Project Media Bay, the FX Bay and the Track Manager in a window (View menu).
pub mod action_list;
pub mod agent;
/// Devices an agent reaches, and this app linked as one (docs/mcp/devices.md).
pub mod agent_devices;
mod agents_here;
mod align;
#[cfg(feature = "window")]
pub mod audio_face;
pub mod bays;
#[cfg(feature = "showcase")]
pub mod bench;
pub mod benchrun;
/// `session bounce`: a song, songs or a set made into files.
pub mod bounce_command;
/// What Studio's browser shows: the selected track's rig, the Songs folder, recent sessions.
pub mod browse;
mod called;
mod came_back;
mod clips;
mod closed_there;
#[cfg(feature = "window")]
mod closing;
pub mod control;
mod copy_merge;
#[cfg(feature = "showcase")]
pub mod counts;
pub mod crowd;
mod delivery;
pub mod devices;
mod dialogs;
pub mod dmx_blind;
pub mod dock_actions;
pub mod effects_not_running;
pub mod faces;
pub mod fakes;
pub mod fixture_test_pane;
pub mod folder_pick;
pub mod follow_table;
mod framed;
mod freeze;
pub mod freezes;
pub mod gallery;
mod guided;
#[cfg(feature = "showcase")]
pub mod harness;
mod held;
pub mod hosted;
pub mod hub;
pub mod ignition_arrangement;
pub mod ignition_window;
mod in_place;
mod insert_compare;
mod insert_media;
/// The Inspector: the selected track's rig or effects, in groups; a press focuses the browser.
pub mod inspector;
#[cfg(feature = "window")]
mod kept_view;
mod keyboard;
pub mod keys;
mod kit;
pub mod late_parts;
/// The program: arguments, the engine, the windows ([`launch::main`]).
pub mod launch;
pub mod launcher;
mod learn;
pub mod library;
pub mod lights_busk;
pub mod lights_link;
pub mod lights_sync;
pub mod link_mode;
pub mod listed_line;
pub mod live;
#[cfg(feature = "showcase")]
pub mod loading_film;
mod machines;
mod macros;
mod master_history;
/// The Mac's menu bar: File, Edit, View, Transport, Window.
#[cfg(feature = "window")]
pub mod menus;
pub mod meter;
pub mod missing_media;
mod mix_overview;
mod mix_transfer;
mod mixer_layout;
mod monitor;
pub mod opening;
mod own_song;
pub mod own_windows;
mod packaging;
mod page_turn;
mod people_here;
mod performance;
mod performing;
#[cfg(feature = "phone")]
pub mod phone;
mod players;
pub mod presses;
mod prints;
pub mod record_space;
mod recorded_tempo;
pub mod reference;
pub mod rehearse;
mod render_takes;
pub mod render_window;
mod replace;
pub mod review;
pub mod screen;
pub mod scripting;
mod set_editing;
pub mod setlist_import;
pub mod sets;
pub mod settings;
mod show_buttons;
pub mod show_follow;
mod show_page;
pub mod show_split;
#[cfg(feature = "showcase")]
pub mod showcase;
pub mod signal_live;
mod signed;
pub mod song_views;
mod songs_drive;
mod sound_path;
pub mod stage;
pub mod stage_pane;
pub mod standby;
mod start_here;
mod status;
pub mod status_icons;
pub mod steps;
pub mod studio;
pub mod surface_pane;
pub mod sync_check;
pub mod tab_strip;
mod takes;
mod theme_tools;
mod this_device;
mod tips;
pub mod title_bar;
pub mod toolbars;
mod touch_arrange;
mod touch_session;
#[cfg(feature = "showcase")]
pub mod trace;
mod track_templates;
pub mod tune;
pub mod unwritten;
pub mod venue_read;
mod versions;
pub mod window_pointer;
pub mod your_tools;

#[cfg(test)]
mod tests;
