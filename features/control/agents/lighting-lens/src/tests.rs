use std::sync::{Arc, Mutex, PoisonError};

use actions::{Refusal, Request};
use architect_surface::{Class, Surface, Value};
use project::ProjectState;
use serde_json::json;

use crate::{Known, Lens};

/// The project as a document holds it, changed by each action's own rule
/// (`ProjectState::apply`), read back whole.
#[derive(Default)]
struct Document(Mutex<(ProjectState, Vec<ProjectState>)>, Mutex<Value>);

impl action_surface::Runner for Document {
    fn run(&self, request: Request) -> Result<Option<Value>, Refusal> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let name = request.action.name().to_string();
        match name.as_str() {
            "read.get_project" => return Ok(Some(serde_json::to_value(&held.0).unwrap())),
            // What the engine answers: the chart's summary, set by the test.
            "read.get_chart" => return Ok(Some(self.1.lock().unwrap().clone())),
            "history.undo" => {
                if let Some(before) = held.1.pop() {
                    held.0 = before;
                }
                return Ok(None);
            }
            "watch.changes_since" => return Ok(Some(json!({ "next": held.1.len(), "actions": [], "lost": false }))),
            "project_history.begin_history_step" | "project_history.end_history_step" => return Ok(None),
            // The engine's starting desk, as it makes it (apps/studio/engine-assembly
            // parts/lighting.rs), one step.
            "desk_convert.desk_from_rig" | "desk_convert.refresh_desk" => {
                let refresh = name == "desk_convert.refresh_desk";
                let project = held.0.clone();
                if !refresh && !project.show.desk.columns.is_empty() {
                    return Err(Refusal::Playback(playback::PlaybackError::HasADesk));
                }
                let effects: Vec<(String, bool)> = light_show::contract::library_from_contract(&project.show.library)
                    .map(|(profile, _)| profile.effects.iter().map(|(n, r)| (n.clone(), r.timing.once)).collect())
                    .unwrap_or_default();
                let made = desk_items::starting_desk(
                    &project.patch,
                    &project.fixtures,
                    &project.show.palettes,
                    &effects,
                    &project.show.library.scenes.keys().cloned().collect::<Vec<_>>(),
                );
                let mut next = project.clone();
                next.show.palettes.palettes.extend(
                    made.palettes
                        .iter()
                        .filter(|p| project.show.palettes.get(p.kind(), &p.name).is_none())
                        .cloned(),
                );
                for (name, palettes) in &made.scenes {
                    next.show
                        .library
                        .scenes
                        .insert(name.clone(), show::Json(serde_json::to_string(palettes).unwrap()));
                }
                next.show.desk = if refresh {
                    desk_items::refreshed(&project.show.desk, &made.desk)
                } else {
                    made.desk
                };
                let before = std::mem::replace(&mut held.0, next);
                held.1.push(before);
                return Ok(Some(
                    json!({ "palettes_made": made.palettes.iter().map(|p| p.name.clone()).collect::<Vec<_>>() }),
                ));
            }
            _ => {}
        }
        // A lighting item's edit comes to edits of its item, as the engine
        // and the window turn it (its contract's rule).
        let next = match &request.action {
            actions::Action::LightingItem(edit) => {
                let edits: Vec<project::ProjectAction> = edit
                    .to_item_actions(&held.0.items)?
                    .into_iter()
                    .map(project::ProjectAction::from)
                    .collect();
                held.0.apply_all(&edits)?
            }
            action => held.0.apply(
                &action
                    .project()
                    .ok_or_else(|| Refusal::Action(actions::ActionError::NotServed { name: name.clone() }))?,
            )?,
        };
        let before = std::mem::replace(&mut held.0, next);
        held.1.push(before);
        Ok(None)
    }
}

/// A made-up song: 120 bpm in 4/4 (2 s a bar), Intro bars 1-4, Verse 5-12,
/// Chorus 13-20, a marker "Hit" at bar 13; the made-up rig (8 pars in the
/// group Pars, 2 heads in Heads) and two colour palettes and a scheme.
fn song() -> (Arc<dyn Surface>, Lens) {
    let document = Arc::new(Document::default());
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(document.clone(), session::Author::LOCAL));
    let setup = view_fixtures::lighting::lit(&ProjectState::default(), 40.0);
    // The rig, the show and its library; not the fixture's own lights.
    for action in &setup[..setup.len() - 2] {
        let mut held = document.0.lock().unwrap();
        held.0 = held.0.apply(action).expect("the rig applies");
    }
    for (n, (name, start, end)) in [("Intro", 0.0, 8.0), ("Verse", 8.0, 24.0), ("Chorus", 24.0, 40.0)]
        .into_iter()
        .enumerate()
    {
        surface
            .call(
                "marker.add_region",
                json!({ "region": { "id": n + 1, "start": start, "end": end, "name": name } }),
            )
            .expect("a region");
    }
    surface
        .call("marker.add_marker", json!({ "marker": { "id": 10, "at": 24.0, "name": "Hit" } }))
        .expect("a marker");
    for json in [
        json!({ "palette": { "name": "Red", "body": { "kind": "colour", "red": 1.0, "green": 0.0, "blue": 0.0 } } }),
        json!({ "palette": { "name": "Blue", "body": { "kind": "colour", "red": 0.0, "green": 0.0, "blue": 1.0 } } }),
    ] {
        surface.call("palette.add_palette", json).expect("a palette");
    }
    surface
        .call(
            "palette.add_scheme",
            json!({ "scheme": { "name": "Fire", "slots": { "Primary": "Red", "Accent": "Blue" } } }),
        )
        .expect("a scheme");
    surface.call("palette.set_scheme", json!({ "scheme": "Fire" })).expect("in use");
    let lens = Lens::new(surface.clone());
    (surface, lens)
}

#[test]
fn the_song_reads_as_sections_in_seconds_bars_and_beats() {
    let (_, lens) = song();
    let song = lens.call("lighting.song", json!({})).unwrap();
    let chorus = &song["sections"][2];
    assert_eq!(
        (
            chorus["name"].clone(),
            chorus["start"]["bar"].clone(),
            chorus["start"]["beats"].clone(),
            chorus["bars"].clone()
        ),
        (json!("Chorus"), json!(13), json!(48.0), json!(8))
    );
    assert_eq!(song["markers"][0]["at"]["bar"], 13);
    assert_eq!(song["length"]["seconds"], 40.0);
}

#[test]
fn the_rig_and_palettes_read_compactly() {
    let (_, lens) = song();
    let rig = lens.call("lighting.rig", json!({})).unwrap();
    assert_eq!(rig["fixtures"].as_array().unwrap().len(), 10);
    assert!(
        rig["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|group| group["name"] == "Pars" && group["count"] == 8),
        "{}",
        rig["groups"]
    );
    assert!(rig["fixtures"].as_array().unwrap().iter().any(|f| f["mover"] == true));
    let palettes = lens.call("lighting.palettes", json!({})).unwrap();
    assert_eq!(palettes["palettes"]["colour"].as_array().unwrap().len(), 2);
    assert_eq!(palettes["scheme"], "Fire");
}

#[test]
fn a_show_is_started_placed_by_section_and_bars_and_read_back() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    let item = show["item"].as_u64().unwrap();
    assert_eq!(show["length"], 40.0);
    let placed = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Primary", "level": 1.0 } }),
        )
        .unwrap();
    assert_eq!(
        (placed["start_beat"].clone(), placed["end_beat"].clone()),
        (json!(48.0), json!(80.0))
    );
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "bars": [5, 12] }, "look": { "colour": "Blue", "level": 0.6 } }),
    )
    .unwrap();
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    let clips = shows["items"][0]["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 2);
    assert!(
        clips
            .iter()
            .any(|clip| clip["section"] == "Verse" && clip["from"] == 8.0 && clip["to"] == 24.0),
        "{clips:?}"
    );
}

#[test]
fn a_wrong_section_or_lane_is_refused_with_what_there_is() {
    let (_, lens) = song();
    let show = lens.call("lighting.start_show", json!({})).unwrap();
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": show["item"], "lane": 1, "at": { "section": "Bridge" }, "look": { "colour": "Red" } }),
        )
        .unwrap_err();
    assert_eq!(fault.class, Class::NotFound);
    assert!(fault.message.contains("Intro, Verse, Chorus"), "{}", fault.message);
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": show["item"], "lane": 7, "at": { "section": "Verse" }, "look": { "colour": "Red" } }),
        )
        .unwrap_err();
    assert_eq!(fault.see, ["lighting.shows"]);
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": show["item"], "lane": 1, "at": { "section": "Verse" } }),
        )
        .unwrap_err();
    assert_eq!(fault.class, Class::BadCall);
}

#[test]
fn the_check_sums_each_section_up_and_finds_what_is_missing() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let item = show["item"].clone();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Blue", "level": 1.0 } }),
    )
    .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Primary", "level": 1.0 } }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let section = |name: &str| {
        check["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["section"] == name)
            .unwrap()
            .clone()
    };
    let verse = section("Verse");
    assert!(verse["groups"]["Pars"]["level"].as_f64().unwrap() > 0.8, "{verse}");
    assert!(
        verse["groups"]["Pars"]["colours"][0].as_str().unwrap().starts_with("blue"),
        "{verse}"
    );
    let chorus = section("Chorus");
    assert!(
        chorus["groups"]["Pars"]["colours"][0].as_str().unwrap().starts_with("red"),
        "the scheme's Primary: {chorus}"
    );
    let findings = check["findings"].as_array().unwrap();
    assert!(
        findings
            .iter()
            .any(|f| f["kind"] == "nothing_programmed" && f["section"] == "Intro"),
        "{findings:?}"
    );
    assert!(findings.iter().any(|f| f["kind"] == "dark" && f["from"] == 0.0), "{findings:?}");
    assert!(
        findings.iter().any(|f| f["kind"] == "never_lit" && f["group"] == "Heads"),
        "{findings:?}"
    );
    assert_eq!(check["ok"], false);
}

#[test]
fn a_picture_of_the_stage_at_a_bar_shows_what_is_lit() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .unwrap();
    let picture = lens.call("lighting.picture", json!({ "bar": 15 })).unwrap();
    assert_eq!(picture["section"], "Chorus");
    let lit_red = picture["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["colour"].as_str().unwrap_or_default().starts_with("red") && f["level"].as_f64().unwrap_or(0.0) > 0.8)
        .count();
    assert_eq!(lit_red, 8, "{}", picture["fixtures"]);
    let png = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        picture["_images"][0]["data"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(&png[..4], b"\x89PNG");
}

#[test]
fn a_placement_is_one_undo_step() {
    let (surface, lens) = song();
    let show = lens.call("lighting.start_show", json!({})).unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Red" } }),
    )
    .unwrap();
    surface.call("history.undo", json!({})).unwrap();
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(
        shows["items"][0]["clips"].as_array().unwrap().len(),
        0,
        "the placement is taken back, the show stays"
    );
}

/// The song the agent's proof lights (`WRITE_SONG=<file.json>`): made up
/// here, never the owner's. "Paper Lanterns", 120 bpm in 4/4 (2 s a bar):
/// Intro 4 bars, Verse 8, Chorus 8, Verse 8, Chorus 8, Bridge 4, Chorus 8,
/// Outro 4; markers on each chorus's first beat ("Hit") and the bridge's
/// last bar ("Drop"); the made-up rig (8 pars, 2 heads), five colour
/// palettes, two schemes, two focus points. A project description: Studio
/// opens it (`studio paper-lanterns.json`).
/// Paper Lanterns, built (see [`writes_the_made_up_song`]).
fn paper_lanterns() -> (Arc<dyn Surface>, Lens) {
    let (surface, _) = song();
    for id in 1..=3 {
        surface
            .call("marker.remove_region", json!({ "id": id }))
            .expect("the small song's regions go");
    }
    surface.call("marker.remove_marker", json!({ "id": 10 })).expect("its marker goes");
    let form = [
        ("Intro", 4),
        ("Verse", 8),
        ("Chorus", 8),
        ("Verse", 8),
        ("Chorus", 8),
        ("Bridge", 4),
        ("Chorus", 8),
        ("Outro", 4),
    ];
    let mut bar = 0.0;
    for (n, (name, bars)) in form.iter().enumerate() {
        let (start, end) = (bar * 2.0, (bar + f64::from(*bars)) * 2.0);
        surface
            .call(
                "marker.add_region",
                json!({ "region": { "id": 100 + n, "start": start, "end": end, "name": name } }),
            )
            .unwrap();
        if *name == "Chorus" {
            surface
                .call(
                    "marker.add_marker",
                    json!({ "marker": { "id": 200 + n, "at": start, "name": "Hit" } }),
                )
                .unwrap();
        }
        if *name == "Bridge" {
            surface
                .call(
                    "marker.add_marker",
                    json!({ "marker": { "id": 300, "at": end - 2.0, "name": "Drop" } }),
                )
                .unwrap();
        }
        bar += f64::from(*bars);
    }
    for (name, [red, green, blue]) in [("Amber", [1.0, 0.6, 0.0]), ("Teal", [0.0, 0.6, 0.6]), ("White", [1.0, 1.0, 1.0])] {
        surface
            .call(
                "palette.add_palette",
                json!({ "palette": { "name": name, "body": { "kind": "colour", "red": red, "green": green, "blue": blue } } }),
            )
            .unwrap();
    }
    surface
        .call(
            "palette.add_scheme",
            json!({ "scheme": { "name": "Ice", "slots": { "Primary": "Blue", "Accent": "Teal" } } }),
        )
        .unwrap();
    for (name, at) in [("Centre", [0.0, 2.0, 0.0]), ("Audience", [0.0, 8.0, 1.5])] {
        surface
            .call(
                "patch.set_focus_point",
                json!({ "point": { "name": name, "at": { "x": at[0], "y": at[1], "z": at[2] } } }),
            )
            .unwrap();
    }
    let lens = Lens::new(surface.clone());
    (surface, lens)
}

#[test]
fn writes_the_made_up_song() {
    let Some(path) = std::env::var_os("WRITE_SONG") else { return };
    let (surface, _) = paper_lanterns();
    let project = surface.call("read.get_project", json!({})).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(&project).unwrap()).expect("the song writes");
}

/// A desk on [`song`]'s: column 1, the pars' colour (Red, Blue); column 2,
/// their level (Full).
fn with_desk() -> (Arc<dyn Surface>, Lens) {
    let (surface, lens) = song();
    let entry = |id: u32, name: &str| json!({ "id": id, "name": name, "mode": "latch", "content": { "content": "palette", "palette": { "kind": "colour", "name": name } } });
    surface
        .call("desk.add_column", json!({ "index": 0, "column": { "id": 1, "name": "Pars colour", "target": { "group": "Pars" }, "family": "colour", "tier": "look", "exclusive": "one", "entries": [entry(1, "Red"), entry(2, "Blue")] } }))
        .expect("a column");
    surface
        .call(
            "palette.add_palette",
            json!({ "palette": { "name": "Full", "body": { "kind": "intensity", "level": 1.0 } } }),
        )
        .expect("a level");
    let full = json!({ "id": 1, "name": "Full", "mode": "latch", "content": { "content": "palette", "palette": { "kind": "intensity", "name": "Full" } } });
    surface
        .call("desk.add_column", json!({ "index": 1, "column": { "id": 2, "name": "Pars level", "target": { "group": "Pars" }, "family": "intensity", "tier": "look", "exclusive": "one", "entries": [full] } }))
        .expect("a column");
    (surface, lens)
}

