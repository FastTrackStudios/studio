use std::sync::Arc;

use actions::{CATALOG, Refusal, Request};
use architect_mcp::Session;
use serde_json::{Value, json};

use crate::{PARITY, Parity, SETS, server};

struct Nothing(bool);
impl action_surface::Runner for Nothing {
    fn run(&self, _: Request) -> Result<Option<Value>, Refusal> {
        Ok(None)
    }
    fn has_window(&self) -> bool {
        self.0
    }
}

fn tools(window: bool, sets: &[&str]) -> Vec<Value> {
    let surface = Arc::new(action_surface::ActionSurface::new(Nothing(window), session::Author::LOCAL));
    let server = server(surface, None);
    let mut session = Session::with_sets(sets.iter().copied());
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    reply[0]["result"]["tools"].as_array().unwrap().clone()
}

fn names(tools: &[Value]) -> Vec<String> {
    tools.iter().map(|tool| tool["name"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn every_action_is_a_tool_and_every_tool_an_action_or_a_generic_one() {
    let listed = names(&tools(true, &["all"]));
    let generic = ["actions", "describe", "run", "batch", "watch", "tools"];
    let expected: Vec<String> = generic
        .iter()
        .map(|name| (*name).to_owned())
        .chain(CATALOG.iter().map(|entry| architect_mcp::tool_name(&entry.name.to_string())))
        .collect();
    assert_eq!(listed, expected);
}

#[test]
fn without_a_window_its_own_actions_are_not_tools_and_everything_else_is() {
    let listed = names(&tools(false, &["all"]));
    for entry in CATALOG {
        let tool = architect_mcp::tool_name(&entry.name.to_string());
        assert_eq!(listed.contains(&tool), !action_surface::is_windows_own(entry), "{}", entry.name);
    }
}

#[test]
fn every_set_names_actions_or_contracts_there_are_and_every_contract_is_in_a_set() {
    for set in SETS {
        for name in set.ops {
            let known = crate::APP_MODULES.contains(name)
                || CATALOG
                    .iter()
                    .any(|entry| entry.name.to_string() == *name || entry.name.contract == *name);
            assert!(known, "{} in the set {} is an action or a contract", name, set.name);
        }
    }
    // A contract no set names is in `more` (so it's a tool the day it
    // lands); say which set it belongs in by adding it to that set in SETS.
    let surface = action_surface::ActionSurface::new(Nothing(true), session::Author::LOCAL);
    let unsorted = crate::unsorted(architect_surface::Surface::ops(&surface));
    if !unsorted.is_empty() {
        eprintln!("contracts in the `more` tool set, to be put in their own set in studio-mcp's SETS: {unsorted:?}");
    }
    let listed = names(&tools(true, &[crate::MORE]));
    for module in &unsorted {
        assert!(
            listed.iter().any(|tool| tool.starts_with(&format!("{module}_"))),
            "{module} is offered in `more`"
        );
    }
}

#[test]
fn the_default_tool_list_is_under_forty_tools_and_small_enough_to_hold() {
    let listed = tools(true, crate::DEFAULT_SETS);
    let bytes = serde_json::to_string(&listed).unwrap().len();
    assert!(listed.len() < 40, "{} tools", listed.len());
    eprintln!("default tools: {} tools, {bytes} bytes", listed.len());
    assert!(bytes < 20_500, "{bytes} bytes");
}

#[test]
fn every_old_tool_is_carried_or_listed_with_a_reason() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../reference/6985ad98f/mcp-tools.json");
    let old: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    for group in ["engine", "studio-mcp"] {
        for tool in old[group]["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            assert!(PARITY.iter().any(|(old, _)| *old == name), "the old tool {name} has a row");
        }
    }
    for (old, parity) in PARITY {
        match parity {
            Parity::Generic => assert!(["actions", "describe", "run", "batch", "watch", "script"].contains(old)),
            Parity::Carried(new) => {
                for name in *new {
                    assert!(actions::is_action(name), "{old} is carried by {name}, an action");
                }
            }
            Parity::NotCarried(why) => assert!(why.len() > 20, "{old} says why"),
        }
    }
}

#[test]
fn an_old_name_answers_as_the_action_it_became() {
    let listed = names(&tools(true, &["aliases"]));
    assert!(listed.contains(&"mix_snapshot".to_owned()) && listed.contains(&"session_tree".to_owned()));
}

#[test]
fn the_lighting_set_holds_what_the_recipe_uses() {
    let listed = names(&tools(true, &["lighting"]));
    for tool in [
        "palette_add_palette",
        "desk_add_column",
        "desk_add_desk_entry",
        "playback_select_entry",
        "playback_read_desk_state",
        "lighting_item_read_unreachable",
        "lighting_item_edit_lighting",
    ] {
        assert!(listed.contains(&tool.to_owned()), "{tool} is in the lighting set");
    }
}

/// What `tools/list` answers for the recipe's sets (`core,lighting`), the
/// lens joined as the apps join it: under 150,000 characters, an agent's
/// client taking 200,000 (it was 273,744 with the rig and the cue list by
/// hand in the set; 130,216 once they were `lighting_rig`; 170,503 as the lens grew, and
/// under 150,000 again with the patch and venue imports in `lighting_rig`).
#[test]
fn the_recipes_tool_list_is_small_enough_for_a_client() {
    let actions: Arc<dyn architect_surface::Surface> = Arc::new(action_surface::ActionSurface::new(Nothing(false), session::Author::LOCAL));
    let lens: Arc<dyn architect_surface::Surface> = Arc::new(lighting_lens::Lens::new(actions.clone()));
    let server = server(Arc::new(architect_surface::Joined::new(vec![actions, lens])), None);
    let mut session = Session::with_sets(["core", "lighting"]);
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    let size = serde_json::to_string(&reply[0]["result"]).unwrap().len();
    eprintln!(
        "core,lighting tools/list: {size} characters, {} tools",
        reply[0]["result"]["tools"].as_array().unwrap().len()
    );
    assert!(size < 150_000, "{size} characters");
    let names: Vec<String> = reply[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_owned())
        .collect();
    for needed in [
        "lighting_place",
        "lighting_check",
        "desk_add_desk_entry",
        "lighting_item_edit_lighting",
        "palette_add_scheme",
    ] {
        assert!(names.contains(&needed.to_owned()), "{needed}");
    }
}

/// A refused call is flagged `isError` whatever refuses it: an argument
/// the tool doesn't take, the lens's own refusal, an action's refusal.
#[test]
fn every_refusal_sets_is_error() {
    let actions: Arc<dyn architect_surface::Surface> = Arc::new(action_surface::ActionSurface::new(Nothing(false), session::Author::LOCAL));
    let lens: Arc<dyn architect_surface::Surface> = Arc::new(lighting_lens::Lens::new(actions.clone()));
    let server = server(Arc::new(architect_surface::Joined::new(vec![actions, lens])), None);
    let mut session = Session::with_sets(["core", "lighting"]);
    let mut call = |name: &str, args: Value| {
        server
            .handle(
                &mut session,
                json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }),
            )
            .remove(0)
    };
    for (name, args) in [
        ("lighting_picture", json!({ "secs": 4.0 })),
        ("lighting_picture", json!({})),
        (
            "lighting_place",
            json!({ "item": 99, "lane": 1, "at": { "section": "Nope" }, "look": { "colour": "Red" } }),
        ),
        ("run", json!({ "name": "lighting.picture", "args": { "secs": 4.0 } })),
    ] {
        let reply = call(name, args.clone());
        assert_eq!(reply["result"]["isError"], true, "{name} {args}: {reply}");
    }
}

