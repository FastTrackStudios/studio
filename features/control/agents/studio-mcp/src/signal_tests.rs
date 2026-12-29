//! Signal's profile (`signal mcp`): the rig alone, a start list a client
//! holds, a prompt for each job.

use std::sync::Arc;

use architect_mcp::Session;
use serde_json::{Value, json};

/// What a client holds of the tools a server lists at the start, in
/// characters of `tools/list`: Studio's start list is 170,000 (it fails
/// `the_recipes_tool_list_is_small_enough_for_a_client`); Signal's is a
/// third of that.
const START_BUDGET: usize = 60_000;
/// The start list with any one more set added on request, which a client
/// still takes (the lighting recipe's own limit, 150,000).
const WITH_ANOTHER_BUDGET: usize = 150_000;

struct Nothing;
impl action_surface::Runner for Nothing {
    fn run(&self, _: actions::Request) -> Result<Option<Value>, actions::Refusal> {
        Ok(None)
    }
    fn has_window(&self) -> bool {
        true
    }
}

/// Signal's server, the lenses joined as the apps join them.
fn signal() -> architect_mcp::Server {
    let actions: Arc<dyn architect_surface::Surface> = Arc::new(action_surface::ActionSurface::new(Nothing, session::Author::LOCAL));
    let lens: Arc<dyn architect_surface::Surface> = Arc::new(signal_lens::Lens::new(actions.clone()));
    let notes: Arc<dyn architect_surface::Surface> = Arc::new(song_notes_lens::Notes::new(actions.clone()));
    crate::server_as(
        &crate::SIGNAL,
        Arc::new(architect_surface::Joined::new(vec![actions, lens, notes])),
        None,
    )
}

/// The biggest tools of a list, by characters (what to take out of a set that is too big).
fn biggest(server: &architect_mcp::Server, sets: &[&str]) -> Vec<(usize, String)> {
    let mut session = Session::with_sets(sets.iter().copied());
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    let mut sizes: Vec<(usize, String)> = reply[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| (tool.to_string().len(), tool["name"].as_str().unwrap().to_owned()))
        .collect();
    sizes.sort_by(|a, b| b.cmp(a));
    sizes
}

fn listed(server: &architect_mcp::Server, sets: Option<&[&str]>) -> (usize, Vec<String>) {
    let mut session = sets.map_or_else(Session::default, |sets| Session::with_sets(sets.iter().copied()));
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    let size = serde_json::to_string(&reply[0]["result"]).unwrap().len();
    let names = reply[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect();
    (size, names)
}

/// Signal starts with the rig and its own few, offers no lighting, mixer-
/// editing, editing, MIDI, comping, chart or window set, and what it lists
/// at the start fits a client.
#[test]
fn signal_offers_the_rig_alone_and_its_start_list_fits_a_client() {
    let server = signal();
    let mut session = Session::default();
    let init = server.handle(
        &mut session,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    assert_eq!(init[0]["result"]["serverInfo"]["name"], "Signal");
    assert!(init[0]["result"]["instructions"].as_str().unwrap().contains("signal_change"));
    let offered: Vec<&str> = server.sets().iter().map(|set| set.name.as_str()).collect();
    for never in [
        "core",
        "mix",
        "edit",
        "midi",
        "comp",
        "chart",
        "lighting",
        "lighting_rig",
        "ignition",
        "window",
        "devices",
        "more",
    ] {
        assert!(!offered.contains(&never), "{never} is offered: {offered:?}");
    }
    for set in ["signal", "signal_chain", "signal_layers", "signal_routing", "signal_automation"] {
        assert!(offered.contains(&set), "{set} isn't offered: {offered:?}");
    }
    let (size, names) = listed(&server, None);
    eprintln!(
        "signal's start tools/list: {size} characters, {} tools; biggest {:?}",
        names.len(),
        &biggest(&server, &["signal"])[..6]
    );
    assert!(size < START_BUDGET, "{size} characters");
    for needed in [
        "effects_add_block",
        "effects_set_block_parameter",
        "effects_bypass_block",
        "effects_move_block",
        "effects_set_block_wet",
        "signal_song",
        "signal_rigs",
        "signal_set_rig",
        "signal_change",
        "signal_clear",
        "signal_check",
        "signal_changes",
        "song_notes_read",
        "song_notes_write",
        "read_get_rigs",
        "transport_play",
        "transport_seek",
        "effects_read_list_chains",
        "effects_read_get_chain",
        "presets_save_chain_preset",
        "presets_load_chain_preset",
        "mix_snapshot_take_snapshot",
        "mix_snapshot_recall_snapshot",
        "routing_set_send_level",
        "read_get_project",
        "read_get_setlist",
        "history_undo",
        "project_file_save_session",
        "run",
        "describe",
    ] {
        assert!(names.contains(&needed.to_owned()), "{needed} isn't a start tool: {names:?}");
    }
    for never in [
        "mixer_set_volume",
        "track_add_track",
        "item_slip_item",
        "workspace_recall_screenset",
        "comping_comp_take",
        "desk_add_look",
        "effects_add_layer",
    ] {
        assert!(!names.contains(&never.to_owned()), "{never} is a start tool");
    }
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("lighting_") || name.starts_with("palette_") || name.starts_with("dmx_")),
        "a lighting tool is a start tool"
    );
}

