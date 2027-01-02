//! Studio's MCP server (#1015): architect's server (`architect-mcp`) over
//! Studio's action surface (`action-surface`), with what is Studio's own
//! as data: its tool sets, the table of old Studio's tools and what each
//! became (#1017, [`PARITY`]), the old names kept as aliases, its prompts
//! and its instructions. No tool is written by hand: every action is a
//! tool in a set, and `run` reaches any of them.
//!
//! Transports are the app's: `studio mcp` speaks stdio, attached to a
//! running Studio over its local socket or on a headless engine; the
//! engine serves streamable HTTP at `POST /mcp` with [`Server::handle_http`].
//!
//! Each app of the family serves its own [`Profile`]: its name, the sets it
//! offers and starts with, its instructions and prompts. [`STUDIO`] is
//! everything; [`IGNITION`] is the lights alone (`ignition mcp`); [`SIGNAL`] is
//! the rig alone (`signal mcp`, `signal.rs`).

use std::sync::Arc;

mod signal;
pub use signal::{
    SIGNAL, SIGNAL_INSTRUCTIONS, SIGNAL_WINDOW, SIGNAL_WINDOW_INSTRUCTIONS, WINDOW_KIND, attached, signal_prompts, window_prompts,
};

use architect_mcp::{Alias, Prompt, Scripts, ToolSet};
pub use architect_mcp::{HttpReply, HttpRequest, Server, Session};
use architect_surface::Surface;
use serde_json::json;

/// Which device the server runs on: `studio.devices`, `studio.use_device`
/// (docs/mcp/devices.md).
pub mod devices;

/// A tool set: its name, what it's for, and the contracts or actions in it.
pub struct Set {
    pub name: &'static str,
    pub about: &'static str,
    pub ops: &'static [&'static str],
}

