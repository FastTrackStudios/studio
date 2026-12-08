//! Out of the Black, imported from old Studio's files.

use std::io::Read as _;

use show_import::{AudioPlan, Imported, Sources, import};

fn data() -> std::path::PathBuf {
    lighting_data::root().join("data")
}

pub fn imported() -> Imported {
    let mut song = String::new();
    flate2::read::ZlibDecoder::new(
        std::fs::read(data().join("songs/jt-recital/out-of-the-black.json.zz"))
            .unwrap()
            .as_slice(),
    )
    .read_to_string(&mut song)
    .unwrap();
    let plan: AudioPlan =
        serde_json::from_str(&std::fs::read_to_string(data().join("songs/jt-recital/out-of-the-black.audio.json")).unwrap()).unwrap();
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
    // The recital show (voyager f2941105), generated from the stems.
    assert_eq!((c.cues, c.hits, c.sections), (65, 1197, 21));
    assert_eq!(c.effects, 54);
    assert_eq!(c.effects_carried, c.effects);
    assert_eq!(c.looks_carried, c.looks);
    assert_eq!(c.hits_carried, c.hits);
    assert_eq!(c.recipes_carried, c.recipes);
    assert_eq!(c.cues_carried, c.cues);
    // Carried as written: each cue's fade is its clips' fade in. The two
    // `safe` and two `reset` cues at the end are pairs at one place, a take
    // each.
    println!("faded: {:?}", imported.translation.faded);
    assert_eq!(imported.translation.faded.len(), FADED, "{:?}", imported.translation.faded);
    // Left out: the cues' per-class
    // fade timing (a clip crossfades every attribute over one time), and
    // one cue whose steps follow its effects on the movers.
    let left: Vec<&str> = imported.translation.not_carried.iter().map(|n| n.what.as_str()).collect();
    let per_class = left.iter().filter(|w| w.contains("per-class timing")).count();
    assert_eq!(per_class, 7, "{left:?}");
    assert!(
        left.contains(&"cue \"· riser\": the order of Movers's steps and effects"),
        "{left:?}"
    );
    assert_eq!(left.len(), 8, "{left:?}");
    // The band's notes are the session's markers; the drums' onsets are
    // hit items in the Ignition folder, never markers (#1149), each at its
    // bar and beat, its strength its velocity.
    let markers = imported.project.marks.markers();
    assert_eq!(markers.len(), 5, "the band's stops: {markers:?}");
    let hits = drum_hits::item_onsets(imported.project.items.all(), &imported.tempo);
    assert_eq!(hits.len(), 877);
    assert_eq!(hits.iter().filter(|(_, kind, _)| kind == "kick").count(), 509);
    assert!(
        hits.iter()
            .any(|(_, kind, strength)| kind == "snare" && (*strength - 67.0 / 127.0).abs() < 1e-6),
        "a strength under full (53%), its velocity 67"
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

/// The takes of the recital show with a fade.
const FADED: usize = 9;

/// The show's colours, colour pool and beams come across as typed
/// palettes (#868): the whites with their colour temperature, the focus
/// points, the beam presets; and what the cue engine reads of the show
/// (its named colours, its pool's colours, splits and focus points, its
/// beams) is what it read from the library before they moved, name for
/// name.
#[test]
fn the_shows_palettes_are_typed_and_play_as_the_library_did() {
    use light_show::contract::{beams_from_contract, lay_palettes, library_from_contract, library_to_contract};
    let imported = imported();
    let show = &imported.project.show;
    let kinds = |kind: palette::PaletteKind| show.palettes.palettes.iter().filter(|p| p.kind() == kind).count();
    assert!(
        kinds(palette::PaletteKind::Colour) > 10,
        "the colours: {:?}",
        show.palettes.palettes.iter().map(|p| &p.name).collect::<Vec<_>>()
    );
    assert!(kinds(palette::PaletteKind::Beam) > 0, "the beam presets");
    assert!(
        show.palettes
            .palettes
            .iter()
            .any(|p| matches!(&p.body, palette::Body::Colour(c) if matches!(c.intent, Some(palette::Intent::Cct { .. })))),
        "a white keeps its colour temperature"
    );

    // The library as the import made it before its palettes moved.
    let mut before = library_to_contract(&imported.stage.profile, Some(&imported.stage.palettes));
    before.beams = imported
        .stage
        .beams
        .iter()
        .map(|(name, beam)| (name.clone(), show::Json(serde_json::to_string(beam).unwrap())))
        .collect();
    // The cue engine's reading of a library with typed palettes over it,
    // each pool by name, each entry as JSON.
    let read = |library: &show::Library, typed: &palette::Palettes| {
        let (mut profile, mut pool) = library_from_contract(library).unwrap();
        let mut beams = beams_from_contract(library).unwrap();
        lay_palettes(typed, &mut profile, &mut pool, &mut beams);
        let named = |items: Vec<(String, String)>| items.into_iter().collect::<std::collections::BTreeMap<_, _>>();
        (
            named(
                profile
                    .colors
                    .iter()
                    .map(|c| (c.name.clone(), serde_json::to_string(c).unwrap()))
                    .collect(),
            ),
            named(
                pool.colors
                    .iter()
                    .map(|c| (c.name.clone(), serde_json::to_string(c).unwrap()))
                    .collect(),
            ),
            named(
                pool.splits
                    .iter()
                    .map(|s| (s.name.clone(), serde_json::to_string(s).unwrap()))
                    .collect(),
            ),
            named(
                pool.focus
                    .iter()
                    .map(|f| (f.name.clone(), serde_json::to_string(f).unwrap()))
                    .collect(),
            ),
            named(
                beams
                    .iter()
                    .map(|(name, beam)| (name.clone(), serde_json::to_string(beam).unwrap()))
                    .collect(),
            ),
        )
    };
    let was = read(&before, &palette::Palettes::default());
    let now = read(&show.library, &show.palettes);
    assert_eq!(now.1, was.1, "the pool's colours");
    assert_eq!(now.2, was.2, "the splits");
    assert_eq!(now.3, was.3, "the focus points");
    assert_eq!(now.4, was.4, "the beams");
    for (name, colour) in &was.0 {
        assert_eq!(now.0.get(name), Some(colour), "named colour {name}");
    }
}

/// Where its drums hit, read from the session's hit items (#1149): every
/// onset in a section with its bar and beat, the kinds as the old show
/// had them, the band's notes apart (its markers).
#[test]
fn its_drum_hits_read_per_section_from_the_sessions_hit_items() {
    let imported = imported();
    let hits = drum_hits::hits_with(&imported.project.marks, imported.project.items.all(), &imported.tempo);
    assert_eq!(
        (
            hits.counts.get("kick"),
            hits.counts.get("snare"),
            hits.counts.get("crash"),
            hits.counts.get("tom")
        ),
        (Some(&509), Some(&285), Some(&42), Some(&41))
    );
    assert_eq!(hits.sections.len(), 21);
    let placed: usize = hits.sections.iter().map(|s| s.onsets.len()).sum();
    assert_eq!(placed + hits.outside.len(), 877);
    assert!(hits.outside.is_empty(), "{:?}", &hits.outside[..hits.outside.len().min(4)]);
    assert_eq!(hits.notes.len(), 5, "{:?}", hits.notes);
    let first = &hits.sections[1].onsets[0];
    assert_eq!(
        (first.kind.as_str(), first.bar, first.beat),
        ("kick", 3, 1.0),
        "the song's first kick, bar 3 beat 1 as the old show has it"
    );
}