/// Each set asked for beside the start list still fits a client.
#[test]
fn each_set_signal_offers_on_request_fits_a_client_beside_the_start_list() {
    let server = signal();
    let (start, _) = listed(&server, None);
    for (set, needed) in [
        ("signal_chain", "effects_replace_block"),
        ("signal_chain", "effects_replace_chain"),
        ("signal_layers", "effects_add_layer"),
        ("signal_layers", "effects_create_module"),
        ("signal_chain", "effects_assign_macro"),
        ("signal_chain", "presets_save_module_preset"),
        ("signal_routing", "routing_add_send"),
        ("signal_automation", "automation_add_envelope"),
    ] {
        let (size, names) = listed(&server, Some(&["signal", set]));
        eprintln!("signal + {set} tools/list: {size} characters, {} tools", names.len());
        assert!(size > start && size < WITH_ANOTHER_BUDGET, "{set}: {size} characters");
        assert!(names.contains(&needed.to_owned()), "{needed} isn't in {set}");
        assert!(
            !names.iter().any(|name| name.starts_with("lighting_") || name == "mixer_set_volume"),
            "a lighting or mixer tool came with {set}"
        );
    }
}

#[test]
fn signal_has_a_prompt_for_each_of_its_jobs_and_every_tool_it_names_is_one() {
    let server = signal();
    let mut session = Session::default();
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/list" }));
    let prompts: Vec<&str> = reply[0]["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    for job in [
        "build-a-rig",
        "make-a-preset",
        "program-song-changes",
        "write-song-notes",
        "check-a-rig",
    ] {
        assert!(prompts.contains(&job), "{job}: {prompts:?}");
    }
    let (_, all) = listed(
        &server,
        Some(&[
            "signal",
            "signal_chain",
            "signal_layers",
            "signal_routing",
            "signal_automation",
            "listen",
            "setlist",
            "transport",
            "session",
        ]),
    );
    for prompt in crate::signal_prompts() {
        for word in prompt.text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let tool_like = word.contains('_')
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                && [
                    "effects_",
                    "presets_",
                    "mix_snapshot_",
                    "routing_",
                    "read_",
                    "project_file_",
                    "history_",
                    "listen_",
                    "automation_",
                    "signal_",
                    "song_notes_",
                    "transport_",
                ]
                .iter()
                .any(|p| word.starts_with(p));
            // A set's name (`tools {sets: [\"signal_chain\"]}`) is not a tool.
            let a_set = crate::SETS.iter().any(|set| set.name == word);
            if tool_like && !a_set {
                assert!(all.contains(&word.to_owned()), "{} names {word}, which isn't a tool", prompt.name);
            }
        }
    }
}

