//! A session paired with a venue (#1149, the owner: "pair any session with
//! any venue with minimal adjustments"; features/lighting/WIRING.md): a
//! recital show's session holds the show and the link, the venue the rig.
//! A session that copied Room 138 in is migrated (its copy dropped, its
//! differences said); it plays on Room 138 and on Riverside, the check's
//! `unmapped` exactly what Riverside lacks; Room 138's Audience Back moved
//! moves the movers with no edit to the session; its saved text holds no
//! coordinate and no address.

use std::sync::Arc;

use crate::pairing;
use project::ProjectState;
use show_cook::Stage;
use show_cook::live_items::{ItemLights, PlayingItems};
use time::SampleRate;

use crate::tests::pilot::{column, pressing, room};

const DESK: (item::ItemId, track::TrackId) = (item::ItemId(u64::MAX), track::TrackId(u64::MAX));

/// The recital pilot's song: Room 138 copied in as an older import did, a
/// desk from its rig, and a look pressed (the movers gold at Audience Back,
/// the wall bars blue, the towers' lamps red at the towers' level).
fn song() -> (ProjectState, item::Item) {
    let room = room();
    let look = pressing(&[
        (column(&room, "Movers position"), "Audience Back", 1.0),
        (column(&room, "Movers colour"), "Gold", 1.0),
        (column(&room, "Movers level"), "Full", 1.0),
        (column(&room, "Wall Bars colour"), "Blue", 1.0),
        (column(&room, "Wall Bars level"), "Full", 1.0),
        (column(&room, "Tower Lamps colour"), "Red", 1.0),
        (column(&room, "Towers level"), "Full", 1.0),
    ]);
    let song = room
        .apply_all(&[
            project::ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(1), "Lights"),
            }),
            project::ProjectAction::Item(item::ItemAction::AddItem { item: look.clone() }),
        ])
        .unwrap();
    (song, look)
}

/// `project` migrated to its venue (`venue`): the steps applied.
fn migrated(project: &ProjectState, venue: &str) -> (ProjectState, pairing::Migration) {
    let migration = pairing::migration(project, venue).unwrap();
    (project.apply_all(&migration.actions).unwrap(), migration)
}

/// Universe 1's bytes at 2 s with the session's lighting items playing, on
/// its paired venue's rig.
fn bytes(project: &ProjectState) -> Vec<u8> {
    let rig = pairing::rig(project);
    let tempo = tempo_map::TempoMap::constant(120.0, tempo_map::TimeSignature::COMMON);
    let items: Vec<item::Item> = project
        .items
        .all()
        .iter()
        .filter(|i| i.kind == lighting_item::KIND)
        .cloned()
        .collect();
    let played = desk_items::played(&items, &rig.show.desk, &playback::Live::default(), &rig.show.palettes, &tempo, DESK);
    let stage = Arc::new(Stage::from_project(&rig.patch, &rig.fixtures, &rig.show));
    let mut lights = ItemLights::build(&PlayingItems {
        stage,
        lists: &show_cook::items::Lists::default(),
        items: &played,
        tempo: &tempo,
        rate: SampleRate::constant(48_000),
        hz: 40,
        hand: None,
    });
    let mut frame = Vec::new();
    for k in 0..=80 {
        frame = lights
            .evaluate_at(k, time::Seconds(k as f64 / 40.0), 0.0)
            .universe(1)
            .map(|u| u.to_vec())
            .unwrap_or_default();
    }
    frame
}

/// Each mover's pan and tilt bytes (coarse) on `project`'s paired rig.
fn mover_aims(project: &ProjectState) -> Vec<(u8, u8)> {
    let rig = pairing::rig(project);
    let b = bytes(project);
    let movers = &rig.patch.groups().iter().find(|g| g.name == "Movers").unwrap().chans;
    movers
        .iter()
        .map(|chan| {
            let patched = rig.patch.get(*chan).unwrap();
            let map = &rig
                .fixtures
                .get(&patched.fixture.fixture_type)
                .unwrap()
                .modes
                .get(&patched.fixture.mode)
                .unwrap()
                .channels;
            let at = |attr| usize::from(patched.addresses[0].start_channel) - 1 + usize::from(map.offset_of(&attr).unwrap());
            (b[at(fixture::Attribute::Pan)], b[at(fixture::Attribute::Tilt)])
        })
        .collect()
}

/// An older import's copy of Room 138, opened: paired by the copy's own
/// venue name, the copy dropped (patch, fixture types, the venue's focus
/// points and beam presets), each difference from the venue said, and the
/// show playing as it did on the venue's rig.
#[test]
fn a_session_that_copied_a_venue_in_is_paired_and_its_copy_dropped() {
    let (song, _) = song();
    assert!(pairing::holds_a_venue(&song) && song.show.venue.is_empty());
    assert_eq!(
        pairing::venue_of(&song).as_deref(),
        Some("room138-cbu"),
        "the copy's own venue name"
    );
    let before = bytes(&song);
    // The copy differs from the venue: one fixture moved on the wire.
    let moved = song.patch.fixtures().next().unwrap().clone();
    let mut shifted = moved.clone();
    shifted.addresses[0].start_channel += 400;
    let differing = song
        .apply(&project::ProjectAction::Patch(patch::PatchAction::SetAddresses {
            chan: moved.fixture.chan,
            addresses: shifted.addresses.clone(),
            force: true,
        }))
        .unwrap();
    let (paired, migration) = migrated(&differing, "room138-cbu");
    assert!(
        migration
            .differences
            .iter()
            .any(|d| d.contains(&format!("fixture {}", moved.fixture.chan)) && d.contains("patched")),
        "{:#?}",
        migration.differences
    );
    assert_eq!(paired.show.venue, "room138-cbu");
    assert!(!pairing::holds_a_venue(&paired), "nothing of the venue kept");
    assert!(paired.patch.fixtures().next().is_none() && paired.fixtures.types().next().is_none());
    assert!(!paired.show.palettes.palettes.iter().any(pairing::venue_owned));
    assert!(
        migration.dropped["fixtures"] > 0 && migration.dropped["palettes"] > 0,
        "{:?}",
        migration.dropped
    );
    // The desk, the schemes, the items and the colours stay the session's.
    assert_eq!(paired.show.desk, song.show.desk);
    assert_eq!(paired.items, song.items);
    // And it plays as it did, now on the venue's rig.
    assert_eq!(bytes(&paired), before, "the same bytes on the venue's rig");
    // Migrated again: nothing to do.
    assert!(pairing::migration(&paired, "room138-cbu").unwrap().actions.is_empty());
}