/// Ignition's server, the lens joined as the app joins it.
fn ignition() -> architect_mcp::Server {
    let actions: Arc<dyn architect_surface::Surface> = Arc::new(action_surface::ActionSurface::new(Nothing(true), session::Author::LOCAL));
    let lens: Arc<dyn architect_surface::Surface> = Arc::new(lighting_lens::Lens::new(actions.clone()));
    crate::server_as(
        &crate::IGNITION,
        Arc::new(architect_surface::Joined::new(vec![actions, lens])),
        None,
    )
}

/// Ignition starts with the lights and its own few, its tool list small
/// enough for a client, and offers no window's, mixer's, editing's, MIDI's,
/// comping's or chart's set (`run` still reaches any action).
#[test]
fn ignition_offers_the_lights_alone_and_its_default_tool_list_fits_a_client() {
    let server = ignition();
    let mut session = Session::default();
    let init = server.handle(
        &mut session,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    assert_eq!(init[0]["result"]["serverInfo"]["name"], "Ignition");
    assert!(init[0]["result"]["instructions"].as_str().unwrap().contains("lighting_check"));
    let offered: Vec<&str> = server.sets().iter().map(|set| set.name.as_str()).collect();
    for never in ["window", "mix", "edit", "midi", "comp", "chart", "core", "more"] {
        assert!(!offered.contains(&never), "{never} is offered: {offered:?}");
    }
    for set in ["ignition", "lighting", "lighting_rig"] {
        assert!(offered.contains(&set), "{set} isn't offered");
    }
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let size = serde_json::to_string(&reply[0]["result"]).unwrap().len();
    let listed = names(reply[0]["result"]["tools"].as_array().unwrap());
    eprintln!("ignition's default tools/list: {size} characters, {} tools", listed.len());
    assert!(size < 150_000, "{size} characters");
    for needed in [
        "lighting_place",
        "lighting_change",
        "lighting_check",
        "lighting_picture",
        "lighting_show_of_song",
        "effect_library_create_effect_file",
        "palette_add_palette",
        "desk_add_look",
        "lighting_busk_look",
        "lighting_busk_looks",
        "transport_play",
        "transport_seek",
        "history_undo",
        "project_file_save_session",
        "read_get_setlist",
    ] {
        assert!(listed.contains(&needed.to_owned()), "{needed}");
    }
    for never in [
        "mixer_set_volume",
        "track_add_track",
        "item_slip_item",
        "workspace_recall_screenset",
        "comping_comp_take",
    ] {
        assert!(!listed.contains(&never.to_owned()), "{never} is a default tool");
    }
}

#[test]
fn ignition_has_a_prompt_for_each_of_its_four_jobs() {
    let server = ignition();
    let mut session = Session::default();
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/list" }));
    let prompts: Vec<&str> = reply[0]["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    for job in [
        "program-a-song",
        "make-an-effect",
        "make-a-look",
        "make-a-busk-look",
        "update-a-song",
    ] {
        assert!(prompts.contains(&job), "{job}: {prompts:?}");
    }
    // Every tool a prompt names is one the server has, or one the app adds.
    let all = names(&ignition().tools(&Session::with_sets(["all"])));
    for prompt in crate::ignition_prompts() {
        for word in prompt.text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let tool_like = word.contains('_')
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                && [
                    "lighting_",
                    "palette_",
                    "desk_",
                    "effect_library_",
                    "project_file_",
                    "history_",
                    "studio_",
                ]
                .iter()
                .any(|p| word.starts_with(p));
            if tool_like && !["studio_use_song", "lighting_setlist"].contains(&word) {
                assert!(all.contains(&word.to_owned()), "{} names {word}, which isn't a tool", prompt.name);
            }
        }
    }
}