/// Signal attached to its window: the window's own tools alone.
fn window() -> architect_mcp::Server {
    let actions: Arc<dyn architect_surface::Surface> = Arc::new(action_surface::ActionSurface::new(Nothing, session::Author::LOCAL));
    let lens: Arc<dyn architect_surface::Surface> = Arc::new(signal_lens::Lens::new(actions.clone()));
    let notes: Arc<dyn architect_surface::Surface> = Arc::new(song_notes_lens::Notes::new(actions.clone()));
    crate::server_as(
        &crate::SIGNAL_WINDOW,
        Arc::new(architect_surface::Joined::new(vec![actions, lens, notes])),
        None,
    )
}

/// The window's tools, by the action table's names.
const WINDOW_TOOLS: [&str; 29] = [
    "signal_live_get_state",
    "signal_live_get_profile",
    "signal_live_get_cues",
    "signal_live_choose_song",
    "signal_live_step_section",
    "signal_live_go_to_section",
    "signal_live_play_patch",
    "signal_live_load_rig",
    "signal_live_unload_rig",
    "signal_live_play_from",
    "signal_live_get_interfaces",
    "signal_live_play_through",
    "signal_live_edit_cues",
    "signal_live_set_song_cues",
    "signal_live_auto_patches",
    "signal_live_get_changes",
    "signal_live_profile_put_patch",
    "signal_live_profile_set_switches",
    "signal_live_profile_remove",
    "signal_live_choose_rig",
    "signal_live_get_macros",
    "signal_live_set_live_macro",
    "signal_live_get_tempo",
    "signal_live_profile_simplify",
    "signal_live_profile_set_level",
    "signal_live_profile_check",
    "signal_live_module_preset_save",
    "signal_live_module_preset_set",
    "signal_live_song_override",
];

#[test]
fn the_window_is_told_apart_by_its_hello_and_a_headless_signal_keeps_its_profile() {
    assert_eq!(crate::WINDOW_KIND, signal_live::WINDOW_KIND);
    let window = json!({ "app": "Signal", "windows": [{ "window": 0, "name": "Signal", "kind": signal_live::WINDOW_KIND }] });
    let headless = json!({ "app": "Signal", "windows": [] });
    assert_eq!(crate::attached(&crate::SIGNAL, &window).default_sets, ["signal_live"]);
    assert_eq!(crate::attached(&crate::SIGNAL, &headless).default_sets, ["signal"]);
    assert_eq!(crate::attached(&crate::SIGNAL, &json!({})).default_sets, ["signal"]);
    assert_eq!(
        crate::attached(&crate::IGNITION, &window).name,
        "Ignition",
        "only Signal has a window profile"
    );
    assert!(crate::SIGNAL_WINDOW.instructions.contains("signal_live_get_state"));
}

#[test]
fn attached_to_the_window_signal_starts_with_its_live_tools_and_fits_a_client() {
    let server = window();
    let (size, names) = listed(&server, None);
    eprintln!(
        "signal (window) start tools/list: {size} characters, {} tools: {names:?}",
        names.len()
    );
    for tool in WINDOW_TOOLS {
        assert!(names.contains(&tool.to_owned()), "{tool}: {names:?}");
    }
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("signal_change") || name.starts_with("effects_")),
        "the session's tools aren't the window's"
    );
    assert!(size < START_BUDGET, "{size} characters");
    // Beside the session's start list, asked for by hand, it still fits.
    let (both, _) = listed(&signal(), Some(&["signal", "signal_live"]));
    eprintln!("signal + signal_live tools/list: {both} characters");
    assert!(both < WITH_ANOTHER_BUDGET, "{both} characters");
    // A headless Signal's start list doesn't grow by the window's tools.
    let (_, start) = listed(&signal(), None);
    assert!(!start.iter().any(|name| name.starts_with("signal_live_")), "{start:?}");
}

#[test]
fn the_windows_prompts_name_only_its_tools() {
    let (_, all) = listed(&window(), None);
    for prompt in crate::window_prompts() {
        for word in prompt.text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            if word.starts_with("signal_live_") {
                assert!(all.contains(&word.to_owned()), "{} names {word}, which isn't a tool", prompt.name);
            }
        }
    }
    let names: Vec<String> = crate::window_prompts().into_iter().map(|prompt| prompt.name).collect();
    assert!(
        names.contains(&"run-the-show".to_owned()) && names.contains(&"set-song-cues".to_owned()),
        "{names:?}"
    );
}