/// Studio's tool sets. `core` is offered by default; `all` (every action)
/// is always there. A contract not named here is still in `all` and
/// reached through `run`.
pub const SETS: &[Set] = &[
    Set {
        name: "core",
        about: "Reading the project, the transport, undo, and the session's files: what every task starts with",
        ops: &[
            "engine",
            "studio.windows",
            "studio.look",
            "read.get_project",
            "read.get_transport",
            "read.get_session",
            "read.get_load",
            "transport.play",
            "transport.stop",
            "transport.seek",
            "transport.set_tempo",
            "history.undo",
            "history.redo",
            "watch.changes_since",
            "project_file.new_session",
            "project_file.open_session",
            "project_file.save_session",
            "project_history.begin_history_step",
            "project_history.end_history_step",
            "track.add_track",
            "track.rename_track",
            "mixer.set_volume",
            "mixer.set_pan",
            "mixer.set_mute",
            "mixer.set_solo",
            "timeline.select_tracks",
            "timeline.select_items",
            "timeline.set_time_selection",
        ],
    },
    Set {
        name: "multitrack",
        about: "Songs, transport, faders, sends, snapshots, metering, undo and save",
        ops: &[
            "engine",
            "studio.windows",
            "studio.look",
            "studio.use_song",
            "read.get_setlists",
            "read.get_setlist",
            "read.get_tracks",
            "read.get_items",
            "read.get_project",
            "read.get_transport",
            "read.get_session",
            "read.get_chart",
            "read.get_chart_at",
            "read.get_followed_song",
            "song_notes",
            "review",
            "review_read",
            "transport.play",
            "transport.stop",
            "transport.seek",
            "history.undo",
            "history.redo",
            "watch.changes_since",
            "project_file.open_session",
            "project_file.save_session",
            "project_history.mark_history",
            "project_history.restore_history",
            "read.list_steps",
            "revert",
            "project_history.begin_history_step",
            "project_history.end_history_step",
            "mixer.set_volume",
            "mixer.set_volume_locked",
            "mixer.set_pan",
            "mixer.set_mute",
            "mixer.set_solo",
            "mixer.set_trim",
            "mixer.set_polarity",
            "routing.set_send_level",
            "mix_snapshot.take_snapshot",
            "mix_snapshot.recall_snapshot",
            "mix_snapshot.compare_snapshot",
            "listen.measure_mix",
            "listen.compare",
            "listen.listen",
            "listen.align_mics",
            "mix_check.check_mix",
            "plugin_query.list_effects",
            "effects_read.list_chains",
        ],
    },
    Set {
        name: "drums",
        about: "Find hits, preview, quantise, review and export grouped edits",
        ops: &[
            "edit.set_up_kit",
            "edit.detect",
            "edit.quantize_events",
            "edit.place",
            "edit.fix",
            "edit.fill_gaps",
            "edit.set_strength",
            "edit.revert",
            "edit.put_back",
            "edit.lock_in_place",
            "edit.move_event_marker",
            "edit_read.events",
            "edit_read.judge",
            "edit_read.no_hit",
            "edit_read.moved_clips",
            "edit_read.preview",
            "editing.set_detect_settings",
            "editing.mark_events",
            "editing.accept_places",
            "comping.audition_lane",
            "listen.render_points",
            "project_export.export_project",
        ],
    },
    Set {
        name: "songs",
        about: "Library, setlists, order, keys, arrangements, tempos, notes and transitions",
        ops: &[
            "read.get_library",
            "read.get_setlist_problems",
            "read.get_set_performance",
            "library.put_song",
            "library.remove_song",
            "library.set_artist",
            "library.set_song_tags",
            "setlist.create_setlist",
            "setlist.rename_setlist",
            "setlist.delete_setlist",
            "setlist.duplicate_setlist",
            "setlist.add_entry",
            "setlist.remove_entry",
            "setlist.move_entry",
            "setlist.set_entry_key",
            "setlist.set_entry_arrangement",
            "setlist.set_entry_tempo",
            "setlist.set_entry_notes",
            "setlist.set_entry_colour",
            "setlist.set_entry_transition",
            "perform.open_setlist",
            "perform.close_setlist",
            "perform.play_setlist",
            "perform.stop_setlist",
            "perform.next_song",
            "perform.previous_song",
            "perform.go_to_song",
            "song_key.change_song_key",
            "song_key.set_key_change",
            "song_key.remove_key_change",
        ],
    },
    Set {
        name: "ignition",
        about: "Every lighting task's start and end: the setlist's songs and which are lit (lighting.setlist), pointing calls at a song (studio.use_song), reading the project and session, the transport, undo and saving",
        ops: &[
            "engine",
            "lighting.setlist",
            "studio.use_song",
            "read.get_setlists",
            "read.get_setlist",
            "read.get_followed_song",
            "read.get_project",
            "read.get_session",
            "read.get_transport",
            "transport.play",
            "transport.stop",
            "transport.seek",
            "history.undo",
            "history.redo",
            "project_file.save_session",
            "watch.changes_since",
        ],
    },
    Set {
        name: "signal",
        about: "Songs, sections, rigs, patch changes, notes, playback, chains, block edits, presets, scenes, sends, undo and save. See signal_chain, signal_routing and signal_automation for more.",
        ops: &[
            "engine",
            "studio.use_song",
            "signal",
            "song_notes",
            "read.get_rigs",
            "read.get_setlists",
            "read.get_setlist",
            "read.get_project",
            "read.get_chart",
            "read.get_transport",
            "transport.play",
            "transport.stop",
            "transport.seek",
            "effects_read.list_chains",
            "effects_read.get_chain",
            "effects_read.get_block",
            "effects_read.get_block_analysis",
            "effects.add_block",
            "effects.remove_block",
            "effects.move_block",
            "effects.bypass_block",
            "effects.set_block_unloaded",
            "effects.set_block_wet",
            "effects.set_block_parameter",
            "effect_settings.set_effect_settings",
            "effect_settings.key_from",
            "effect_settings.release_key",
            "plugin_query.list_effects",
            "plugin_query.list_effect_parameters",
            "plugin_query.describe_effect",
            "plugin_query.list_effect_kinds",
            "presets.save_chain_preset",
            "presets.load_chain_preset",
            "presets.save_block_preset",
            "presets.load_block_preset",
            "presets.rename_preset",
            "presets.delete_preset",
            "mix_snapshot.take_snapshot",
            "mix_snapshot.recall_snapshot",
            "mix_snapshot.update_snapshot",
            "mix_snapshot.rename_snapshot",
            "mix_snapshot.delete_snapshot",
            "mix_snapshot.move_snapshot",
            "routing.set_send_level",
            "history.undo",
            "history.redo",
            "project_file.save_session",
            "watch.changes_since",
        ],
    },
    Set {
        name: "signal_live",
        about: "Signal's running window (`signal mcp` attached to it): the set's songs and where it is, the rig loaded or not and the patch playing, the profile's patches, each song's cues; choosing a song, stepping or going to a section, playing a patch, Load and Unload, a song's cues rewritten",
        ops: &["signal_live"],
    },
    Set {
        name: "signal_chain",
        about: "The rest of a chain's edits: replacing a chain or a block whole, renaming, resetting, a block's algorithm, state, key, asset and words (what an EQ's bands are called), macros, moving blocks between chains, module and layer presets, analysis",
        ops: &[
            "effects.replace_block",
            "effects.rename_block",
            "effects.reset_block_parameter",
            "effects.set_block_algorithm",
            "effects.set_block_state",
            "effects.set_block_key",
            "effects.set_block_asset",
            "effects.set_block_text",
            "effects.set_block_analysis",
            "effects.mark_analysis_stale",
            "effects.add_macro",
            "effects.remove_macro",
            "effects.rename_macro",
            "effects.assign_macro",
            "effects.unassign_macro",
            "effects.set_macro",
            "effects.put_macro",
            "effects.move_macro",
            "effects.set_macro_set",
            "effects.rename_chain",
            "effects.bypass_chain",
            "effects.replace_chain",
            "effects_move",
            "analysis",
            "presets.save_module_preset",
            "presets.load_module_preset",
            "presets.save_layer_preset",
            "presets.load_layer_preset",
        ],
    },
    Set {
        name: "signal_layers",
        about: "A chain's layers and modules: adding, moving and removing them, their gain, form, output, sends and trigger, grouping blocks in a module, the mix phases",
        ops: &[
            "effects.create_module",
            "effects.set_block_module",
            "effects.ungroup_module",
            "effects.remove_module",
            "effects.rename_module",
            "effects.bypass_module",
            "effects.move_module",
            "effects.add_layer",
            "effects.remove_layer",
            "effects.rename_layer",
            "effects.move_layer",
            "effects.set_layer_gain",
            "effects.mute_layer",
            "effects.set_layer_form",
            "effects.set_layer_output",
            "effects.add_layer_send",
            "effects.remove_layer_send",
            "effects.set_layer_trigger",
            "effects.set_layer_notes",
            "effects.set_block_phase",
            "effects.bypass_phase",
            "effects.set_phase_makeup",
        ],
    },
    Set {
        name: "signal_routing",
        about: "Sends and outputs: adding, removing and routing a send, its pan, mono, polarity and mute",
        ops: &["routing"],
    },
    Set {
        name: "signal_automation",
        about: "A parameter changing at a bar: envelopes and their points",
        ops: &["automation"],
    },
    Set {
        name: "transport",
        about: "Playing, stopping, tempo and the loop",
        ops: &["transport", "transport_link", "transport_preferences"],
    },
    Set {
        name: "mix",
        about: "Faders, pans, sends, effects, snapshots and mix variants",
        ops: &[
            "mixer",
            "routing",
            "effects",
            "effects_move",
            "effects_read",
            "mix_snapshot",
            "mix_variants",
            "mix_read",
            "group",
            "vocal_leveling",
            "presets",
            "plugin_query",
            "effect_settings",
            "mix_check",
        ],
    },
    Set {
        name: "review",
        about: "The comments people leave on the mix: read, waited for, answered, ticked off",
        ops: &["review", "review_read"],
    },
    Set {
        name: "edit",
        about: "Tracks, items, tempo, markers, splits, fades, timing and cleanup",
        ops: &[
            "track",
            "item",
            "audio_item",
            "media_finding",
            "tempo",
            "marker",
            "track_marks",
            "points_of_interest",
            "editing",
            "edit",
            "edit_read",
            "arrange",
            "arrange_read",
            "timebase",
            "grouped",
            "automation",
            "automation_items",
            "timeline",
        ],
    },
    Set {
        name: "midi",
        about: "MIDI items and their notes",
        ops: &["midi_item", "midi_selection", "midi_device", "note_map"],
    },
    Set {
        name: "comp",
        about: "Takes, lanes and comping",
        ops: &[
            "comping",
            "takes",
            "comp_holds",
            "comp_analysis",
            "recording",
            "recorder",
            "live_tracks",
        ],
    },
    Set {
        name: "tuning",
        about: "Tuning a vocal's notes",
        ops: &["tuning", "tuner", "tuning_read"],
    },
    Set {
        name: "chart",
        about: "The song's chart and key",
        ops: &["chart", "song_chart", "song_key", "read.get_chart", "read.get_chart_at"],
    },
    Set {
        name: "lighting",
        about: "Programming a light show: what's there in one read each (lighting.*), looks and effects over sections, the offline check, the stage picture, palettes, the desk and the effect library",
        ops: &[
            "lighting",
            "palette",
            "desk",
            "playback",
            "playback_read",
            "lighting_item",
            "lighting_item_read",
            "setlist_lighting",
            "lighting_declared",
            "lights_read",
            "effect_library",
        ],
    },
    Set {
        name: "lighting_rig",
        about: "The rig and the show by hand: fixtures, the patch, imported venues, fixture types, safety rules, DMX outputs, the cue list and the programmer (big schemas, so apart from `lighting`)",
        ops: &[
            "patch",
            "patch_import",
            "show_import",
            "desk_convert",
            "fixture",
            "show",
            "light_safety",
            "hand",
            "dmx_output",
            "dmx_output_read",
        ],
    },
    Set {
        name: "setlist",
        about: "Songs, setlists and performing a set",
        ops: &[
            "setlist",
            "library",
            "song_notes",
            "perform",
            "set_playback",
            "show_log",
            "read.get_show_log",
            "read.get_show_report",
            "show_mode",
            "read.get_show_mode",
            "show_recording",
            "read.get_show_recording",
            "standby",
            "read.get_standby",
            "call",
            "read.get_call",
            "clip_launch",
            "read.get_clips",
            "player_click",
            "read.get_players_clicks",
            "read.get_setlists",
            "read.get_event_report",
            "read.get_setlist_changes",
            "read.get_setlist",
            "read.get_library",
            "read.get_set_performance",
            "read.get_followed_song",
        ],
    },
    Set {
        name: "listen",
        about: "Rendering and measuring sound, jobs",
        ops: &["listen", "analysis", "jobs", "render_ahead", "project_export"],
    },
    Set {
        name: "session",
        about: "The session, its people, files and history",
        ops: &[
            "session",
            "sync",
            "connection",
            "project_file",
            "project_file_read",
            "package",
            "read.get_needs",
            "project_history",
            "project_history_read",
            "script_state",
            "clip_grid",
            "history",
            "watch",
            "preview",
            "room",
            "account",
        ],
    },
    Set {
        name: "window",
        about: "Attached windows, docks, arrangement and commands",
        ops: &["studio", "workspace", "dock", "windows", "arrangement", "command"],
    },
    Set {
        name: "workflow",
        about: "Jobs done step by step, each step checked before the next: mixing a kit, comping takes. Lists them, begins one, says where a run is",
        ops: &["workflow"],
    },
    Set {
        name: "devices",
        about: "Audio, keys, surfaces, plug-ins, streaming and video",
        ops: &[
            "audio_output",
            "key_bindings",
            "macros",
            "control_surface",
            "plugin_host",
            "streaming",
            "video_item",
            "video_capture",
        ],
    },
];