/// Session's server over the action table with a window attached, as the
/// app serves it.
fn session() -> architect_mcp::Server {
    let actions: Arc<dyn architect_surface::Surface> = Arc::new(action_surface::ActionSurface::new(Nothing(true), session::Author::LOCAL));
    let notes: Arc<dyn architect_surface::Surface> = Arc::new(song_notes_lens::Notes::new(actions.clone()));
    crate::server_as(
        &crate::SESSION,
        Arc::new(architect_surface::Joined::new(vec![actions, notes])),
        None,
    )
}

/// Session starts with what every multitrack task needs and its tool list
/// fits a client with room to spare (Studio's `core,lighting` is 170k
/// characters and fails `the_recipes_tool_list_is_small_enough_for_a_client`;
/// Ignition's starts at ~130k). It offers no lighting set, none of the
/// window's own by default, and none of the planning that moved to
/// FastTrackStudio.
#[test]
fn session_starts_small_enough_for_a_client_and_offers_no_lighting() {
    let server = session();
    let mut session = Session::default();
    let init = server.handle(
        &mut session,
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
    );
    assert_eq!(init[0]["result"]["serverInfo"]["name"], "Session");
    assert!(init[0]["result"]["instructions"].as_str().unwrap().contains("read_get_project"));
    let offered: Vec<&str> = server.sets().iter().map(|set| set.name.as_str()).collect();
    for never in ["lighting", "lighting_rig", "ignition", "setlist", "core", "more"] {
        assert!(!offered.contains(&never), "{never} is offered: {offered:?}");
    }
    for set in [
        "multitrack",
        "drums",
        "songs",
        "mix",
        "edit",
        "comp",
        "tuning",
        "midi",
        "chart",
        "listen",
        "transport",
        "session",
        "devices",
        "window",
    ] {
        assert!(offered.contains(&set), "{set} isn't offered: {offered:?}");
    }
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }));
    let size = serde_json::to_string(&reply[0]["result"]).unwrap().len();
    let listed = names(reply[0]["result"]["tools"].as_array().unwrap());
    eprintln!("session's start tools/list: {size} characters, {} tools", listed.len());
    let mut heaviest: Vec<(usize, &str)> = reply[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| (serde_json::to_string(tool).unwrap().len(), tool["name"].as_str().unwrap()))
        .collect();
    heaviest.sort_unstable_by(|a, b| b.cmp(a));
    eprintln!("heaviest: {:?}", &heaviest[..heaviest.len().min(14)]);
    assert!(size < SESSION_START_BUDGET, "{size} characters of {SESSION_START_BUDGET}");
    for needed in [
        "read_get_setlist",
        "read_get_tracks",
        "read_get_items",
        "read_get_project",
        "transport_play",
        "mixer_set_volume",
        "mixer_set_trim",
        "mixer_set_polarity",
        "routing_set_send_level",
        "mix_snapshot_take_snapshot",
        "mix_snapshot_recall_snapshot",
        "listen_measure_mix",
        "listen_compare",
        "listen_listen",
        "listen_align_mics",
        "project_file_save_session",
        "history_undo",
        "project_history_mark_history",
        "song_notes_read",
        "song_notes_write",
    ] {
        assert!(listed.contains(&needed.to_owned()), "{needed} isn't a start tool");
    }
    // Never a lighting tool, a team's or an event's, or a window's own at the start.
    for never in [
        "lighting_place",
        "desk_add_look",
        "effect_library_create_effect_file",
        "setlist_put_event",
        "setlist_put_team",
        "setlist_put_person",
        "setlist_publish_setlist",
        "workspace_recall_screenset",
    ] {
        assert!(!listed.contains(&never.to_owned()), "{never} is a start tool");
    }
    // The mixer, editing and comping are one `tools` away.
    let all = names(&server.tools(&Session::with_sets([
        "songs", "mix", "edit", "comp", "tuning", "midi", "chart", "listen",
    ])));
    for later in [
        "setlist_add_entry",
        "setlist_move_entry",
        "setlist_set_entry_transition",
        "perform_open_setlist",
        "routing_add_send",
        "mix_read_compare_mixes",
        "effects_add_block",
        "effects_set_block_parameter",
        "item_split_item",
        "comping_create_comp",
        "edit_level",
        "edit_read_events",
        "chart_set_chart_text",
        "midi_item_add_notes",
        "mix_variants_add_mix_variant",
        "tuner_analyse_takes",
        "tuning_snap_tuned_notes",
        "tuning_read_propose_tuning",
    ] {
        assert!(all.contains(&later.to_owned()), "{later} isn't offered on request");
    }
}