/// An agent programs a show as presses of the desk (#1149 step 4): the
/// desk read compactly, a lane per column, a press per section, and the
/// check sees what the presses light.
#[test]
fn a_show_is_programmed_as_presses_of_the_desk() {
    let (_, lens) = with_desk();
    let read = lens.call("lighting.palettes", json!({})).unwrap();
    let column = &read["desk"][0];
    assert_eq!(
        (column["column"].clone(), column["entries"].clone(), column["family"].clone()),
        (json!(1), json!(["Red", "Blue"]), json!("colour")),
        "compact: {read}"
    );
    let read = lens.call("lighting.palettes", json!({ "full": true })).unwrap();
    let column = &read["desk"][0];
    assert_eq!(
        (column["entries"][1]["name"].clone(), column["entries"][1]["plays"].clone()),
        (json!("Blue"), json!("colour Blue")),
        "{read}"
    );
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars colour", "column": 1 }, { "name": "Pars level", "column": 2 }] }),
        )
        .unwrap();
    assert_eq!(show["lanes"][0]["column"], 1);
    let item = show["item"].clone();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "press": { "column": 1, "entry": "Blue" } }),
    )
    .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "section": "Chorus" }, "press": { "column": 1, "entry": "Red" } }),
    )
    .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 2, "at": { "bars": [5, 20] }, "press": { "column": 2, "entry": "Full" } }),
    )
    .unwrap();
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(
        shows["items"][0]["clips"][0]["content"],
        json!({ "content": "press", "entry": "Blue" })
    );
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let section = |name: &str| {
        check["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["section"] == name)
            .unwrap()
            .clone()
    };
    assert!(
        section("Verse")["groups"]["Pars"]["colours"][0]
            .as_str()
            .unwrap()
            .starts_with("blue"),
        "{}",
        section("Verse")
    );
    assert!(
        section("Chorus")["groups"]["Pars"]["colours"][0]
            .as_str()
            .unwrap()
            .starts_with("red"),
        "{}",
        section("Chorus")
    );
}

/// An agent makes a busk look by name (docs/ignition/concepts.md, "Looks"):
/// made, given steps, recorded at two steps and a focus with columns and
/// entries by name, renamed, moved ahead of another, one cell cleared,
/// read back as the Console lists it; a name the desk hasn't is refused
/// with what it has; and removed. (One undo step: apps/ignition/tests/integration/mcp.rs,
/// on the engine.)
#[test]
fn a_busk_look_is_made_recorded_and_arranged_by_name() {
    let (_, lens) = with_desk();
    lens.call("lighting.busk_look", json!({ "look": "Walk In" })).unwrap();
    let made = lens
        .call(
            "lighting.busk_look",
            json!({
                "look": "Red Wall",
                "steps": [{ "name": "Glow", "at": 0.2 }, { "name": "Peak", "at": 1.0 }],
                "cells": [
                    { "step": "Glow", "focus": "lead", "columns": [{ "column": "Pars colour", "entries": ["Red"] }, { "group": "Pars", "family": "intensity", "entries": ["Full"], "level": 0.4 }] },
                    { "step": "Peak", "columns": [{ "column": 1, "entry": "Blue" }] },
                ],
                "fx": [{ "kind": "hit", "include": ["flash"] }],
            }),
        )
        .unwrap();
    assert_eq!(
        (made["made"].clone(), made["index"].clone(), made["cells"].as_array().unwrap().len()),
        (json!(true), json!(1), 2),
        "{made}"
    );
    let moved = lens
        .call(
            "lighting.busk_look",
            json!({ "look": "Red Wall", "rename": "Red Lead", "index": 0, "clear": [{ "step": "Peak", "focus": "all" }] }),
        )
        .unwrap();
    assert_eq!(moved["looks"], json!(["Red Lead", "Walk In"]), "{moved}");
    let read = lens.call("lighting.busk_looks", json!({})).unwrap();
    let look = &read["looks"][0];
    assert_eq!(
        (
            look["name"].clone(),
            look["steps"][1]["name"].clone(),
            look["fx"][0]["include"].clone()
        ),
        (json!("Red Lead"), json!("Peak"), json!(["flash"])),
        "{read}"
    );
    let cell = &look["cells"][0];
    assert_eq!(
        (
            cell["step"].clone(),
            cell["focus"].clone(),
            cell["columns"][0]["entries"].clone(),
            cell["columns"][1]["level"].clone()
        ),
        (json!("Glow"), json!("lead"), json!(["Red"]), json!(0.4)),
        "{read}"
    );
    assert_eq!(look["cells"].as_array().unwrap().len(), 1, "Peak at all cleared: {read}");
    let fault = lens
        .call(
            "lighting.busk_look",
            json!({ "look": "Red Lead", "cells": [{ "columns": [{ "column": "Pars colour", "entries": ["Green"] }] }] }),
        )
        .unwrap_err();
    assert!(fault.message.contains("Red, Blue"), "{}", fault.message);
    let fault = lens
        .call(
            "lighting.busk_look",
            json!({ "look": "Red Lead", "cells": [{ "step": "Huge", "columns": [{ "column": 1, "entry": "Red" }] }] }),
        )
        .unwrap_err();
    assert!(fault.message.contains("Glow (0), Peak (1)"), "{}", fault.message);
    lens.call("lighting.busk_look", json!({ "look": "Walk In", "remove": true }))
        .unwrap();
    assert_eq!(
        lens.call("lighting.busk_looks", json!({})).unwrap()["looks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

/// A press on a lane of no column makes the lane play its column; a lane
/// of another column, an entry the column hasn't, or a target of its own
/// is refused, with what there is.
#[test]
fn a_press_sets_its_lane_and_is_refused_what_the_desk_has_not() {
    let (_, lens) = with_desk();
    let show = lens.call("lighting.start_show", json!({ "lanes": [{ "name": "Pars" }] })).unwrap();
    let item = show["item"].clone();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "bars": [1, 2] }, "press": { "column": 1, "entry": "Red" } }),
    )
    .unwrap();
    assert_eq!(lens.call("lighting.shows", json!({})).unwrap()["items"][0]["lanes"][0]["column"], 1);
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "bars": [3, 4] }, "press": { "column": 1, "entry": "Green" } }),
        )
        .unwrap_err();
    assert!(fault.message.contains("Red, Blue"), "{}", fault.message);
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "bars": [3, 4] }, "press": { "column": 9, "entry": "Red" } }),
        )
        .unwrap_err();
    assert!(fault.message.contains("1 Pars colour"), "{}", fault.message);
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "bars": [3, 4] }, "press": { "column": 1, "entry": "Red" }, "priority": 3 }),
        )
        .unwrap_err();
    assert_eq!(fault.class, Class::BadCall);
}

/// One frame's bytes, for the 3D stage offline: the chorus's red on the
/// pars as their channels carry it, every patched universe whole.
#[test]
fn a_frame_of_the_show_is_its_bytes_for_the_stage() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .unwrap();
    let lit = lens.call("lighting.frame", json!({ "bar": 15 })).unwrap();
    let dark = lens.call("lighting.frame", json!({ "bar": 1 })).unwrap();
    assert_eq!(lit["section"], "Chorus");
    let universe = &lit["universes"][0];
    assert_eq!(universe["bytes"].as_array().unwrap().len(), 512, "{lit}");
    let sum = |frame: &Value| {
        frame["universes"][0]["bytes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| b.as_u64().unwrap())
            .sum::<u64>()
    };
    assert!(sum(&lit) > sum(&dark), "the chorus sends more than the dark intro");
}

/// The song with focus points Centre and Audience in the patch, and a show
/// with a lane for the pars and one for the heads.
fn with_heads() -> (Arc<dyn Surface>, Lens, Value) {
    let (surface, lens) = song();
    for (name, at) in [("Centre", [0.0, 2.0, 0.0]), ("Audience", [0.0, 8.0, 1.5])] {
        surface
            .call(
                "patch.set_focus_point",
                json!({ "point": { "name": name, "at": { "x": at[0], "y": at[1], "z": at[2] } } }),
            )
            .unwrap();
    }
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    (surface, lens, show["item"].clone())
}

fn heads_aim(lens: &Lens, bar: u32) -> Vec<(f64, f64)> {
    let picture = lens.call("lighting.picture", json!({ "bar": bar })).unwrap();
    picture["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| !f["pan"].is_null())
        .map(|f| (f["pan"].as_f64().unwrap(), f["tilt"].as_f64().unwrap()))
        .collect()
}

#[test]
fn movers_aim_at_a_focus_point_by_name_and_the_check_finds_movers_never_aimed() {
    let (_, lens, item) = with_heads();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 2, "at": { "section": "Verse" }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .unwrap();
    let rest = heads_aim(&lens, 7);
    let unaimed = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let finding = unaimed["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "never_aimed")
        .cloned();
    assert!(
        finding.is_some_and(|f| f["fixtures"].as_array().unwrap().len() == 2),
        "{}",
        unaimed["findings"]
    );

    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 2, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0, "position": "Centre" } }),
    )
    .unwrap();
    let aimed = heads_aim(&lens, 15);
    assert_eq!(aimed.len(), 2);
    for (now, before) in aimed.iter().zip(&rest) {
        assert!(
            (now.0 - before.0).abs() > 1.0 || (now.1 - before.1).abs() > 1.0,
            "aimed at Centre: {aimed:?} from rest {rest:?}"
        );
    }
    // The evaluator's own stage aims at the patch's focus points: nothing is
    // added to the palettes for it.
    let palettes = lens.call("lighting.palettes", json!({})).unwrap();
    assert!(palettes["palettes"]["position"].is_null(), "{}", palettes["palettes"]);
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    assert!(
        !check["findings"].as_array().unwrap().iter().any(|f| f["kind"] == "never_aimed"),
        "{}",
        check["findings"]
    );
}

#[test]
fn an_unknown_position_effect_or_riding_effect_is_refused_naming_what_there_is() {
    let (_, lens, item) = with_heads();
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 2, "at": { "section": "Verse" }, "look": { "position": "Bogus" } }),
        )
        .unwrap_err();
    assert_eq!(fault.class, Class::NotFound);
    assert!(
        fault.message.contains("Bogus") && fault.message.contains("Centre"),
        "{}",
        fault.message
    );
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "effect": { "effect": "Nope" } }),
        )
        .unwrap_err();
    assert!(
        fault.message.contains("there's no effect Nope; there are: chase"),
        "{}",
        fault.message
    );
    let fault = lens.call("lighting.place", json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Red", "effects": [{ "effect": "Circle" }] } })).unwrap_err();
    assert!(fault.message.contains("no effect Circle"), "{}", fault.message);
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Mauve" } }),
        )
        .unwrap_err();
    assert!(
        fault.message.contains("no colour Mauve") && fault.message.contains("Primary"),
        "{}",
        fault.message
    );
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(shows["items"][0]["clips"].as_array().unwrap().len(), 0, "nothing refused was kept");
}

#[test]
fn many_placements_are_one_undo_step_and_one_refused_keeps_none() {
    let (surface, lens, item) = with_heads();
    let placements = json!([
        { "lane": 1, "at": { "section": "Intro" }, "look": { "colour": "Blue", "level": 0.5 } },
        { "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Blue", "level": 0.7 } },
        { "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Primary", "level": 1.0 } },
        { "lane": 2, "at": { "section": "Chorus" }, "look": { "colour": "Red", "position": "Audience", "level": 1.0 } },
    ]);
    let placed = lens
        .call("lighting.place", json!({ "item": item, "placements": placements }))
        .unwrap();
    assert_eq!(placed["placed"].as_array().unwrap().len(), 4);
    let refused = lens.call("lighting.place", json!({ "item": item, "placements": [{ "lane": 2, "at": { "section": "Verse" }, "look": { "colour": "Red" } }, { "lane": 9, "at": { "section": "Verse" }, "look": { "colour": "Red" } }] })).unwrap_err();
    assert!(refused.message.starts_with("placement 1:"), "{}", refused.message);
    let clips = |lens: &Lens| {
        lens.call("lighting.shows", json!({})).unwrap()["items"][0]["clips"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(clips(&lens), 4, "the refused batch kept nothing");
    surface.call("history.undo", json!({})).unwrap();
    assert_eq!(clips(&lens), 0, "one undo takes all four back");
}

#[test]
fn the_names_a_look_may_use_are_listed_with_the_effects() {
    let (_, lens, _) = with_heads();
    let names = lens.call("lighting.palettes", json!({})).unwrap()["names"].clone();
    assert!(names["effects"].as_array().unwrap().iter().any(|e| e["name"] == "chase"), "{names}");
    assert!(names["positions"].as_array().unwrap().iter().any(|p| p == "Centre"));
    assert!(names["colours"].as_array().unwrap().iter().any(|c| c == "Primary"));
}

#[test]
fn movers_held_on_one_aim_across_sections_do_not_read_as_moving() {
    let (_, lens, item) = with_heads();
    for section in ["Verse", "Chorus"] {
        lens.call("lighting.place", json!({ "item": item, "lane": 2, "at": { "section": section }, "look": { "colour": "Red", "level": 1.0, "position": "Centre" }, "fade_in": 1 })).unwrap();
    }
    let check = lens.call("lighting.check", json!({ "per_second": 8 })).unwrap();
    for section in check["sections"].as_array().unwrap().iter().filter(|s| s["section"] != "Intro") {
        assert_eq!(section["groups"]["Heads"]["moves"], false, "{section}");
    }
}

#[test]
fn placements_are_in_the_tool_s_own_schema() {
    let (_, lens) = song();
    let place = architect_surface::Surface::op(&lens, "lighting.place").unwrap();
    assert!(place.input["properties"]["placements"].is_object());
    assert_eq!(place.input["required"], json!(["item"]));
}

#[test]
fn a_session_with_no_regions_takes_its_sections_from_the_chart() {
    let document = Arc::new(Document::default());
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(document.clone(), session::Author::LOCAL));
    let setup = view_fixtures::lighting::lit(&ProjectState::default(), 40.0);
    for action in &setup[..setup.len() - 2] {
        let mut held = document.0.lock().unwrap();
        held.0 = held.0.apply(action).unwrap();
    }
    // One bar of count-in: chart bar 1 is the tempo map's bar 2 (2 s).
    *document.1.lock().unwrap() = json!({ "source": "chart", "title": "", "count_in": 1, "text": "", "sections": [{ "name": "Verse", "first_bar": 1, "bars": 8 }, { "name": "Chorus", "first_bar": 9, "bars": 8 }] });
    let lens = Lens::new(surface.clone());
    let song = lens.call("lighting.song", json!({})).unwrap();
    assert_eq!(song["sections_from"], "chart");
    let chorus = &song["sections"][1];
    assert_eq!(
        (
            chorus["name"].clone(),
            chorus["start"]["seconds"].clone(),
            chorus["end"]["seconds"].clone()
        ),
        (json!("Chorus"), json!(18.0), json!(34.0))
    );
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let placed = lens
        .call(
            "lighting.place",
            json!({ "item": show["item"], "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0 } }),
        )
        .unwrap();
    assert_eq!((placed["from"].clone(), placed["to"].clone()), (json!(18.0), json!(34.0)));
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let names: Vec<&str> = check["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["section"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["(before the first section)", "Verse", "Chorus"],
        "the count-in a span of its own"
    );
    assert!(
        check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "nothing_programmed" && f["section"] == "Verse")
    );
    assert!(
        check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "nothing_programmed" && f["section"] == "(before the first section)")
    );
    assert!(
        document.0.lock().unwrap().0.marks.regions().is_empty(),
        "the chart's sections were never written as regions"
    );
}