/// Modules an app adds beside the action table, which sets may name: the
/// engine binary's `engine.open`, `engine.import`, `engine.status`; the
/// running app's `studio.windows`, `studio.use_window`, `studio.look`.
pub const APP_MODULES: &[&str] = &[
    "engine",
    "studio",
    "studio.windows",
    "studio.look",
    "studio.use_song",
    "lighting",
    "lighting.setlist",
    "signal",
    "song_notes",
    "workflow",
];

/// The set made of every module no set in [`SETS`] names: a contract added
/// by another feature is a tool set's at once, before anyone files it.
pub const MORE: &str = "more";

/// The modules of `ops` no set in [`SETS`] names (`read`, whose reads the
/// sets name one by one, aside).
pub fn unsorted(ops: &[architect_surface::Op]) -> Vec<String> {
    architect_surface::modules(ops)
        .into_iter()
        .filter(|module| *module != "read")
        .filter(|module| {
            let named = |name: &&str| *name == *module || name.rsplit_once('.').is_some_and(|(of, _)| of == *module);
            !SETS
                .iter()
                .filter(|set| !matches!(set.name, "core" | "ignition"))
                .any(|set| set.ops.iter().any(named))
        })
        .map(str::to_owned)
        .collect()
}

/// The sets a session starts with.
pub const DEFAULT_SETS: &[&str] = &["core"];