/// A paired session's saved text holds no coordinate and no DMX address:
/// no fixture, no place, no focus point, no position palette in metres.
#[test]
fn a_paired_sessions_text_holds_no_coordinate_and_no_address() {
    let (song, _) = song();
    let copied = session_text::to_text(&song);
    assert!(
        copied.contains("start_channel") && copied.contains("focus_point"),
        "the copy did hold them (the test sees them)"
    );
    let (paired, _) = migrated(&song, "room138-cbu");
    let text = session_text::to_text(&paired);
    for word in [
        "start_channel",
        "universe",
        "address",
        "placement",
        "orientation",
        "focus_point",
        "\"x\"",
        " x ",
    ] {
        assert!(!text.contains(word), "the saved text holds {word:?}");
    }
    // The rig's sections are there, empty.
    for empty in [
        "fixture-types ()",
        "patch {}",
        "fixtures ()",
        "fixture-groups ()",
        "focus-points ()",
    ] {
        assert!(text.lines().any(|line| line == empty), "{empty:?} isn't empty");
    }
    assert!(text.contains("room138-cbu"), "the link");
    // And it reads back as the same session.
    let back = session_text::from_text(&text).unwrap();
    assert_eq!(back.show.venue, "room138-cbu");
    assert_eq!(bytes(&back), bytes(&paired));
}

/// One show, two venues: on Room 138 and then on Riverside (the link set,
/// nothing else edited) it plays, and the check's `unmapped` is exactly the
/// names it uses that Riverside lacks: each group it names that Riverside
/// has neither as a group nor as a role (a group it binds as a role plays
/// as that role), each position it lacks.
#[test]
fn one_show_plays_on_two_venues_and_says_what_doesnt_map() {
    let (song, _) = song();
    let (paired, _) = migrated(&song, "room138-cbu");
    assert!(
        pairing::rig(&paired).unmapped.is_empty(),
        "on its own venue everything maps: {:#?}",
        pairing::rig(&paired).unmapped
    );
    assert!(bytes(&paired).iter().any(|b| *b > 0));
    let elsewhere = paired
        .apply(&project::ProjectAction::Show(show::ShowAction::SetShowVenue {
            venue: "riverside".into(),
        }))
        .unwrap();
    let rig = pairing::rig(&elsewhere);
    assert!(rig.venue.is_some(), "Riverside reads: {:?}", rig.error);
    // Riverside's own groups, roles and focus points, read from its files.
    let dir = lighting_data::root().join("data/venues/riverside");
    let groups: Vec<String> = serde_json::from_str::<serde_json::Value>(&std::fs::read_to_string(dir.join("groups.json")).unwrap())
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["label"].as_str().unwrap().to_string())
        .collect();
    let profile: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("profile.json")).unwrap()).unwrap();
    let roles: Vec<String> = profile["groups"].as_object().unwrap().keys().cloned().collect();
    // Every group the show names.
    let mut named: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut add = |target: &palette::Target| {
        fn walk(target: &palette::Target, out: &mut std::collections::BTreeSet<String>) {
            match target {
                palette::Target::Group(name) => {
                    out.insert(name.clone());
                }
                palette::Target::Union(all) => all.iter().for_each(|t| walk(t, out)),
                _ => {}
            }
        }
        walk(target, &mut named);
    };
    elsewhere
        .show
        .desk
        .columns
        .iter()
        .filter_map(|c| c.target.as_ref())
        .for_each(&mut add);
    // A role Riverside leaves unbound plays as its fallback (the profile's
    // chains), so it isn't dark either.
    let falls_back = |n: &String| n == "Towers" && roles.iter().any(|r| r == "Back");
    let want: std::collections::BTreeSet<String> = named
        .iter()
        .filter(|n| !groups.contains(n) && !roles.contains(n) && !falls_back(n))
        .cloned()
        .collect();
    let by_role: std::collections::BTreeSet<String> = named
        .iter()
        .filter(|n| !groups.contains(n) && (roles.contains(n) || falls_back(n)))
        .cloned()
        .collect();
    let unmapped: std::collections::BTreeSet<String> = rig
        .unmapped
        .iter()
        .filter(|u| u.kind == "group" && u.fallback.is_none())
        .map(|u| u.name.clone())
        .collect();
    let fell_back: std::collections::BTreeSet<String> = rig
        .unmapped
        .iter()
        .filter(|u| u.kind == "group" && u.fallback.is_some())
        .map(|u| u.name.clone())
        .collect();
    assert_eq!(unmapped, want, "exactly the groups Riverside lacks");
    assert_eq!(fell_back, by_role, "a group Riverside binds as a role plays as it");
    assert!(want.contains("Wall Bars"), "{want:?}");
    // Towers: a profile role Riverside leaves unbound, played as its
    // fallback (Back), never dark.
    let towers = rig.unmapped.iter().find(|u| u.kind == "group" && u.name == "Towers");
    assert_eq!(
        towers.and_then(|u| u.fallback.as_deref()),
        Some("role Back (for Towers)"),
        "{:#?}",
        rig.unmapped
    );
    assert!(!rig.unmapped.iter().any(|u| u.name == "Movers"), "Riverside has movers");
    // The desk names groups, never channel numbers (the towers' lamps by
    // the group holding them): nothing unmapped by number.
    assert!(!rig.unmapped.iter().any(|u| u.kind == "fixtures"), "{:#?}", rig.unmapped);
    // Every unmapped name says what uses it.
    assert!(rig.unmapped.iter().all(|u| !u.used_by.is_empty()));
    // It plays there: the movers (Riverside's own) are lit at Audience Back.
    assert!(bytes(&elsewhere).iter().any(|b| *b > 0), "lit on Riverside");
    assert_ne!(mover_aims(&elsewhere), Vec::<(u8, u8)>::new());
}