/// The made-up song, its chorus at 90 bpm in 3/4 (from 24 s): bars, beats,
/// placing by bars and the check across the change.
#[test]
fn a_tempo_and_meter_change_is_read_in_bars_and_beats_and_placed_across() {
    let (surface, lens) = song();
    surface
        .call(
            "tempo.add_tempo_point",
            json!({ "point": { "at": 24.0, "bpm": 90.0, "signature": { "numerator": 3, "denominator": 4 } } }),
        )
        .expect("the change");
    let song = lens.call("lighting.song", json!({})).unwrap();
    assert_eq!(song["tempo"]["changes"][0]["bpm"], 90.0);
    let chorus = &song["sections"][2];
    // 24 s at 120 in 4/4 is 12 bars; 16 s at 90 in 3/4 is 24 beats, 8 bars.
    assert_eq!(
        (
            chorus["start"]["bar"].clone(),
            chorus["start"]["beats"].clone(),
            chorus["bars"].clone(),
            chorus["end"]["beats"].clone()
        ),
        (json!(13), json!(48.0), json!(8), json!(72.0)),
        "{chorus}"
    );
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    // Bars 13 to 16 of 3/4 at 90: 12 beats, 8 s from 24 s.
    let placed = lens
        .call(
            "lighting.place",
            json!({ "item": show["item"], "lane": 1, "at": { "bars": [13, 16] }, "look": { "colour": "Red", "level": 1.0 } }),
        )
        .unwrap();
    assert_eq!(
        (
            placed["from"].clone(),
            placed["to"].clone(),
            placed["start_beat"].clone(),
            placed["end_beat"].clone()
        ),
        (json!(24.0), json!(32.0), json!(48.0), json!(60.0))
    );
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let chorus = check["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["section"] == "Chorus")
        .unwrap()
        .clone();
    let lit = chorus["groups"]["Pars"]["lit"].as_f64().unwrap();
    assert!((0.4..0.6).contains(&lit), "lit for 8 of the chorus's 16 s: {chorus}");
}

/// A song already lit as an import leaves it (the made-up show: a cue list
/// played by cue clips, a chase effect, colour clips on the heads, over its
/// first 16 s): read back clip by clip with its section, and checked, the
/// stretch it doesn't reach found unprogrammed.
#[test]
fn a_song_already_lit_reads_back_and_checks() {
    let document = Arc::new(Document::default());
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(document.clone(), session::Author::LOCAL));
    for action in view_fixtures::lighting::lit(&ProjectState::default(), 40.0) {
        let mut held = document.0.lock().unwrap();
        held.0 = held.0.apply(&action).expect("the lit fixture applies");
    }
    for (n, (name, start, end)) in [("Intro", 0.0, 8.0), ("Verse", 8.0, 24.0), ("Chorus", 24.0, 40.0)]
        .into_iter()
        .enumerate()
    {
        surface
            .call(
                "marker.add_region",
                json!({ "region": { "id": n + 1, "start": start, "end": end, "name": name } }),
            )
            .unwrap();
    }
    let lens = Lens::new(surface);
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    let item = &shows["items"][0];
    assert_eq!(item["track_name"], "Lights");
    let clips = item["clips"].as_array().unwrap();
    assert_eq!(clips.len(), 7, "{clips:?}");
    assert!(
        clips.iter().any(|c| c["content"]["content"] == "cue"),
        "cue clips read back: {clips:?}"
    );
    assert!(
        clips.iter().all(|c| c["section"] == "Intro" || c["section"] == "Verse"),
        "each with its section: {clips:?}"
    );
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let section = |name: &str| {
        check["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["section"] == name)
            .unwrap()
            .clone()
    };
    assert!(
        section("Intro")["groups"]["Pars"]["level"].as_f64().unwrap() > 0.1,
        "{}",
        section("Intro")
    );
    let findings = check["findings"].as_array().unwrap();
    assert!(
        findings
            .iter()
            .any(|f| f["kind"] == "nothing_programmed" && f["section"] == "Chorus"),
        "{findings:?}"
    );
}

#[test]
fn facts_and_the_brief_say_what_an_agent_starts_from() {
    let (surface, lens) = song();
    let facts = crate::facts(&serde_json::from_value(surface.call("read.get_project", json!({})).unwrap()).unwrap());
    assert_eq!(
        (
            facts["sections"].clone(),
            facts["sections_from"].clone(),
            facts["lit"]["items"].clone(),
            facts["length"].clone(),
            facts["fixtures"].clone()
        ),
        (json!(3), json!("regions"), json!(0), json!(40.0), json!(10))
    );
    // A drum track from the verse on, a vocal only in the chorus.
    // A chord guide and a video over the whole song aren't the band.
    let brief = lens.call("lighting.brief", json!({})).unwrap();
    assert!(
        brief["density"].as_str().unwrap().starts_with("tells nothing"),
        "{}",
        brief["density"]
    );
    assert!(
        brief["sections"][0].get("density").is_none() && brief["sections"][0].get("playing").is_none(),
        "said once, not per section: {}",
        brief["sections"][0]
    );
    assert_eq!(brief["chart"]["says"], "the song has no chart of its own");
    for (id, name) in [(50, "Drums"), (51, "Vocal"), (52, "CHORDS"), (53, "Video")] {
        surface
            .call("track.add_track", json!({ "track": { "id": id, "name": name } }))
            .unwrap();
    }
    for (id, track, kind, position, length) in [
        (60, 50, "audio", 8.0, 32.0),
        (61, 51, "audio", 24.0, 16.0),
        (62, 52, "midi", 0.0, 40.0),
        (63, 53, "video", 0.0, 40.0),
    ] {
        surface
            .call(
                "item.add_item",
                json!({ "item": { "id": id, "track": track, "kind": kind, "position": position, "length": length, "data": {} } }),
            )
            .unwrap();
    }
    let brief = lens.call("lighting.brief", json!({})).unwrap();
    assert!(
        brief["density"].as_str().unwrap().starts_with("per section"),
        "{}",
        brief["density"]
    );
    let section = |name: &str| {
        brief["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(section("Intro")["density"], 0);
    assert_eq!(
        (section("Verse")["playing"].clone(), section("Verse")["enter"].clone()),
        (json!(["Drums"]), json!(["Drums"]))
    );
    assert_eq!(
        (section("Chorus")["density"].clone(), section("Chorus")["enter"].clone()),
        (json!(2), json!(["Vocal"]))
    );
    assert_eq!(brief["markers"][0]["section"], "Chorus");
    assert!(brief["loudness"].is_null() && brief["loudness_note"].as_str().unwrap().contains("not measured"));
}

fn rule<'a>(review: &'a Value, name: &str) -> &'a Value {
    review["rules"].as_array().unwrap().iter().find(|r| r["rule"] == name).unwrap()
}

/// The proof agent's kind of show on Paper Lanterns passes every rule: each
/// section its own look through the scheme's slots, verses calmer than
/// choruses, the heads aimed in the choruses and the bridge, a hit at each
/// Hit and the Drop.
#[test]
fn a_show_by_the_recipe_passes_the_review() {
    let (_, lens) = paper_lanterns();
    let show = lens.call("lighting.start_show", json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }, { "name": "Hits", "target": { "group": "Pars" } }] })).unwrap();
    let look = |lane: u32, section: &str, nth: u32, colour: &str, level: f64, position: Option<&str>| {
        let mut look = json!({ "colour": colour, "level": level });
        if let Some(position) = position {
            look["position"] = json!(position);
        }
        json!({ "lane": lane, "at": { "section": section, "nth": nth }, "look": look })
    };
    let mut placements = vec![
        look(1, "Intro", 1, "Accent", 0.3, None),
        look(1, "Verse", 1, "Accent", 0.6, None),
        look(1, "Verse", 2, "Accent", 0.6, None),
        look(1, "Bridge", 1, "Accent", 0.8, None),
        look(2, "Bridge", 1, "Accent", 0.8, Some("Centre")),
        look(1, "Outro", 1, "Primary", 0.3, None),
    ];
    for nth in 1..=3 {
        placements.push(look(1, "Chorus", nth, "Primary", 1.0, None));
        placements.push(look(2, "Chorus", nth, "Primary", 1.0, Some("Audience")));
    }
    for at in [24.0, 56.0, 78.0, 80.0] {
        placements
            .push(json!({ "lane": 3, "at": { "seconds": [at, at + 1.0] }, "look": { "colour": "Accent", "level": 1.0 }, "priority": 4 }));
    }
    lens.call("lighting.place", json!({ "item": show["item"], "placements": placements }))
        .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    assert_eq!(review["ok"], true, "{review:#}");
    assert_eq!(
        review["score"], "8/8",
        "the drums rule applies to its hits now: none busier than two a bar"
    );
}

/// One look for the whole song fails, with the findings that say what to do.
#[test]
fn a_flat_show_fails_the_review_with_the_right_findings() {
    let (_, lens) = paper_lanterns();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "seconds": [0.0, 104.0] }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    assert_eq!(review["ok"], false);
    assert_eq!(rule(&review, "every_section_lit")["passed"], true, "{review:#}");
    for failing in [
        "verses_calmer_than_choruses",
        "hits_on_hit_markers",
        "movers_used_and_aimed",
        "colours_through_the_scheme",
        "each_section_its_own_look",
    ] {
        assert_eq!(rule(&review, failing)["passed"], false, "{failing}: {review:#}");
    }
    assert_eq!(
        rule(&review, "hits_on_hit_markers")["findings"].as_array().unwrap().len(),
        4,
        "three Hits and the Drop"
    );
    let scheme = &rule(&review, "colours_through_the_scheme")["findings"][0]["says"];
    assert!(
        scheme.as_str().unwrap().contains("name Red directly") && scheme.as_str().unwrap().contains("Primary"),
        "{scheme}"
    );
    assert!(
        rule(&review, "movers_used_and_aimed")["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["group"] == "Heads")
    );
    assert_eq!(review["score"], "2/7", "colours_as_pressed passes: Red renders red");
}

/// What's declared isn't held against the show: a dark intro, a repeat.
#[test]
fn declared_dark_and_same_sections_pass() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    for section in ["Verse", "Chorus"] {
        lens.call(
            "lighting.place",
            json!({ "item": show["item"], "lane": 1, "at": { "section": section }, "look": { "colour": "Primary", "level": 1.0 } }),
        )
        .unwrap();
    }
    let undeclared = lens.call("lighting.review", json!({})).unwrap();
    assert_eq!(rule(&undeclared, "every_section_lit")["passed"], false);
    assert_eq!(rule(&undeclared, "each_section_its_own_look")["passed"], false);
    let declared = lens
        .call("lighting.review", json!({ "declared": { "dark": ["Intro"], "same": ["Chorus"] } }))
        .unwrap();
    assert_eq!(rule(&declared, "every_section_lit")["passed"], true, "{declared:#}");
    assert_eq!(rule(&declared, "each_section_its_own_look")["passed"], true, "{declared:#}");
}

/// Spans placed end to end (twenty in seconds, sixteen bars, as many as the
/// made-up song holds at its slower tempo), all kept:
/// touching isn't overlapping, whatever rounding the conversion to beats
/// makes (spans of 0.04 s and 0.1 s, which aren't exact in binary, and a
/// tempo change mid-way).
#[test]
fn spans_touching_end_to_end_in_seconds_or_bars_are_all_placed() {
    let (surface, lens) = song();
    surface
        .call("tempo.add_tempo_point", json!({ "point": { "at": 13.7, "bpm": 97.3 } }))
        .unwrap();
    let show = lens.call("lighting.start_show", json!({ "lanes": [{ "name": "A", "target": { "group": "Pars" } }, { "name": "B", "target": { "group": "Pars" } }, { "name": "C", "target": { "group": "Pars" } }] })).unwrap();
    let content = json!({ "content": "preset", "kind": "set", "name": "Scene" });
    let seconds = |lane: u32, step: f64| -> Vec<Value> {
        (0..20)
            .map(|n| json!({ "lane": lane, "at": { "seconds": [f64::from(n) * step, f64::from(n) * step + step] }, "content": content }))
            .collect()
    };
    let bars: Vec<Value> = (0..16)
        .map(|n| json!({ "lane": 3, "at": { "bars": [n + 1, n + 1] }, "content": content }))
        .collect();
    for (lane, placements) in [(1, seconds(1, 0.04)), (2, seconds(2, 0.1)), (3, bars)] {
        let placed = lens
            .call("lighting.place", json!({ "item": show["item"], "placements": placements }))
            .unwrap_or_else(|fault| panic!("lane {lane}: {fault}"));
        let placed = placed["placed"].as_array().unwrap();
        assert_eq!(placed.len(), if lane == 3 { 16 } else { 20 });
        for pair in placed.windows(2) {
            assert_eq!(pair[0]["end_beat"], pair[1]["start_beat"], "lane {lane}: touching, not overlapping");
        }
    }
    // One at a time, as an agent places them, too.
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "D", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    for placement in seconds(1, 0.07) {
        let mut one = placement.clone();
        one["item"] = show["item"].clone();
        lens.call("lighting.place", one).unwrap();
    }
}

/// Paper Lanterns with its drums as markers, as a drum track's onsets come
/// in (`kick`, `snare 60%`, `crash`): the intro a kick a bar; verses and
/// the outro kicks on 1 and 3, soft snares on 2 and 4; choruses four on
/// the floor, hard snares and a crash on their first beat; the bridge a
/// crash, then kicks on 1 and 3.
fn paper_lanterns_drums() -> (Arc<dyn Surface>, Lens) {
    let (surface, lens) = paper_lanterns();
    let form = [
        ("Intro", 4),
        ("Verse", 8),
        ("Chorus", 8),
        ("Verse", 8),
        ("Chorus", 8),
        ("Bridge", 4),
        ("Chorus", 8),
        ("Outro", 4),
    ];
    let mut id = 1000;
    let mut mark = |at: f64, name: &str| {
        surface
            .call("marker.add_marker", json!({ "marker": { "id": id, "at": at, "name": name } }))
            .unwrap();
        id += 1;
    };
    let mut bar = 0;
    for (name, bars) in form {
        for n in 0..bars {
            let at = |beat: u32| f64::from(bar + n) * 2.0 + f64::from(beat - 1) * 0.5;
            let (kicks, snare): (&[u32], Option<&str>) = match name {
                "Intro" => (&[1], None),
                "Chorus" => (&[1, 2, 3, 4], Some("snare 90%")),
                "Bridge" => (&[1, 3], None),
                _ => (&[1, 3], Some("snare 60%")),
            };
            for beat in kicks {
                mark(at(*beat), "kick");
            }
            if let Some(snare) = snare {
                mark(at(2), snare);
                mark(at(4), snare);
            }
            if n == 0 && matches!(name, "Chorus" | "Bridge") {
                mark(at(1), "crash");
            }
        }
        bar += bars;
    }
    (surface, lens)
}

#[test]
fn writes_the_made_up_song_with_its_drums() {
    let Some(path) = std::env::var_os("WRITE_DRUMS") else { return };
    let (surface, _) = paper_lanterns_drums();
    let project = surface.call("read.get_project", json!({})).unwrap();
    std::fs::write(path, serde_json::to_string_pretty(&project).unwrap()).expect("the song writes");
}

/// `lighting.hits`: the drums per section with bar and beat, the counts,
/// the band's notes apart, and the picks: cymbals and hard snares, never
/// a kick, never more than two a bar.
#[test]
fn the_drums_read_per_section_and_the_picks_are_the_big_ones() {
    let (_, lens) = paper_lanterns_drums();
    let hits = lens.call("lighting.hits", json!({})).unwrap();
    assert_eq!(hits["counts"]["crash"], 4, "{}", hits["counts"]);
    assert_eq!(hits["counts"]["kick"], 4 + 2 * 8 * 2 + 4 * 8 * 3 + 2 * 4 + 2 * 4);
    assert_eq!(
        hits["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n["name"].clone())
            .collect::<Vec<_>>(),
        vec![json!("Drop")],
        "a note of the band's, apart"
    );
    let chorus = &hits["sections"][2];
    assert_eq!(
        (chorus["name"].clone(), chorus["counts"]["snare"].clone()),
        (json!("Chorus"), json!(16))
    );
    let first = &chorus["onsets"][0];
    assert_eq!(
        (first["bar"].clone(), first["beat"].clone(), first["seconds"].clone()),
        (json!(13), json!(1.0), json!(24.0))
    );
    let picks = |n: usize| hits["picks"][n]["onsets"].as_array().unwrap().clone();
    assert!(picks(1).is_empty(), "a verse's soft snares are no hits: {:?}", picks(1));
    let chorus = picks(2);
    assert!(chorus.iter().all(|o| o["kind"] != "kick"), "{chorus:?}");
    assert!(
        chorus[0]["seconds"] == 24.0 && ["crash", "hit"].contains(&chorus[0]["kind"].as_str().unwrap()),
        "one of the crash and the Hit marker on its beat: {chorus:?}"
    );
    assert_eq!(chorus.len(), 2 * 8, "two a bar");
    assert_eq!(picks(5).len(), 1, "the bridge's crash");
}

/// The recipe's looks on Paper Lanterns with its drums, `hits` placed.
fn drums_review(lens: &Lens, hits: &[f64]) -> Value {
    let show = lens.call("lighting.start_show", json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }, { "name": "Hits", "target": { "group": "Pars" } }] })).unwrap();
    let look = |lane: u32, section: &str, nth: u32, colour: &str, level: f64, position: Option<&str>| {
        let mut look = json!({ "colour": colour, "level": level });
        if let Some(position) = position {
            look["position"] = json!(position);
        }
        json!({ "lane": lane, "at": { "section": section, "nth": nth }, "look": look })
    };
    let mut placements = vec![
        look(1, "Intro", 1, "Accent", 0.3, None),
        look(1, "Verse", 1, "Accent", 0.6, None),
        look(1, "Verse", 2, "Accent", 0.6, None),
        look(1, "Bridge", 1, "Accent", 0.8, None),
        look(2, "Bridge", 1, "Accent", 0.8, Some("Centre")),
        look(1, "Outro", 1, "Primary", 0.3, None),
    ];
    for nth in 1..=3 {
        placements.push(look(1, "Chorus", nth, "Primary", 1.0, None));
        placements.push(look(2, "Chorus", nth, "Primary", 1.0, Some("Audience")));
    }
    for at in hits {
        placements
            .push(json!({ "lane": 3, "at": { "seconds": [at, at + 0.25] }, "look": { "colour": "Accent", "level": 1.0 }, "priority": 4 }));
    }
    lens.call("lighting.place", json!({ "item": show["item"], "placements": placements }))
        .unwrap();
    lens.call("lighting.review", json!({})).unwrap()
}

