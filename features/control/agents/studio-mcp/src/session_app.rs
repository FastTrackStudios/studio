//! Session's MCP profile (`session mcp`, docs/session/mcp.md): the
//! multitrack app's own name, instructions and prompts, over the same
//! action table as every app of the family. Its start set is `multitrack`;
//! `songs` (the set's order, keys and transitions) is offered beside it (both in [`crate::SETS`]); the rest of what it
//! offers are the sets Studio has, never the lighting ones, and never the
//! teams, events and planning that moved to FastTrackStudio.

use architect_mcp::Prompt;

use crate::Profile;

/// What a Session agent is told when it connects: what it can do, and the
/// workflow (docs/session/mcp.md).
pub const INSTRUCTIONS: &str = "Session, the multitrack app: setlists and songs, the transport, the multitrack mixer (levels, pan, mute and solo, sends, plug-ins on tracks, gain staging, loudness), editing and comping, MIDI, and each song's chart and lyrics. \
Everything is a named action (`contract.action`, a tool `contract_action`); `actions` searches them, `describe` gives one's schema, `run` calls any, `batch` makes several one undo step, `script` runs Luau as one. \
Offered now: `multitrack` (reading the set and a song, the transport, the faders, snapshots, measuring, undo and save); `tools {sets: [\"drums\"]}` adds `drums` (a kit's hits found, previewed, quantised and judged: the edit-drums prompt), and others `songs` (the set's order, keys and transitions), `mix` (sends, plug-ins and Signal chains, variants), `edit`, `comp`, `tuning` (a vocal's notes), `midi`, `chart`, `listen`, `transport`, `session`, `devices`, `window`. Lighting is Ignition's and the rig is Signal's (a Signal chain loads on a track like a plug-in: `effects_*`); teams, events and planning are FastTrackStudio's. \
Workflow for a song: \
1. `read_get_setlist` lists the set's songs; `studio_use_song {song: \"<title>\"}` points every later call at that song, open or not (none: the open one): its tracks, items, sends, fader and chain edits and renders work on it as it is. `read_get_tracks` is its tracks, a line each, and `read_get_items {tracks, from, to}` a stretch of its items: `read_get_project` is the whole song at once, millions of characters when its drums are cut. What needs the live engine (the chart reads, edit events, the transport) needs the song open: `perform_open_setlist {setlist, from: <entry>}` opens the song at an entry (the first playable without `from`); `perform_go_to_song {entry}` moves a window on to another. `read_get_project` is the song (large: read one part at a time). \
2. Take a way back before you change the sound: `mix_snapshot_take_snapshot {id, name}` for faders, pans, sends and plug-in state (`mix_snapshot_recall_snapshot` puts it back); `project_history_mark_history {name}` for items and edits. \
3. Try a proposed mixer edit on a copy with `listen_compare {span, change}` for the original and changed levels, difference and matched waveform. Measure with `listen_measure_mix {span, tracks}` (loudness and spectrum per track), `listen_listen` (a point of the chain, quicker over a section). A volume is a gain (1 unchanged; 0.5 is -6 dB), a trim is dB. \
4. Notes on a song (\"Bridge: drums too loud in the monitors\") are `song_notes_write {text, at?: {section, nth} | {bar, beat} | {seconds}, song?}` and `song_notes_read {song?}`: the same two tools in every app. Anchored notes are the session's points of interest, the song's own text is in its song file; `studio_use_song` points them at a song. `project_file_save_session` writes the song; `history_undo` takes a step back. \
5. People listen to the mix elsewhere and leave comments on it. `review_read_list_comments` is all that are open: what each says, where (bar, section), the track it's about, what was playing there and the replies. Make the change, listen, then `review_reply {to: <id>, text, done?}` says what you did (`review_comment {text, at, until?, track?}` asks something of your own). `review_read_wait_for_comments {next, within: <seconds>}` waits for the next one: `next` is in every answer. \
A refusal says `class`, `detail` (the contract's own error) and `see` (what to read first).";