/// Room 138's Audience Back moved in the venue (a copy of its folder, the
/// session paired by its path) moves the movers' aim: the session isn't
/// edited, the venue is read again when its files change.
#[test]
fn moving_the_venues_audience_back_moves_the_movers_with_no_session_edit() {
    let dir = std::env::temp_dir().join(format!("room138-pairing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let source = lighting_data::root().join("data/venues/room138-cbu");
    for entry in std::fs::read_dir(&source).unwrap().flatten().filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let (song, _) = song();
    let (paired, _) = migrated(&song, dir.to_str().unwrap());
    let before = mover_aims(&paired);
    // Audience Back moved 3 m to house left in the venue's palettes.
    let palettes = dir.join("palettes.json");
    let mut venue: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&palettes).unwrap()).unwrap();
    let back = venue["focus"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|p| p["name"] == "Audience Back")
        .unwrap();
    back["target"]["x"] = serde_json::json!(3.0);
    std::fs::write(&palettes, serde_json::to_string_pretty(&venue).unwrap()).unwrap();
    let after = mover_aims(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    assert_ne!(before, after, "the movers follow the venue's Audience Back");
    assert!(
        before.iter().zip(&after).all(|(b, a)| b.0 != a.0),
        "every mover's pan moved: {before:?} -> {after:?}"
    );
}

/// `project` with a beam column on the movers (the pilot's desk had no beam
/// palettes to make one from), and its id.
fn with_beam_column(project: &ProjectState) -> (ProjectState, playback::ColumnId) {
    let id = playback::ColumnId(project.show.desk.columns.iter().map(|c| c.id.0).max().unwrap_or(0) + 1);
    let column = playback::Column::new(
        id,
        "Movers beam",
        Some(palette::Target::Group("Movers".into())),
        playback::Family::Beam,
    );
    let index = project.show.desk.columns.len();
    (
        project
            .apply(&project::ProjectAction::Desk(playback::DeskAction::AddColumn { column, index }))
            .unwrap(),
        id,
    )
}

/// Out of the Black, imported with Room 138 copied in, migrated: the movers
/// (their gobo wheel, the raw beam palettes its scenes press: `raw:
/// GoboWheel 0 1%` and the rest, now Room 138's own `beams.json`) and every
/// other byte play the same before and after, frame for frame through the
/// song; nothing it uses was dropped, nothing is unmapped.
#[test]
fn out_of_the_black_migrated_plays_its_movers_beams_as_before() {
    let imported = crate::tests::out_of_the_black::imported();
    let copied = imported.project.clone();
    assert!(
        copied.show.palettes.palettes.iter().any(|p| p.name == "raw: GoboWheel 0 1%"),
        "the copy holds the raw beams"
    );
    let (paired, migration) = migrated(&copied, "room138-cbu");
    assert!(
        migration.kept.is_empty(),
        "the venue holds every one it uses: {:#?}",
        migration.kept
    );
    assert!(pairing::rig(&paired).unmapped.is_empty(), "{:#?}", pairing::rig(&paired).unmapped);
    let play = |project: &ProjectState| {
        let rig = pairing::rig(project);
        let stage = Arc::new(Stage::from_project(&rig.patch, &rig.fixtures, &rig.show));
        let items: Vec<item::Item> = project.items.all().to_vec();
        ItemLights::build(&PlayingItems {
            stage,
            lists: &show_cook::items::Lists::default(),
            items: &items,
            tempo: &imported.tempo,
            rate: SampleRate::constant(48_000),
            hz: 40,
            hand: None,
        })
    };
    let (mut before, mut after) = (play(&copied), play(&paired));
    let rig = pairing::rig(&paired);
    let movers = &rig.patch.groups().iter().find(|g| g.name == "Movers").unwrap().chans;
    let gobo_at: Vec<usize> = movers
        .iter()
        .map(|chan| {
            let patched = rig.patch.get(*chan).unwrap();
            let map = &rig
                .fixtures
                .get(&patched.fixture.fixture_type)
                .unwrap()
                .modes
                .get(&patched.fixture.mode)
                .unwrap()
                .channels;
            usize::from(patched.addresses[0].start_channel) - 1
                + usize::from(map.offset_of(&fixture::Attribute::GoboWheel { slot: 0 }).unwrap())
        })
        .collect();
    let length = imported.project.items.all().iter().map(item::Item::end).fold(0.0, f64::max);
    let frames = (length * 40.0) as u64;
    let mut gobo_lit = 0;
    for k in 0..frames {
        let at = time::Seconds(k as f64 / 40.0);
        let a = before.evaluate_at(k, at, 0.0).universe(1).map(|u| u.to_vec()).unwrap_or_default();
        let b = after.evaluate_at(k, at, 0.0).universe(1).map(|u| u.to_vec()).unwrap_or_default();
        assert_eq!(a, b, "frame {k} ({:.2} s) differs after the migration", k as f64 / 40.0);
        gobo_lit += usize::from(gobo_at.iter().any(|at| a.get(*at).is_some_and(|byte| *byte > 0)));
    }
    assert!(gobo_lit > 100, "the movers' gobo was pressed ({gobo_lit} frames)");
}

/// `unmapped` covers every palette kind the show presses or plays: a beam
/// palette Room 138 lacks, pressed from the desk and named by a scene the
/// desk presses, is unmapped (it plays nothing).
#[test]
fn a_beam_palette_the_venue_lacks_is_unmapped() {
    let (song, _) = song();
    let (paired, _) = migrated(&song, "room138-cbu");
    let (paired, beam) = with_beam_column(&paired);
    let mut library = paired.show.library.clone();
    library.scenes.insert(
        "Prism Full".into(),
        show::Json(serde_json::json!({ "beam": "raw: Prism 50%", "level": 1.0 }).to_string()),
    );
    let entry = |id: u32, name: &str, content: playback::Content| playback::Entry {
        id: playback::EntryId(id),
        name: name.into(),
        content,
        mode: playback::Mode::Latch,
        releases_all: false,
        tags: Vec::new(),
    };
    let actions: Vec<project::ProjectAction> = vec![
        show::ShowAction::SetLibrary { library }.into(),
        playback::DeskAction::AddDeskEntry {
            column: beam,
            index: 0,
            entry: entry(
                900,
                "Prism",
                playback::Content::Palette {
                    palette: palette::PaletteRef {
                        kind: palette::PaletteKind::Beam,
                        name: "raw: Prism 50%".into(),
                    },
                },
            ),
        }
        .into(),
        playback::DeskAction::AddDeskEntry {
            column: column(&paired, "Movers hits"),
            index: 0,
            entry: playback::Entry {
                mode: playback::Mode::Flash,
                ..entry(
                    901,
                    "Prism Full",
                    playback::Content::Scene {
                        scene: "Prism Full".into(),
                    },
                )
            },
        }
        .into(),
    ];
    let pressing = paired.apply_all(&actions).unwrap();
    let unmapped = pairing::rig(&pressing).unmapped;
    let prism = unmapped
        .iter()
        .find(|u| u.kind == "beam" && u.name == "raw: Prism 50%")
        .unwrap_or_else(|| panic!("unmapped: {unmapped:#?}"));
    assert!(prism.fallback.is_none(), "it plays nothing: {prism:?}");
    assert!(
        prism.used_by.iter().any(|u| u.contains("entry Prism")) && prism.used_by.iter().any(|u| u.contains("scene Prism Full")),
        "{prism:?}"
    );
    // (The session's own copy, kept by the migration, is the next test's:
    // a paired session refuses a beam palette put in.)
}

/// The migration never drops a palette the show uses that the venue lacks:
/// a copy's beam palette pressed by the desk is kept (and said), one
/// nothing uses is dropped (and said).
#[test]
fn the_migration_keeps_a_used_palette_the_venue_lacks() {
    let (song, _) = song();
    let (song, beam) = with_beam_column(&song);
    let raw = |name: &str| {
        palette::Palette::new(
            name,
            palette::Body::Beam(palette::Beam {
                values: vec![(fixture::Attribute::Custom("Prism".into()), 0.5)],
            }),
        )
    };
    let actions: Vec<project::ProjectAction> = vec![
        palette::PaletteAction::AddPalette {
            palette: raw("raw: Prism 50%"),
        }
        .into(),
        palette::PaletteAction::AddPalette {
            palette: raw("raw: Unused 10%"),
        }
        .into(),
        playback::DeskAction::AddDeskEntry {
            column: beam,
            index: 0,
            entry: playback::Entry {
                id: playback::EntryId(900),
                name: "Prism".into(),
                content: playback::Content::Palette {
                    palette: palette::PaletteRef {
                        kind: palette::PaletteKind::Beam,
                        name: "raw: Prism 50%".into(),
                    },
                },
                mode: playback::Mode::Latch,
                releases_all: false,
                tags: Vec::new(),
            },
        }
        .into(),
    ];
    let copy = song.apply_all(&actions).unwrap();
    let (paired, migration) = migrated(&copy, "room138-cbu");
    assert!(
        paired.show.palettes.get(palette::PaletteKind::Beam, "raw: Prism 50%").is_some(),
        "the used one kept"
    );
    assert!(
        paired.show.palettes.get(palette::PaletteKind::Beam, "raw: Unused 10%").is_none(),
        "the unused one dropped"
    );
    assert!(migration.kept.iter().any(|k| k.contains("raw: Prism 50%")), "{:#?}", migration.kept);
    assert!(
        migration.differences.iter().any(|d| d.contains("raw: Unused 10%")),
        "{:#?}",
        migration.differences
    );
    let unmapped = pairing::rig(&paired).unmapped;
    assert!(
        unmapped.iter().any(|u| u.name == "raw: Prism 50%" && u.fallback.is_some()),
        "still said: {unmapped:#?}"
    );
}

/// On a paired session nothing puts the venue back (WIRING.md): adding or
/// changing a fixture type, a fixture, a group, a binding, a focus point, a
/// position palette that's a point in the room, a protected fixture or the
/// strobe ceiling is refused, typed `paired` with what and how; taking one
/// away isn't; a session text edited to hold a copy again doesn't apply;
/// and a text an older Studio wrote holding a link and a copy builds whole
/// (the link last) for the migration to drop it.
#[test]
fn a_paired_session_refuses_whatever_would_put_the_venue_back() {
    use project::{ProjectAction as A, ProjectError, ProjectRefusal};
    let (song, _) = song();
    let copy = song.clone();
    let (paired, _) = migrated(&song, "room138-cbu");
    let fixture = copy.patch.fixtures().next().unwrap().clone();
    let kind = copy.fixtures.types().next().unwrap().clone();
    let point = patch::FocusPoint {
        name: "Somewhere".into(),
        at: patch::Vec3 { x: 1.0, y: -3.0, z: 1.6 },
    };
    let tries: Vec<(&str, A)> = vec![
        ("a fixture type", A::Fixture(fixture::FixtureAction::AddType { fixture_type: kind })),
        (
            "the patch",
            A::Patch(patch::PatchAction::AddFixture {
                fixture: fixture.fixture.clone(),
                address: fixture.addresses.first().cloned(),
                force: true,
            }),
        ),
        (
            "the patch",
            A::Patch(patch::PatchAction::AddFixtureGroup {
                group: patch::Group {
                    name: "Mine".into(),
                    chans: vec![1],
                },
            }),
        ),
        (
            "the patch",
            A::Patch(patch::PatchAction::SetBindings {
                bindings: copy.patch.bindings().clone(),
            }),
        ),
        ("a focus point", A::Patch(patch::PatchAction::SetFocusPoint { point })),
        (
            "a position palette that's a point in the room",
            A::Palette(palette::PaletteAction::AddPalette {
                palette: palette::Palette::new(
                    "Somewhere",
                    palette::Body::Position(palette::Position::FocusPoint { x: 1.0, y: -3.0, z: 1.6 }),
                ),
            }),
        ),
        (
            "the protected fixtures",
            A::Safety(light_safety::SafetyAction::SetProtected {
                protected: vec![light_safety::Protected {
                    target: patch::Selection::Group("Movers".into()),
                    max_level: 0.5,
                    min_level: 0.0,
                    survives_blackout: false,
                }],
            }),
        ),
        (
            "where the moving heads may point",
            A::Safety(light_safety::SafetyAction::SetMovement {
                movement: vec![movers_slowed(90.0)],
            }),
        ),
        (
            "the strobe ceiling",
            A::Safety(light_safety::SafetyAction::SetVenueCeiling { hz: 5.0 }),
        ),
    ];
    for (what, action) in tries {
        match paired.apply(&action) {
            Err(ProjectError::Project(ProjectRefusal::Paired { venue, what: said, how })) => {
                assert_eq!((venue.as_str(), said.as_str()), ("room138-cbu", what), "{action:?}");
                assert!(!how.is_empty());
            }
            other => panic!("{what}: {action:?} wasn't refused: {other:?}"),
        }
    }
    // A beam palette (raw fixture channels) is the venue's too.
    let beam = A::Palette(palette::PaletteAction::AddPalette {
        palette: palette::Palette::new(
            "Narrow",
            palette::Body::Beam(palette::Beam {
                values: vec![(fixture::Attribute::Zoom, 0.1)],
            }),
        ),
    });
    assert!(
        matches!(paired.apply(&beam), Err(ProjectError::Project(ProjectRefusal::Paired { .. }))),
        "a beam palette is the venue's"
    );
    // The show's own palettes still go in: a direction, a colour.
    for palette in [
        palette::Palette::new(
            "Straight Out",
            palette::Body::Position(palette::Position::Direction { x: 0.0, y: -1.0, z: 0.0 }),
        ),
        palette::Palette::new(
            "Teal Mine",
            palette::Body::Colour(palette::Colour {
                red: 0.0,
                green: 0.8,
                blue: 0.7,
                ..palette::Colour::default()
            }),
        ),
    ] {
        paired
            .apply(&A::Palette(palette::PaletteAction::AddPalette { palette }))
            .expect("the show's own");
    }
    // A text edited to hold a copy again: its diff doesn't apply.
    let with_copy = ProjectState {
        patch: copy.patch.clone(),
        fixtures: copy.fixtures.clone(),
        ..paired.clone()
    };
    assert!(
        paired.apply_all(&session_text::changes(&paired, &with_copy)).is_err(),
        "a text edit can't put the copy back"
    );
    // A text holding a link and a copy (an older Studio's): builds, and
    // the migration drops the copy.
    let both = copy
        .apply(&A::Show(show::ShowAction::SetShowVenue {
            venue: "room138-cbu".into(),
        }))
        .unwrap();
    let back = session_text::from_text(&session_text::to_text(&both)).expect("an older text with link and copy builds");
    assert!(pairing::holds_a_venue(&back) && back.show.venue == "room138-cbu");
    let (dropped, _) = migrated(&back, "room138-cbu");
    assert!(!pairing::holds_a_venue(&dropped));
}

/// The movers turning at most `max` degrees a second.
fn movers_slowed(max: f32) -> light_safety::MovementLimit {
    light_safety::MovementLimit {
        target: patch::Selection::Group("Movers".into()),
        pan: None,
        tilt: None,
        max_deg_per_second: Some(max),
        keep_out: Vec::new(),
    }
}

/// Where a venue's heads may point is the venue's too, its audience in its
/// own metres; and a limit an action would be refused for keeps its heads dark
/// and is said, the venue and its other rules played.
#[test]
fn the_venue_says_where_its_heads_may_point() {
    let dir = std::env::temp_dir().join(format!("room138-movement-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let write = |speed: &str| {
        let zone = r#"{"name": "Audience", "from": {"x": -6, "y": -12.5, "z": 0}, "to": {"x": 6, "y": -3, "z": 2.2}, "margin_deg": 8}"#;
        std::fs::write(
            dir.join("safety.json"),
            format!(r#"{{"movement": [{{"target": {{"Group": "Movers"}}, {speed} "keep_out": [{zone}]}}]}}"#),
        )
        .unwrap();
    };
    write(r#""max_deg_per_second": 180,"#);
    let (song, _) = song();
    let own = song
        .apply(
            &light_safety::SafetyAction::SetMovement {
                movement: vec![movers_slowed(90.0)],
            }
            .into(),
        )
        .unwrap();
    let (paired, migration) = migrated(&own, dir.to_str().unwrap());
    assert!(paired.safety.movement.is_empty(), "the session's own dropped");
    assert!(
        migration.differences.iter().any(|d| d.contains("may point")),
        "{:#?}",
        migration.differences
    );
    let rig = pairing::rig(&paired);
    assert_eq!(rig.safety.movement.len(), 1, "the venue's");
    assert_eq!(
        (
            rig.safety.movement[0].max_deg_per_second,
            rig.safety.movement[0].keep_out[0].name.as_str()
        ),
        (Some(180.0), "Audience")
    );
    assert!(rig.error.is_none(), "{:?}", rig.error);
    write("");
    let rig = pairing::rig(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(rig.venue.is_some(), "the venue plays");
    assert!(
        matches!(&rig.error, Some(pairing::PairError::Safety { why, .. }) if why.contains("max_deg_per_second") && why.contains("dark")),
        "{:?}",
        rig.error
    );
    assert!(rig.venue.unwrap().notes.iter().any(|note| note.contains("max_deg_per_second")));
    assert!(
        rig.safety
            .movement
            .iter()
            .all(|limit| limit.target == patch::Selection::Group("Movers".into()))
    );
    let pans: Vec<f32> = rig.safety.movement.iter().filter_map(|limit| Some(limit.pan?.from_deg)).collect();
    assert_eq!(pans, [0.0, 1.0], "nowhere to point");
}

/// Room 138 with `safety` for its `safety.json`, played by a song.
fn rig_with(name: &str, safety: &str) -> pairing::Rig<'static> {
    let dir = std::env::temp_dir().join(format!("room138-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    std::fs::write(dir.join("safety.json"), safety).unwrap();
    let (paired, _) = migrated(&song().0, dir.to_str().unwrap());
    let rig = pairing::rig(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    pairing::Rig {
        patch: std::borrow::Cow::Owned(rig.patch.into_owned()),
        fixtures: std::borrow::Cow::Owned(rig.fixtures.into_owned()),
        show: std::borrow::Cow::Owned(rig.show.into_owned()),
        safety: std::borrow::Cow::Owned(rig.safety.into_owned()),
        venue: rig.venue,
        error: rig.error,
        unmapped: rig.unmapped,
    }
}

/// A `safety.json` from before its values were checked: its numbers past
/// their range are the end of it, which is what they sent, and it's noted.
#[test]
fn an_old_safety_file_out_of_range_still_plays() {
    let rig = rig_with(
        "old-safety",
        r#"{"venue_ceiling_hz": 25, "protected": [
            {"target": {"Group": "Movers"}, "max_level": 1.5, "min_level": -0.5, "survives_blackout": true},
            {"target": {"Group": "Trees"}, "max_level": 0.2, "min_level": 0.9, "survives_blackout": false}]}"#,
    );
    assert_eq!(rig.error, None);
    assert_eq!(rig.safety.venue_ceiling_hz, light_safety::DMX_MAX_FLASH_HZ);
    let levels: Vec<(f32, f32)> = rig.safety.protected.iter().map(|p| (p.min_level, p.max_level)).collect();
    assert_eq!(levels, [(0.0, 1.0), (0.2, 0.9)], "in range, the right way round");
    let notes = rig.venue.unwrap().notes.clone();
    assert_eq!(notes.iter().filter(|note| note.starts_with("safety.json")).count(), 4, "{notes:#?}");
}

/// A `safety.json` nobody can read (here a folder; on a venue's drive, no
/// permission) isn't a venue without a ceiling.
#[test]
fn a_safety_file_that_cant_be_opened_holds_the_strictest_ceiling() {
    let dir = std::env::temp_dir().join(format!("room138-shut-safety-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("safety.json")).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file() && e.file_name() != "safety.json")
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let (paired, _) = migrated(&song().0, dir.to_str().unwrap());
    let rig = pairing::rig(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rig.safety.venue_ceiling_hz, light_safety::BROADCAST_MAX_HZ);
    assert!(rig.error.is_some_and(|why| why.to_string().contains("safety.json")));
}

/// A venue file that is there and doesn't read (one byte of it isn't text)
/// is never taken for one the venue hasn't got: the edit is refused, and
/// every byte stays.
#[test]
fn an_edit_never_writes_over_a_file_it_cant_read() {
    let dir = std::env::temp_dir().join(format!("room138-unreadable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("fixtures.json"), "[]").unwrap();
    let venue = dir.to_str().unwrap();
    pairing::set_beam(venue, "Tight", &[(fixture::Attribute::Zoom, 0.1)]).unwrap();
    assert!(std::fs::read_to_string(dir.join("beams.json")).unwrap().contains("Tight"));
    let damaged = b"{\"Wide\": \xff}".as_slice();
    std::fs::write(dir.join("beams.json"), damaged).unwrap();
    std::fs::write(dir.join("groups.json"), damaged).unwrap();
    let edited = pairing::set_beam(venue, "Tight", &[(fixture::Attribute::Zoom, 0.1)]);
    let kept = std::fs::read(dir.join("beams.json")).unwrap();
    let before = pairing::snapshot(venue);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(edited.is_err());
    assert_eq!(kept, damaged);
    assert!(before.is_err(), "undo would have deleted the groups");
}

/// A copy of `venue` to edit, in a folder of its own.
fn copy_of(venue: &str, name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("{venue}-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues").join(venue))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    dir
}

/// Riverside's fixtures name no mode: each has the widest that fits before the
/// next. Par 50, just after light bar 83, moved to another universe: the bar
/// stays in its mode, and so does the par.
#[test]
fn moving_a_fixture_leaves_its_neighbours_mode() {
    let dir = copy_of("riverside", "neighbour");
    let venue = dir.to_str().unwrap();
    let before = pairing::read(venue, "").unwrap();
    let after = before
        .patch
        .apply(
            &before.fixtures,
            &patch::PatchAction::SetAddresses {
                chan: 50,
                addresses: vec![patch::DmxAddress {
                    universe: 9,
                    start_channel: 1,
                }],
                force: false,
            },
        )
        .unwrap();
    pairing::write_patch(venue, &before.patch, &after).unwrap();
    let read = pairing::read(venue, "").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let modes =
        |patch: &patch::Patch| -> Vec<(u32, String)> { patch.fixtures().map(|p| (p.fixture.chan, p.fixture.mode.clone())).collect() };
    assert_eq!(read.patch.get(50).unwrap().addresses[0].universe, 9);
    assert_eq!(modes(&read.patch), modes(&before.patch));
}

/// A group renamed: the roles bound to it and the safety held on it follow.
#[test]
fn a_group_renamed_keeps_its_roles_and_its_safety() {
    let dir = copy_of("riverside", "group-renamed");
    let venue = dir.to_str().unwrap();
    std::fs::write(
        dir.join("safety.json"),
        r#"{"protected": [{"target": {"Group": "Movers"}, "max_level": 1.0, "min_level": 0.2, "survives_blackout": true}]}"#,
    )
    .unwrap();
    let before = pairing::read(venue, "").unwrap();
    assert_eq!(before.safety.protected.len(), 1, "the file as it's written");
    let rename = patch::PatchAction::RenameFixtureGroup {
        name: "Movers".into(),
        to: "Heads".into(),
    };
    let after = before.patch.apply(&before.fixtures, &rename).unwrap();
    pairing::write_patch(venue, &before.patch, &after).unwrap();
    let text = |file: &str| std::fs::read_to_string(dir.join(file)).unwrap();
    let (profile, safety) = (text("profile.json"), text("safety.json"));
    let _ = std::fs::remove_dir_all(&dir);
    let json = |text: &str| -> serde_json::Value { serde_json::from_str(text).unwrap() };
    assert_eq!(json(&profile)["groups"]["Movers"], serde_json::json!({"Group": "Heads"}));
    assert_eq!(json(&profile)["groups"]["Wash"], serde_json::json!({"Group": "Beam Pars"}));
    assert_eq!(json(&safety)["protected"][0]["target"], serde_json::json!({"Group": "Heads"}));
}

/// Par 1 taken off the wire at Riverside: it keeps its places in the venue's
/// groups, in order, through edits to them.
#[test]
fn a_fixture_off_the_wire_keeps_its_places_in_the_groups() {
    use patch::PatchAction;
    let dir = copy_of("riverside", "off-the-wire");
    let venue = dir.to_str().unwrap();
    let edit = |action: PatchAction| {
        let before = pairing::read(venue, "").unwrap();
        let (patch, _) = before.patch.buildable();
        let after = patch.apply(&before.fixtures, &action).unwrap();
        pairing::write_patch(venue, &patch, &after).unwrap();
    };
    let group = |name: &str| -> Vec<u32> {
        let text = std::fs::read_to_string(dir.join("groups.json")).unwrap();
        let groups: Vec<serde_json::Value> = serde_json::from_str(&text).unwrap();
        let record = groups.iter().find(|g| g["label"] == name).unwrap_or_else(|| panic!("no {name}"));
        show_cook::stage::chans_of(record["channels"].as_array().unwrap())
    };
    edit(PatchAction::SetAddresses {
        chan: 1,
        addresses: Vec::new(),
        force: true,
    });
    edit(PatchAction::SetFixtureGroup {
        name: "Pole 1".into(),
        chans: vec![2, 3],
    });
    edit(PatchAction::RenameFixtureGroup {
        name: "Par Row 1".into(),
        to: "Row 1".into(),
    });
    let (one, row, all) = (group("Pole 1"), group("Row 1"), group("Back Wall Pars"));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(one, [1, 2, 3], "4 taken out by hand");
    assert_eq!(row, [1, 5, 9, 13]);
    assert_eq!(all, (1..=16).collect::<Vec<u32>>(), "one nobody edited");
}

/// A venue's file saved with a mistake in it while it plays: the rig stays as
/// it last read, and says why. A `safety.json` the same: the fixtures it
/// protected still are, the strobes at the lowest ceiling.
#[test]
fn a_mistake_saved_in_a_venue_file_leaves_the_rig_as_it_was() {
    let dir = copy_of("room138-cbu", "mistake");
    std::fs::write(
        dir.join("safety.json"),
        r#"{"protected": [{"target": {"Group": "Movers"}, "max_level": 0.5, "min_level": 0.0, "survives_blackout": false}], "venue_ceiling_hz": 8.0}"#,
    )
    .unwrap();
    let (paired, _) = migrated(&song().0, dir.to_str().unwrap());
    let fixtures = pairing::rig(&paired).patch.fixtures().count();
    std::fs::write(dir.join("safety.json"), r#"{"protected": [],}"#).unwrap();
    let rig = pairing::rig(&paired);
    assert_eq!(rig.patch.fixtures().count(), fixtures);
    assert_eq!(
        (rig.safety.venue_ceiling_hz, rig.safety.protected.len()),
        (light_safety::BROADCAST_MAX_HZ, 1)
    );
    assert!(rig.error.is_some_and(|why| why.to_string().contains("safety.json")));
    let good = std::fs::read_to_string(dir.join("fixtures.json")).unwrap();
    std::fs::write(dir.join("fixtures.json"), format!("{good},")).unwrap();
    let rig = pairing::rig(&paired);
    assert_eq!(rig.patch.fixtures().count(), fixtures, "not a dark stage");
    assert!(rig.error.is_some_and(|why| why.to_string().contains("last read")));
    std::fs::write(dir.join("fixtures.json"), format!("{good}\n")).unwrap();
    std::fs::remove_file(dir.join("safety.json")).unwrap();
    let rig = pairing::rig(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(rig.error.is_none(), "put right: {:?}", rig.error);
    let rig = pairing::rig(&paired);
    assert_eq!(rig.patch.fixtures().count(), fixtures, "its disk gone while it plays");
    assert!(rig.error.is_some_and(|why| why.to_string().contains("isn't there")));
}

/// Movement limits that don't read: each said, the good one and the venue's
/// other protections kept.
#[test]
fn a_bad_movement_limit_loses_nothing_else() {
    let rig = rig_with(
        "bad-movement",
        r#"{"venue_ceiling_hz": 8, "protected": [{"target": {"Group": "Trees"}, "max_level": 0.5, "min_level": 0.0, "survives_blackout": false}],
            "movement": [{"target": {"Group": "Movers"}, "max_deg_per_second": 90}, {"target": {"Group": "Trees"}, "tilt": "down"}, {"target": 7}]}"#,
    );
    assert_eq!((rig.safety.venue_ceiling_hz, rig.safety.protected.len()), (8.0, 1));
    assert_eq!(rig.safety.movement[0], movers_slowed(90.0));
    assert_eq!(rig.safety.movement.len(), 3, "and the second's heads with nowhere to point");
    let said = rig.error.map(|why| why.to_string()).unwrap_or_default();
    assert!(
        said.contains("limit 2") && said.contains("limit 3") && !said.contains("limit 1"),
        "{said}"
    );
    let rig = rig_with("no-list", r#"{"venue_ceiling_hz": 8, "movement": "fast"}"#);
    assert!(
        rig.venue.is_some() && rig.safety.movement.is_empty() && rig.error.is_some(),
        "{:?}",
        rig.error
    );
}

/// The safety rules' fixtures are the venue's (its `safety.json`): played
/// over the show's own rules; a session's own protected fixtures and strobe
/// ceiling are dropped by the migration, the difference said.
#[test]
fn the_safety_fixtures_are_the_venues() {
    let dir = std::env::temp_dir().join(format!("room138-safety-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    std::fs::write(dir.join("safety.json"), r#"{"protected": [{"target": {"Group": "Movers"}, "max_level": 0.5, "min_level": 0.0, "survives_blackout": false}], "venue_ceiling_hz": 8.0}"#).unwrap();
    let (song, _) = song();
    let own = light_safety::Protected {
        target: patch::Selection::Group("Trees".into()),
        max_level: 0.3,
        min_level: 0.0,
        survives_blackout: true,
    };
    let guarded = song
        .apply_all(&[
            light_safety::SafetyAction::SetProtected { protected: vec![own] }.into(),
            light_safety::SafetyAction::SetVenueCeiling { hz: 6.0 }.into(),
        ])
        .unwrap();
    let (paired, migration) = migrated(&guarded, dir.to_str().unwrap());
    assert!(
        paired.safety.protected.is_empty() && (paired.safety.venue_ceiling_hz - light_safety::DEFAULT_MAX_HZ).abs() < f32::EPSILON,
        "the session's own dropped"
    );
    assert!(
        migration.differences.iter().any(|d| d.contains("protected")) && migration.differences.iter().any(|d| d.contains("ceiling")),
        "{:#?}",
        migration.differences
    );
    let rig = pairing::rig(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rig.safety.protected.len(), 1, "the venue's");
    assert_eq!(rig.safety.protected[0].target, patch::Selection::Group("Movers".into()));
    assert!((rig.safety.venue_ceiling_hz - 8.0).abs() < f32::EPSILON);
    assert_eq!(rig.safety.strobe, paired.safety.strobe, "the show's own strobe rule");
}

/// A role the profile adds (Strobe, Blinders, Towers) that a venue leaves
/// unbound plays as the first role of its fallback chain the venue binds:
/// Room 138 has no strobes, so a desk column on Strobe plays its wash.
#[test]
fn a_role_the_venue_lacks_plays_as_its_fallback() {
    let (song, _) = song();
    let (paired, _) = migrated(&song, "room138-cbu");
    let column = playback::Column::new(
        playback::ColumnId(9_001),
        "Strobe level",
        Some(palette::Target::Role("Strobe".into())),
        playback::Family::Intensity,
    );
    let with = paired
        .apply(&project::ProjectAction::Desk(playback::DeskAction::AddColumn {
            column,
            index: usize::MAX,
        }))
        .unwrap();
    let rig = pairing::rig(&with);
    let strobe = rig.unmapped.iter().find(|u| u.kind == "role" && u.name == "Strobe");
    assert_eq!(
        strobe.and_then(|u| u.fallback.as_deref()),
        Some("role Wash (for Strobe)"),
        "{:#?}",
        rig.unmapped
    );
    let bindings = rig.patch.bindings();
    assert_eq!(bindings.roles.get("Strobe"), bindings.roles.get("Wash"));
    // Room 138 binds Towers itself (its tower lamps): no finding.
    assert!(!rig.unmapped.iter().any(|u| u.name == "Towers"), "{:#?}", rig.unmapped);
}

/// A venue's movement limit on a group its rig hasn't got holds nobody: said,
/// not silent.
#[test]
fn a_venue_rule_that_names_a_group_the_rig_lacks_is_an_error() {
    let dir = std::env::temp_dir().join(format!("studio-venue-nobody-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    std::fs::write(
        dir.join("safety.json"),
        r#"{"movement": [{"target": {"Union": [{"Group": "Movers"}, {"Group": "Moving Heads"}]}, "max_deg_per_second": 180}]}"#,
    )
    .unwrap();
    let (song, _) = song();
    let (paired, _) = migrated(&song, dir.to_str().unwrap());
    let rig = pairing::rig(&paired);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(rig.safety.movement.len(), 1, "what it does name is held");
    assert!(
        matches!(&rig.error, Some(pairing::PairError::Safety { why, .. }) if why.contains("Moving Heads") && !why.contains("Movers,")),
        "{:?}",
        rig.error
    );
}

/// A write that fails (here, as a full disk's does, before the file is
/// whole) leaves the venue as it was, and a file that doesn't read isn't
/// taken for one that isn't there: nothing is written over it.
#[test]
fn a_venue_file_is_never_emptied_or_taken_for_missing() {
    let dir = std::env::temp_dir().join(format!("venue-full-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let venue = dir.to_str().unwrap();
    let file = dir.join("palettes.json");
    let set = || pairing::set_focus_point(venue, "Riser", patch::Vec3 { x: 1.0, y: 2.0, z: 3.0 });
    let before = std::fs::read(&file).unwrap();
    std::fs::create_dir(dir.join("palettes.part")).unwrap();
    assert!(set().is_err());
    assert_eq!(std::fs::read(&file).unwrap(), before);
    std::fs::remove_dir(dir.join("palettes.part")).unwrap();
    set().unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains("Riser"));
    std::fs::write(&file, [0xff, 0xfe, 0x00]).unwrap();
    assert!(set().is_err() && pairing::snapshot(venue).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), [0xff, 0xfe, 0x00]);
    let _ = std::fs::remove_dir_all(&dir);
}