/// Hits on the picks and the Drop pass every rule, the drums' too, in one
/// placement call.
#[test]
fn hits_on_the_picks_pass_the_review() {
    let (_, lens) = paper_lanterns_drums();
    let hits = lens.call("lighting.hits", json!({})).unwrap();
    let mut at: Vec<f64> = hits["picks"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["onsets"].as_array().unwrap().iter().map(|o| o["seconds"].as_f64().unwrap()))
        .collect();
    at.push(78.0);
    let review = drums_review(&lens, &at);
    assert_eq!(review["ok"], true, "{review:#}");
    assert_eq!(review["score"], "8/8");
}

/// A hit on every kick is too dense, and says where; no hit at all says so.
#[test]
fn a_hit_per_kick_is_too_dense_and_none_is_said() {
    let (_, lens) = paper_lanterns_drums();
    let review = drums_review(&lens, &[]);
    let says = rule(&review, "hits_follow_the_drums")["findings"][0]["says"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(says.contains("no hit is placed"), "{says}");
    let (_, lens) = paper_lanterns_drums();
    let hits = lens.call("lighting.hits", json!({})).unwrap();
    let kicks: Vec<f64> = hits["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| {
            s["onsets"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|o| o["kind"] == "kick")
                .map(|o| o["seconds"].as_f64().unwrap())
        })
        .collect();
    let review = drums_review(&lens, &kicks);
    let drums = rule(&review, "hits_follow_the_drums");
    assert_eq!(drums["passed"], false);
    let dense: Vec<&Value> = drums["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["says"].as_str().unwrap().contains("flicker") && f["bar"].is_null())
        .collect();
    assert!(
        drums["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["bar"] == 13 && f["hits"] == 4),
        "and bar by bar: {drums:#}"
    );
    assert_eq!(
        dense.iter().map(|f| f["section"].clone()).collect::<Vec<_>>(),
        vec![json!("Chorus"), json!("Chorus"), json!("Chorus")],
        "{drums:#}"
    );
}

/// What renders isn't what was pressed: the pars' Blue in the verse is
/// covered by a Red at a higher priority on another lane, so the check
/// and the review say the Pars in Verse were pressed Blue and render red;
/// the Red is as pressed.
#[test]
fn a_colour_that_does_not_render_as_pressed_is_found() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Over", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let item = show["item"].clone();
    lens.call(
        "lighting.place",
        json!({ "item": item, "placements": [
        { "lane": 1, "at": { "section": "Intro" }, "look": { "colour": "Blue", "level": 0.5 } },
        { "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Blue", "level": 0.6 } },
        { "lane": 2, "at": { "section": "Verse" }, "look": { "colour": "Red", "level": 1.0 }, "priority": 3 },
        { "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Primary", "level": 1.0 } },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let wrong: Vec<&Value> = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "not_as_pressed")
        .collect();
    assert_eq!(wrong.len(), 1, "{:#}", check["findings"]);
    let says = wrong[0]["says"].as_str().unwrap();
    assert!(
        says.starts_with("Pars in Verse: pressed Blue (blue #0000ff), renders red"),
        "{says}"
    );
    let colours = check["colours"].as_array().unwrap();
    assert!(
        colours
            .iter()
            .any(|c| c["section"] == "Verse" && c["pressed"] == "Red" && c["as_pressed"] == 1.0),
        "{colours:#?}"
    );
    assert!(
        colours
            .iter()
            .any(|c| c["section"] == "Chorus" && c["pressed"] == "Primary" && c["expected"].as_str().unwrap().starts_with("red")),
        "a scheme slot, as its palette: {colours:#?}"
    );
    let review = lens.call("lighting.review", json!({})).unwrap();
    let found = rule(&review, "colours_as_pressed");
    assert_eq!(
        (found["applies"].clone(), found["passed"].clone()),
        (json!(true), json!(false)),
        "{found:#}"
    );
    assert_eq!(found["findings"][0]["group"], "Pars");
}

/// Time outside the sections is read as spans of its own: a tail after
/// the last section (a marker past it) is checked and, with nothing in
/// it, said; declared dark (`after`), it passes.
#[test]
fn time_after_the_last_section_is_a_span_of_its_own() {
    let (surface, lens) = song();
    surface
        .call(
            "marker.add_marker",
            json!({ "marker": { "id": 11, "at": 46.0, "name": "SONGEND" } }),
        )
        .unwrap();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "seconds": [0.0, 40.0] }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let last = check["sections"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(
        (
            last["section"].clone(),
            last["name"].clone(),
            last["from"].clone(),
            last["to"].clone()
        ),
        (
            json!("(after the last section)"),
            json!("(after the last section)"),
            json!(40.0),
            json!(46.0)
        )
    );
    assert!(
        check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "nothing_programmed" && f["section"] == "(after the last section)"),
        "{:#}",
        check["findings"]
    );
    let review = lens.call("lighting.review", json!({})).unwrap();
    assert_eq!(rule(&review, "every_section_lit")["passed"], false);
    let review = lens.call("lighting.review", json!({ "declared": { "dark": ["after"] } })).unwrap();
    assert_eq!(rule(&review, "every_section_lit")["passed"], true, "{review:#}");
}

/// A song with no chorus (a pre-chorus is a build, not a chorus) has
/// nothing to compare its verses with, and the rule says so; with a
/// chorus, it says what it compared.
#[test]
fn verses_calmer_than_choruses_says_what_it_compared() {
    let (surface, lens) = song();
    surface.call("marker.remove_region", json!({ "id": 3 })).unwrap();
    surface
        .call(
            "marker.add_region",
            json!({ "region": { "id": 3, "start": 24.0, "end": 40.0, "name": "Pre-Chorus" } }),
        )
        .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    let found = rule(&review, "verses_calmer_than_choruses");
    assert_eq!(found["applies"], false);
    assert!(
        found["says"]
            .as_str()
            .unwrap()
            .starts_with("nothing to compare: no chorus (calm: Verse)"),
        "{found}"
    );
    let (_, lens) = song();
    let review = lens.call("lighting.review", json!({})).unwrap();
    assert!(
        rule(&review, "verses_calmer_than_choruses")["says"]
            .as_str()
            .unwrap()
            .starts_with("compared calm Verse with big Chorus (big: a chorus"),
        "{review:#}"
    );
    // A down chorus and a breakdown are pulled back, not big.
    let (surface, lens) = song();
    surface.call("marker.remove_region", json!({ "id": 3 })).unwrap();
    surface
        .call(
            "marker.add_region",
            json!({ "region": { "id": 3, "start": 24.0, "end": 32.0, "name": "DownChorus" } }),
        )
        .unwrap();
    surface
        .call(
            "marker.add_region",
            json!({ "region": { "id": 4, "start": 32.0, "end": 40.0, "name": "Breakdown" } }),
        )
        .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    let found = rule(&review, "verses_calmer_than_choruses");
    assert_eq!(found["applies"], false, "{found}");
    assert!(
        found["says"]
            .as_str()
            .unwrap()
            .contains("not a pre-chorus (a build), a down chorus or a breakdown"),
        "{found}"
    );
}

/// A real desk is a hundred columns: the read is compact by default (each
/// column's entries by name, each palette by name) and narrows to a
/// group, a family, or the desk alone.
#[test]
fn the_palettes_read_is_compact_and_narrows() {
    let (_, lens) = with_desk();
    let all = lens.call("lighting.palettes", json!({})).unwrap();
    assert_eq!(all["palettes"]["colour"], json!(["Red", "Blue"]), "names, not bodies");
    assert_eq!(all["columns"], 2);
    let level = lens
        .call("lighting.palettes", json!({ "group": "Pars", "family": "intensity" }))
        .unwrap();
    assert_eq!(
        level["desk"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["name"].clone())
            .collect::<Vec<_>>(),
        vec![json!("Pars level")]
    );
    let none = lens.call("lighting.palettes", json!({ "group": "Heads" })).unwrap();
    assert_eq!(none["desk"], json!([]));
    let desk = lens.call("lighting.palettes", json!({ "columns_only": true })).unwrap();
    assert_eq!(desk.as_object().unwrap().keys().collect::<Vec<_>>(), vec!["columns", "desk"]);
    let full = lens.call("lighting.palettes", json!({ "full": true })).unwrap();
    assert!(full.to_string().len() > all.to_string().len());
    assert!(full["palettes"]["colour"][0]["holds"].is_object());
}

/// The chart's own text, read for what it says beyond chords: per
/// section its dynamics, a key change, a tempo change, the accented hits
/// and stops, and its cues; named from the chart's summary.
#[test]
fn the_brief_carries_what_the_chart_says() {
    let document = Arc::new(Document::default());
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(document.clone(), session::Author::LOCAL));
    let text = "Made Up Ride - Nobody\n#B 86bpm 4/4\n\nCount 2\n\nIN 4\n@drums \"Drums in\"\nr1\n>E/F#_8. >E/F#_16 ~ E/F#_8 >E/F#_8 ~ E/F#_2\n[lyrics lrc]\n@4:3 Just hear\n\nVS 8\ndyn mf\nFm9 /// Bb9 / Ebmaj9 x2\n>C#m9_8 !STOP r8 r2.\n\n[TAG] 5 #C\ndyn f\nhairpin < 1..+3\n->84bpm Cmaj7 \"Let ring\" F/G_4 ~\nC_1 \\fermata\n";
    *document.1.lock().unwrap() = json!({ "source": "chart", "title": "Made Up Ride", "count_in": 2, "text": text, "sections": [{ "name": "Intro", "first_bar": 1, "bars": 4 }, { "name": "Verse 1", "first_bar": 5, "bars": 8 }, { "name": "Tag", "first_bar": 13, "bars": 5 }] });
    let lens = Lens::new(surface);
    let brief = lens.call("lighting.brief", json!({})).unwrap();
    let dynamics: Vec<Value> = brief["sections"].as_array().unwrap().iter().map(|s| s["dynamic"].clone()).collect();
    assert_eq!(
        dynamics,
        vec![Value::Null, json!("mf"), json!("f")],
        "each section's dynamic, the chart's at its start: {:#}",
        brief["sections"]
    );
    let chart = brief["chart"].clone();
    assert_eq!(chart["initial_key"], "B");
    let sections = chart["sections"].as_array().unwrap();
    assert_eq!(
        sections.iter().map(|s| s["name"].clone()).collect::<Vec<_>>(),
        vec![json!("Intro"), json!("Verse 1"), json!("Tag")],
        "{chart:#}"
    );
    assert_eq!(
        (sections[0]["accents"].clone(), sections[0]["cues"].clone()),
        (json!(3), json!(["Drums in"])),
        "lyrics aren't cues: {chart:#}"
    );
    assert_eq!(
        (
            sections[1]["dynamics"].clone(),
            sections[1]["stops"].clone(),
            sections[1]["accents"].clone()
        ),
        (json!(["mf"]), json!(1), json!(1))
    );
    let tag = &sections[2];
    assert_eq!(
        (
            tag["key_change"].clone(),
            tag["dynamics"].clone(),
            tag["tempo_change"].clone(),
            tag["fermatas"].clone(),
            tag["cues"].clone()
        ),
        (json!("C"), json!(["f", "crescendo"]), json!(84.0), json!(1), json!(["Let ring"])),
        "{tag:#}"
    );
    // One bar numbering, the project's (at.bars takes it); the chart's own
    // beside it. Two bars of count-in, 2 s a bar: chart bar 5 is bar 7, 12 s.
    assert_eq!(
        (
            sections[1]["bar"].clone(),
            sections[1]["chart_bar"].clone(),
            sections[1]["seconds"].clone()
        ),
        (json!(7), json!(5), json!(12.0)),
        "{chart:#}"
    );
    // Every accent, stop, cue, dynamic and key change, when.
    let events = chart["events"].as_array().unwrap();
    let event = |kind: &str, n: usize| {
        events
            .iter()
            .filter(|e| e["kind"] == kind)
            .nth(n)
            .unwrap_or_else(|| panic!("no {kind} {n}: {events:#?}"))["at"]
            .clone()
    };
    assert_eq!(event("accent", 0), json!({ "seconds": 6.0, "bar": 4, "beat": 1.0, "chart_bar": 2 }));
    assert_eq!(event("accent", 1)["beat"], 1.75, "the accent on the 'and' after a dotted eighth");
    assert_eq!(
        (event("stop", 0)["bar"].clone(), event("stop", 0)["seconds"].clone()),
        (json!(11), json!(20.0))
    );
    assert_eq!(event("cue", 0)["bar"], 3, "Drums in, the intro's first bar");
    assert_eq!(event("dynamic", 0)["bar"], 7, "mf at the verse");
    assert_eq!(event("key", 0)["bar"], 15, "C at the tag");
    assert_eq!(
        events.iter().filter(|e| e["kind"] == "accent").count(),
        4,
        "three in the intro, one in the verse"
    );
}

/// A span given in seconds read back to three places (a section's end at
/// 10.0002 s read as 10.0) starts where the clip before it ends, not a
/// hair inside it; and a clip starting on a boundary, its seconds a
/// rounding short of it, is listed in the section that starts there.
#[test]
fn a_span_read_to_three_places_snaps_to_its_neighbour_and_lists_in_its_section() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let item = show["item"].clone();
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "seconds": [0.0, 10.0002] }, "look": { "colour": "Red" } }),
    )
    .unwrap();
    let placed = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "seconds": [10.0, 12.0] }, "look": { "colour": "Blue" } }),
        )
        .expect("snapped to the clip before, not refused as overlapping");
    assert_eq!(placed["clip"], 2, "{placed}");
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "seconds": [23.9999995, 26.0] }, "look": { "colour": "Red" } }),
    )
    .unwrap();
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    let last = shows["items"][0]["clips"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["start_beat"].as_f64().unwrap() > 47.0)
        .unwrap()
        .clone();
    assert_eq!(last["section"], "Chorus", "{last}");
}