/// What became of an old Studio MCP tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Parity {
    /// A generic tool of the same name.
    Generic,
    /// These actions do it now (the first, alone, is the old name's alias).
    Carried(&'static [&'static str]),
    /// Not carried, and why.
    NotCarried(&'static str),
}

/// Every tool old Studio's MCP had (`reference/6985ad98f/mcp-tools.json`:
/// the 39 of the stdio bridge and the 5 of the engine), and what it is now.
pub const PARITY: &[(&str, Parity)] = &[
    ("actions", Parity::Generic),
    ("describe", Parity::Generic),
    ("run", Parity::Generic),
    ("batch", Parity::Generic),
    ("watch", Parity::Generic),
    ("script", Parity::Generic),
    ("changes", Parity::Carried(&["watch.changes_since"])),
    ("engine_status", Parity::Carried(&["read.get_transport", "read.get_audio_health"])),
    ("session_open", Parity::Carried(&["project_file.open_session"])),
    ("session_tree", Parity::Carried(&["read.get_project"])),
    ("sections", Parity::Carried(&["read.get_chart", "read.get_chart_at"])),
    ("mix_state", Parity::Carried(&["read.get_project", "effects_read.list_chains"])),
    (
        "track_set",
        Parity::Carried(&[
            "mixer.set_volume",
            "mixer.set_pan",
            "mixer.set_mute",
            "mixer.set_solo",
            "track.rename_track",
        ]),
    ),
    (
        "fx_params",
        Parity::Carried(&["plugin_query.list_effect_parameters", "plugin_query.describe_effect"]),
    ),
    ("fx_set", Parity::Carried(&["effects.set_block_parameter"])),
    ("mix_snapshot", Parity::Carried(&["mix_snapshot.take_snapshot"])),
    ("mix_restore", Parity::Carried(&["mix_snapshot.recall_snapshot"])),
    (
        "mix_diff",
        Parity::Carried(&["mix_read.compare_mixes", "mix_snapshot.compare_snapshot"]),
    ),
    (
        "signal_block",
        Parity::Carried(&["effects_read.get_block", "effects_read.get_chain"]),
    ),
    (
        "signal_block_set",
        Parity::Carried(&["effects.set_block_parameter", "effects.bypass_block"]),
    ),
    ("signal_run", Parity::Carried(&["effects.add_block", "effects.replace_chain"])),
    ("listen", Parity::Carried(&["listen.listen"])),
    ("listen_hits", Parity::Carried(&["listen.listen_hits"])),
    ("listen_align", Parity::Carried(&["listen.align_mics"])),
    ("listen_render", Parity::Carried(&["listen.render_mix"])),
    ("listen_cache", Parity::Carried(&["listen.read_listen_cache"])),
    ("mix_measure", Parity::Carried(&["listen.measure_mix"])),
    ("block_measure", Parity::Carried(&["effects_read.get_block_analysis"])),
    ("hits_list", Parity::Carried(&["edit_read.events"])),
    ("drums_fundamental", Parity::Carried(&["edit_read.fundamental"])),
    ("job", Parity::Carried(&["jobs.list_jobs"])),
    ("jobs", Parity::Carried(&["jobs.list_jobs"])),
    ("job_cancel", Parity::Carried(&["jobs.cancel_job"])),
    ("hits_mark", Parity::Carried(&["edit.mark_kinds"])),
    ("listen_ab", Parity::Carried(&["listen.compare"])),
    (
        "balance",
        Parity::NotCarried("the automatic balance is the mixer plan's (#924); listen.measure_mix and mixer.set_volume are the steps"),
    ),
    (
        "drums_level",
        Parity::NotCarried("leveling with a target is the mixer plan's (#924); nothing drum-specific is carried in editing code"),
    ),
    (
        "more",
        Parity::NotCarried("answers aren't paged: a read answers whole (queries that page are #1007)"),
    ),
    (
        "session_mode",
        Parity::NotCarried(
            "a screenset is a window's own (workspace.recall_screenset): an agent reaches it only with a window attached, by that name",
        ),
    ),
];

