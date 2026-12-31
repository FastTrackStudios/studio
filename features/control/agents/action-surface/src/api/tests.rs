use std::path::PathBuf;

use super::*;

fn repository(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..").join(path)
}

/// A table of one action, `mixer.set_volume`, taking `input`.
fn table(input: Value) -> Value {
    let definitions = json!({
        "Track": { "type": "integer", "minimum": 0 },
        "Law": { "type": "string", "enum": ["linear", "power"] },
        "Any": true,
        "Tree": { "type": "object", "properties": { "in": { "$ref": "#/$defs/Tree" }, "gain": { "type": "number" } } },
    });
    json!({ "version": "1.0", "contracts": { "mixer": { "actions": { "set_volume": { "effect": "changes", "needs": "edit", "since": "1.0", "input": input } }, "definitions": definitions } } })
}

fn volume() -> Value {
    json!({ "type": "object", "properties": { "id": { "$ref": "#/$defs/Track" }, "gain": { "type": "number", "minimum": 0.0, "maximum": 4.0 }, "law": { "$ref": "#/$defs/Law" } }, "required": ["id", "gain"] })
}

/// Anything by a definition's name is still anything.
#[test]
fn what_takes_anything_by_name_takes_what_it_did() {
    let named = table(json!({ "type": "object", "properties": { "with": { "$ref": "#/$defs/Any" } }, "required": [] }));
    assert_eq!(breaks(&named, &named, &[]), Vec::<String>::new());
}

/// What changing the action's input with `change` breaks.
fn broken(change: impl FnOnce(&mut Value)) -> Vec<String> {
    let before = table(volume());
    let mut now = before.clone();
    change(&mut now["contracts"]["mixer"]);
    breaks(&before, &now, &[])
}

fn input(mixer: &mut Value) -> &mut Value {
    &mut mixer["actions"]["set_volume"]["input"]
}

/// The published table against the one there is: red on what would break a
/// caller. What's only new passes and asks for a minor version.
///
/// `UPDATE_API=1 cargo test -p action-surface --lib api` publishes the
/// table as it is, once what broke has an alias, a deprecation or a major
/// version.
#[test]
fn the_action_table_breaks_no_caller_of_the_published_one() {
    let now = published();
    let path = repository("reference/api/actions.json");
    if std::env::var_os("UPDATE_API").is_some() {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(&path, written(&now)).expect("written");
        let page_path = repository("docs/api/ACTIONS.md");
        std::fs::create_dir_all(page_path.parent().expect("a folder")).expect("made");
        std::fs::write(page_path, page()).expect("written");
    }
    let text = std::fs::read_to_string(&path).expect("reference/api/actions.json: publish it with UPDATE_API=1");
    let before: Value = serde_json::from_str(&text).expect("the published table is JSON");
    let major = |table: &Value| {
        table["version"]
            .as_str()
            .and_then(|version| version.split('.').next().map(str::to_owned))
    };
    let broken = breaks(&before, &now, actions::ALIASES);
    assert!(
        broken.is_empty() || major(&before) != major(&now),
        "a caller of the published actions would break:\n- {}",
        broken.join("\n- ")
    );
    let added = additions(&before, &now);
    if !added.is_empty() && before["version"] == now["version"] {
        println!(
            "new since version {}: a minor version (`API_VERSION`, and `ARRIVED` for an action), then UPDATE_API=1:\n- {}",
            before["version"],
            added.join("\n- ")
        );
    }
}

/// Every action has a schema of its own (not its whole contract's, nor
/// nothing at all) and words that say what it does.
#[test]
fn every_action_has_its_own_schema_and_a_summary() {
    let mut without = Vec::new();
    for entry in CATALOG {
        let schema = serde_json::to_value((entry.schema)()).expect("a schema is JSON");
        let (input, description) = input_of(&schema, entry.name.action);
        // One that takes nothing still says so; one not found is `{"type": "object"}` alone.
        if input.as_object().is_none_or(|fields| fields.len() == 1) {
            without.push(format!("{} has no schema of its own", entry.name));
        }
        if description.trim().is_empty() {
            without.push(format!("{} doesn't say what it does: give its variant a doc comment", entry.name));
        }
    }
    assert!(without.is_empty(), "{}", without.join("\n"));
}