/// The rig says how its groups stand, as the patch works it out: a group
/// within another, one covering it, and none for one apart.
#[test]
fn the_rig_says_how_its_groups_stand() {
    let (surface, lens) = song();
    surface
        .call(
            "patch.add_fixture_group",
            json!({ "group": { "name": "Front pars", "chans": [1, 2] } }),
        )
        .expect("a group");
    let rig = lens.call("lighting.rig", json!({})).unwrap();
    let group = |name: &str| {
        rig["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(group("Front pars")["within"], json!(["Pars"]), "{rig:#}");
    assert_eq!(group("Pars")["covers"], json!(["Front pars"]));
    assert!(group("Heads").get("overlaps").is_none() && group("Heads").get("covers").is_none());
    assert!(rig["fixtures"][0]["cell"].is_null() && rig["fixtures"][0]["master"].is_null());
}

/// A fresh song with Room 138's rig, palettes and library and its
/// starting desk, as `patch_import.import_venue` and
/// `desk_convert.desk_from_rig` make them; Verse 0-8 s, Chorus 8-16 s.
fn room138() -> (Arc<dyn Surface>, Lens) {
    venue(&lighting_data::root().join("data/venues/room138-cbu"))
}

/// [`room138`] for the venue folder `folder`.
fn venue(folder: &std::path::Path) -> (Arc<dyn Surface>, Lens) {
    venue_with(folder, true)
}

/// [`venue`], with its starting desk or none.
fn venue_with(folder: &std::path::Path, with_desk: bool) -> (Arc<dyn Surface>, Lens) {
    let data = lighting_data::root().join("data");
    let mut docs = light_fixture::Library::load_dir(data.join("fixtures"));
    docs.load_aliases(data.join("gdtf/aliases.json"));
    let venue = show_cook::stage::venue_project(folder, &data.join("profiles/ignition.ig-profile"), &docs).unwrap();
    let fresh = ProjectState::default();
    let mut lit = fresh
        .apply_all(&show_import::venue::venue_actions(&fresh, &venue).unwrap().actions)
        .unwrap();
    let effects: Vec<(String, bool)> = light_show::contract::library_from_contract(&lit.show.library)
        .unwrap()
        .0
        .effects
        .iter()
        .map(|(n, r)| (n.clone(), r.timing.once))
        .collect();
    let made = desk_items::starting_desk(
        &lit.patch,
        &lit.fixtures,
        &lit.show.palettes,
        &effects,
        &lit.show.library.scenes.keys().cloned().collect::<Vec<_>>(),
    );
    if with_desk {
        lit.show.palettes.palettes.extend(made.palettes);
        for (name, palettes) in &made.scenes {
            lit.show
                .library
                .scenes
                .insert(name.clone(), show::Json(serde_json::to_string(palettes).unwrap()));
        }
        lit.show.desk = made.desk;
    }
    let document = Arc::new(Document::default());
    document.0.lock().unwrap().0 = lit;
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(document, session::Author::LOCAL));
    for (n, (name, start, end)) in [("Verse", 0.0, 8.0), ("Chorus", 8.0, 16.0)].into_iter().enumerate() {
        surface
            .call(
                "marker.add_region",
                json!({ "region": { "id": n + 1, "start": start, "end": end, "name": name } }),
            )
            .unwrap();
    }
    let lens = Lens::new(surface.clone());
    (surface, lens)
}

/// On Room 138's rig, read as the stage now reads it (colours at full
/// through the LED model, movers by their wheel, bars' level from their
/// colour, lamps by their own channels), each of four groups that don't
/// overlap pressed a colour and a level renders as pressed; and Bars
/// pressed Green on a later lane over Wall Bars' Blue is found: Wall Bars
/// were pressed Blue and render green.
#[test]
fn on_room_138_colours_render_as_pressed_and_a_covering_group_is_found() {
    let (surface, lens) = room138();
    let desk = lens
        .call("lighting.palettes", json!({ "columns_only": true, "full": true }))
        .unwrap()["desk"]
        .clone();
    let column = |name: &str| {
        desk.as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no column {name}"))["column"]
            .as_u64()
            .unwrap()
    };
    let groups = ["Wall Bars", "Tower Lamps", "Movers", "RockStrips"];
    let mut lanes = Vec::new();
    for group in groups {
        lanes.push(json!({ "name": format!("{group} colour"), "column": column(&format!("{group} colour")) }));
        lanes.push(json!({ "name": format!("{group} level"), "column": column(&format!("{group} level")) }));
    }
    let show = lens.call("lighting.start_show", json!({ "lanes": lanes })).unwrap();
    let mut presses = Vec::new();
    for (n, group) in groups.iter().enumerate() {
        let lane = |k: usize| u32::try_from(2 * n + k + 1).unwrap();
        // The movers' wheel takes its blue for Blue since d458f829.
        for (section, colour) in [("Verse", "Blue"), ("Chorus", "Red")] {
            presses.push(json!({ "lane": lane(0), "at": { "section": section }, "press": { "column": column(&format!("{group} colour")), "entry": colour } }));
            presses.push(json!({ "lane": lane(1), "at": { "section": section }, "press": { "column": column(&format!("{group} level")), "entry": "Full" } }));
        }
    }
    lens.call("lighting.place", json!({ "item": show["item"], "placements": presses }))
        .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let colours = check["colours"].as_array().unwrap();
    for group in groups {
        for section in ["Verse", "Chorus"] {
            let seen = colours
                .iter()
                .find(|c| c["group"] == group && c["section"] == section)
                .unwrap_or_else(|| panic!("{group} in {section} compared: {colours:#?}"));
            assert_eq!(seen["as_pressed"], 1.0, "{seen}");
        }
    }
    assert!(
        !check["findings"].as_array().unwrap().iter().any(|f| f["kind"] == "not_as_pressed"),
        "{:#}",
        check["findings"]
    );

    // Bars (which covers Wall Bars) pressed Green on a later lane.
    let item = show["item"].as_u64().unwrap();
    surface
        .call(
            "lighting_item.edit_lighting",
            json!({ "id": item, "edit": { "edit": "add_lane", "lane": 20, "name": "Bars colour", "index": 20 } }),
        )
        .unwrap();
    surface
        .call(
            "lighting_item.edit_lighting",
            json!({ "id": item, "edit": { "edit": "add_lane", "lane": 21, "name": "Bars level", "index": 21 } }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": item, "placements": [
        { "lane": 20, "at": { "section": "Verse" }, "press": { "column": column("Bars colour"), "entry": "Green" } },
        { "lane": 21, "at": { "section": "Verse" }, "press": { "column": column("Bars level"), "entry": "Full" } },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let says: Vec<&str> = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "not_as_pressed")
        .filter_map(|f| f["says"].as_str())
        .collect();
    assert!(
        says.iter()
            .any(|s| s.starts_with("Wall Bars in Verse: pressed Blue") && s.contains("renders green")),
        "{says:#?}"
    );
}

/// A press's intensity scales a level and nothing else: given on a colour
/// press it's refused, naming the level entries to press instead.
#[test]
fn intensity_on_a_colour_press_is_refused_naming_the_levels() {
    let (_, lens) = with_desk();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars colour", "column": 1 }, { "name": "Pars level", "column": 2 }] }),
        )
        .unwrap();
    let fault = lens.call("lighting.place", json!({ "item": show["item"], "lane": 1, "at": { "section": "Verse" }, "press": { "column": 1, "entry": "Blue" }, "intensity": 0.5 })).unwrap_err();
    assert_eq!(fault.class, Class::BadCall);
    assert!(
        fault.message.contains("does nothing on a colour press") && fault.message.contains("Full"),
        "{}",
        fault.message
    );
    lens.call("lighting.place", json!({ "item": show["item"], "lane": 2, "at": { "section": "Verse" }, "press": { "column": 2, "entry": "Full" }, "intensity": 0.5 })).expect("on a level press it scales the level");
}

/// A made-up venue folder (the engine's fresh-song test's): four `36 LED
/// Par Can` in Pars, two `Mini Gobo Moving Head Light` in Heads, a focus
/// point Centre.
#[expect(clippy::approx_constant, reason = "a quaternion as the venue file writes it, to five digits")]
fn made_up_venue(dir: &std::path::Path) {
    let fixture = |chan: u32, address: u32, model: &str, name: &str, x: f64, z: f64, tags: &[&str]| {
        json!({
            "chan": chan, "address": address, "universe": 1, "global_address": address, "patched": true,
            "manufacturer": "", "model": model, "name": name,
            "position": { "x": x, "y": -2.0, "z": z }, "quat": { "w": 0.70711, "x": 0.70711, "y": 0.0, "z": 0.0 },
            "tags": tags,
        })
    };
    let mut fixtures: Vec<Value> = (0..4)
        .map(|n| {
            fixture(
                n + 1,
                1 + 7 * n,
                "36 LED Par Can",
                &format!("Par {}", n + 1),
                f64::from(n) - 1.5,
                2.5,
                &["Luminaire_LED_Wash", "Pars"],
            )
        })
        .collect();
    fixtures.extend((0..2).map(|n| {
        fixture(
            n + 5,
            101 + 11 * n,
            "Mini Gobo Moving Head Light",
            &format!("Head {}", n + 1),
            f64::from(n) * 2.0 - 1.0,
            3.0,
            &["Luminaire_Beam", "Heads"],
        )
    }));
    let groups = json!([{ "channels": ["1", "2", "3", "4"], "label": "Pars", "target": "1" }, { "channels": ["5", "6"], "label": "Heads", "target": "2" }]);
    let palettes = json!({ "colors": [], "focus": [{ "name": "Centre", "target": { "x": 0.0, "y": 0.6, "z": 1.5 } }] });
    let venue = json!({ "name": "Made-up Hall", "profile": "Ignition", "version": 1 });
    std::fs::create_dir_all(dir).unwrap();
    for (file, value) in [
        ("fixtures.json", json!(fixtures)),
        ("groups.json", groups),
        ("palettes.json", palettes),
        ("venue.ig-venue", venue),
    ] {
        std::fs::write(dir.join(file), serde_json::to_string_pretty(&value).unwrap()).unwrap();
    }
}

/// On the made-up venue every colour of the pars' colour column renders as
/// pressed, and the heads' Red and Green do.
#[test]
fn on_the_made_up_venue_every_par_colour_renders_as_pressed() {
    let folder = std::env::temp_dir().join(format!("made-up-hall-{}", std::process::id()));
    made_up_venue(&folder);
    let (_, lens) = venue(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    let desk = lens.call("lighting.palettes", json!({ "columns_only": true })).unwrap()["desk"].clone();
    let column = |name: &str| {
        desk.as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap_or_else(|| panic!("no column {name}: {desk:#}"))
            .clone()
    };
    let colours: Vec<String> = column("Pars colour")["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.as_str().map(str::to_owned))
        .filter(|e| e != "OFF")
        .collect();
    let id = |name: &str| column(name)["column"].clone();
    let show = lens.call("lighting.start_show", json!({ "lanes": [{ "name": "c", "column": id("Pars colour") }, { "name": "l", "column": id("Pars level") }, { "name": "hc", "column": id("Heads colour") }, { "name": "hl", "column": id("Heads level") }] })).unwrap();
    let mut presses = Vec::new();
    // Every one, 0.4 s each, in the song's 16 s.
    assert!(colours.len() <= 40, "{colours:?}");
    for (n, colour) in colours.iter().enumerate() {
        let at = json!({ "seconds": [n as f64 * 0.4, n as f64 * 0.4 + 0.4] });
        presses.push(json!({ "lane": 1, "at": at, "press": { "column": id("Pars colour"), "entry": colour } }));
        presses.push(json!({ "lane": 2, "at": at, "press": { "column": id("Pars level"), "entry": "Full" } }));
    }
    for (lane, section, entry) in [
        (3, "Verse", "Red"),
        (3, "Chorus", "Green"),
        (4, "Verse", "Full"),
        (4, "Chorus", "Full"),
    ] {
        let column = if lane == 3 { id("Heads colour") } else { id("Heads level") };
        presses.push(json!({ "lane": lane, "at": { "section": section }, "press": { "column": column, "entry": entry } }));
    }
    lens.call("lighting.place", json!({ "item": show["item"], "placements": presses }))
        .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 20 })).unwrap();
    let compared = check["colours"].as_array().unwrap().len();
    assert!(
        compared >= 25,
        "the colours (not the splits) compared: {compared} of {}",
        colours.len()
    );
    let wrong: Vec<&Value> = check["colours"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["as_pressed"].as_f64().unwrap() < 1.0)
        .collect();
    assert!(wrong.is_empty(), "{} colours, these not as pressed: {wrong:#?}", colours.len());
    assert!(
        !check["findings"].as_array().unwrap().iter().any(|f| f["kind"] == "not_as_pressed"),
        "{:#}",
        check["findings"]
    );
}

/// The desk is made once, from the scheme in use: with none it's refused,
/// saying how to make one; then a hundred-column desk answers a line per
/// group, the colour columns' slots first, and the palettes read stays
/// small until narrowed.
#[test]
fn the_desk_waits_for_a_scheme_and_answers_a_line_per_group() {
    let (surface, lens) = venue_with(&lighting_data::root().join("data/venues/room138-cbu"), false);
    let fault = lens.call("lighting.desk_from_rig", json!({})).unwrap_err();
    assert!(
        fault.message.contains("no colour scheme") && fault.message.contains("palette_add_scheme"),
        "{}",
        fault.message
    );
    surface
        .call(
            "palette.add_scheme",
            json!({ "scheme": { "name": "Song", "slots": { "Primary": "Blue", "Accent": "Red" } } }),
        )
        .unwrap();
    surface.call("palette.set_scheme", json!({ "scheme": "Song" })).unwrap();
    let made = lens.call("lighting.desk_from_rig", json!({})).unwrap();
    assert!(made["columns"].as_u64().unwrap() > 100, "{made}");
    assert!(
        made.to_string().len() < 12_000,
        "a line per group: {} characters",
        made.to_string().len()
    );
    let wall = made["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["group"] == "Wall Bars")
        .unwrap()
        .clone();
    assert!(
        wall["columns"]["colour"].is_u64() && wall["columns"]["intensity"].is_u64() && wall["columns"]["hit"].is_u64(),
        "{wall}"
    );
    let read = lens.call("lighting.palettes", json!({ "columns_only": true })).unwrap();
    assert!(
        read.to_string().len() < 12_000 && read["desk"]["groups"].is_array(),
        "a summary until narrowed: {} characters",
        read.to_string().len()
    );
    let colour = lens
        .call(
            "lighting.palettes",
            json!({ "group": "Wall Bars", "family": "colour", "columns_only": true }),
        )
        .unwrap();
    assert_eq!(
        colour["desk"][0]["entries"].as_array().unwrap()[..2],
        [json!("Accent"), json!("Primary")],
        "the slots first: {colour}"
    );
    assert!(lens.call("lighting.desk_from_rig", json!({})).is_err(), "made once");
}

/// Where the heads point is compared with the position pressed: aimed at
/// Centre they pass; with another lane's Audience over the chorus (as a
/// movement effect over the aim would), the check and the review say the
/// Heads in Chorus were pressed Centre and point elsewhere.
#[test]
fn heads_pointing_away_from_their_pressed_position_are_found() {
    let (_, lens, item) = with_heads();
    lens.call(
        "lighting.place",
        json!({ "item": item, "placements": [
        { "lane": 1, "at": { "section": "Intro" }, "look": { "colour": "Red", "level": 0.4 } },
        { "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Blue", "level": 0.6 } },
        { "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0 } },
        { "lane": 2, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0, "position": "Centre" } },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let aims = check["aims"].as_array().unwrap();
    assert_eq!(
        (
            aims.len(),
            aims[0]["pressed"].clone(),
            aims[0]["off"].clone(),
            aims[0]["all_alike"].clone()
        ),
        (1, json!("Centre"), json!(0), json!(false)),
        "two heads converge on a point: {aims:#?}"
    );
    assert!(
        !check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "not_aimed_as_pressed"),
        "{:#}",
        check["findings"]
    );

    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(shows["items"][0]["lanes"].as_array().unwrap().len(), 2);
    lens.call("lighting.start_show", json!({ "name": "Over", "lanes": [{ "name": "Heads over", "target": { "group": "Heads" } }] })).map(|over| {
        lens.call("lighting.place", json!({ "item": over["item"], "lane": 1, "at": { "section": "Chorus" }, "look": { "level": 1.0, "position": "Audience" }, "priority": 3 })).unwrap();
    }).unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let found: Vec<&Value> = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "not_aimed_as_pressed")
        .collect();
    assert_eq!(found.len(), 1, "{:#}", check["findings"]);
    assert!(
        found[0]["says"]
            .as_str()
            .unwrap()
            .starts_with("Heads in Chorus: pressed Centre, but 2 of 2 heads point elsewhere"),
        "{}",
        found[0]["says"]
    );
    let review = lens.call("lighting.review", json!({})).unwrap();
    let movers = rule(&review, "movers_used_and_aimed");
    assert_eq!(movers["passed"], false, "{movers:#}");
}

/// A session's Hits track: each MIDI note of its items, and an item where
/// it isn't MIDI, is a hit in lighting.hits' `track_hits` and its section's
/// picks, timed.
#[test]
fn a_hits_track_is_read_as_picks() {
    let (surface, lens) = song();
    for (id, name) in [(70, "Hits"), (71, "Band hits")] {
        surface
            .call("track.add_track", json!({ "track": { "id": id, "name": name } }))
            .unwrap();
    }
    let mut midi = midi_item::MidiItem::new();
    for (n, start) in [0i64, 4 * 960].into_iter().enumerate() {
        midi.notes
            .insert(midi_item::NoteId(n as u64 + 1), midi_item::Note::new(start, 240, 36, 100));
    }
    let item = midi.item(item::ItemId(80), track::TrackId(70), 24.0, 8.0);
    surface.call("item.add_item", json!({ "item": item })).unwrap();
    surface
        .call(
            "item.add_item",
            json!({ "item": { "id": 81, "track": 71, "kind": "audio", "position": 30.0, "length": 1.0, "data": {} } }),
        )
        .unwrap();
    let hits = lens.call("lighting.hits", json!({})).unwrap();
    let tracked = hits["track_hits"].as_array().unwrap();
    assert_eq!(
        tracked
            .iter()
            .map(|h| (h["seconds"].clone(), h["bar"].clone(), h["track"].clone()))
            .collect::<Vec<_>>(),
        vec![
            (json!(24.0), json!(13), json!("Hits")),
            (json!(26.0), json!(14), json!("Hits")),
            (json!(30.0), json!(16), json!("Band hits"))
        ]
    );
    assert_eq!(tracked[0]["strength"], 0.787);
    assert_eq!(
        tracked.iter().map(|h| h["section"].clone()).collect::<Vec<_>>(),
        vec![json!("Chorus"); 3],
        "each with the section it falls in"
    );
    let chorus = hits["picks"].as_array().unwrap().iter().find(|p| p["section"] == "Chorus").unwrap();
    assert_eq!(
        chorus["onsets"].as_array().unwrap().iter().filter(|o| o["kind"] == "track").count(),
        3,
        "{chorus}"
    );
}

/// lighting.clear removes clips in one call: those on a lane starting in a
/// section, then every clip; one undo step brings them back.
#[test]
fn clear_removes_clips_by_lane_and_section_in_one_step() {
    let (surface, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    let item = show["item"].clone();
    let mut placements = Vec::new();
    for lane in [1, 2] {
        for section in ["Intro", "Verse", "Chorus"] {
            placements.push(json!({ "lane": lane, "at": { "section": section }, "look": { "colour": "Red", "level": 0.5 } }));
        }
    }
    lens.call("lighting.place", json!({ "item": item, "placements": placements }))
        .unwrap();
    let cleared = lens
        .call("lighting.clear", json!({ "item": item, "lane": 1, "section": "Verse" }))
        .unwrap();
    assert_eq!((cleared["removed"].clone(), cleared["left"].clone()), (json!(1), json!(5)));
    let all = lens.call("lighting.clear", json!({ "item": item })).unwrap();
    assert_eq!((all["removed"].clone(), all["left"].clone()), (json!(5), json!(0)));
    surface.call("history.undo", json!({})).unwrap();
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(
        shows["items"][0]["clips"].as_array().unwrap().len(),
        5,
        "one undo brings the clear back"
    );
}

/// Movers make colour with a wheel: pressed a colour it has none of (a
/// cyan; Blue takes its blue since d458f829), the finding names what the
/// wheel has.
#[test]
fn a_wheel_fixture_not_as_pressed_lists_its_wheel() {
    let (_, lens) = room138();
    let desk = lens
        .call("lighting.palettes", json!({ "group": "Movers", "columns_only": true }))
        .unwrap()["desk"]
        .clone();
    let column = |family: &str| desk.as_array().unwrap().iter().find(|c| c["family"] == family).unwrap()["column"].clone();
    let entries = lens
        .call(
            "lighting.palettes",
            json!({ "group": "Movers", "family": "colour", "columns_only": true }),
        )
        .unwrap()["desk"][0]["entries"]
        .clone();
    let lacking = ["Cyan", "Teal", "Purple", "Lavender", "Magenta"]
        .into_iter()
        .find(|c| entries.as_array().unwrap().contains(&json!(c)))
        .unwrap_or_else(|| panic!("a colour the wheel lacks among {entries}"));
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "c", "column": column("colour") }, { "name": "l", "column": column("intensity") }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "placements": [
        { "lane": 1, "at": { "section": "Verse" }, "press": { "column": column("colour"), "entry": lacking } },
        { "lane": 2, "at": { "section": "Verse" }, "press": { "column": column("intensity"), "entry": "Full" } },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    let found = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["kind"] == "not_as_pressed")
        .cloned()
        .unwrap_or_else(|| panic!("{:#}", check["findings"]));
    assert!(
        found["wheel"].as_array().unwrap().iter().any(|c| c == "blue")
            && found["says"].as_str().unwrap().contains("with a wheel, which has: white, red"),
        "{found:#}"
    );
}

/// A crossfade between two colours isn't read as either being wrong: each
/// is read once faded in and until its fade out, so both are wholly as
/// pressed.
#[test]
fn colours_are_read_away_from_their_fades() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "placements": [
        { "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Red", "level": 1.0 }, "fade_out": 4 },
        { "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Blue", "level": 1.0 }, "fade_in": 4 },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 10 })).unwrap();
    let colours = check["colours"].as_array().unwrap();
    assert_eq!(
        colours.iter().map(|c| c["as_pressed"].clone()).collect::<Vec<_>>(),
        vec![json!(1.0), json!(1.0)],
        "{colours:#?}"
    );
}