/// Session: the multitrack app. Its own start and second sets; the mixer,
/// editing, comping, MIDI, chart and listening sets on request; no lighting,
/// no `more`.
pub const SESSION: Profile = Profile {
    name: "Session",
    scheme: "session",
    offers: Some(&[
        "multitrack",
        "drums",
        "songs",
        "transport",
        "mix",
        "review",
        "edit",
        "comp",
        "tuning",
        "midi",
        "chart",
        "listen",
        "session",
        "devices",
        "window",
        "workflow",
    ]),
    more: false,
    // Small on purpose: what a client holds from the first message (the
    // test `session_starts_small_enough_for_a_client`); the rest is `tools`.
    default_sets: &["multitrack"],
    instructions: INSTRUCTIONS,
    prompts,
};

/// The prompts for Session's jobs: mix a song, mix its drums, edit and comp,
/// prepare a setlist, update a chart and its lyrics.
pub fn prompts() -> Vec<Prompt> {
    let song = || {
        (
            "song".to_owned(),
            "The song's title in the setlist (read_get_setlist lists them).".to_owned(),
            true,
        )
    };
    vec![
        Prompt {
            name: "mix-a-song".into(),
            description: "Mix a song: gain stage, then balance, then tone, measuring as you go, with a way back.".into(),
            arguments: vec![song(), ("brief".into(), "What the mix should be, in words (optional).".into(), false)],
            text: "Mix {{song}}. Brief: {{brief}}\n\n\
1. studio_use_song {song: \"{{song}}\"}. read_get_project: the tracks and folders (`tracks`: id, name, parent), the sends, the snapshots. Read one part at a time; it is large.\n\
2. A way back: mix_snapshot_take_snapshot {id, name: \"before-mix\"}, and project_history_mark_history {name: \"before-mix\"} for the items. Then mix_check_check_mix {listen: {from, to}} over a part where everything plays: what is silent, doubled, left over or wrongly routed, each with why. Ask the owner about what you can't tell is meant, before you balance around it.\n\
3. Gain stage first, the order that makes the rest easier: pick the loudness each group should hit and measure it, listen_measure_mix {span: {from, to}, tracks: [ids]} (a section, not the whole song, unless it is the last check), then set the group's fader with mixer_set_volume {id, gain} (a gain: 1 is unchanged, 0.5 is -6 dB) or the input with mixer_set_trim {id, db}. Leave the processing as it is; move the fader after it.\n\
4. Balance on the folders and buses with mixer_set_volume and mixer_set_pan, mixer_set_mute and mixer_set_solo to listen to a part. Sends: routing_set_send_level {id, gain}, routing_add_send {send}. Measure again with listen_measure_mix.\n\
5. Tone, after the balance: plug-ins and Signal chains on a track are the `effects` actions (plugin_query_list_effects {track} lists what is there, effects_read_list_chains the chains by owner; a chain's layers are addressed by name, `Main` first: effects_add_layer {owner: {track}, layer: {id, name, blocks: []}} for another, effects_add_block {owner, layer: \"<layer name>\", block: {id: \"<a decimal number>\", kind: {signal: \"eq\"}, name}}, plugin_query_describe_effect {effect: \"eq\"} for what it can be set to, effect_settings_set_effect_settings {slot: <the id>, settings: {type_1: \"low shelf\", gain_1: -3, q_1: 0.7}} in the units its window shows, effects_bypass_block); check a block with effects_read_get_block_analysis, and a point of the chain with listen_listen. Variants to compare: mix_variants_create_mix_variant_group, mix_variants_add_mix_variant.\n\
6. What you heard and left for later goes in the song's notes: song_notes_write {text, at: {section: \"<section>\"}} (read them first with song_notes_read: they are the owner's and your earlier ones; `id` changes or removes one, `done` ticks it off).\n\
7. mix_snapshot_compare_snapshot against \"before-mix\", mix_read_compare_mixes for the numbers. Wrong? mix_snapshot_recall_snapshot. Then project_file_save_session. Report what moved, in dB, and what you measured.\n\
A drum kit is its own job: the mix-drums prompt.".into(),
        },
        Prompt {
            name: "answer-comments".into(),
            description: "Work through the comments people left on a song's mix: change what each is about, answer it, wait for the next.".into(),
            arguments: vec![song()],
            text: "Work through the comments on {{song}}. The song must be the open one.\n\n\
1. review_read_list_comments: what is open, in song order. Each says who wrote it, where (bar, section, a range when it has `until`), the track it is about when it names one, what was playing there, and the replies. Keep `next`.\n\
2. A way back: mix_snapshot_take_snapshot {id, name: \"before-comments\"}.\n\
3. One comment at a time. Measure its range first (listen_measure_mix {span: {from, to}, tracks}), make the smallest change that answers it, measure again. A comment that can be read two ways: answer with a question and leave the mix alone.\n\
4. review_reply {to: <id>, text}: what you changed, by how much and where, in a musician's words (\"Voice down 1.5 dB in the 2nd chorus\"). Leave the tick to who wrote it, once they have heard it; done: true only when they asked for that.\n\
5. project_file_save_session. Then review_read_wait_for_comments {next, within: 600} for what they say next, with the `next` of the last answer, and go on from 2.".into(),
        },
        Prompt {
            name: "mix-drums".into(),
            description: "Mix a multitrack drum kit, in the order that works: polarity and alignment, leveling, the -23 LUFS lock, balance, gates, tone.".into(),
            arguments: vec![song(), ("bus".into(), "The drums' folder or bus track name (default: Drums).".into(), false)],
            text: "Mix the drums of {{song}} (folder: {{bus}}); its audio must be here (a library copy without its media measures silence and detects no hits). The workflow is the `drum-mixing` skill (~/.claude/skills/drum-mixing/SKILL.md): follow its order, finish each step and check its \"Done when\" before the next. The calls, in Session's names:\n\n\
0. Open the song (the edit reads and the leveling need the live engine): perform_open_setlist {setlist, from: <entry>}; read_get_project for the kit's tracks (folders: Kick, Snare, Toms, Cymbals, Rooms; mics and sample tracks under them). mix_snapshot_take_snapshot {id, name: \"before-drum-mix\"} (and one before each step); project_history_mark_history {name} before edits to items. No edit group yet (edit_level needs its hits): edit_set_up_kit {group: 1}, edit_detect {group: 1}.\n\
1. Polarity and alignment, per piece with more than one source (a close mic, a sample, a fundamental track): listen_align_mics {sum, hits, mics, max_ms: 8} dry first; hits are the times the piece's hits play now, `plays` of edit_read_events (not `at`, where they were recorded); widen max_ms if the best delay is on the edge. The fix is the track's `align` block, first in its chain (effects_add_block, then effects_set_block_parameter): delay_samples, invert and the allpass values exactly as answered, signs too (minus is earlier). Never slip or move the items of an edited kit for this: one mic cut apart from the others. The kit's hits are an edit group's events: editing_add_edit_group {group: {id, name, tracks: [{track}]}}, edit_mark_kinds {group} (names the tracks by kit kind), edit_detect {group, span} and edit_read_events {group}. Check the samples first: they are often inverted or late.\n\
2. Leveling, before any compressor: edit_level {group, range_db, classes} (each stroke toward its drum's median): it answers with the gain changes and writes nothing, so write what you want of them as volume automation or item gain.\n\
3. Gain stage, set once: the whole kit at -23 LUFS integrated, then locked (what should be louder moves, the drums don't). listen_measure_mix {span, tracks: [the folder and its pieces]} over the song's sections, set the folder's fader with mixer_set_volume {id, gain} by the difference, measure again. Do not repeat a whole-song measure for every change: use listen_listen over a section.\n\
4. Balance inside the kit on the pieces' folder faders (mixer_set_volume), against the reference balance in the skill; check the -23 lock after.\n\
5. Gates: each piece folder's gate is keyed by its trigger; read effects_read_get_chain per folder and check the key. A piece hit rarely must not fail open. effects_set_block_parameter, effects_set_block_key.\n\
   A drum whose samples don't suit it: mix_suggest_drums {drum} lists the sounds closest to the recorded one, mix_swap_drums {preset, drum} puts one in while the song plays (one undo step; routing, effects and gates stay, levels are the kit's own). Listen to two or three before you choose.\n\
6. Tone, then polish: compression and EQ per piece and on the bus as `effects` blocks, measured with effects_read_get_block_analysis and listen_listen over a chorus, level-matched; the mix_variants actions to keep an A and a B for the owner.\n\
Before you start, song_notes_read for what is already known about the kit; leave what you found with song_notes_write {text, at}. Then mix_snapshot_take_snapshot {name: \"drum-mix-v1\"}, project_file_save_session, and note what you found in the skill's log.".into(),
        },
        Prompt {
            name: "edit-drums".into(),
            description: "Edit a whole song's multitrack drums: set the kit up, detect, preview, quantise phase-locked, listen to what is doubtful, with a way back.".into(),
            arguments: vec![song(), ("feel".into(), "How tight, where to leave the playing alone, in words (optional).".into(), false)],
            text: "Edit the drums of {{song}}. Feel: {{feel}}\n\n\
Every edit cuts all the kit's mics at the same places by the same amount, on an Edit lane; the recording's lane is never touched, and each call is one undo step (history_undo). The song's audio must be here.\n\
1. tools {sets: [\"drums\"]} offers what follows. Open the song; read_get_tracks for its ids; project_history_mark_history {name: \"before-drum-edit\"}. edit_set_up_kit {group: 1}: the Drums folder's mics as one group, each track's drum read from its name (folder: <track id> when it is called something else). Read back `report.notes`: what is cut together, each with its drum, and what was left out (another kit: a group of its own, edit_set_up_kit {group: 2, folder: <track id>}; percussion: a group for each part that was recorded by itself, folder: that part's track, not the whole percussion folder).\n\
2. edit_detect {group: 1}. Check it: edit_read_judge {group: 1, kinds: [\"unsure\"]}. A drum heard too much or too little: editing_set_detect_settings {id: 1, classes: [\"Snare\"], patch: {sensitivity_db: 3}} (more is more hits), then detect again; hits placed, moved or approved by hand stay.\n\
3. Before: edit_read_judge {group: 1}: `timing` (average_ms, most_within_ms, lean_ms, worst_ms) for the kit and per drum, measured to the planned lines: straight or triplet per beat, the player's lean taken out, the written drum part's lines where the song has one.\n\
4. Preview, nothing changed: edit_read_preview {request: {action: \"quantize_events\", group: 1, settings: {strength: 1, tolerance_ms: 3}}}: `before`, `after`, the 40 furthest moves (moves: <n> for more), the places to listen to. Looser: strength 0.8, or a larger tolerance_ms (nearer hits are left alone). Another target: {target: \"Grid\", grid: 16, swing: 58}, or groove: <track id>. A part only: `where` {sections: [\"Verse 1\"]} (every section of that name) or {spans: [{from, to}]}, seconds. Hits a hand placed or approved stay where they are, unless a span holds the placed ones. method: \"stretch\" instead of slicing.\n\
5. edit_quantize_events with the same fields. Refused with `conflicts`: each names two strokes sent to one place; settle them with edit_fix or edit_place, or leave that stretch out.\n\
6. edit_read_judge {group: 1} (with the `settings` you quantized with, if you gave a target, grid, swing or groove): `after`, and `spots`, the worst first (gap, lost, doubled, off, far_move, stretched, choice, unsure). Go through gap, lost, doubled and off until there are none (edit_fill_gaps {group: 1} fills every gap, no hit moved). A `choice` has its `other` line: edit_place {group: 1, ids: [id], to: {to: {seconds: <other>}}}. One that is right as it is: editing_mark_events {id: 1, ids: [id], mark: {approve: true}}; a place with no hit (a gap): editing_accept_places {id: 1, places: [{kind, at}]}.\n\
7. Finished: edit_lock_in_place {group: 1}, so nothing moves its clips any more (mixing and samples go on; locked: false lets go). edit_read_moved_clips {group: 1} lists what was moved since the edit, and edit_put_back {group: 1} puts it back.\n\
8. project_file_save_session, or a REAPER copy beside the song: project_export_export_project {name: \"<song> (Studio edit)\"}. Report the timing before and after, and list the spots left (count, drum, why): a measurement says where a hit is, not whether it feels right, so those are for a person's ear. comping_audition_lane on the source lane, then with no lane, is the before and after, with no undo step.".into(),
        },
        Prompt {
            name: "edit-and-comp".into(),
            description: "Edit a song's items and comp its takes, with a way back at each step.".into(),
            arguments: vec![song(), ("change".into(), "What to edit or comp, in words (a track, a section, what is wrong).".into(), true)],
            text: "In {{song}}, edit and comp: {{change}}.\n\n\
1. studio_use_song {song: \"{{song}}\"} (open it, perform_open_setlist {setlist, from: <entry>}, for the edit reads and read_get_chart); read_get_project (`items`: id, track, position, length, takes; `marks` for the sections). project_history_mark_history {name: \"before-edit\"}.\n\
2. Edit items with arrange_split_items {on: {items: [ids]} or {tracks, from, to}, at}, arrange_nudge_items {on, by}, arrange_trim_items {on, start, end}, arrange_slip_items {on, by}, arrange_remove_items {on, close}: they take a drum kit's other mics and an item's group along, so nothing goes out of phase. One item by itself (never one mic of a kit): item_split_item {id, at, new_id}, item_move_item {id, track, position}, item_trim_item, item_set_fades {id, fade_in, fade_out} (seconds), item_slip_item {id, by} (content under the edges, for alignment), item_set_item_mute. Computed edits (quantise, level, fix, a grid from hits): edit_detect, edit_plan, edit_apply, edit_level, and edit_read_explain and edit_read_events to see what they would do first.\n\
3. Comp: takes of one item go to lanes with takes_explode_takes {item, new_ids}; comping_add_lane, comping_create_comp {id, name, owner}, comping_add_comp_area / comping_comp_whole_lane {comp, lane, start, end, owner}, comping_set_comp_area_fades for the seams. Choose between takes with comp_analysis_rank_takes, comp_analysis_survey_seams and comp_analysis_propose_best_comp (with auto true its actions make a new comp named Auto and choose it, leaving the comp that played as it was); comp_analysis_trim_seam {at} ends a take switch's old take just ahead of the downbeat so it sounds once (apply its actions); comping_set_active_comp picks the comp that plays.\n\
4. Group the steps that belong together in one undo step (`batch`). Check with read_get_project and listen_listen over the seam. Wrong? history_undo, or project_history_restore_history to the mark.\n\
5. project_file_save_session. Report each change.".into(),
        },
        Prompt {
            name: "tune-a-vocal".into(),
            description: "Tune one voice's takes in a song: hear its notes, propose, apply, measure, and list what a person should listen to.".into(),
            arguments: vec![song(), ("track".into(), "The vocal's track (one voice at a time: a lead or one double, not a choir).".into(), true), ("brief".into(), "How it should come out: natural (the default), tight, or hard; notes to leave alone.".into(), false)],
            text: "Tune {{track}} in {{song}}. Brief: {{brief}}\n\n\
You can't judge it by ear: work from the numbers, and say so in the report.\n\
1. Open the song (perform_open_setlist {setlist, from: <entry>}); read_get_project for the track's audio items (`items`: id, track, position, offset, length) and the song's key. project_history_mark_history {name: \"before-tuning\"}. The tools: tools {sets: [\"tuning\"]}.\n\
2. tuner_analyse_takes {items: [ids]} hears each item's take and writes down its notes; nothing sounds different yet. Notes are in seconds of the recording: an item plays the ones from its `offset` for its `length`. tuning_read_list_tuned_notes {id}: each note's name, the cents it's off, its confidence.\n\
3. The scale is the song's key, not the take's best guess: {scale: {root: 0-11, kind: \"major\"}}. tuning_read_propose_tuning {id, snap: {scale, strength: 0.8, within: 8, drift: 0.7, vibrato: 1}} says what a natural tuning would do, note by note, and which are `doubtful` (unsure, outside the scale, between two notes, very short). Changes nothing.\n\
4. Apply it: tuning_snap_tuned_notes {id, snap}; the doubtful notes stay as they are. Move one of those only when the melody says what it is (the chart, another verse, the double): tuning_set_tuned_pitch {id, note, pitch}. Leave slides, spoken words and breaths. tuning_set_tuned_drift and tuning_set_tuned_vibrato {id, notes, amount} (1 as sung, 0 none) for a note that wanders.\n\
5. tuning_read_measure_tuning {id}: how far each note landed from where it was asked to be (cents), and how much the voice's colour changed (under 2 dB is hard to hear). A note far off was misheard: tuning_reset_tuned_notes {id, notes: [it]}.\n\
6. tuning_bypass_tuning {id, bypass: true} plays it as recorded, to compare; tuner_render_tuned_take {id, file: \"<a new full path>.wav\"} writes it. Wrong? history_undo.\n\
7. project_file_save_session. Report every note moved and by how many cents, the doubtful ones with their time in the song and why, and what you measured. Say a person should listen before it's used.".into(),
        },
        Prompt {
            name: "prep-a-setlist".into(),
            description: "Prepare a setlist for playing: its songs and their order, keys and transitions, and each song's click and cues.".into(),
            arguments: vec![("setlist".into(), "The setlist's id (read_get_setlists lists them).".into(), true), ("brief".into(), "What the set should do, in words (optional).".into(), false)],
            text: "Prepare the setlist {{setlist}} to play. Brief: {{brief}}\n\n\
1. read_get_setlist {setlist: \"{{setlist}}\"}: its entries (song, title, key, transition) and, for each song, whether it is here, its length and key; read_get_setlist_problems for what is missing. read_get_library lists every song there is.\n\
2. The order and the songs: setlist_add_entry {setlist, piece, at}, setlist_remove_entry, setlist_move_entry {setlist, entry, to}; a song not in the library is library_put_song first. Each entry's key: setlist_set_entry_key {setlist, entry, key: {root, minor, sharps}} (the song's own key is in read_get_setlist's `availability`); its arrangement and notes: setlist_set_entry_arrangement, setlist_set_entry_notes.\n\
3. Transitions: setlist_set_entry_transition {setlist, entry, transition: \"segue\" | \"stop\"} (segue: the next starts on the sample this one ends).\n\
4. Each song's click and cues (the guide): studio_use_song {song}, read_get_project for the Guide, Click and Cues tracks, the tempo (`tempo`) and the sections (`marks`); read_get_chart_at for a bar. Fix what is wrong with the tempo and marker actions, transport_set_metronome {on}, and the guide's items (item_move_item, item_set_item_mute). A song's key change: song_key_change_song_key.\n\
5. A song's notes for the gig are song_notes_read / song_notes_write {text, at?, song?}; read them for each song as you go. Check the set plays through: perform_open_setlist {setlist} opens at `from` or its first playable song (read_get_followed_song says which), perform_next_song moves on. project_file_save_session for each song changed (the setlist file itself is written by the setlist actions). Report the order, keys and transitions as they are now.\n\
The people, events and lineups of a set are FastTrackStudio's, not here.".into(),
        },
        Prompt {
            name: "update-chart-and-lyrics".into(),
            description: "Change a song's chart (chords, sections, key) and its lyrics, check them against the song, save.".into(),
            arguments: vec![song(), ("setlist".into(), "The setlist the song is in (read_get_setlists lists them).".into(), true), ("change".into(), "What to change, in words (a chord, a section's name, a line of lyrics, the key).".into(), true)],
            text: "In {{song}} (setlist {{setlist}}), change: {{change}}.\n\n\
1. Open the song: perform_open_setlist {setlist, from: <entry>} (the chart reads need it open). read_get_chart: the chart summed up (sections, and its Keyflow `text` with the lyrics); read_get_chart_at {at} the bar at a time. project_history_mark_history {name: \"before-chart\"}.\n\
2. Notes about the chart are the song's notes: song_notes_read, song_notes_write {text, at: {bar, beat} | {section, nth}}. Small changes by bar: chart_set_chord, chart_set_rest, chart_set_push, chart_add_bar, chart_remove_bar, chart_name_section {section, name} (a section's number from 1), chart_move_section, chart_set_key {bar, key}, chart_set_lyric {bar, words} (blank: none). A key change of the whole song: song_key_change_song_key {root, sharps}.\n\
3. A larger change: the chart is Keyflow text (`.kf`): read it back (read_get_chart) and write all of it with chart_set_chart_text {text} (or song_chart_set_chart {text}, which also takes the tempo and sections); the `keyflow` skill has the syntax.\n\
4. Conform the chart to the song: its sections and bars against the session's markers and tempo map (read_get_project `marks`, `tempo`); read_get_chart_at over each section's first bar.\n\
5. project_file_save_session. Report what changed.".into(),
        },
        crate::prompts().into_iter().find(|prompt| prompt.name == "explain-refusal").expect("Studio's prompts explain a refusal"),
    ]
}
