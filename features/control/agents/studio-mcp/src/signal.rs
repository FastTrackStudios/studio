//! Signal's profile (`signal mcp`, docs/signal/mcp.md): the rig as an agent
//! works it, over what the action table already holds for it: a track's
//! chain of blocks (`effects.*`, `effects_read.*`), its presets
//! (`presets.*`), the mix snapshots that are a song's scenes
//! (`mix_snapshot.*`), sends and outputs (`routing.*`) and the set's songs.
//! Its tool sets are in [`crate::SETS`] (`signal`, `signal_chain`).
//!
//! Never offered: the lights, the mixer's faders, editing, MIDI, comping,
//! the chart's and the window's sets. `run` still reaches any action by name.

use architect_mcp::Prompt;

use crate::Profile;

/// What a Signal agent is told when it connects (docs/signal/mcp.md).
pub const SIGNAL_INSTRUCTIONS: &str = "Signal, the rig app: a song's signal chains (a chain per track: layers of blocks), their presets, the scenes a song moves between, and where each chain's sound goes. \
Everything is a named action (`contract.action`); `actions` searches them, `describe` gives one's schema, `run` calls any, `batch` makes several one undo step. \
Offered now: `signal` (chain reads, the common edits of a block, presets, scenes, a send's level, set and song, undo, save); `tools` adds `signal_chain` (replacing a chain or a block whole, macros, moving blocks between chains), `signal_layers` (layers, modules, phases), `signal_routing` (sends and outputs), `signal_automation`, `setlist`, `transport`, `session`, `listen` (measuring). \
A chain belongs to an owner: `{track: <id>}`, `master`, `{input: <id>}`, `{item: <id>}` or `monitoring`; read.get_project lists the tracks. A plain chain is one layer, `Main`. A block's id is a decimal number text (`\"9001\"`), chosen by you and unused in the project (effects_read_list_chains shows the ones in use). A block's kind is `{signal: \"<name>\"}`, one of Signal's own (reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler), or `{plugin: {format, id, name}}` for a third-party plug-in. \
Workflow: \
1. `studio_use_song {song: \"<title>\"}` points every later call at a song, open or not (none: the open one); read_get_setlist lists the set's songs. \
2. Read the rig: effects_read_list_chains (every chain), effects_read_get_chain / effects_read_get_block (one). \
3. Build it (effects_replace_chain puts a whole chain at once): effects_add_block, effects_set_block_parameter (a plain value in the parameter's own units), effects_set_block_wet, effects_bypass_block (macros, replacing a block whole and renaming: `signal_chain`; layers and modules: `signal_layers`). Presets: presets_save_chain_preset / presets_load_chain_preset (and block ones; module and layer ones in `signal_chain`). Scenes: mix_snapshot_take_snapshot {id (a number), name}, mix_snapshot_recall_snapshot {id}. Sends and outputs: routing_set_send_level, the rest in `signal_routing`. \
4. Check it: a refusal is not the only error to look for. A block whose kind isn't one of Signal's own, or a parameter its processor doesn't have, is taken without a refusal: read the chains back (the check-a-rig prompt). \
5. `project_file_save_session` writes the song; `history_undo` takes a step back. \
A refusal says `class`, `detail` and `see` (what to read before trying again).";

/// Signal: the rig alone. Its own sets, plus the set's, transport, session
/// and measuring ones when asked for; never the lights, the mixer's faders,
/// editing's, MIDI's, comping's, the chart's or a window's.
pub const SIGNAL: Profile = Profile {
    name: "Signal",
    scheme: "signal",
    offers: Some(&[
        "signal",
        "signal_chain",
        "signal_layers",
        "signal_routing",
        "signal_automation",
        "setlist",
        "transport",
        "session",
        "listen",
    ]),
    more: false,
    default_sets: &["signal"],
    instructions: SIGNAL_INSTRUCTIONS,
    prompts: signal_prompts,
};