/// A desk made before the scheme gains its slots when refreshed, keeping
/// what it had; the rig says the movers' wheel order is a guess.
#[test]
fn a_desk_refreshed_after_the_scheme_gains_its_slots() {
    let (surface, lens) = venue_with(&lighting_data::root().join("data/venues/room138-cbu"), false);
    lens.call("lighting.desk_from_rig", json!({ "without_scheme": true })).unwrap();
    let colours = || {
        lens.call(
            "lighting.palettes",
            json!({ "group": "Wall Bars", "family": "colour", "columns_only": true }),
        )
        .unwrap()["desk"][0]["entries"]
            .clone()
    };
    let before = colours();
    assert!(!before.as_array().unwrap().contains(&json!("Primary")), "{before}");
    surface
        .call(
            "palette.add_scheme",
            json!({ "scheme": { "name": "Song", "slots": { "Primary": "Blue", "Accent": "Red" } } }),
        )
        .unwrap();
    surface.call("palette.set_scheme", json!({ "scheme": "Song" })).unwrap();
    let refreshed = lens.call("lighting.desk_refresh", json!({})).unwrap();
    assert!(
        refreshed["added"].as_u64().unwrap() > 0 && refreshed["new_columns"] == 0,
        "{refreshed}"
    );
    let after = colours();
    assert!(
        after.as_array().unwrap().contains(&json!("Primary")) && after.as_array().unwrap().contains(&json!("Accent")),
        "{after}"
    );
    for entry in before.as_array().unwrap() {
        assert!(after.as_array().unwrap().contains(entry), "{entry} kept");
    }
    let rig = lens.call("lighting.rig", json!({})).unwrap();
    let mover = rig["fixtures"].as_array().unwrap().iter().find(|f| f["mover"] == true).unwrap();
    assert_eq!(mover["wheel_guessed"], true, "{mover}");
}

/// A movement effect moves each head around where its pressed position
/// aims it (114db6d9): Room 138's movers on Drums with a circle riding
/// pass the aim rule (each head's mean within tolerance of Drums), and
/// they do move.
#[test]
fn a_circle_around_the_pressed_position_passes_the_aim_rule() {
    let (_, lens) = room138();
    let desk = lens
        .call("lighting.palettes", json!({ "group": "Movers", "columns_only": true }))
        .unwrap()["desk"]
        .clone();
    let id = |family: &str| {
        desk.as_array().unwrap().iter().find(|c| c["family"] == family).unwrap()["column"]
            .as_u64()
            .unwrap()
    };
    let (level, position, fx) = (id("intensity"), id("position"), id("fx"));
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "l", "column": level }, { "name": "p", "column": position }, { "name": "fx", "column": fx }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "placements": [
        { "lane": 1, "at": { "seconds": [0.0, 16.0] }, "press": { "column": level, "entry": "Full" } },
        { "lane": 2, "at": { "seconds": [0.0, 16.0] }, "press": { "column": position, "entry": "Drums" } },
        { "lane": 3, "at": { "section": "Chorus" }, "press": { "column": fx, "entry": "circle" } },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 10 })).unwrap();
    let aims = check["aims"].as_array().unwrap();
    let chorus = aims
        .iter()
        .find(|a| a["section"] == "Chorus")
        .unwrap_or_else(|| panic!("{aims:#?}"));
    assert_eq!(chorus["off"], 0, "{aims:#?} {:#}", check["findings"]);
    assert!(
        !check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "not_aimed_as_pressed"),
        "{:#}",
        check["findings"]
    );
    let moving = check["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["section"] == "Chorus")
        .unwrap()["groups"]["Movers"]["moves"]
        .clone();
    assert_eq!(moving, true, "the circle moves them");
}

/// A scheme slot and a palette sharing a name (Room 138's library has
/// palettes named Primary, Secondary, Accent): pressing the name plays the
/// slot, as the stage lays it, and the check expects the slot, not the
/// palette.
#[test]
fn a_slot_and_a_palette_of_one_name_are_judged_as_the_slot() {
    let (surface, lens) = song();
    surface
        .call(
            "palette.add_palette",
            json!({ "palette": { "name": "Primary", "body": { "kind": "colour", "red": 0.0, "green": 1.0, "blue": 0.0 } } }),
        )
        .unwrap();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Primary", "level": 1.0 } }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let chorus = check["colours"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["section"] == "Chorus")
        .unwrap()
        .clone();
    assert!(
        chorus["expected"].as_str().unwrap().starts_with("red") && chorus["as_pressed"] == 1.0,
        "the scheme Fire's Primary (Red), not the green palette named Primary: {chorus}"
    );
    assert!(
        !check["findings"].as_array().unwrap().iter().any(|f| f["kind"] == "not_as_pressed"),
        "{:#}",
        check["findings"]
    );
}

/// Two hits in one call, the first running into the second: refused,
/// naming both placements and their times; with `trim`, the first ends
/// where the second begins. The picture takes a bar and a beat.
#[test]
fn colliding_hits_are_named_or_trimmed_and_the_picture_takes_a_beat() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Hits", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let hits = json!([
        { "lane": 1, "at": { "seconds": [10.0, 10.5] }, "look": { "colour": "Red", "level": 1.0 }, "priority": 4 },
        { "lane": 1, "at": { "seconds": [11.75, 12.125] }, "look": { "colour": "Red", "level": 1.0 }, "priority": 4 },
        { "lane": 1, "at": { "seconds": [12.0, 12.25] }, "look": { "colour": "Blue", "level": 1.0 }, "priority": 4 },
    ]);
    let fault = lens
        .call("lighting.place", json!({ "item": show["item"], "placements": hits }))
        .unwrap_err();
    assert!(
        fault
            .message
            .starts_with("placement 2 (12.000-12.250 s) overlaps placement 1 (11.75-12.125 s) on lane 1")
            && fault.message.contains("trim"),
        "{}",
        fault.message
    );
    let placed = lens
        .call(
            "lighting.place",
            json!({ "item": show["item"], "placements": [hits[0], hits[2], hits[1]], "trim": true }),
        )
        .unwrap();
    let trimmed = &placed["placed"][2];
    assert_eq!(
        (trimmed["to"].clone(), trimmed["trimmed_beats"].clone()),
        (json!(12.0), json!(0.25)),
        "{placed}"
    );
    let picture = lens
        .call("lighting.picture", json!({ "bar": 7, "beat": 1.5, "width": 64, "height": 64 }))
        .unwrap();
    assert_eq!(
        picture["at"]["seconds"], 12.25,
        "bar 7 beat 1.5 is 12.25 s at 120: {}",
        picture["at"]
    );
}

/// A dip to black inside a lit section (a level fading up from zero at
/// the chorus's start): every fixture dark for over a beat, too short for
/// `dark`, is a `dips_dark` finding, and the review's every-section-lit
/// rule counts it.
#[test]
fn a_dip_to_black_inside_a_lit_section_is_found() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    let mut placements = Vec::new();
    for lane in [1, 2] {
        placements.push(json!({ "lane": lane, "at": { "seconds": [0.0, 24.0] }, "look": { "colour": "Blue", "level": 0.6 } }));
        placements.push(json!({ "lane": lane, "at": { "seconds": [25.2, 40.0] }, "look": { "colour": "Red", "level": 1.0 } }));
    }
    lens.call("lighting.place", json!({ "item": show["item"], "placements": placements }))
        .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 10 })).unwrap();
    let dips: Vec<&Value> = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "dips_dark")
        .collect();
    assert_eq!(dips.len(), 1, "{:#}", check["findings"]);
    assert_eq!(dips[0]["section"], "Chorus");
    assert!(
        !check["findings"].as_array().unwrap().iter().any(|f| f["kind"] == "dark"),
        "too short for dark"
    );
    let review = lens.call("lighting.review", json!({})).unwrap();
    assert_eq!(rule(&review, "every_section_lit")["passed"], false);
}

/// Every rule that doesn't apply says why.
#[test]
fn a_rule_that_does_not_apply_says_why() {
    let (_, lens) = song();
    let review = lens.call("lighting.review", json!({})).unwrap();
    let silent: Vec<&Value> = review["rules"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["applies"] == false && !r["says"].is_string())
        .collect();
    assert!(silent.is_empty(), "{silent:#?}");
    assert!(
        rule(&review, "hits_follow_the_drums")["says"]
            .as_str()
            .unwrap()
            .starts_with("doesn't apply: no drum onsets"),
        "{review:#}"
    );
}

/// A hit at a bar and beat for half a beat: `{"bar": 7, "beat": 2.5,
/// "beats": 0.5}` is 12.75 to 13.0 s at 120 (bar 7 starts at 12 s).
#[test]
fn a_hit_is_placed_at_a_bar_and_beat_for_part_of_a_beat() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Hits", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let placed = lens.call("lighting.place", json!({ "item": show["item"], "lane": 1, "at": { "bar": 7, "beat": 2.5, "beats": 0.5 }, "look": { "colour": "Red", "level": 1.0 }, "priority": 4 })).unwrap();
    assert_eq!(
        (
            placed["from"].clone(),
            placed["to"].clone(),
            placed["start_beat"].clone(),
            placed["end_beat"].clone()
        ),
        (json!(12.75), json!(13.0), json!(25.5), json!(26.0)),
        "{placed}"
    );
}

/// A session's Hits track is judged as the drums are: with its notes and
/// no light hit, the drums rule applies and says so; hits placed on its
/// notes pass.
#[test]
fn the_hits_track_is_judged_as_the_drums_are() {
    let (surface, lens) = song();
    surface
        .call("track.add_track", json!({ "track": { "id": 70, "name": "Hits" } }))
        .unwrap();
    let mut midi = midi_item::MidiItem::new();
    for (n, start) in [0i64, 4 * 960, 8 * 960].into_iter().enumerate() {
        midi.notes
            .insert(midi_item::NoteId(n as u64 + 1), midi_item::Note::new(start, 240, 36, 110));
    }
    surface
        .call(
            "item.add_item",
            json!({ "item": midi.item(item::ItemId(80), track::TrackId(70), 24.0, 8.0) }),
        )
        .unwrap();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Hits", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "seconds": [0.0, 40.0] }, "look": { "colour": "Primary", "level": 0.6 } }),
    )
    .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    let drums = rule(&review, "hits_follow_the_drums");
    assert_eq!(
        (drums["applies"].clone(), drums["passed"].clone()),
        (json!(true), json!(false)),
        "{drums:#}"
    );
    let picks: Vec<Value> = lens.call("lighting.hits", json!({})).unwrap()["track_hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| {
            let at = h["seconds"].as_f64().unwrap();
            json!({ "lane": 2, "at": { "seconds": [at, at + 0.25] }, "look": { "colour": "Accent", "level": 1.0 }, "priority": 4 })
        })
        .collect();
    lens.call("lighting.place", json!({ "item": show["item"], "placements": picks }))
        .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    assert_eq!(rule(&review, "hits_follow_the_drums")["passed"], true, "{review:#}");
}

/// A chart whose bar 1 isn't where its count-in would put it: its text
/// counts in 2 bars and starts at the verse, the session has a 4-bar
/// intro before the verse (Drive To LA's shape). Its sections line up with
/// the session's regions from bar 5, so its events are placed from there:
/// the chorus's accent at bar 13, 24 s, not bar 11.
#[test]
fn chart_events_follow_where_the_chart_is_placed_not_its_count_in() {
    let document = Arc::new(Document::default());
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(document.clone(), session::Author::LOCAL));
    for (n, (name, start, end)) in [("Intro", 0.0, 8.0), ("Verse", 8.0, 24.0), ("Chorus", 24.0, 40.0)]
        .into_iter()
        .enumerate()
    {
        surface
            .call(
                "marker.add_region",
                json!({ "region": { "id": n + 1, "start": start, "end": end, "name": name } }),
            )
            .unwrap();
    }
    let text =
        "Made Up Drive - Nobody\n#D 120bpm 4/4\n\nCount 2\n\nVS 8\ndyn mp\nD % G %\nD % G %\n\nCH 8\ndyn f\n>Dm_4 r2. G\nD % G %\nD G\n";
    *document.1.lock().unwrap() = json!({ "source": "chart", "title": "Made Up Drive", "count_in": 2, "text": text, "sections": [{ "name": "Verse", "first_bar": 1, "bars": 8 }, { "name": "Chorus", "first_bar": 9, "bars": 8 }] });
    let lens = Lens::new(surface);
    let chart = lens.call("lighting.brief", json!({})).unwrap()["chart"].clone();
    assert_eq!(chart["bar_one"], 5, "{chart:#}");
    let accent = chart["events"].as_array().unwrap().iter().find(|e| e["kind"] == "accent").unwrap()["at"].clone();
    assert_eq!(
        (accent["bar"].clone(), accent["chart_bar"].clone(), accent["seconds"].clone()),
        (json!(13), json!(9), json!(24.0)),
        "{chart:#}"
    );
    assert_eq!(chart["sections"][1]["bar"], 13);
}

