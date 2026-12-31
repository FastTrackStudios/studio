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
pub const SIGNAL_INSTRUCTIONS: &str = "Signal, the rig app: the rigs on a song's tracks (stacks of patches), the patch changes that switch them at sections and bars as the song plays, each patch's chain of blocks, presets, scenes, and the notes kept for the song. \
Everything is a named action (`contract.action`); `actions` searches them, `describe` gives one's schema, `run` calls any, `batch` makes several one undo step. \
Offered now: `signal` (the lens, chain reads and a block's common edits, presets, scenes, notes, playing, undo, save); attached to Signal's open window instead, `signal_live` (its set, sections, patches and rig, live). `tools` adds `signal_chain` (replacing a chain or a block whole, macros, moving blocks between chains), `signal_layers` (layers, modules, phases), `signal_routing` (sends and outputs), `signal_automation`, `setlist`, `transport`, `session`, `listen` (measuring). \
Workflow for a song: \
1. `studio_use_song {song: \"<title>\"}` points every later call at a song, open or not (none: the open one, which is the one the transport plays); read_get_setlist lists the set's songs. \
2. `signal_song`: the sections in bars, beats and seconds, where the song is, and for each rig the patch playing now, the patch next and what each section opens on; `signal_rigs`: the rigs, their stacks, patches and blocks. No rig yet: `signal_set_rig {name, stacks: [{name, patches: [{name, blocks: [{kind}]}]}]}` makes a live instrument track with one. \
3. Program it: `signal_change {at: {section, nth}, sound}` (or `at: {bar, beat}`, `{seconds}`; `changes` for many as one undo step) makes the rig play that patch from there until the next change, by the patch's name; answers what was there. `signal_clear` takes one away. Name patches, never places. \
4. Check it: `signal_check` (sounds the rig lacks, changes off a bar line, two at one place, the chart's sections against the session's, what every section plays). \
5. `project_file_save_session` writes the song. Saved, the changes fire by themselves as Session's transport plays: `transport_seek` just before a section, `transport_play`, and `read_get_rigs` says the patch playing now (stop with `transport_stop`). \
Notes: `song_notes_write {text, at?}` saves a note for the song (anchored to a section or bar, or the song's own); `song_notes_read` reads them back. They are the shared song's: Session, Ignition and FastTrackStudio read the same. \
A block's id is a decimal number text, unique in the project; a block's kind is one of Signal's own (reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler; MIDI effects before an instrument: note-transpose, note-velocity, note-scale, note-chord, note-length, arpeggiator, note-repeat, note-echo, note-random, note-filter) or `{plugin: {format, id, name}}`. A kind or parameter that doesn't exist is taken without a refusal: read the chains back. \
A refusal says `class`, `detail` and `see` (what to read before trying again).";

