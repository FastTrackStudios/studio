//! Opens one `.rpp` named by `RPP_FILE` and prints what landed and what
//! wasn't carried, by kind. Skipped when `RPP_FILE` isn't set.

use std::collections::BTreeMap;

#[test]
fn opens_the_file_rpp_file_names() {
    let Some(path) = std::env::var_os("RPP_FILE") else { return };
    let text = std::fs::read_to_string(&path).expect("readable");
    let file = rpp::parse_project_text(&text).expect("it parses");
    let opened = rpp_to_project::open(&file);
    let state = project::ProjectState::default().apply_all(&opened.actions).expect("it builds");
    let mut kinds: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for note in &opened.not_carried {
        let kind = serde_json::to_value(&note.what).expect("JSON")["what"].as_str().expect("a kind").to_owned();
        let entry = kinds.entry(kind).or_insert_with(|| (0, format!("{:?}: {}", note.place, note.what)));
        entry.0 += 1;
    }
    println!("actions {}", opened.actions.len());
    println!("state {}", serde_json::to_string(&serde_json::json!({
        "tracks": state.tracks.len(),
        "items": state.items.all().len(),
        "effect_chains": serde_json::to_value(&state.effects).map(|v| v.to_string().len()).unwrap_or(0),
        "sends": state.routing.sends().len(),
        "envelopes": state.automation.envelopes().len(),
        "points": state.automation.envelopes().iter().map(|e| e.points.len()).sum::<usize>(),
    })).unwrap());
    let mut targets: BTreeMap<String, usize> = BTreeMap::new();
    for envelope in state.automation.envelopes() {
        let target = format!("{:?}", envelope.target).replace("Address { target: ", "");
        *targets.entry(target.split(['(', ' ']).next().unwrap_or_default().to_owned()).or_default() += 1;
    }
    println!("envelopes by target {targets:?}");
    for (kind, (count, example)) in kinds {
        println!("not carried {kind} x{count}: {example}");
    }
}