/// What a Session start list may weigh: a client holds 200,000 characters
/// of tools beside everything else it knows.
const SESSION_START_BUDGET: usize = 36_000;
/// And with `drums` beside it: a third of it is the preview, whose schema
/// holds every request it can try.
const DRUMS_BUDGET: usize = 100_000;

/// An agent can only call what its client lists: the kit's editing names
/// nothing that the start tools and `drums` don't hold, and stays small.
#[test]
fn a_kit_is_edited_with_the_start_tools_and_one_set_more() {
    let server = session();
    let tools = server.tools(&Session::with_sets(["multitrack", "drums"]));
    let size = serde_json::to_string(&tools).unwrap().len();
    eprintln!("multitrack and drums: {size} characters, {} tools", tools.len());
    assert!(size < DRUMS_BUDGET, "{size} characters");
    let offered = names(&tools);
    let all = names(&server.tools(&Session::with_sets(["all"])));
    let prompt = crate::session_prompts()
        .into_iter()
        .find(|prompt| prompt.name == "edit-drums")
        .expect("the drums' prompt");
    assert!(prompt.text.contains(r#"tools {sets: ["drums"]}"#), "it says which set to ask for");
    for word in prompt
        .text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| all.contains(&(*word).to_owned()))
    {
        assert!(offered.contains(&word.to_owned()), "{word} isn't offered");
    }
}

#[test]
fn session_has_a_prompt_for_each_of_its_jobs_and_each_names_real_tools() {
    let server = session();
    let mut session = Session::default();
    let reply = server.handle(&mut session, json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/list" }));
    let prompts: Vec<&str> = reply[0]["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    for job in [
        "mix-a-song",
        "master-a-song",
        "mix-drums",
        "edit-drums",
        "edit-and-comp",
        "tune-a-vocal",
        "prep-a-setlist",
        "update-chart-and-lyrics",
        "explain-refusal",
    ] {
        assert!(prompts.contains(&job), "{job}: {prompts:?}");
    }
    assert!(
        crate::session_prompts()
            .iter()
            .find(|prompt| prompt.name == "mix-drums")
            .unwrap()
            .text
            .contains("drum-mixing"),
        "mix-drums points at the workflow"
    );
    // Every tool a prompt names is a tool of an action there is (or one the app adds).
    let all = names(&server.tools(&Session::with_sets(["all"])));
    let contracts: Vec<String> = CATALOG.iter().map(|entry| entry.name.contract.to_string()).collect();
    for prompt in crate::session_prompts() {
        for word in prompt.text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
            let tool_like = word.contains('_')
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
                && contracts.iter().any(|contract| word.starts_with(&format!("{contract}_")));
            if tool_like && !word.starts_with("studio_") {
                assert!(all.contains(&word.to_owned()), "{} names {word}, which isn't a tool", prompt.name);
            }
        }
    }
}

/// The mixing guide names the tool for each question that comes up in a mix,
/// so nobody writes a script for what Session has (#2970), and links the
/// skill's lessons instead of repeating them.
#[test]
fn the_mixing_guides_say_which_tool_answers_what() {
    let prompts = crate::session_prompts();
    let text = |name: &str| &prompts.iter().find(|prompt| prompt.name == name).unwrap().text;
    for (question, tool) in [
        ("Did that change help", "listen_compare"),
        ("What does this drum sound like", "listen_listen_hits"),
        ("How does it compare with the reference", "listen_compare_sounds"),
        ("Why is it so loud", "listen_trace_sound"),
        ("Can the owner hear it", "listen_render_points"),
        ("only what matters", "changed: true"),
        ("One change, one undo", "batch {label"),
        ("check the file", "project_file_check_saved_session"),
    ] {
        let line = text("mix-a-song").lines().find(|line| line.contains(question));
        assert!(line.is_some_and(|line| line.contains(tool)), "{question}: {line:?}");
    }
    let master = text("master-a-song");
    assert!(
        master.find("owner: \"mastering\"") < master.find("owner: \"master\""),
        "the section first"
    );
    assert!(master.contains("mastering: true"), "its export says so");
    let plain_mix = master.find("listen_start_bounce {sample").unwrap();
    let compared = master.find("listen_compare_sounds").unwrap();
    assert!(plain_mix < compared && compared < master.find("Hand over").unwrap());
    for (wanted, said) in [
        ("one wait", "listen_read_bounce {within: 600}"),
        ("copies to judge by", "matched: true"),
        ("the short answer", "short: true}"),
    ] {
        assert!(master.contains(said), "{wanted}");
    }
    // The engine refuses any other id.
    let added = master.split_once("block: {id: \"").expect("the guide adds a block").1;
    let id = added.split_once('"').unwrap().0;
    assert!(id.parse::<u64>().is_ok(), "a block's id is a number: {id}");
    for guide in ["mix-a-song", "master-a-song"] {
        assert!(text(guide).contains("session-mixing"), "{guide} links the lessons");
    }
}

/// The calls the mixing guides spell out are taken as they're written there.
#[test]
fn the_mixing_guides_calls_are_taken_as_written() {
    let server = session();
    let chorus = json!({ "from": { "section": "Chorus" }, "to": { "section": "Chorus" } });
    let off = json!({ "owner": "master", "layer": "Main", "block": "7", "bypass": true });
    let change = json!({ "action": "effects.bypass_block", "owner": "master", "layer": "Main", "block": "7", "bypass": false });
    let ceiling = json!({ "action": "effects.set_block_parameter", "owner": "master", "layer": "Main", "block": "7", "parameter": "ceiling", "value": -1 });
    let limiter = json!({
        "action": "effects.add_block", "owner": "mastering", "layer": "Main",
        "block": { "id": "901", "kind": { "signal": "master-limiter" }, "params": { "in_gain": 3, "ceiling": -1 } },
    });
    let named = json!({ "action": "effect_settings.set_effect_settings", "slot": 901, "settings": { "in_gain": 3 } });
    let mix = json!({ "file": { "path": "Renders/Mix.wav" } });
    let seconds = json!({ "from": 10.0, "to": 14.0 });
    for (name, args) in [
        ("mix_check_check_mix", json!({ "listen": seconds })),
        (
            "listen_compare",
            json!({ "span": chorus, "source": { "hears": "solo", "tracks": [2, 3] } }),
        ),
        (
            "listen_compare",
            json!({ "span": chorus, "change": [change, ceiling], "inline": true }),
        ),
        ("listen_listen_hits", json!({ "sum": 2, "of": { "section": "Chorus" } })),
        (
            "listen_listen",
            json!({ "points": [{ "track": 2, "at": "pre_fx" }, { "track": 2, "at": "post_fx" }, { "track": 2, "at": "post_fader" }], "span": seconds }),
        ),
        ("listen_trace_sound", json!({ "tracks": [2], "at": 12.0 })),
        ("listen_measure_mix", json!({ "span": seconds, "tracks": [2] })),
        ("listen_measure_sections", json!({})),
        (
            "listen_compare_sounds",
            json!({ "a": mix, "b": { "file": { "path": "Renders/Master.wav" } }, "short": true }),
        ),
        ("listen_read_bounce", json!({ "within": 600 })),
        ("listen_compare", json!({ "span": chorus, "change": [change], "short": true })),
        (
            "listen_render_points",
            json!({ "points": [{ "track": 2, "at": "post_fader" }], "span": seconds, "folder": "/tmp/points", "master": "mix" }),
        ),
        ("read_get_setlist", json!({})),
        ("effects_read_list_chains", json!({})),
        ("effects_read_get_chain", json!({ "owner": "master" })),
        ("plugin_query_list_effect_parameters", json!({ "slot": 7, "changed": true })),
        (
            "listen_start_bounce",
            json!({ "versions": [{ "name": "Mix" }, { "name": "Master", "change": [change, ceiling] }] }),
        ),
        (
            "listen_start_bounce",
            json!({ "sample": "float32", "matched": true, "versions": [{ "name": "Mix" }, { "name": "Master", "mastering": true, "change": [limiter, named] }] }),
        ),
        (
            "batch",
            json!({ "label": "Snare forward", "calls": [{ "name": "mixer.set_volume", "args": { "id": 2, "gain": 1.2 } }, { "name": "effects.bypass_block", "args": off }] }),
        ),
        ("project_history_begin_history_step", json!({ "name": "Snare" })),
        ("project_history_end_history_step", json!({ "name": "Snare" })),
        ("project_file_check_saved_session", json!({ "path": "/tmp/song.ftsession" })),
    ] {
        let reply = server.handle(
            &mut Session::with_sets(["all"]),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } }),
        );
        let answer = &reply[0]["result"];
        assert!(answer.is_object() && answer["isError"] != true, "{name} {args}: {}", reply[0]);
    }
}