#[test]
fn a_removed_or_renamed_action_breaks_naming_the_alias_to_add() {
    let before = table(volume());
    let mut now = before.clone();
    let actions = now["contracts"]["mixer"]["actions"].as_object_mut().expect("actions");
    let action = actions.remove("set_volume").expect("there");
    actions.insert("set_gain".into(), action);
    let broken = breaks(&before, &now, &[]);
    assert!(
        broken.len() == 1 && broken[0].starts_with("mixer.set_volume is gone") && broken[0].contains("ALIASES"),
        "{broken:?}"
    );
    let alias = |new| {
        [Alias {
            old: "mixer.set_volume",
            new,
            since: API_VERSION,
            removed_in: 2,
        }]
    };
    assert_eq!(breaks(&before, &now, &alias("mixer.set_gain")), Vec::<String>::new());
    assert_eq!(
        breaks(&before, &now, &alias("mixer.set_level")).len(),
        1,
        "an alias of nothing is no alias"
    );
    assert_eq!(additions(&before, &now), ["mixer.set_gain is new"]);
}

#[test]
fn what_takes_more_than_it_did_breaks_nobody() {
    assert_eq!(broken(|_| {}), Vec::<String>::new());
    // A new optional field asks for a minor version.
    let before = table(volume());
    let mut now = before.clone();
    input(&mut now["contracts"]["mixer"])["properties"]["ramp"] = json!({ "type": "number" });
    assert_eq!(
        (breaks(&before, &now, &[]), additions(&before, &now)),
        (vec![], vec!["mixer.set_volume takes `ramp`".to_owned()])
    );
    assert!(
        broken(|mixer| mixer["definitions"]["Law"]["enum"] = json!(["linear", "power", "sine"])).is_empty(),
        "another value"
    );
    assert!(
        broken(|mixer| input(mixer)["properties"]["gain"]["maximum"] = json!(8.0)).is_empty(),
        "a wider range"
    );
    assert!(broken(|mixer| input(mixer)["required"] = json!(["id"])).is_empty(), "less needed");
    assert!(
        broken(|mixer| input(mixer)["properties"]["id"] = json!({ "anyOf": [{ "$ref": "#/$defs/Track" }, { "type": "null" }] })).is_empty(),
        "one more way"
    );
    assert!(
        broken(|mixer| mixer["definitions"]["Law"] = json!({ "oneOf": [{ "const": "linear" }, { "const": "power" }] })).is_empty(),
        "the same values, each with words"
    );
    assert!(
        broken(|mixer| mixer["actions"]["set_volume"]["effect"] = json!("reads")).is_empty(),
        "does less"
    );
}

#[test]
fn what_takes_less_than_it_did_breaks_saying_where() {
    let says = |broken: Vec<String>, what: &str| assert!(broken.len() == 1 && broken[0].contains(what), "{what}: {broken:?}");
    says(
        broken(|mixer| drop(input(mixer)["properties"].as_object_mut().expect("fields").remove("law"))),
        "no `law` any more",
    );
    says(
        broken(|mixer| input(mixer)["required"] = json!(["id", "gain", "law"])),
        "needs `law` now",
    );
    says(
        broken(|mixer| input(mixer)["properties"]["gain"]["maximum"] = json!(2.0)),
        "`gain` is at most 2",
    );
    says(
        broken(|mixer| input(mixer)["properties"]["gain"]["type"] = json!("integer")),
        "`gain` was number",
    );
    says(
        broken(|mixer| mixer["definitions"]["Law"]["enum"] = json!(["linear"])),
        "`law` can't be \"power\"",
    );
    says(
        broken(|mixer| mixer["definitions"]["Law"] = json!({ "oneOf": [{ "const": "linear" }] })),
        "`law` can't be \"power\"",
    );
    says(
        broken(|mixer| mixer["definitions"]["Track"] = json!({ "type": "string" })),
        "`id` was integer",
    );
    says(
        broken(|mixer| mixer["actions"]["set_volume"]["effect"] = json!("destroys")),
        "\"destroys\" now",
    );
    says(
        broken(|mixer| mixer["actions"]["set_volume"]["needs"] = json!("transport")),
        "permission",
    );
}

#[test]
fn a_definition_that_holds_itself_is_compared_once() {
    let tree = || table(json!({ "type": "object", "properties": { "tree": { "$ref": "#/$defs/Tree" } } }));
    assert_eq!(breaks(&tree(), &tree(), &[]), Vec::<String>::new());
    let mut now = tree();
    now["contracts"]["mixer"]["definitions"]["Tree"]["properties"]["gain"]["type"] = json!("string");
    let broken = breaks(&tree(), &now, &[]);
    assert!(broken.len() == 1 && broken[0].contains("`gain` was number"), "{broken:?}");
}

#[test]
fn a_table_written_a_line_an_action_reads_back_as_itself() {
    let mut table = table(volume());
    table["contracts"]["read"] = json!({ "actions": {}, "definitions": {} });
    let text = written(&table);
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), table, "{text}");
    assert_eq!(text.lines().filter(|line| line.contains("set_volume")).count(), 1);
    assert_eq!(
        sentence("Play, or stop\nwhen playing. Then more.\n\nMore."),
        "Play, or stop when playing."
    );
}
