//! Old Studio's golden template as data: the classification config, and
//! per structural path its colour, icon, bus routing and slot band; the
//! bus tree. Read-only use of dynamic-template's public API at 6985ad98f.
use dynamic_template::buses::{bus_for_path, is_attachment_point, BUS_TREE};
use dynamic_template::colors::color_for_path;
use dynamic_template::icons::icon_for_path;
use serde_json::{json, Value};

fn walk(g: &monarchy::Group<dynamic_template::ItemMetadata>, path: &mut Vec<String>, out: &mut Vec<Value>) {
    path.push(g.name.clone());
    let p: Vec<&str> = path.iter().map(String::as_str).collect();
    let band = music_catalog::groups::SLOT_BANDS
        .iter()
        .find(|b| b.path.len() == p.len() && b.path.iter().zip(&p).all(|(a, c)| a.eq_ignore_ascii_case(c)))
        .map(|b| b.label);
    out.push(json!({
        "path": path.clone(),
        "color": color_for_path(&p).map(|c| c.to_hex_string()),
        "icon": icon_for_path(&p).map(|i| format!("{i:?}")),
        "attach": is_attachment_point(path),
        "bus": if is_attachment_point(path) { bus_for_path(path) } else { None },
        "band": band,
    }));
    for child in &g.groups {
        walk(child, path, out);
    }
    path.pop();
}

fn main() {
    let config = dynamic_template::default_config();
    let mut paths = Vec::new();
    for g in &config.groups {
        walk(g, &mut Vec::new(), &mut paths);
    }
    let buses: Vec<Value> = BUS_TREE
        .iter()
        .map(|b| json!({
            "name": b.name, "parent": b.parent, "channels": b.channels,
            "sources": b.sources, "aliases": b.aliases,
            "materialize": format!("{:?}", b.materialize),
            "color": b.color_hex(),
        }))
        .collect();
    let out = json!({
        "config": serde_json::to_value(&config).expect("config serializes"),
        "paths": paths,
        "buses": buses,
    });
    println!("{}", serde_json::to_string_pretty(&out).expect("json"));
}