/// The old names kept as tools (in the set `aliases`): each old tool carried
/// by one action, named as it was.
pub fn aliases() -> Vec<Alias> {
    PARITY
        .iter()
        .filter_map(|(old, parity)| match parity {
            Parity::Carried([op, ..]) => Some(Alias {
                name: (*old).to_owned(),
                op: (*op).to_owned(),
                args: json!({}),
            }),
            _ => None,
        })
        .collect()
}

/// The prompts: workflows in words, with their arguments.
pub fn prompts() -> Vec<Prompt> {
    vec![
        Prompt {
            name: "explain-refusal".into(),
            description: "Explain a refusal and the next step to take.".into(),
            arguments: vec![("refusal".into(), "The refusal as Studio answered it (its JSON).".into(), true)],
            text: "Studio refused a call with this:\n\n{{refusal}}\n\nSay in one sentence why, read what its `see` names (with `run`), and propose the corrected call.".into(),
        },
        Prompt {
            name: "light-a-song".into(),
            description: "Make the lighting for the open song from its sections.".into(),
            arguments: vec![("palette".into(), "Colours to use, in order (names or hex).".into(), false)],
            text: "Read the song's sections (read.get_chart) and the show (read.get_project's show). For each section, add a lighting item in the lighting track in the palette's colours {{palette}}, as one batch. Then read the DMX output's status (dmx_output_read.output_status).".into(),
        },
    ]
}

