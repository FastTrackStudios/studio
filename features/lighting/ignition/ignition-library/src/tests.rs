use std::collections::BTreeSet;

use super::layers::{self, Inventory, Origin};
use super::{FILES, Library, Resolved, resolve};

#[test]
fn every_library_file_is_listed() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("library");
    let mut on_disk = Vec::new();
    for folder in ["", "looks", "presets", "venues", "plans", "cues"] {
        for entry in std::fs::read_dir(root.join(folder)).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".json") && name != "factory-inventory.json" {
                on_disk.push(if folder.is_empty() { name } else { format!("{folder}/{name}") });
            }
        }
    }
    on_disk.sort();
    let listed: Vec<String> = FILES.iter().map(|(p, _)| (*p).to_owned()).collect();
    assert_eq!(listed, on_disk);
}

#[test]
fn the_factory_library_reads() {
    let library = Library::factory().unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!library.version().is_empty());
    assert!(library.looks.len() >= 15, "{} looks", library.looks.len());
}

#[test]
fn a_user_file_of_the_same_id_replaces_the_factory_one() {
    let user = r#"{"name":"Mine","kind":"generic","about":"mine","slots":{"back":"Red","accent":"Red","front":"Red","hit":"Red"}}"#;
    let library = Library::read(FILES.iter().copied().chain([("presets/night.json", user)])).unwrap_or_default();
    assert_eq!(library.presets["night"].name, "Mine");
}

#[test]
fn a_typo_in_a_field_is_refused_not_ignored() {
    let bad = r#"{"name":"x","kind":"generic","about":"x","slot":{}}"#;
    let errors = Library::read([("presets/x.json", bad)]).err().unwrap_or_default();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].message.contains("slot"), "{}", errors[0]);
}

#[test]
fn fingerprints_are_stable() {
    assert_eq!(layers::fingerprint(""), "cbf29ce484222325");
    assert_eq!(layers::fingerprint("a"), "af63dc4c8601ec8c");
}

#[test]
fn item_ids_name_the_kind() {
    assert_eq!(layers::item_id("looks/cinematic-hang.json").as_deref(), Some("look/cinematic-hang"));
    assert_eq!(layers::item_id("soft-bump.luau").as_deref(), Some("effect/soft bump"));
    assert_eq!(layers::item_id("_prelude.luau"), None);
    assert_eq!(layers::item_id("library.json"), None);
}

#[test]
fn an_update_says_what_was_added_changed_and_removed() {
    let seen = Inventory::of("1", [("looks/a.json", "1"), ("looks/b.json", "1"), ("looks/c.json", "1")]);
    let now = Inventory::of("2", [("looks/a.json", "1"), ("looks/b.json", "2"), ("looks/d.json", "1")]);
    let update = layers::update(&seen, &now);
    assert_eq!((update.from.as_str(), update.to.as_str()), ("1", "2"));
    assert_eq!(update.added, ["look/d"]);
    assert_eq!(update.changed, ["look/b"]);
    assert_eq!(update.removed, ["look/c"]);
    assert!(layers::update(&now, &now).is_empty());
}

#[test]
fn origin_tells_factory_user_override_and_stale_override() {
    assert_eq!(layers::origin(Some("f1"), false, None), Origin::Factory);
    assert_eq!(layers::origin(None, true, None), Origin::User);
    assert_eq!(layers::origin(Some("f1"), true, Some("f1")), Origin::Override);
    assert_eq!(layers::origin(Some("f2"), true, Some("f1")), Origin::OverrideStale);
    assert_eq!(layers::origin(Some("f2"), true, None), Origin::Override);
}

#[test]
fn a_reference_an_update_removed_is_a_finding_not_a_crash() {
    let was = Inventory::of("1", [("looks/gone.json", "x"), ("looks/here.json", "x")]);
    let now = Inventory::of("2", [("looks/here.json", "x")]);
    let answers = layers::layered(&now, &BTreeSet::from(["look/mine".to_owned()]));
    let refs = [
        ("look/gone".to_owned(), "plan/p: Verse".to_owned()),
        ("look/never".to_owned(), "plan/p: Chorus".to_owned()),
        ("look/here".to_owned(), "plan/p: Bridge".to_owned()),
        ("look/mine".to_owned(), "plan/p: Outro".to_owned()),
    ];
    let findings = layers::unanswered(&refs, &answers, &was);
    let whys: Vec<(&str, &str)> = findings.iter().map(|f| (f.item.as_str(), f.why.as_str())).collect();
    assert_eq!(whys, [("look/gone", "removed"), ("look/never", "unknown")]);
}