/// Signal: the rig alone. Its own sets, plus the set's, transport, session
/// and measuring ones when asked for; never the lights, the mixer's faders,
/// editing's, MIDI's, comping's, the chart's or a window's.
pub const SIGNAL: Profile = Profile {
    name: "Signal",
    scheme: "signal",
    offers: Some(&[
        "signal",
        "signal_live",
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

/// The `kind` Signal's window gives its one window in a control socket's
/// `hello` (`signal_live::WINDOW_KIND`): the window serves `signal_live.*`,
/// a headless Signal a song's session.
pub const WINDOW_KIND: &str = "signal-window";

/// What an agent is told attached to Signal's window (docs/signal/mcp.md).
pub const SIGNAL_WINDOW_INSTRUCTIONS: &str = "Signal's window, live: the rig the owner plays through, the set open in it, where the set is (a song and a section, as the foot pedal steps them) and the cue sheet (each song's sections and the patch each plays). \
Offered now: `signal_live`. Every call acts on the running window at once: what you do is heard. \
1. Read first: `signal_live_get_state` (the set's songs with their numbers, where the set is, the rig loaded or not, the patch playing); `signal_live_get_profile` (the stacks and patches, by name and id); `signal_live_get_cues {song}` (a song's sections and patches). \
2. Move through the set: `signal_live_choose_song {song: <number | title>}` goes to its first section and plays its patch; `signal_live_step_section` (`back: true` to go back) is the pedal's step; `signal_live_go_to_section {song?, section: <number | name>, nth?}` jumps. \
3. Sound: `signal_live_play_patch {patch: <name | id>}` plays a patch now; `signal_live_load_rig` / `signal_live_unload_rig` are Load and Unload (unloading stops the sound: only when asked). \
4. Cues: `signal_live_edit_cues {song, edit}` changes one section (`set_patch`, `rename`, `add`, `delete`, `move`); `signal_live_set_song_cues {song, cues: [{section, patch, alternate?: {every, with}}]}` rewrites a song's whole (Signal's cues.json, the file before kept as a backup); a patch the profile lacks is refused. Sections are the song document's: a repeated name's second is `\"Tag (2)\"`. `alternate` (or the edit `alternate {section, every, with}`) makes patches take turns inside a section every `every` bars. \
5. Patch changes fire as the followed show plays into each section; a patch played by hand holds until the next change point. `signal_live_get_tempo` says the tempo synced delays play at and its source (the followed show, else the song's tempo map). `signal_live_get_changes {song}` lists them (section, bar, seconds, patch). `signal_live_auto_patches {on?, now?}` reads or turns them on and off (off: none fire; back on: nothing until the next change point, unless `now`). \
6. Macros (old Signal's bar: Gate, Pre-Comp, Pitch, Drive, Gain, Tone, Comp, Mod, Motion, Boost, Delay, Reverb, Space, Clarity, Width, Output): `signal_live_get_macros` (each one's value 0–1 and the block parameters it moves); `signal_live_set_live_macro {name, value: 0..1}` turns one as the bar does, heard and saved. \
A song's session (its tracks' rigs, patch changes on the timeline, presets) isn't the window's: `signal mcp --start` serves those from a headless Signal. A refusal says `class`, `detail` and `see` (what to read first).";

/// Signal attached to its window: the window's live tools alone at the start.
pub const SIGNAL_WINDOW: Profile = Profile {
    default_sets: &["signal_live"],
    instructions: SIGNAL_WINDOW_INSTRUCTIONS,
    prompts: window_prompts,
    ..SIGNAL
};

/// The profile to serve for an app `profile` names, attached to the app
/// whose control socket said `hello`: Signal's window has a profile of its
/// own ([`SIGNAL_WINDOW`]); everything else is served as named.
#[must_use]
pub fn attached(profile: &'static Profile, hello: &serde_json::Value) -> &'static Profile {
    let window = hello["windows"]
        .as_array()
        .is_some_and(|windows| windows.iter().any(|window| window["kind"] == WINDOW_KIND));
    if profile.name == SIGNAL.name && window {
        &SIGNAL_WINDOW
    } else {
        profile
    }
}

/// The prompts attached to the window: running the show, and setting a
/// song's cues.
pub fn window_prompts() -> Vec<Prompt> {
    let song = || {
        (
            "song".to_owned(),
            "The song's title or number in the set (signal_live_get_state lists them).".to_owned(),
            true,
        )
    };
    vec![
        Prompt {
            name: "run-the-show".into(),
            description: "Follow the set live in Signal's window: say where it is, go to a song or section, step on, play a patch.".into(),
            arguments: vec![("where".into(), "Where to go, in words (e.g. song 3, the second chorus).".into(), false)],
            text: "Drive Signal's window: {{where}}.\n\n\
1. signal_live_get_state: the set's songs, where it is now, whether the rig is loaded and what plays. No rig loaded and sound wanted: signal_live_load_rig.\n\
2. signal_live_choose_song {song} for a song's start; signal_live_go_to_section {song, section, nth} for a place in it; signal_live_step_section (back: true) to step as the pedal does.\n\
3. A sound the cues don't give: signal_live_play_patch {patch} (signal_live_get_profile names them).\n\
4. signal_live_get_state again, and report the song, the section and the patch playing.".into(),
        },
        Prompt {
            name: "set-song-cues".into(),
            description: "Write a song's cues: which patch each section plays, as the pedal steps through it.".into(),
            arguments: vec![song(), ("cues".into(), "What to change, in words: a section's patch, a section added, renamed, moved or taken out.".into(), true)],
            text: "Change the cues of {{song}}: {{cues}}.\n\n\
1. signal_live_get_profile: the patches there are, by name. signal_live_get_cues {song: \"{{song}}\"}: its sections now, numbered from 1.\n\
2. One change at a time: signal_live_edit_cues {song: \"{{song}}\", edit: {edit: \"set_patch\", section: 2, patch: \"<patch>\"}} (also `rename` {section, name}, `add` {at, section, patch}, `delete` {section}, `move` {section, to}). A song with none yet, or rewritten whole: signal_live_set_song_cues {song, cues: [{section: \"Intro\", patch: \"<patch>\"}, …]}. A patch the profile lacks is refused, naming those it has.\n\
3. signal_live_get_cues to read it back; signal_live_go_to_section {song, section: 1} to hear the first. Report the cues.".into(),
        },
        crate::prompts().into_iter().find(|prompt| prompt.name == "explain-refusal").expect("Studio's prompts explain a refusal"),
    ]
}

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
            description: "Build a rig for a song: stacks of patches, each a chain of blocks, on a live instrument track; then tune a patch's blocks, read it back, save.".into(),
            arguments: vec![song(), ("rig".into(), "The sounds, in words: each patch by name, its blocks in order and what each does.".into(), true)],
            text: "In {{song}}, build this rig: {{rig}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. signal_rigs: is there one already (signal_set_rig replaces a rig whole). read_get_project: the tracks.\n\
2. signal_set_rig {name, stacks: [{name: \"Clean\", patches: [{name: \"Clean\", blocks: [{kind: \"eq\"}, {kind: \"comp\", params: {…}}]}]}, …], opens_on: \"<patch>\"} makes a track for it (`track` puts it on one) and the rig on it. Signal's own kinds: reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler; MIDI effects before an instrument: note-transpose, note-velocity, note-scale, note-chord, note-length, arpeggiator, note-repeat, note-echo, note-random, note-filter. Never invent one: a kind that doesn't exist is taken without a refusal and then plays nothing. One patch for each sound the song needs, each its own name: changes ask for them by name.\n\
3. signal_rigs to read it back: every stack, patch and block. A single track's chain (not a rig) is built with effects_add_block {owner: {track: <id>}, layer: \"Main\", block: {id: \"<number>\", kind: {signal: \"<name>\"}}}, effects_set_block_parameter, effects_set_block_wet, effects_bypass_block.\n\
4. Then its changes: the program-song-changes prompt. project_file_save_session. Report the rig, patch by patch.".into(),
        },
        Prompt {
            name: "make-a-preset".into(),
            description: "Save a track's chain (or one block of it) as a preset, and put it on another track.".into(),
            arguments: vec![song(), ("from".into(), "The track whose chain is the preset (name or id).".into(), true), ("name".into(), "The preset's name.".into(), true), ("onto".into(), "A track to put it on (optional).".into(), false)],
            text: "In {{song}}, save the chain of {{from}} as a preset named {{name}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. effects_read_get_chain {owner: {track: <id>}}: it is the chain you mean, and has no block you wouldn't want in a preset.\n\
2. presets_save_chain_preset {owner, id: \"<a short unique text>\", name: \"{{name}}\"}. It answers every preset there is. One block alone: presets_save_block_preset {owner, layer, block, id, name}; a layer or module (`tools {sets: [\"signal_chain\"]}`): presets_save_layer_preset, presets_save_module_preset.\n\
3. Onto another track ({{onto}}): presets_load_chain_preset {owner: {track: <id>}, id} puts it there in place of the chain that track has, as one undo step, and answers it: its blocks have numbers of their own (a block's id is the project's alone), so read them from the answer.\n\
4. presets_rename_preset {id, name} renames, presets_delete_preset {id} takes one away. Save with project_file_save_session. Report the preset's id, name and blocks.".into(),
        },
        Prompt {
            name: "program-song-changes".into(),
            description: "Program a song's patch changes against its sections and bars, check them against the chart, save, and hear them fire.".into(),
            arguments: vec![song(), ("changes".into(), "What plays where, in words (e.g. clean for verses, lead from the second chorus).".into(), true)],
            text: "Program {{song}}'s patch changes: {{changes}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. signal_song: the sections in order (name, bar, beat, seconds), and for each rig what it opens on; signal_rigs: the patches there are, by name. No rig: signal_set_rig first, with a patch for each sound the song needs.\n\
2. Decide per section which patch plays (docs/signal/mcp.md: it holds until the next change, so a change goes where the sound changes, on the section's first bar). Then signal_change {changes: [{at: {section: \"Chorus\", nth: 2}, sound: \"Lead\"}, …]} as one undo step; a change inside a section is `at: {bar, beat}`. It answers what each was before. Wrong? history_undo.\n\
3. signal_check: fix every error (a patch the rig lacks, two changes at one place) and read each warning (a change off a bar line, the chart's section lengths); signal_changes lists what is programmed.\n\
4. project_file_save_session. Then hear it: studio_use_song with none (the open song plays), transport_seek to a second before a change, transport_play, read_get_rigs until `playing` is the patch asked for, transport_stop; signal_song {at} says what plays at any place without playing.\n\
5. Report per section which patch plays. A sound change that isn't a patch (a knob) is a scene: mix_snapshot_take_snapshot / recall.".into(),
        },
        Prompt {
            name: "write-song-notes".into(),
            description: "Save a note for a song, on a section or bar or the song's own, and read it back.".into(),
            arguments: vec![song(), ("note".into(), "The note, in words (e.g. switch to the lead patch early, tone is too bright).".into(), true), ("where".into(), "A section (and which), a bar, or none for the song's own notes.".into(), false)],
            text: "Save a note for {{song}}: {{note}}. Where: {{where}}.\n\n\
1. studio_use_song {song: \"{{song}}\"}. song_notes_read: the notes there are (the song's own, and each anchored one with its section and bar). Don't write one that is there.\n\
2. song_notes_write {text, at: {section: \"Verse\", nth: 2}} anchors it to that section's start (`at: {bar, beat}` or `{seconds}` to a place inside it); without `at` it is a line added to the song's own notes (`replace: true` for all of them). An anchored note changed or ticked off: song_notes_write {id, text | done}; `remove: true` with its id.\n\
3. song_notes_read to see it as it is now. project_file_save_session keeps an anchored note with the song; the song's own are in its song file at once. They are the shared song's: Session, Ignition and FastTrackStudio read them. Report the note, and where it is.".into(),
        },
        Prompt {
            name: "check-a-rig".into(),
            description: "Check a song's rig: its patch changes against the chart, kinds and parameters that don't exist, plug-ins that aren't there, blocks off, routing and levels.".into(),
            arguments: vec![song()],
            text: "Check the rig of {{song}} and report what is wrong, without changing anything.\n\n\
1. studio_use_song {song: \"{{song}}\"}. signal_check: the patch changes against the rig and the chart (sounds the rig lacks, changes off a bar line, two at one place, the chart's sections the session lacks, what every section plays); signal_changes and signal_rigs for the detail. effects_read_list_chains: every chain, every block.\n\
2. Per block: a `signal` kind that isn't one of Signal's own (reverb, delay, eq, comp, gate, limiter, saturation, modulation, pitch, unison, transient, mic-modeling, drum-trigger, nam, amp-sim, synth, sampler; MIDI effects before an instrument: note-transpose, note-velocity, note-scale, note-chord, note-length, arpeggiator, note-repeat, note-echo, note-random, note-filter) plays nothing; a `plugin` block names a plug-in this machine may not have (an `unloaded` one is already off); a block with `bypass` true or `wet` 0 is silent; two blocks of one kind in a row on a chain are usually a mistake; an `asset` (a capture, an IR) must be a file that is there. An unknown kind or parameter is refused when you add one, naming what there is; a session saved with one still opens, and that block or value does nothing (setting such a parameter again says which there are).\n\
3. Routing: read_get_project's sends (each track's sends to tracks and to hardware outputs) and, with `tools {sets: [\"signal_routing\"]}`, the routing actions for what can be changed. A chain's tracks must reach the master or an output: follow each send to it, and say any that ends nowhere, goes round (a send that feeds back is refused) or is muted.\n\
4. Levels: effects_read_get_block_analysis for a block that has one; with `tools {sets: [\"listen\"]}`, listen_measure_mix over a section (peak and loudness per track). A chain's gain stage after its last block, a limiter that is bypassed, a send above 1.\n\
5. Report per rig and chain: what is fine, what is wrong and the call that fixes it (do not make it).".into(),
        },
        crate::prompts().into_iter().find(|prompt| prompt.name == "explain-refusal").expect("Studio's prompts explain a refusal"),
    ]
}