/// What a client is told when it connects.
pub const INSTRUCTIONS: &str = "Studio, a DAW. Everything it can do is a named action (`contract.action`, e.g. `mixer.set_volume`). \
Search them with `actions`, read one with `describe`, call any with `run`, and several as one undo step with `batch`. \
`run` `preview.preview_actions` first to ask what some calls would change and destroy, or why they'd be refused, without doing them. \
Tool sets (`tools`) offer actions as tools of their own: `core` now, and mix, edit, midi, comp, chart, lighting, setlist, listen, session, window, devices, all. \
A refusal is structured: `class` (what kind of no), `retry` (whether trying again can work), `detail` (the contract's own error), and `see` (what to read before trying again). \
Reads are resources too (studio://read.get_project). `script` runs Luau against the same actions, one undo step a run.";

/// What an Ignition agent is told when it connects: what it can do, and
/// the workflow (docs/ignition/mcp.md).
pub const IGNITION_INSTRUCTIONS: &str = "Ignition, the lights app: each song's light show, played against the song's timeline. \
Everything is a named action (`contract.action`); `actions` searches them, `describe` gives one's schema, `run` calls any, `batch` makes several one undo step, `script` runs Luau as one. \
Offered now: `ignition` (songs, transport, undo, save) and `lighting` (programming); `tools` adds `lighting_rig` (fixtures, safety, DMX outputs, the cue list by hand: big), `setlist`, `transport`, `session`. \
Workflow for a song: \
1. `lighting_setlist` lists the set's songs, which are lit and by which show; `studio_use_song {song: \"<title>\"}` points every later call at that song, open or not (none: the open one), leaving what plays alone. \
2. Read it: `lighting_song` (sections in bars, beats and seconds; tempo), `lighting_show_of_song` (what plays per section), `lighting_rig` (groups and focus points), `lighting_palettes` (colours, positions, beams, effects, schemes). \
3. Program it: `lighting_change` changes what plays over a section (colour, level, position, effects) on clips already there; `lighting_place` adds a clip (a look of palettes, a library effect, a desk press) on a lane of a lighting item (`lighting_shows` names the items and lanes; `lighting_start_show` and `lighting_add_lane` make them). Effects are Luau (`effect_library_list_effect_files`, `effect_library_create_effect_file`); colours are palettes and schemes (`palette_add_palette`, `lighting_set_scheme`); the Console's busk looks (energy steps × focus, each cell what the desk's columns select) are `lighting_busk_looks` and `lighting_busk_look`, everything by name. Name groups and roles, never fixture numbers. \
4. Check it with no rig: `lighting_check` (dark spans, flashing, unlit sections, colours not as pressed) after every change, `lighting_picture` (the stage from above at a bar, as a picture). \
5. `project_file_save_session` writes the song (its show sidecar `Ignition/<show>.ignition` included); `history_undo` takes a step back. \
The library's looks, presets and effects: docs/ignition/REFERENCE.md; the guide agents follow: docs/ignition/README.md. A refusal says `class`, `detail` and `see` (what to read first).";

/// One app's server: its name, its resources' scheme, the sets it offers
/// (beside `all`) and starts with, what a client is told, and its prompts.
pub struct Profile {
    pub name: &'static str,
    pub scheme: &'static str,
    /// The sets of [`SETS`] it offers; none: every one.
    pub offers: Option<&'static [&'static str]>,
    /// Whether the `more` set (contracts no set names yet) is offered.
    pub more: bool,
    pub default_sets: &'static [&'static str],
    pub instructions: &'static str,
    pub prompts: fn() -> Vec<Prompt>,
}

/// Studio: every set, `core` first.
pub const STUDIO: Profile = Profile {
    name: "Studio",
    scheme: "studio",
    offers: None,
    more: true,
    default_sets: DEFAULT_SETS,
    instructions: INSTRUCTIONS,
    prompts,
};

/// Ignition: the lights alone. Its own sets and the lighting ones; never a
/// window's, the mixer's, editing's, MIDI's, comping's or the chart's.
pub const IGNITION: Profile = Profile {
    name: "Ignition",
    scheme: "ignition",
    offers: Some(&[
        "ignition",
        "lighting",
        "lighting_rig",
        "setlist",
        "transport",
        "session",
        "workflow",
    ]),
    more: false,
    // `lighting_rig` is offered, not started with: with `lighting` its
    // schemas pass what a client holds (the_ignition_tool_list_…).
    default_sets: &["ignition", "lighting"],
    instructions: IGNITION_INSTRUCTIONS,
    prompts: ignition_prompts,
};