/// The prompts for Signal's jobs: build a rig, make a preset, program a
/// song's changes, check a rig.
pub fn signal_prompts() -> Vec<Prompt> {
    let song = || {
        (
            "song".to_owned(),
            "The song's title in the set (read_get_setlist lists them).".to_owned(),
            true,
        )
    };
    vec![
        Prompt {
            name: "build-a-rig".into(),
            description: "Build a signal chain on a track of a song from a description, read it back, save.".into(),
            arguments: vec![song(), ("track".into(), "The track's name or id (read_get_project lists them).".into(), true), ("rig".into(), "The sound, in words: the blocks in order and what each does.".into(), true)],
            text: "In {{song}}, build this rig on the track {{track}}: {{rig}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. read_get_project: the track's id. effects_read_list_chains: the chains there are and the block ids in use (a block's id is a decimal number text no other block uses).\n\
2. One effects_add_block per block, in order, as a batch: {owner: {track: <id>}, layer: \"Main\", block: {id: \"<number>\", kind: {signal: \"<name>\"}, name: \"<what it's for>\"}}. Signal's own kinds: reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler. Never invent one: a kind that doesn't exist is taken without a refusal and then plays nothing.\n\
3. effects_set_block_parameter {owner, layer, block, parameter, value} for each setting (plain values in the parameter's own units); effects_set_block_wet and effects_bypass_block as it needs. A knob that moves several settings together, or replacing a block whole: `tools {sets: [\"signal_chain\"]}` first, then effects_add_macro, effects_assign_macro, effects_set_macro.\n\
4. effects_read_get_chain {owner} to read it back: every block there, in order, with its values. Fix what isn't as asked (effects_move_block, effects_remove_block, history_undo).\n\
5. project_file_save_session. Report the chain, block by block.".into(),
        },
        Prompt {
            name: "make-a-preset".into(),
            description: "Save a track's chain (or one block of it) as a preset, and put it on another track.".into(),
            arguments: vec![song(), ("from".into(), "The track whose chain is the preset (name or id).".into(), true), ("name".into(), "The preset's name.".into(), true), ("onto".into(), "A track to put it on (optional).".into(), false)],
            text: "In {{song}}, save the chain of {{from}} as a preset named {{name}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. effects_read_get_chain {owner: {track: <id>}}: it is the chain you mean, and has no block you wouldn't want in a preset.\n\
2. presets_save_chain_preset {owner, id: \"<a short unique text>\", name: \"{{name}}\"}. It answers every preset there is. One block alone: presets_save_block_preset {owner, layer, block, id, name}; a layer or module (`tools {sets: [\"signal_chain\"]}`): presets_save_layer_preset, presets_save_module_preset.\n\
3. Onto another track ({{onto}}): presets_load_chain_preset {owner: {track: <id>}, id} answers the preset's chain and, today, puts it nowhere: put it there with effects_replace_chain {owner: {track: <id>}, chain: <the answer>}, then effects_read_get_chain to see it there. The preset's block ids are the first chain's too, and a block's id is the project's alone: give each block of the copy a number of its own (rewrite `id` in the chain you pass) so effects_add_block and the reads don't meet two.\n\
4. presets_rename_preset {id, name} renames, presets_delete_preset {id} takes one away. Save with project_file_save_session. Report the preset's id, name and blocks.".into(),
        },
        Prompt {
            name: "program-song-changes".into(),
            description: "Make the scenes a song moves between (a snapshot of the chains' settings per section) and say which plays where.".into(),
            arguments: vec![song(), ("changes".into(), "What changes, section by section, in words (e.g. the chorus opens the reverb and the drive).".into(), true)],
            text: "Program {{song}}'s changes: {{changes}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. read_get_chart (and read_get_project's marks.regions): the sections, in order, with their times. effects_read_list_chains: the chains and settings it starts from.\n\
2. Per section, in order: set the chains as that section wants them (effects_set_block_parameter, effects_bypass_block, effects_set_block_wet, routing_set_send_level), then mix_snapshot_take_snapshot {id: <a number>, name: \"<section name>\"}. A scene is the settings of every chain and send at the time it is taken. Take the first scene before changing anything, so the song's own sound is one too.\n\
3. Read each scene back: mix_snapshot_recall_snapshot {id}, then effects_read_get_block of what you changed. mix_snapshot_update_snapshot keeps a scene's settings as they now stand; mix_snapshot_rename_snapshot and mix_snapshot_move_snapshot order them.\n\
4. A change that must happen at a bar, not by a press, is automation of the parameter (`tools {sets: [\"signal_chain\"]}`, then the automation actions). Say which scene belongs to which section and where the song's own sound is: the sections' names are the scenes' names.\n\
5. project_file_save_session. Report the scenes, in order, with what each changes.".into(),
        },
        Prompt {
            name: "check-a-rig".into(),
            description: "Check a song's rig: kinds and parameters that don't exist, plug-ins that aren't there, blocks off, routing and levels.".into(),
            arguments: vec![song()],
            text: "Check the rig of {{song}} and report what is wrong, without changing anything.\n\n\
1. studio_use_song {song: \"{{song}}\"}. effects_read_list_chains: every chain, every block.\n\
2. Per block: a `signal` kind that isn't one of Signal's own (reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler) plays nothing; a `plugin` block names a plug-in this machine may not have (an `unloaded` one is already off); a block with `bypass` true or `wet` 0 is silent; two blocks of one kind in a row on a chain are usually a mistake; an `asset` (a capture, an IR) must be a file that is there. A parameter in `params` that the processor doesn't have is taken without a refusal and does nothing: compare with effects_read_get_block of a fresh block of the same kind.\n\
3. Routing: read_get_project's sends (each track's sends to tracks and to hardware outputs) and, with `tools {sets: [\"signal_routing\"]}`, the routing actions for what can be changed. A chain's tracks must reach the master or an output: follow each send to it, and say any that ends nowhere, goes round (a send that feeds back is refused) or is muted.\n\
4. Levels: effects_read_get_block_analysis for a block that has one; with `tools {sets: [\"listen\"]}`, listen_measure_mix over a section (peak and loudness per track). A chain's gain stage after its last block, a limiter that is bypassed, a send above 1.\n\
5. Report per chain: what is fine, what is wrong and the call that fixes it (do not make it).".into(),
        },
        crate::prompts().into_iter().find(|prompt| prompt.name == "explain-refusal").expect("Studio's prompts explain a refusal"),
    ]
}
