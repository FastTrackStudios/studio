//! Opens one `.rpp` named by `RPP_FILE` and prints what landed and what
//! wasn't carried, by kind. Skipped when `RPP_FILE` isn't set.

use std::collections::BTreeMap;

#[test]
fn opens_the_file_rpp_file_names() {
    let Some(path) = std::env::var_os("RPP_FILE") else { return };
    let text = std::fs::read_to_string(&path).expect("readable");
    let file = rpp::parse_project_text(&text).expect("it parses");
    let opened = crate::open(&file);
    let state = project::ProjectState::default().apply_all(&opened.actions).expect("it builds");
    let mut kinds: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for note in &opened.not_carried {
        let kind = serde_json::to_value(&note.what).expect("JSON")["what"]
            .as_str()
            .expect("a kind")
            .to_owned();
        let entry = kinds.entry(kind).or_insert_with(|| (0, format!("{:?}: {}", note.place, note.what)));
        entry.0 += 1;
    }
    println!("actions {}", opened.actions.len());
    println!(
        "state {}",
        serde_json::to_string(&serde_json::json!({
            "tracks": state.tracks.len(),
            "items": state.items.all().len(),
            "effect_chains": serde_json::to_value(&state.effects).map(|v| v.to_string().len()).unwrap_or(0),
            "sends": state.routing.sends().len(),
            "envelopes": state.automation.envelopes().len(),
            "points": state.automation.envelopes().iter().map(|e| e.points.len()).sum::<usize>(),
        }))
        .unwrap()
    );
    let mut targets: BTreeMap<String, usize> = BTreeMap::new();
    for envelope in state.automation.envelopes() {
        let target = format!("{:?}", envelope.target).replace("Address { target: ", "");
        *targets
            .entry(target.split(['(', ' ']).next().unwrap_or_default().to_owned())
            .or_default() += 1;
    }
    println!("envelopes by target {targets:?}");
    if std::env::var_os("RPP_ENVELOPES").is_some() {
        for envelope in state.automation.envelopes() {
            println!("envelope {:?}: {} points", envelope.target, envelope.points.len());
        }
    }
    // Each effect by its format, and how many keep their plug-in's own state.
    let mut effects: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let chains = serde_json::to_value(&state.effects).expect("JSON");
    let mut blocks = Vec::new();
    collect_blocks(&chains, &mut blocks);
    for block in blocks {
        let format = serde_json::from_value::<signal::BlockKind>(block["kind"].clone())
            .map(|kind| kind.processor().format.prefix().to_owned())
            .unwrap_or_else(|_| block["kind"].to_string());
        // Its own state: base64 (REAPER's text of it, kept for one no host reads here, isn't).
        let own = block["state"].as_str().is_some_and(|state| {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD.decode(state).is_ok()
        });
        if !own && matches!(format.as_str(), "vst3" | "clap") {
            println!("no state of its own: {} {}", block["name"], block["kind"]);
        }
        let entry = effects.entry(format).or_default();
        entry.0 += 1;
        entry.1 += usize::from(own);
    }
    println!("effects by format (count, with their own state) {effects:?}");
    for (kind, (count, example)) in kinds {
        println!("not carried {kind} x{count}: {example}");
    }
}

/// Every block in `value` (anything with a `kind` and an `id`).
fn collect_blocks<'a>(value: &'a serde_json::Value, into: &mut Vec<&'a serde_json::Value>) {
    match value {
        serde_json::Value::Object(map) => {
            if map.contains_key("kind") && map.contains_key("id") {
                into.push(value);
            }
            map.values().for_each(|inner| collect_blocks(inner, into));
        }
        serde_json::Value::Array(list) => list.iter().for_each(|inner| collect_blocks(inner, into)),
        _ => {}
    }
}
