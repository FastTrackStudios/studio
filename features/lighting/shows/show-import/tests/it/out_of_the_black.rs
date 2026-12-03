//! Out of the Black, imported from old Studio's files.

use std::io::Read as _;

use show_import::{AudioPlan, Imported, Sources, import};


fn data() -> std::path::PathBuf {
    lighting_data::root().join("data")
}

pub fn imported() -> Imported {
    let mut song = String::new();
    flate2::read::ZlibDecoder::new(std::fs::read(data().join("songs/jt-recital/out-of-the-black.json.zz")).unwrap().as_slice())
        .read_to_string(&mut song)
        .unwrap();
    let plan: AudioPlan = serde_json::from_str(&std::fs::read_to_string(data().join("songs/jt-recital/out-of-the-black.audio.json")).unwrap()).unwrap();
    let set = std::fs::read_to_string(data().join("library/jt-recital.json")).unwrap();
    let mut fixtures = light_fixture::Library::load_dir(data().join("fixtures"));
    fixtures.load_aliases(data().join("gdtf/aliases.json"));
    import(&Sources {
        song: &song,
        plan: &plan,
        set_library: Some(&set),
        venue: &data().join("venues/room138-cbu"),
        profile: &data().join("profiles/ignition.ig-profile"),
        fixtures: &fixtures,
    })
    .unwrap()
}

#[test]
fn every_cue_effect_and_hit_comes_across_or_is_listed() {
    let imported = imported();
    let c = imported.translation.counts;
    println!("{c:#?}");
    for n in &imported.translation.not_carried {
        println!("not carried: {}: {}", n.what, n.why);
    }
    assert_eq!((c.cues, c.hits, c.sections), (39, 1095, 21));
    assert_eq!(c.effects, 62);
    assert_eq!(c.effects_carried, c.effects);
    assert_eq!(c.looks_carried, c.looks);
    assert_eq!(c.hits_carried, c.hits);
    assert_eq!(c.recipes_carried, c.recipes);
    assert_eq!(c.cues_carried, c.cues);
    // Left out: the drum markers, one look's place over what its cue
    // tracks, and the cues' fades (old Studio's timeline never ran them:
    // each cue landed at once, so a clip that crossfaded would play what
    // the show never did).
    assert_eq!(imported.translation.faded.len(), 10, "{:?}", imported.translation.faded);
    let left: Vec<&str> = imported.translation.not_carried.iter().map(|n| n.what.as_str()).collect();
    assert_eq!(
        left,
        [
            "cue \"· Hook (2) lift blackout\": its look over what it tracks",
            "882 drum markers (kick, snare, crash, tom, stop)"
        ]
    );
}

#[test]
fn the_project_round_trips_through_its_session_text() {
    let imported = imported();
    let text = session_text::to_text(&imported.project);
    println!("{} bytes of session text", text.len());
    let back = session_text::from_text(&text).unwrap();
    assert_eq!(back.items, imported.project.items);
    assert_eq!(back.tempo, imported.project.tempo);
    assert_eq!(back.show, imported.project.show);
    assert_eq!(back.patch, imported.project.patch);
    assert_eq!(back.marks, imported.project.marks);
}

/// What the engine does on open: the session text's actions, executed into
/// its document (loro-project), read back as the project.
#[test]
fn the_project_round_trips_through_the_engines_document() {
    let imported = imported();
    let text = session_text::to_text(&imported.project);
    let actions = session_text::import(&text, &project::ProjectState::default()).unwrap();
    let mut document = loro_project::LoroProject::new(1);
    document.execute_all(&actions).unwrap();
    let back = document.state();
    assert_eq!(back.tempo, imported.project.tempo);
    assert_eq!(back.patch, imported.project.patch);
    assert_eq!(back.fixtures, imported.project.fixtures);
    assert_eq!(back.show, imported.project.show);
    assert_eq!(back.items, imported.project.items);
}