/// A dark head isn't judged for its aim (it may be moving, unseen, to the
/// next section's position): heads pressed Centre at level 0 while
/// another lane points them at Audience raise nothing; lit, they would.
#[test]
fn a_dark_head_is_not_judged_for_its_aim() {
    let (_, lens, item) = with_heads();
    lens.call(
        "lighting.place",
        json!({ "item": item, "placements": [
        { "lane": 1, "at": { "seconds": [0.0, 40.0] }, "look": { "colour": "Red", "level": 0.6 } },
        { "lane": 2, "at": { "section": "Verse" }, "look": { "level": 0.0, "position": "Centre" } },
    ] }),
    )
    .unwrap();
    let over = lens
        .call(
            "lighting.start_show",
            json!({ "name": "Over", "lanes": [{ "name": "Heads over", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    lens.call("lighting.place", json!({ "item": over["item"], "lane": 1, "at": { "section": "Verse" }, "look": { "level": 0.0, "position": "Audience" }, "priority": 3 })).unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    assert!(
        !check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["kind"] == "not_aimed_as_pressed"),
        "dark heads: {:#}",
        check["findings"]
    );
}

/// lighting.add_lane answers the new lanes' ids, in a batch as alone; a
/// lane on a desk column takes the column.
#[test]
fn add_lane_answers_the_new_lanes_ids() {
    let (_, lens) = with_desk();
    let show = lens
        .call("lighting.start_show", json!({ "lanes": [{ "name": "Pars colour", "column": 1 }] }))
        .unwrap();
    let one = lens
        .call(
            "lighting.add_lane",
            json!({ "item": show["item"], "name": "Hits", "target": { "group": "Pars" } }),
        )
        .unwrap();
    assert_eq!(one["lanes"], json!([{ "lane": 2, "name": "Hits", "column": null }]));
    let many = lens.call("lighting.add_lane", json!({ "item": show["item"], "lanes": [{ "name": "Pars level", "column": 2 }, { "name": "Heads", "target": { "group": "Heads" } }] })).unwrap();
    assert_eq!(
        many["lanes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l["lane"].clone(), l["column"].clone()))
            .collect::<Vec<_>>(),
        vec![(json!(3), json!(2)), (json!(4), Value::Null)]
    );
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(shows["items"][0]["lanes"].as_array().unwrap().len(), 4);
}

/// The check takes `declared` as the review does: a dark count-in meant
/// dark is listed under `declared`, and the check reads ok.
#[test]
fn the_check_takes_what_is_declared_dark() {
    let (surface, lens) = song();
    surface.call("marker.remove_region", json!({ "id": 1 })).unwrap();
    surface
        .call(
            "patch.set_focus_point",
            json!({ "point": { "name": "Centre", "at": { "x": 0.0, "y": 2.0, "z": 0.0 } } }),
        )
        .unwrap();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    let placements = vec![
        json!({ "lane": 1, "at": { "seconds": [8.0, 40.0] }, "look": { "colour": "Red", "level": 0.8 } }),
        json!({ "lane": 2, "at": { "seconds": [8.0, 40.0] }, "look": { "colour": "Red", "level": 0.8, "position": "Centre" } }),
    ];
    lens.call("lighting.place", json!({ "item": show["item"], "placements": placements }))
        .unwrap();
    let plain = lens.call("lighting.check", json!({ "per_second": 2 })).unwrap();
    assert_eq!(plain["ok"], false, "the count-in before the verse is dark: {:#}", plain["findings"]);
    let declared = lens
        .call("lighting.check", json!({ "per_second": 2, "declared": { "dark": ["before"] } }))
        .unwrap();
    assert_eq!(declared["ok"], true, "{:#}", declared["findings"]);
    assert!(!declared["declared"].as_array().unwrap().is_empty());
}

/// The picture at the and of a beat says so (bar 7 beat 2.5, not 2), and
/// takes `seconds` as well as `at`.
#[test]
fn the_picture_reports_a_fractional_beat_and_takes_seconds() {
    let (_, lens) = song();
    let at = lens
        .call("lighting.picture", json!({ "bar": 7, "beat": 2.5, "width": 64, "height": 64 }))
        .unwrap()["at"]
        .clone();
    assert_eq!(
        (at["bar"].clone(), at["beat"].clone(), at["seconds"].clone()),
        (json!(7), json!(2.5), json!(12.75)),
        "{at}"
    );
    let by_seconds = lens
        .call("lighting.picture", json!({ "seconds": 12.75, "width": 64, "height": 64 }))
        .unwrap()["at"]
        .clone();
    assert_eq!(by_seconds, at);
}

/// A section's bars come from its start and end on the tempo map, a hair
/// of rounding either way: a 2-bar intro ending a millisecond past bar 3's
/// start is 2 bars, one starting a hair before its barline too.
#[test]
fn a_sections_bars_allow_for_rounding_at_its_edges() {
    let (surface, lens) = song();
    for id in 1..=3 {
        surface.call("marker.remove_region", json!({ "id": id })).unwrap();
    }
    for (n, (name, start, end)) in [("Intro", 0.0, 4.0004), ("Verse", 4.0004, 19.9996), ("Build", 19.9996, 30.0)]
        .into_iter()
        .enumerate()
    {
        surface
            .call(
                "marker.add_region",
                json!({ "region": { "id": n + 1, "start": start, "end": end, "name": name } }),
            )
            .unwrap();
    }
    let song = lens.call("lighting.song", json!({})).unwrap();
    let bars: Vec<Value> = song["sections"].as_array().unwrap().iter().map(|s| s["bars"].clone()).collect();
    assert_eq!(bars, vec![json!(2), json!(8), json!(5)], "{:#}", song["sections"]);
}

/// Five hits in one bar fail the review though the section's average is
/// low; declared a band figure (`declared.busy_bars`), they pass.
#[test]
fn a_bar_with_five_hits_is_caught_unless_declared() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Hits", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let mut placements = vec![json!({ "lane": 1, "at": { "seconds": [0.0, 40.0] }, "look": { "colour": "Primary", "level": 0.6 } })];
    for beat in [1.0, 1.5, 2.0, 3.0, 4.5] {
        placements.push(json!({ "lane": 2, "at": { "bar": 9, "beat": beat, "beats": 0.25 }, "look": { "colour": "Accent", "level": 1.0 }, "priority": 4 }));
    }
    lens.call("lighting.place", json!({ "item": show["item"], "placements": placements }))
        .unwrap();
    let review = lens.call("lighting.review", json!({})).unwrap();
    let drums = rule(&review, "hits_follow_the_drums");
    assert_eq!(drums["applies"], true, "hits with no drums: how many a bar is judged");
    assert!(
        drums["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["bar"] == 9 && f["hits"] == 5),
        "{drums:#}"
    );
    let declared = lens.call("lighting.review", json!({ "declared": { "busy_bars": [9] } })).unwrap();
    assert!(
        !rule(&declared, "hits_follow_the_drums")["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["bar"] == 9),
        "{declared:#}"
    );
}

/// On a tempo map with a point every bar (alternating 120 and 131, each
/// with its meter, a hair off the barline, as a recital session's), what a
/// read says is where a write lands: a section starting mid-bar is read
/// at some bar and beat, and a hit placed at that bar and beat starts
/// exactly there; and every bar and beat written reads back the same.
#[test]
fn a_bar_and_beat_read_is_where_one_written_lands_on_a_changing_tempo_map() {
    use tempo_map::{TempoPoint, TimeSignature};
    let (surface, lens) = song();
    let mut at = 0.0;
    for bar in 0..60 {
        let bpm = if bar % 2 == 0 { 120.0 } else { 131.0 };
        let point: TempoPoint = serde_json::from_value(json!({ "at": at, "bpm": bpm, "signature": TimeSignature::COMMON })).unwrap();
        surface
            .call("tempo.add_tempo_point", json!({ "point": point }))
            .expect("a tempo point");
        at += 4.0 * 60.0 / bpm + 1e-7;
    }
    surface
        .call(
            "marker.add_region",
            json!({ "region": { "id": 50, "start": 61.3, "end": 70.0, "name": "Mid" } }),
        )
        .unwrap();
    let song = lens.call("lighting.song", json!({})).unwrap();
    let mid = song["sections"].as_array().unwrap().iter().find(|s| s["name"] == "Mid").unwrap()["start"].clone();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Hits", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let placed = lens.call("lighting.place", json!({ "item": show["item"], "lane": 1, "at": { "bar": mid["bar"], "beat": mid["beat"], "beats": 0.25 }, "look": { "colour": "Red", "level": 1.0 }, "priority": 4 })).unwrap();
    assert!(
        (placed["from"].as_f64().unwrap() - 61.3).abs() < 0.002,
        "read at bar {} beat {}, written there: {placed}",
        mid["bar"],
        mid["beat"]
    );
    // Each point a hair late starts a bar, leaving a sliver bar after each
    // whole one: the whole ones are the odd bars.
    for (bar, beat) in [(11, 2.0), (13, 3.0), (21, 4.5), (33, 1.0)] {
        let picture = lens
            .call("lighting.picture", json!({ "bar": bar, "beat": beat, "width": 64, "height": 64 }))
            .unwrap();
        assert_eq!(
            (picture["at"]["bar"].clone(), picture["at"]["beat"].clone()),
            (json!(bar), json!(beat)),
            "bar {bar} beat {beat} written reads back: {}",
            picture["at"]
        );
    }
}

/// Density counts the band, not the Guide family: tracks in a Guide folder
/// and tracks named MEASURES, SECTIONS +CC, SONG NAME, TEMPO or UAD Tuning
/// aren't counted.
#[test]
fn density_leaves_out_the_guide_family() {
    let (surface, lens) = song();
    surface
        .call("track.add_track", json!({ "track": { "id": 60, "name": "Guide" } }))
        .unwrap();
    surface
        .call("track.add_track", json!({ "track": { "id": 61, "name": "Count", "parent": 60 } }))
        .unwrap();
    surface
        .call(
            "track.add_track",
            json!({ "track": { "id": 62, "name": "Talkback", "parent": 60 } }),
        )
        .unwrap();
    for (id, name) in [
        (63, "MEASURES"),
        (64, "SECTIONS +CC"),
        (65, "SONG NAME"),
        (66, "TEMPO"),
        (67, "UAD Tuning"),
        (68, "Drums"),
        (69, "Bass"),
    ] {
        surface
            .call("track.add_track", json!({ "track": { "id": id, "name": name } }))
            .unwrap();
    }
    for (n, track) in [62, 63, 64, 65, 66, 67, 68].into_iter().enumerate() {
        surface
            .call(
                "item.add_item",
                json!({ "item": { "id": 100 + n, "track": track, "kind": "midi", "position": 0.0, "length": 40.0, "data": {} } }),
            )
            .unwrap();
    }
    surface
        .call(
            "item.add_item",
            json!({ "item": { "id": 120, "track": 69, "kind": "audio", "position": 24.0, "length": 16.0, "data": {} } }),
        )
        .unwrap();
    let brief = lens.call("lighting.brief", json!({})).unwrap();
    let chorus = brief["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Chorus")
        .unwrap()
        .clone();
    assert_eq!(chorus["playing"], json!(["Bass", "Drums"]), "{chorus}");
}

/// A scheme is made, then redefined under its own name (its slots
/// replaced, ones not given gone), and in use, by lighting.set_scheme; a
/// slot naming no colour palette is refused.
#[test]
fn a_scheme_is_made_or_redefined_by_name() {
    let (_, lens) = song();
    let made = lens
        .call(
            "lighting.set_scheme",
            json!({ "name": "Night", "slots": { "Primary": "Blue", "Accent": "Red" } }),
        )
        .unwrap();
    assert_eq!((made["made"].clone(), made["in_use"].clone()), (json!(true), json!(true)), "{made}");
    let again = lens
        .call("lighting.set_scheme", json!({ "name": "Night", "slots": { "Primary": "Red" } }))
        .unwrap();
    assert_eq!(again["replaced"], true, "{again}");
    let palettes = lens.call("lighting.palettes", json!({})).unwrap();
    let night = palettes["schemes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "Night")
        .unwrap()
        .clone();
    assert_eq!(
        (night["slots"].clone(), palettes["scheme"].clone()),
        (json!({ "Primary": "Red" }), json!("Night")),
        "{palettes:#}"
    );
    let fault = lens
        .call("lighting.set_scheme", json!({ "name": "Night", "slots": { "Primary": "Nope" } }))
        .unwrap_err();
    assert!(fault.message.contains("no colour palette Nope"), "{}", fault.message);
}

/// Who enters and leaves: a band track whose item runs on past a region
/// plays in the next section and doesn't leave; and a region on another
/// ruler lane (a note, "Drums out" over a gap) isn't the section before,
/// so the drums don't "enter" the chorus after playing through the verse.
#[test]
fn the_band_playing_on_past_a_region_does_not_leave() {
    let (surface, lens) = song();
    surface
        .call(
            "marker.add_region",
            json!({ "region": { "id": 9, "start": 22.5, "end": 23.5, "name": "Drums out", "lane": 1 } }),
        )
        .unwrap();
    for (id, name) in [(70, "Bass"), (71, "Drums")] {
        surface
            .call("track.add_track", json!({ "track": { "id": id, "name": name } }))
            .unwrap();
    }
    surface
        .call(
            "item.add_item",
            json!({ "item": { "id": 80, "track": 70, "kind": "audio", "position": 0.0, "length": 40.0, "data": {} } }),
        )
        .unwrap();
    surface
        .call(
            "item.add_item",
            json!({ "item": { "id": 81, "track": 71, "kind": "audio", "position": 0.0, "length": 22.5, "data": {} } }),
        )
        .unwrap();
    surface
        .call(
            "item.add_item",
            json!({ "item": { "id": 82, "track": 71, "kind": "audio", "position": 23.5, "length": 16.5, "data": {} } }),
        )
        .unwrap();
    let brief = lens.call("lighting.brief", json!({})).unwrap();
    let section = |name: &str| {
        brief["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()
            .clone()
    };
    let chorus = section("Chorus");
    assert!(chorus["playing"].as_array().unwrap().contains(&json!("Bass")), "{chorus}");
    assert_eq!(
        (chorus["enter"].clone(), chorus["leave"].clone()),
        (json!([]), json!([])),
        "against the Verse on its own lane, not the note: {chorus}"
    );
}

/// Clips placed at a section's start as the reads give it (three places:
/// 24.0005 s) start exactly on it, and a picture on that first beat shows
/// the section's look and the hit starting there, as it's labelled.
#[test]
fn a_picture_on_a_boundary_shows_the_section_starting_there() {
    let (_, lens) = song();
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }] }),
        )
        .unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "placements": [
        { "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Blue", "level": 0.6 } },
        { "lane": 1, "at": { "seconds": [24.0005, 40.0] }, "look": { "colour": "Red", "level": 1.0 } },
        { "lane": 2, "at": { "seconds": [24.0004, 24.25] }, "look": { "colour": "Red", "level": 1.0 } },
    ] }),
    )
    .unwrap();
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    let starts: Vec<f64> = shows["items"][0]["clips"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["start_beat"].as_f64().unwrap())
        .collect();
    assert!(
        starts.iter().filter(|b| **b > 40.0).all(|b| *b == 48.0),
        "a start read to three places is the section's: {starts:?}"
    );
    let picture = lens
        .call("lighting.picture", json!({ "bar": 13, "width": 64, "height": 64 }))
        .unwrap();
    assert_eq!(picture["section"], "Chorus");
    let rig = lens.call("lighting.rig", json!({})).unwrap();
    let in_group = |group: &str| {
        rig["fixtures"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["groups"].as_array().unwrap().contains(&json!(group)))
            .map(|f| f["chan"].clone())
            .collect::<Vec<_>>()
    };
    let lit = |group: &str| {
        let chans = in_group(group);
        picture["fixtures"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| chans.contains(&f["chan"]) && f["level"].as_f64().unwrap_or(0.0) > 0.05)
            .map(|f| f["colour"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert!(
        !lit("Pars").is_empty() && lit("Pars").iter().all(|c| c.starts_with("red")),
        "the chorus's red: {:?}",
        lit("Pars")
    );
    assert!(!lit("Heads").is_empty(), "the hit starting there: {:#}", picture["fixtures"]);
}

/// A dark count-in declared meant is kept with the show: saved as the
/// session's text and reopened from it, the check reads ok with it under
/// `declared` (its reason given); something programmed over it since, or
/// the dark span grown past it, and it's reported again, said stale.
#[test]
fn a_declared_finding_is_kept_with_the_show_until_its_span_changes() {
    let (surface, lens) = song();
    surface.call("marker.remove_region", json!({ "id": 1 })).unwrap();
    surface
        .call(
            "patch.set_focus_point",
            json!({ "point": { "name": "Centre", "at": { "x": 0.0, "y": 2.0, "z": 0.0 } } }),
        )
        .unwrap();
    let show = lens.call("lighting.start_show", json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "Heads", "target": { "group": "Heads" } }, { "name": "Spare", "target": { "group": "Pars" } }] })).unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "placements": [
        { "lane": 1, "at": { "seconds": [8.0, 40.0] }, "look": { "colour": "Red", "level": 0.8 } },
        { "lane": 2, "at": { "seconds": [8.0, 40.0] }, "look": { "colour": "Red", "level": 0.8, "position": "Centre" } },
    ] }),
    )
    .unwrap();
    assert_eq!(
        lens.call("lighting.check", json!({ "per_second": 4 })).unwrap()["ok"],
        false,
        "the count-in is dark"
    );
    let made = lens
        .call(
            "lighting.declare",
            json!({ "section": "(before the first section)", "reason": "count-in, dark on purpose" }),
        )
        .unwrap();
    assert!(!made["declared"].as_array().unwrap().is_empty(), "{made}");

    // Saved as text, reopened from it: a fresh session, the same show.
    let saved = session_text::to_text(&serde_json::from_value(surface.call("read.get_project", json!({})).unwrap()).unwrap());
    assert!(saved.contains("lighting-declared"), "kept in the text");
    let reopened = Arc::new(Document::default());
    reopened.0.lock().unwrap().0 = session_text::from_text(&saved).expect("the text reads");
    let surface: Arc<dyn Surface> = Arc::new(action_surface::ActionSurface::new(reopened, session::Author::LOCAL));
    let lens = Lens::new(surface.clone());
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    assert_eq!(check["ok"], true, "{:#}", check["findings"]);
    assert!(
        check["declared"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["declared"]["reason"] == "count-in, dark on purpose"),
        "{:#}",
        check["declared"]
    );
    let listed = lens.call("lighting.declarations", json!({})).unwrap();
    assert_eq!(listed["declared"][0]["state"], "holds", "{listed}");

    // Something programmed over the span (dark still): stale, reported.
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 3, "at": { "seconds": [2.0, 6.0] }, "look": { "colour": "Blue", "level": 0.0 } }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    assert_eq!(check["ok"], false);
    let stale = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["stale_declaration"].is_u64())
        .unwrap_or_else(|| panic!("{:#}", check["findings"]));
    assert!(
        stale["says"].as_str().unwrap().contains("programmed over it has changed"),
        "{stale}"
    );
    assert_eq!(
        lens.call("lighting.declarations", json!({})).unwrap()["declared"][0]["state"],
        "stale"
    );

    // Let go of, and declared again over what's there now: it holds.
    lens.call("lighting.undeclare", json!({ "all": true })).unwrap();
    lens.call(
        "lighting.declare",
        json!({ "section": "(before the first section)", "reason": "count-in" }),
    )
    .unwrap();
    assert_eq!(lens.call("lighting.check", json!({ "per_second": 4 })).unwrap()["ok"], true);

    // The dark grows past the span: the verse's start taken away.
    lens.call("lighting.clear", json!({ "item": show["item"] })).unwrap();
    lens.call(
        "lighting.place",
        json!({ "item": show["item"], "placements": [
        { "lane": 1, "at": { "seconds": [12.0, 40.0] }, "look": { "colour": "Red", "level": 0.8 } },
        { "lane": 2, "at": { "seconds": [12.0, 40.0] }, "look": { "colour": "Red", "level": 0.8, "position": "Centre" } },
        { "lane": 3, "at": { "seconds": [2.0, 6.0] }, "look": { "colour": "Blue", "level": 0.0 } },
    ] }),
    )
    .unwrap();
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    assert_eq!(check["ok"], false, "{:#}", check["findings"]);
    assert!(
        check["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["stale_declaration"].is_u64() && f["says"].as_str().unwrap().contains("it covered 0.00-8.00 s")),
        "the span grew: {:#}",
        check["findings"]
    );
}