/// Each app offers the workflows it has the tools for, none that can't be
/// begun yet, and each prompt asks for the sets it needs.
#[test]
fn an_app_has_a_prompt_for_each_workflow_it_has_the_tools_for() {
    let offers = |server: architect_mcp::Server| {
        let reply = server.handle(
            &mut Session::default(),
            json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/list" }),
        );
        let prompts = reply[0]["result"]["prompts"].as_array().unwrap().clone();
        let names: Vec<String> = prompts.iter().map(|prompt| prompt["name"].as_str().unwrap().to_owned()).collect();
        ["mix-a-kit", "comp-takes", "lighting-from-chart", "chart-from-recording"]
            .into_iter()
            .filter(|workflow| names.iter().any(|name| name == workflow))
            .collect::<Vec<_>>()
    };
    assert_eq!(offers(session()), ["mix-a-kit", "comp-takes"]);
    assert_eq!(offers(ignition()), ["lighting-from-chart"]);
    let told = json!({ "jsonrpc": "2.0", "id": 1, "method": "prompts/get", "params": { "name": "comp-takes", "arguments": { "group": "7", "stretches": "[]" } } });
    let reply = session().handle(&mut Session::default(), told).pop().unwrap();
    let text = reply.pointer("/result/messages/0/content/text").and_then(Value::as_str).unwrap();
    assert!(text.contains(r#"tools {sets: ["workflow", "comp", "listen"]}"#), "{text}");
    assert!(text.contains("group: 7") && text.contains("workflow_begin"), "{text}");
}
