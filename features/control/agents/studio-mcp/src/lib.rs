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

use std::sync::Arc;

use architect_mcp::{Alias, Prompt, Scripts, ToolSet};
pub use architect_mcp::{HttpReply, HttpRequest, Server, Session};
use architect_surface::Surface;
use serde_json::json;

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
        ],
    },
    Set {
        name: "edit",
        about: "Tracks, items, tempo, markers and computed edits",
        ops: &[
            "track",
            "item",
            "audio_item",
            "tempo",
            "marker",
            "track_marks",
            "points_of_interest",
            "editing",
            "edit",
            "edit_read",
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
        ops: &["midi_item", "midi_selection", "midi_device"],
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
        name: "chart",
        about: "The song's chart and key",
        ops: &["chart", "song_chart", "song_key", "read.get_chart", "read.get_chart_at"],
    },
    Set {
        name: "lighting",
        about: "Programming a light show: the song, rig, palettes and what's programmed in one read each (lighting.*), placing looks and effects over sections, the offline check and the stage picture; fixtures, the patch, palettes and schemes, lighting items, the cue list by hand, safety, DMX output and what was sent, and the effect library (effect_library.*: Luau effects and MAtricks presets)",
        ops: &[
            "lighting",
            "palette",
            "desk",
            "playback",
            "playback_read",
            "lighting_item",
            "lighting_item_read",
            "desk_convert",
            "patch_import",
            "show_import",
            "setlist_lighting",
            "lighting_declared",
            "patch",
            "lights_read",
            "effect_library",
        ],
    },
    Set {
        name: "lighting_rig",
        about: "The rig and the show by hand, beyond programming a song: fixture types, safety rules, DMX outputs, the cue list by hand and the programmer (big schemas: asked for apart from `lighting`)",
        ops: &["fixture", "show", "light_safety", "hand", "dmx_output", "dmx_output_read"],
    },
    Set {
        name: "setlist",
        about: "Songs, setlists and performing a set",
        ops: &[
            "setlist",
            "library",
            "perform",
            "set_playback",
            "read.get_setlists",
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
            "project_history",
            "project_history_read",
            "history",
            "watch",
            "room",
            "account",
        ],
    },
    Set {
        name: "window",
        about: "The window's own: its workspace, docks, windows and arrangement view (only with a window attached)",
        ops: &["studio", "workspace", "dock", "windows", "arrangement"],
    },
    Set {
        name: "devices",
        about: "Audio output, key bindings, control surfaces, plug-ins, streaming, video capture",
        ops: &[
            "audio_output",
            "key_bindings",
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
pub const APP_MODULES: &[&str] = &["engine", "studio", "studio.windows", "studio.look", "lighting"];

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
            !SETS.iter().filter(|set| set.name != "core").any(|set| set.ops.iter().any(named))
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
    ("fx_params", Parity::Carried(&["plugin_query.list_effect_parameters"])),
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
    (
        "listen_ab",
        Parity::NotCarried(
            "comparing two renders by ear waits on #1049 (listen.compare); listen.render_mix twice and mix_read.compare_mixes cover the numbers",
        ),
    ),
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
            name: "mix-a-kit".into(),
            description: "Balance a drum kit step by step, measuring as you go.".into(),
            arguments: vec![("bus".into(), "The drum bus's track name.".into(), true)],
            text: "In the open session, find the tracks under {{bus}} (read.get_project). Measure the kit (listen.measure_mix), then set each close mic's volume (mixer.set_volume) so the kick and snare lead, as one batch with the label \"Mix: kit\". Measure again and report the change.".into(),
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
Tool sets (`tools`) offer actions as tools of their own: `core` now, and mix, edit, midi, comp, chart, lighting, setlist, listen, session, window, devices, all. \
A refusal is structured: `class`, `detail` (the contract's own error), and `see` (what to read before trying again). \
Reads are resources too (studio://read.get_project). `script` runs Luau against the same actions, one undo step a run.";

/// Studio's server over `surface` (and `scripts` for the `script` tool).
pub fn server(surface: Arc<dyn Surface>, scripts: Option<Arc<dyn Scripts>>) -> Server {
    let mut sets: Vec<ToolSet> = SETS
        .iter()
        .map(|set| ToolSet::new(set.name, set.about, set.ops.iter().copied()))
        .collect();
    let more = unsorted(surface.ops());
    if !more.is_empty() {
        sets.push(ToolSet::new(
            MORE,
            "Every module no other set names yet (a contract new since the sets were written)",
            more,
        ));
    }
    let server = Server::new("Studio", env!("CARGO_PKG_VERSION"), surface)
        .with_scheme("studio")
        .with_sets(sets)
        .with_default_sets(DEFAULT_SETS.iter().copied())
        .with_aliases(aliases())
        .with_prompts(prompts())
        .with_instructions(INSTRUCTIONS);
    match scripts {
        Some(scripts) => server.with_scripts(scripts),
        None => server,
    }
}

#[cfg(test)]
mod tests;