/// A session paired with another venue (features/lighting/WIRING.md):
/// Room 138's desk, paired with Riverside by its link alone, is read on
/// Riverside's rig (its movers), and `lighting.check` lists each group the
/// show names that Riverside lacks as an `unmapped` finding, saying what
/// uses it; a group Riverside binds as a role plays as that role.
#[test]
fn a_show_paired_with_another_venue_is_checked_for_what_doesnt_map() {
    let (surface, lens) = venue(&lighting_data::root().join("data/venues/room138-cbu"));
    surface.call("show.set_show_venue", json!({ "venue": "riverside" })).unwrap();
    let rig = lens.call("lighting.rig", json!({})).unwrap();
    assert!(
        rig.to_string().contains("Back Wall Pars"),
        "Riverside's rig is read: {}",
        &rig.to_string()[..rig.to_string().len().min(400)]
    );
    let check = lens.call("lighting.check", json!({ "per_second": 4 })).unwrap();
    let unmapped: Vec<&Value> = check["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["kind"] == "unmapped")
        .collect();
    let named = |name: &str| unmapped.iter().find(|f| f["name"] == name).copied();
    let wall = named("Wall Bars").unwrap_or_else(|| panic!("Wall Bars unmapped: {unmapped:#?}"));
    assert!(
        wall["fallback"].is_null()
            && wall["used_by"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u.as_str().unwrap().contains("desk column Wall Bars")),
        "{wall}"
    );
    assert!(named("Movers").is_none(), "Riverside has movers");
    let bars = named("Bars").expect("Room 138's Bars, Riverside's role");
    assert_eq!(bars["fallback"], "role Bars", "{bars}");
    assert!(check["ok"] == false);
}

/// The song lit as a recital show is: the Pars' Verse and Chorus each a
/// scene of the library by name (a set clip with no palettes of its own),
/// and a strobe effect over the Chorus on a lane of its own.
fn lit_with_scenes() -> (Arc<dyn Surface>, Lens, u64) {
    let (surface, lens) = song();
    let scenes = json!({ "Verse look": "{\"colour\":\"Blue\",\"level\":1.0}", "Chorus look": "{\"colour\":\"Blue\",\"level\":1.0}" });
    surface
        .call("show.set_library", json!({ "library": { "name": "Test", "scenes": scenes } }))
        .expect("the library");
    let show = lens
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Pars", "target": { "group": "Pars" } }, { "name": "FX", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    let item = show["item"].as_u64().unwrap();
    for (section, scene) in [("Verse", "Verse look"), ("Chorus", "Chorus look")] {
        lens.call("lighting.place", json!({ "item": item, "lane": 1, "at": { "section": section }, "content": { "content": "preset", "kind": "set", "name": scene } })).unwrap();
    }
    // A strobe the library doesn't name (as an imported show's can be): added as the contract takes it.
    let strobe = lighting_item::Clip::new(
        lighting_item::ClipId(99),
        lighting_item::LaneId(2),
        48.0,
        32.0,
        lighting_item::ClipContent::effect("Strobe", None),
    );
    let mut edit = serde_json::to_value(lighting_item::LightingItemAction::EditLighting {
        id: item::ItemId(item),
        edit: lighting_item::Edit::AddClip { clip: strobe },
    })
    .unwrap();
    edit.as_object_mut().unwrap().remove("action");
    surface.call("lighting_item.edit_lighting", edit).expect("the strobe");
    (surface, lens, item)
}

fn red_pars(lens: &Lens, bar: u32) -> usize {
    let picture = lens.call("lighting.picture", json!({ "bar": bar })).unwrap();
    picture["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["colour"].as_str().unwrap_or_default().starts_with("red"))
        .count()
}

#[test]
fn the_show_of_a_song_reads_per_section_with_scenes_resolved() {
    let (_, lens, item) = lit_with_scenes();
    let show = lens.call("lighting.show_of_song", json!({})).unwrap();
    let chorus = show["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["section"] == "Chorus")
        .unwrap();
    assert_eq!(chorus["at"]["bars"], json!([13, 20]));
    let pars = chorus["plays"].as_array().unwrap().iter().find(|row| row["lane"] == 1).unwrap();
    assert_eq!(
        (
            pars["item"].as_u64(),
            pars["plays"]["kind"].clone(),
            pars["plays"]["colour"].clone(),
            pars["target"].clone()
        ),
        (Some(item), json!("scene"), json!("Blue"), json!("group:Pars")),
        "{pars}"
    );
    let narrowed = lens.call("lighting.show_of_song", json!({ "section": "Verse" })).unwrap();
    assert_eq!(narrowed["sections"].as_array().unwrap().len(), 1);
}

#[test]
fn the_chorus_made_red_is_red_there_only_and_one_undo_takes_it_back() {
    let (surface, lens, _) = lit_with_scenes();
    assert_eq!(red_pars(&lens, 15), 0);
    let changed = lens
        .call("lighting.change", json!({ "section": "Chorus", "track": "Pars", "colour": "Red" }))
        .unwrap();
    assert_eq!(changed["changed"], 1, "{changed}");
    assert_eq!(red_pars(&lens, 15), 8, "the Chorus is red");
    assert_eq!(red_pars(&lens, 7), 0, "the Verse isn't");
    let show = lens.call("lighting.show_of_song", json!({ "section": "Chorus" })).unwrap();
    assert_eq!(show["sections"][0]["plays"][0]["plays"]["own"], true, "{show}");
    surface.call("history.undo", json!({})).unwrap();
    assert_eq!(red_pars(&lens, 15), 0, "undone whole");
}

#[test]
fn a_strobe_is_killed_by_name_and_a_lane_muted() {
    let (_, lens, item) = lit_with_scenes();
    let killed = lens
        .call("lighting.change", json!({ "section": "Chorus", "remove_effects": "strobe" }))
        .unwrap();
    assert_eq!(killed["clips"][0]["changed"], json!(["muted (its effect removed)"]), "{killed}");
    let muted = lens
        .call("lighting.change", json!({ "item": item, "lane": 1, "lane_muted": true }))
        .unwrap();
    assert!(muted["changed"].as_u64().unwrap() >= 1);
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(shows["items"][0]["lanes"][0]["muted"], true);
}

#[test]
fn a_change_nothing_takes_is_refused_pointing_at_the_read() {
    let (_, lens, _) = lit_with_scenes();
    let fault = lens
        .call("lighting.change", json!({ "section": "Intro", "colour": "Red" }))
        .unwrap_err();
    assert_eq!(fault.class, Class::NotFound);
    assert_eq!(fault.see, ["lighting.show_of_song"]);
}

/// A look field the look doesn't have was dropped without a word (the
/// recital: `{"color": …}` and `{"strobe": …}` placed a look that did
/// nothing). It is refused, naming the fields a look has.
#[test]
fn a_look_field_the_look_has_not_got_is_refused_with_the_ones_it_has() {
    let (_, lens, item) = with_heads();
    let fault = lens
        .call(
            "lighting.place",
            json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Red", "strobe": 1 } }),
        )
        .unwrap_err();
    assert_eq!(fault.class, Class::BadCall, "{}", fault.message);
    assert!(fault.message.contains("strobe isn't a look field"), "{}", fault.message);
    for field in ["colour", "position", "beam", "level", "effects"] {
        assert!(fault.message.contains(field), "names {field}: {}", fault.message);
    }
    let shows = lens.call("lighting.shows", json!({})).unwrap();
    assert_eq!(shows["items"][0]["clips"].as_array().unwrap().len(), 0, "nothing refused was kept");
    lens.call(
        "lighting.place",
        json!({ "item": item, "lane": 1, "at": { "section": "Verse" }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .expect("the fields it has still place");
}

/// An effect file in the library's folder that doesn't load is refused
/// with its error, not as an effect nobody has heard of.
#[test]
fn an_effect_that_does_not_load_is_refused_with_its_error() {
    let mut known = Known::of(&ProjectState::default());
    known.add_library(&[
        json!({ "name": "glow", "kind": "frame" }),
        json!({ "name": "half done", "kind": "recipe", "plays": false, "error": "half done:1: expected ')'" }),
    ]);
    assert!(known.effect("glow").is_ok());
    let fault = known.effect("half done").unwrap_err();
    assert!(
        fault.message.contains("doesn't load (half done:1: expected ')')"),
        "{}",
        fault.message
    );
    assert!(
        !known.effects.iter().any(|e| e == "half done"),
        "a file that never loaded isn't an effect to offer"
    );
    assert!(known.effect("nope").unwrap_err().message.contains("there's no effect nope"));
}

/// A per-frame Luau effect (the kind `effect_library.create_effect_file`
/// makes) plays in the picture and the check once the effect library is
/// laid over the offline stage, as the engine lays it; before, the offline
/// evaluation knew the show's recipes alone and the effect did nothing.
#[test]
fn a_per_frame_library_effect_plays_in_the_picture_once_the_library_is_laid() {
    const HALVES: &str = r#"return {
	family = "intensity", about = "stage right on the first half of each bar, stage left on the second — a test",
	kind = "continuous", weight = "light", tags = { "test" },
	frame = function(ctx, f, p)
		local right = (f.side or 0) < 0
		local first = ctx.bar_phase < 0.5
		return { Dimmer = { rel = ((right == first) and 0 or -1) } }
	end,
}"#;
    let library = || {
        let mut library = light_effect_library::Library::shipped();
        assert!(library.load_all([("test halves.luau", HALVES)]).is_empty(), "it loads");
        library
    };
    let levels = |lens: &Lens, beat: f64| -> Vec<f64> {
        let picture = lens
            .call("lighting.picture", json!({ "bar": 15, "beat": beat, "width": 64, "height": 64 }))
            .unwrap();
        picture["fixtures"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| f["name"].as_str().unwrap_or_default().starts_with("Par"))
            .map(|f| f["level"].as_f64().unwrap())
            .collect()
    };
    let (surface, bare) = song();
    let show = bare
        .call(
            "lighting.start_show",
            json!({ "lanes": [{ "name": "Look", "target": { "group": "Pars" } }, { "name": "FX", "target": { "group": "Pars" } }] }),
        )
        .unwrap();
    bare.call(
        "lighting.place",
        json!({ "item": show["item"], "lane": 1, "at": { "section": "Chorus" }, "look": { "colour": "Red", "level": 1.0 } }),
    )
    .unwrap();
    // Not in the show and no library answering: refused, naming what there is.
    assert!(bare.call("lighting.place", json!({ "item": show["item"], "lane": 2, "at": { "section": "Chorus" }, "effect": { "effect": "test halves", "bars": 1 }, "priority": 3 })).is_err());

    let laid = Lens::new(surface).with_effects(Arc::new(move || Some(library())));
    laid.call("lighting.place", json!({ "item": show["item"], "lane": 2, "at": { "section": "Chorus" }, "effect": { "effect": "test halves", "bars": 1 }, "priority": 3 })).expect("the library's effect is placed");
    let (first, second) = (levels(&laid, 1.5), levels(&laid, 3.5));
    assert!(
        first.iter().any(|l| *l > 0.8) && first.iter().any(|l| *l < 0.2),
        "half the pars lit on beat 1: {first:?}"
    );
    assert_ne!(first, second, "the other half on beat 3");
    let unlaid = levels(&bare, 1.5);
    assert!(
        unlaid.iter().all(|l| *l > 0.8),
        "without the library the effect does nothing: {unlaid:?}"
    );
}
