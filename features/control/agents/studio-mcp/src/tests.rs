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
    assert!(bytes < 20_000, "{bytes} bytes");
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
/// lens joined as the apps join it: under 160,000 characters, an agent's
/// client taking 200,000 (it was 273,744 with the rig and the cue list by
/// hand in the set; 130,216 since they're `lighting_rig`; 150,158 with
/// `transport_link`'s connect and find, past the 150,000 this held before).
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
    assert!(size < 160_000, "{size} characters");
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