#[test]
fn a_role_a_venue_lacks_plays_as_its_fallback() {
    let library = Library::factory().unwrap_or_default();
    let club = &library.venues["club-rig"];
    assert_eq!(resolve(&library, club, "key"), Resolved::Groups(vec!["Front Pars".to_owned()]));
    assert_eq!(resolve(&library, club, "towers"), Resolved::Fallback { via: "back".to_owned(), groups: vec!["Back Truss".to_owned()] });
    assert!(matches!(resolve(&library, club, "floor"), Resolved::Fallback { .. }));
    let room = &library.venues["room138-mobile-rig"];
    assert_eq!(resolve(&library, room, "house"), Resolved::Unmapped);
    assert!(matches!(resolve(&library, room, "blinders"), Resolved::Fallback { .. }));
}

/// docs/ignition/examples.md (d): the same show on two venues.
#[test]
fn the_two_venue_example_resolves_as_the_guide_says() {
    let library = Library::factory().unwrap_or_default();
    let (room, club) = (&library.venues["room138-mobile-rig"], &library.venues["club-rig"]);
    let via = |venue, role| match resolve(&library, venue, role) {
        Resolved::Groups(g) => format!("= {}", g.join(", ")),
        Resolved::Fallback { via, groups } => format!("{via}: {}", groups.join(", ")),
        Resolved::Unmapped => "unmapped".to_owned(),
    };
    assert_eq!(via(room, "towers"), "= Tower Lamps");
    assert_eq!(via(club, "towers"), "back: Back Truss");
    assert_eq!(via(club, "bars"), "back: Back Truss");
    assert_eq!(via(club, "floor"), "key: Front Pars");
    assert_eq!(via(room, "beams"), "movers: Movers");
    assert_eq!(via(room, "blinders"), "wash: Tree Colour");
    assert_eq!(via(room, "strobe"), "wash: Tree Colour");
    assert_eq!(via(club, "strobe"), "= Strobe");
    assert_eq!(via(room, "house"), "unmapped");
}

/// docs/ignition/concepts.md, "Energy": the energy fader is also the
/// intensity (below a look's first step it fades to dark), so no look has
/// a dark step of its own. Black Out, Blue Out and Walk-in are holds.
#[test]
fn no_look_has_a_black_or_off_energy_step() {
    let library = Library::factory().unwrap_or_default();
    let dark_names = ["black", "blackout", "black out", "off", "dark", "out"];
    let mut bad: Vec<String> = Vec::new();
    for (id, look) in library.looks.iter().filter(|(_, look)| look.kind == "look") {
        for step in &look.steps {
            if step.levels.values().all(|level| *level <= 0.0) {
                bad.push(format!("{id}: step {:?} lights nothing", step.name));
            }
            if dark_names.contains(&step.name.trim().to_lowercase().as_str()) {
                bad.push(format!("{id}: step {:?} is named as dark", step.name));
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn every_energy_look_fades_in_from_dark() {
    // The energy fader is also the intensity: 0 is dark and nudging up
    // fades the first step in, so no look's first step sits at 0 (the
    // holds stand still and have no fade).
    let library = Library::factory().unwrap_or_else(|e| panic!("{e:?}"));
    for (id, look) in &library.looks {
        if look.kind != "look" {
            continue;
        }
        let first = look.steps.first().map_or(0.0, |s| s.at);
        assert!(first >= 0.15, "{id}: first step at {first}, so it has no fade from dark");
    }
}

#[test]
fn talking_is_an_overlay_not_a_focus() {
    // docs/ignition/concepts.md, "Talking": its own toggle, laid over
    // whatever plays at its own level; no look offers it as a focus.
    let library = Library::factory().unwrap_or_else(|e| panic!("{e:?}"));
    let talking = &library.looks["house-talking"];
    assert_eq!((talking.kind.as_str(), talking.level), ("overlay", Some(1.0)));
    assert!(talking.steps.iter().all(|s| s.at == 0.0), "the energy fader doesn't fade it");
    for (id, look) in &library.looks {
        assert!(!look.focus.contains_key("talking") && look.focus.get("default").is_none_or(|d| d != "talking"), "{id} offers talking as a focus");
    }
}

#[test]
fn an_older_look_with_a_talking_focus_still_reads() {
    let mut old: serde_json::Value = serde_json::from_str(FILES.iter().find(|(p, _)| *p == "looks/groove-drive.json").map_or("{}", |(_, t)| *t)).unwrap_or_default();
    old["focus"]["talking"] = "house and audience up".into();
    old["focus"]["default"] = "talking".into();
    let text = old.to_string();
    let library = Library::read([("looks/mine.json", text.as_str())]).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(library.looks["mine"].focus["default"], "talking");
}
