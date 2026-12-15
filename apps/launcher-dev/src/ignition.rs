//! Ignition's main page (the Console) without the engine: a desk made from
//! the repo's own libraries (the Ignition looks and presets, the effect
//! library's tags, a venue's colour palettes) and a busk put in a state.
//! The stage's feed is Studio's own visualizer (`visualizer-3d`, drawn by the
//! app), so here the stage area is left empty; shoot the page in Studio to
//! see it with the stage. What the page asks of the desk is printed.
//!
//! The state is words joined by commas: `auto`, `plan`, `queued`, `blind`,
//! `pending` (an energy and a focus waiting for GO), `e=0.8`,
//! `look=Peak Chaos`.

use std::path::{Path, PathBuf};

use dioxus::prelude::*;
use launcher_model::busk::{Busk, Focus, GoMode, Hold, View};
use launcher_model::desk::{ColourPreset, PhoneDesk};
use launcher_model::ignition::{Mode, Shows};
use launcher_model::live_fx::LightAsk;
use launcher_model::looks::{PhoneLook, Step};
use launcher_model::navigation::Tab;

/// The repo's folder the libraries are read from (`LAUNCHER_REPO`, else here).
fn repo() -> PathBuf {
    std::env::var_os("LAUNCHER_REPO").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

/// The effect library's effects and their tags (each `.luau`'s `tags = {…}`).
fn effects(folder: &Path) -> Vec<(String, Vec<String>)> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut out: Vec<(String, Vec<String>)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "luau") && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('_')))
        .filter_map(|p| {
            let text = std::fs::read_to_string(&p).ok()?;
            // As Studio reads them: the file's kind, weight and tags.
            let field = |key: &str| text.lines().find_map(|l| l.trim().strip_prefix(key)?.trim_start().strip_prefix('=').map(|v| v.trim().trim_end_matches(',').trim_matches('"').to_owned()));
            let mut tags: Vec<String> = [field("kind"), field("weight")].into_iter().flatten().collect();
            if let Some(line) = text.lines().find(|l| l.trim_start().starts_with("tags")) {
                let inside = line.split_once('{').and_then(|(_, rest)| rest.split_once('}')).map_or("", |(inside, _)| inside);
                tags.extend(inside.split(',').map(|t| t.trim().trim_matches('"').to_owned()).filter(|t| !t.is_empty()));
            }
            Some((p.file_stem()?.to_string_lossy().replace('-', " "), tags))
        })
        .collect();
    out.sort();
    out
}

/// A venue's colour palettes, name → CSS colour.
fn palettes(file: &Path) -> Vec<(String, String)> {
    let Ok(text) = std::fs::read_to_string(file) else { return Vec::new() };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    value["colors"]
        .as_array()
        .map(|all| {
            all.iter()
                .filter_map(|c| {
                    let byte = |k: &str| (c[k].as_f64().unwrap_or(0.0).clamp(0.0, 1.0) * 255.0).round() as u8;
                    Some((c["name"].as_str()?.to_owned(), format!("#{:02x}{:02x}{:02x}", byte("red"), byte("green"), byte("blue"))))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The desk: Ignition's library looks and presets, the effects' tags.
pub fn desk() -> PhoneDesk {
    let library = ignition_library::Library::shared();
    let root = repo();
    let swatches = palettes(&root.join("features/lighting/shared/lighting-data/data/venues/norco/palettes.json"));
    let swatch = |name: &str| swatches.iter().find(|(n, _)| n == name).map_or_else(|| "#26262c".to_owned(), |(_, c)| c.clone());
    let looks = library
        .looks
        .values()
        .filter(|look| !look.steps.is_empty())
        .enumerate()
        .map(|(n, look)| PhoneLook {
            id: n as u32 + 1,
            name: look.name.clone(),
            steps: look.steps.iter().enumerate().map(|(i, s)| Step { id: i as u8, name: s.name.clone(), at: s.at }).collect(),
            ..PhoneLook::default()
        })
        .collect();
    let presets = library
        .presets
        .values()
        .map(|p| ColourPreset {
            name: p.name.clone(),
            colours: ["back", "accent", "front", "hit"].iter().filter_map(|slot| p.slots.get(*slot)).map(|name| (name.clone(), swatch(name))).collect(),
        })
        .collect();
    PhoneDesk {
        looks,
        presets,
        library: effects(&root.join("features/lighting/effects/light-effect-library/library")),
        points: ["Stage left", "Centre", "Stage right", "Keys", "Drums"].iter().map(|p| (*p).to_owned()).collect(),
        ..PhoneDesk::default()
    }
}

/// The busk in `state`: Cinematic Hang at Bloom, lead centre, the walk-in held.
pub fn busk(state: &str, desk: &PhoneDesk) -> Busk {
    let mut busk = Busk::default();
    (busk.auto, busk.energy, busk.focus, busk.hold) = (false, 0.5, Focus::Lead.at(), Some(Hold::WalkIn));
    busk.leads = vec!["Centre".to_owned()];
    busk.look = Some("Cinematic Hang".to_owned());
    for word in state.split(',').map(str::trim).filter(|w| !w.is_empty()) {
        match word.split_once('=') {
            Some(("e", v)) => busk.energy = v.parse().unwrap_or(0.5),
            Some(("look", v)) => busk.look = Some(v.to_owned()),
            _ => match word {
                "auto" => busk.auto = true,
                "plan" => busk.plan_mode = true,
                "taken" => busk.taken.energy = true,
                "queued" => (busk.view, busk.go) = (View::Queued, GoMode::Queued),
                "blind" => (busk.view, busk.go) = (View::Blind, GoMode::Queued),
                "pending" => {
                    if busk.view == View::Live {
                        (busk.view, busk.go) = (View::Queued, GoMode::Queued);
                    }
                    busk.pending.energy = Some(0.8);
                    busk.pending.focus = Some(Focus::All.at());
                }
                _ => eprintln!("launcher-dev: no busk state {word:?}"),
            },
        }
    }
    // The look's own colour preset.
    if let Some((_, look)) = busk.look.as_deref().and_then(|name| ignition_library::Library::shared().look_named(name)) {
        let wanted = ignition_library::Library::shared().presets.get(&look.default_preset).map(|p| p.name.clone());
        busk.preset = desk.presets.iter().position(|p| Some(&p.name) == wanted.as_ref()).unwrap_or(0);
    }
    busk
}

/// Ignition's first tab, busking, on the desk and busk above.
#[component]
pub fn DevIgnition(state: String) -> Element {
    let desk = use_hook(desk);
    let made = busk(&state, &desk);
    use_context_provider(|| launcher_view::BuskShared(Signal::new(made)));
    rsx! {
        launcher_view::LightsView {
            tab: Tab::Ignition,
            start: Some(Mode::Manual),
            desk: Some(desk.clone()),
            shows: Shows::default(),
            venue: Some("Room138".to_owned()),
            status: String::new(),
            on_light: move |ask: LightAsk| match ask {
                LightAsk::Drives(_) => {}
                other => eprintln!("launcher-dev: Studio would {other:?}"),
            },
            // Studio's visualizer isn't here: the stage area stays empty.
            feed: rsx! {},
        }
    }
}