/// The prompts for Ignition's jobs: program a song, make an effect, make a
/// look, make a look for the busk, update a pre-programmed song.
pub fn ignition_prompts() -> Vec<Prompt> {
    let song = || {
        (
            "song".to_owned(),
            "The song's title in the setlist (lighting_setlist lists them).".to_owned(),
            true,
        )
    };
    vec![
        Prompt {
            name: "program-a-song".into(),
            description: "Program a song's light show from its sections, then check it and save.".into(),
            arguments: vec![song(), ("brief".into(), "What it should feel like, section by section (optional).".into(), false)],
            text: "Program the light show for {{song}}. Brief: {{brief}}\n\n\
1. studio_use_song {song: \"{{song}}\"}. Read lighting_song (sections), lighting_show_of_song (what plays now), lighting_rig (groups, focus points), lighting_palettes (colours, positions, effects, schemes).\n\
2. Decide per section: its energy, who is seen, its colour (a scheme slot or palette), and the effect riding on it (docs/ignition/workflow.md: intros grow, verses hold back, choruses open up, the last chorus is the biggest).\n\
3. No lighting item yet (lighting_shows is empty): lighting_start_show with a lane per group you'll light. Then lighting_place with `placements` (one undo step): a `look` {colour, level, position} per section and lane, `effect` clips where something moves. Where clips are there, lighting_change {at: {section, nth}, track, colour, level, effects} changes them.\n\
4. lighting_check: fix every finding (or lighting_declare one that is meant), and look at lighting_picture {bar} for the first bar of each kind of section.\n\
5. project_file_save_session. Report per section what plays now.".into(),
        },
        Prompt {
            name: "make-an-effect".into(),
            description: "Write a Luau lighting effect, load it, and use it in a song.".into(),
            arguments: vec![("idea".into(), "What the effect does, in words.".into(), true), ("song".into(), "A song to try it in (optional).".into(), false)],
            text: "Make a lighting effect: {{idea}}.\n\n\
1. effect_library_list_effect_files: is there one already (by tags)? Read one close to it with effect_library_read_effect_file to see the format (its `kind`, `weight`, `tags`, `about`, and the function of the clock, the fixture's places f.side, f.height, f.rank, never group names or metres).\n\
2. effect_library_create_effect_file {name, source}, named by what it does (not by the song); refused if it doesn't load: read the error, fix it and try again (effect_library_update_effect_file for a new version).\n\
3. In {{song}} (studio_use_song), place it on a section with lighting_place {item, lane, at, effect: {effect: <name>, bars, params}} and run lighting_check and lighting_picture over that section to see it play.\n\
4. It belongs in the factory library when every show could use it (docs/ignition/README.md, \"Promoting an item\"): say so.".into(),
        },
        Prompt {
            name: "make-a-look".into(),
            description: "Make a look: a colour palette or scheme, and a look of palettes over a section.".into(),
            arguments: vec![("look".into(), "The look, in words (colours, level, where it points).".into(), true), song()],
            text: "Make this look for {{song}}: {{look}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}; lighting_palettes lists the palettes and schemes there are. Colours are the profile's colour names.\n\
2. A colour the song lacks: palette_add_palette (describe it first for its schema). A set of role colours: lighting_set_scheme {name, slots: {Primary, Secondary, Tertiary, Accent}}.\n\
3. Use it: lighting_change {at: {section}, track, colour, level, position} over the section's clips, or lighting_place with a `look` {colour, level, position, effects}. A look to busk live on the Console: the make-a-busk-look prompt.\n\
4. lighting_check and lighting_picture at the section's first bar; project_file_save_session.".into(),
        },
        Prompt {
            name: "make-a-busk-look".into(),
            description: "Make or change a look for live busking on the Console: its energy steps and, per step and focus, what the desk selects.".into(),
            arguments: vec![("look".into(), "The look, in words: its name, how it grows from its calmest step to its peak, who is seen.".into(), true), song()],
            text: "Make this busk look for {{song}}: {{look}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. lighting_busk_looks: the desk's energy levels and the looks there are (the Console lists them in this order; a library look appears once it's played). lighting_rig: the groups. lighting_palettes {group: \"<group>\"}: that group's desk columns (name, family: intensity, colour, position, beam, fx) and their entries by name. No desk (lighting_palettes says 0 columns): lighting_desk_from_rig.\n\
2. lighting_busk_look {look: \"<name>\", steps: [{name, at}]} (optional: calmest first, the first at about 0.2, the peak at 1; none: the desk's levels).\n\
3. Record its cells, as many as one call takes: lighting_busk_look {look, cells: [{step: \"<step>\", focus: \"all\" | \"lead\" | \"ambient\" | \"silhouette\" | \"dark\", columns: [{column: \"<column name>\", entries: [\"<entry>\"], level: 0-1}]}]}. Record the calmest and the peak step at `all` at least (between them the fader tweens; a cell not recorded plays the nearest step), and `lead` where the lead singer should stand out. Front light follows focus: none at silhouette or dark. `fx: [{kind: \"hit\", include: [tags], exclude: [tags]}]` changes which live hits it picks.\n\
4. Arrange: `index` moves it among the looks, `rename` renames it; `clear` [{step, focus}] and `remove: true` take back. A refusal names what the desk has. history_undo takes one call back.\n\
5. lighting_busk_looks to read it back, then project_file_save_session: it shows on the Console's Looks page of {{song}}. Report its steps and cells.".into(),
        },
        Prompt {
            name: "update-a-song".into(),
            description: "Change a pre-programmed song's show (a section's look, colour or effects), check it, save it.".into(),
            arguments: vec![song(), ("change".into(), "What to change, in words (e.g. the second chorus in deep blue).".into(), true)],
            text: "In {{song}}, change: {{change}}.\n\n\
1. lighting_setlist: the song and the show it plays. studio_use_song {song: \"{{song}}\"}.\n\
2. lighting_show_of_song: per section, each lane's clip and what it plays. Find the rows to change (section and nth, track or target).\n\
3. lighting_change {at: {section, nth}, track, colour | level | position | effects | add_effects | remove_effects}: it answers each clip changed with what it was. Wrong? history_undo.\n\
4. lighting_check over the section (from, to in seconds) and lighting_picture at its first bar; read lighting_show_of_song again to confirm.\n\
5. project_file_save_session (it writes the show's sidecar). Report what changed.".into(),
        },
        prompts().into_iter().find(|prompt| prompt.name == "explain-refusal").expect("Studio's prompts explain a refusal"),
    ]
}

/// A prompt for each workflow that can be begun with the sets `offered`, made
/// from its folder.
fn workflow_prompts(offered: &dyn Fn(&str) -> bool) -> Vec<Prompt> {
    let can = |workflow: &&workflows::Workflow| {
        workflow.waits_on.is_empty() && offered("workflow") && workflow.sets.iter().all(|set| offered(set))
    };
    workflows::shipped()
        .iter()
        .filter(can)
        .map(|workflow| Prompt {
            name: workflow.name.clone(),
            description: workflow.says.clone(),
            arguments: workflow
                .args
                .iter()
                .map(|arg| (arg.name.clone(), arg.says.clone(), arg.default.is_none()))
                .collect(),
            text: workflows::words::prompt(workflow),
        })
        .collect()
}

/// Studio's server over `surface` (and `scripts` for the `script` tool).
pub fn server(surface: Arc<dyn Surface>, scripts: Option<Arc<dyn Scripts>>) -> Server {
    server_as(&STUDIO, surface, scripts)
}

/// `profile`'s server over `surface` (and `scripts` for the `script` tool).
pub fn server_as(profile: &Profile, surface: Arc<dyn Surface>, scripts: Option<Arc<dyn Scripts>>) -> Server {
    // Studio offers every set but another app's own (`signal*`: Signal's; `multitrack`, `songs`: Session's), which `tools` would list and its size grow by.
    let offered = |name: &str| {
        profile.offers.map_or(
            !(name.starts_with("signal") || matches!(name, "multitrack" | "drums" | "songs")),
            |offers| offers.contains(&name),
        )
    };
    let mut sets: Vec<ToolSet> = SETS
        .iter()
        .filter(|set| offered(set.name))
        .map(|set| ToolSet::new(set.name, set.about, set.ops.iter().copied()))
        .collect();
    // A server over `devices::Targeted` offers its device ops from the start.
    devices::offer(&mut sets, profile.default_sets, &*surface);
    let more = unsorted(surface.ops());
    if profile.more && !more.is_empty() {
        sets.push(ToolSet::new(
            MORE,
            "Every module no other set names yet (a contract new since the sets were written)",
            more,
        ));
    }
    let surface = Arc::new(listing::Listing::new(surface));
    let server = Server::new(profile.name, env!("CARGO_PKG_VERSION"), surface)
        .with_scheme(profile.scheme)
        .with_sets(sets)
        .with_default_sets(profile.default_sets.iter().copied())
        .with_aliases(if profile.offers.is_none() { aliases() } else { Vec::new() })
        .with_prompts((profile.prompts)().into_iter().chain(workflow_prompts(&offered)).collect())
        .with_instructions(profile.instructions);
    match scripts {
        Some(scripts) => server.with_scripts(scripts),
        None => server,
    }
}

mod listing;
mod session_app;
pub use session_app::{INSTRUCTIONS as SESSION_INSTRUCTIONS, SESSION, prompts as session_prompts};

#[cfg(test)]
mod devices_tests;
#[cfg(test)]
mod signal_tests;
#[cfg(test)]
mod tests;
