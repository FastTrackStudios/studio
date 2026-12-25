use std::collections::BTreeMap;
use std::time::Duration;

use fixture::Attribute;

use super::*;

const WAVE: &str = r#"
return {
  family = "intensity",
  about = "a sine across the selection",
  params = { size = { default = 0.5, min = 0, max = 1 } },
  frame = function(ctx, fixture, p)
    local phase = ctx.bar_phase + fixture.index / fixture.count
    return { Dimmer = p.size * (0.5 + 0.5 * math.sin(phase * 2 * math.pi)), ["ColorAdd.Red"] = ctx.hits.kick and ctx.hits.kick.level or 0 }
  end,
}
"#;

/// A library whose effects may take their time: only the tests of the budget
/// itself (their own [`Limits`]) are timed, so a busy machine fails none.
fn unhurried() -> Library {
    Library::new(Limits {
        frame: Duration::from_secs(60),
        load: Duration::from_secs(60),
        ..Limits::default()
    })
}

fn fixtures<'a>(groups: &'a [&'a str], can: &'a [Attribute]) -> Vec<Fixture<'a>> {
    (0..4)
        .map(|index| Fixture {
            chan: 101 + u32::try_from(index).unwrap_or(0),
            index,
            count: 4,
            place: [0.0; 3],
            groups,
            can,
        })
        .collect()
}

#[test]
fn the_shipped_library_loads_without_errors() {
    let library = Library::shipped();
    assert_eq!(library.errors().count(), 0, "{:?}", library.errors().collect::<Vec<_>>());
    assert!(
        library
            .effect("chase")
            .is_some_and(|e| e.recipe.is_some() && e.family == "intensity")
    );
    assert!(library.module("prelude").is_some());
}

#[test]
fn every_shipped_file_is_listed() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("library");
    let mut on_disk: Vec<String> = std::fs::read_dir(folder)
        .map(|d| {
            d.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    on_disk.sort();
    let listed: Vec<String> = shipped::FILES.iter().map(|(f, _)| (*f).to_string()).collect();
    assert_eq!(listed, on_disk);
}

#[test]
fn a_frame_effect_reads_the_clock_hits_and_params() {
    let mut library = unhurried();
    assert_eq!(library.load("wave", WAVE), Loaded::Ok);
    let can = [Attribute::Dimmer];
    let fixtures = fixtures(&["Wash"], &can);
    let hits = [Hit {
        piece: "kick",
        level: 1.0,
        since: 0.0,
        at: 0.0,
        strength: 1.0,
        next: 1.0,
        next_strength: 0.5,
    }];
    let frame = Frame {
        bar_phase: 0.25,
        hits: &hits,
        ..Frame::default()
    };
    let mut out = Vec::new();
    let params = BTreeMap::from([("size".to_string(), 2.0)]);
    library
        .frame("wave", &frame, &fixtures, None, &params, &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out.len(), 8);
    // size clamps to 1; fixture 0 sits at a quarter bar: the sine's top.
    assert!((out[0].value - 1.0).abs() < 1e-5, "{out:?}");
    assert_eq!(out[0].attr, Attribute::Dimmer);
    assert_eq!(
        out[1].attr,
        Attribute::ColorAdd {
            channel: fixture::ColorChannel::Red
        }
    );
    assert!((out[1].value - 1.0).abs() < 1e-6);
}

const HEARS: &str = r#"
return {
  family = "intensity",
  about = "what ctx carries of the song",
  frame = function(ctx, fixture, p)
    local s = ctx.section
    local snare = ctx.hits.snare
    return {
      Dimmer = s and s.name == "Chorus 2" and s.index or 0,
      Pan = s and s.phase or -1,
      Tilt = snare and snare.next or -1,
      Zoom = ctx.audio.tracks.Bass or -1,
      Iris = ctx.hits.kick and 1 or 0,
    }
  end,
}
"#;

/// `ctx.section` is a table (name, index, phase), a piece no longer heard
/// is gone from `ctx.hits`, and each track's level is in `ctx.audio.tracks`.
#[test]
fn a_frame_effect_reads_the_section_hits_and_tracks() {
    let mut library = unhurried();
    assert_eq!(library.load("hears", HEARS), Loaded::Ok);
    let can = [Attribute::Dimmer];
    let fixtures = fixtures(&["Wash"], &can);
    let hit = |piece| Hit {
        piece,
        level: 0.0,
        since: 2.0,
        at: 0.0,
        strength: 1.0,
        next: 0.25,
        next_strength: 1.0,
    };
    let both = [hit("kick"), hit("snare")];
    let tracks = [("Bass", 0.75)];
    let section = Section {
        name: "Chorus 2",
        index: 3,
        phase: 0.5,
        beats: 8.0,
        length: 16.0,
    };
    let frame = Frame {
        section: Some(section),
        hits: &both,
        audio: Audio {
            tracks: &tracks,
            ..Audio::default()
        },
        ..Frame::default()
    };
    let mut out = Vec::new();
    let value = |out: &[FrameValue], attr: Attribute| out.iter().find(|v| v.attr == attr).map(|v| v.value);
    library
        .frame("hears", &frame, &fixtures, None, &BTreeMap::new(), &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(value(&out, Attribute::Dimmer), Some(3.0));
    assert_eq!(value(&out, Attribute::Pan), Some(0.5));
    assert_eq!(value(&out, Attribute::Tilt), Some(0.25));
    assert_eq!(value(&out, Attribute::Zoom), Some(0.75));
    assert_eq!(value(&out, Attribute::Iris), Some(1.0));
    // Out of the section, and the kick no longer heard.
    let snare = [hit("snare")];
    let after = Frame {
        hits: &snare,
        ..Frame::default()
    };
    library
        .frame("hears", &after, &fixtures, None, &BTreeMap::new(), &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(value(&out, Attribute::Dimmer), Some(0.0));
    assert_eq!(value(&out, Attribute::Pan), Some(-1.0));
    assert_eq!(value(&out, Attribute::Iris), Some(0.0));
}

#[test]
fn a_broken_reload_keeps_the_last_good_version() {
    let mut library = unhurried();
    assert_eq!(library.load("wave", WAVE), Loaded::Ok);
    let Loaded::Kept(error) = library.load("wave", "return { frame = function( end }") else {
        panic!("a syntax error loaded")
    };
    assert_eq!(error.line, Some(1));
    assert_eq!(library.source("wave"), Some(WAVE));
    assert_eq!(library.errors().count(), 1);
    // And it still plays.
    let can = [Attribute::Dimmer];
    let mut out = Vec::new();
    library
        .frame("wave", &Frame::default(), &fixtures(&[], &can), None, &BTreeMap::new(), &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(out.len(), 8);
    // A good load clears the error.
    assert_eq!(library.load("wave", WAVE), Loaded::Ok);
    assert_eq!(library.errors().count(), 0);
}

#[test]
fn a_runaway_frame_stops_at_its_budget_and_gives_the_last_good_frame() {
    let runaway = r"
      return { frame = function(ctx, fixture)
        if ctx.secs > 1 then while true do end end
        return { Dimmer = 0.5 }
      end }";
    let mut library = Library::new(Limits {
        // The good frame before must fit in it on a busy machine; the runaway one never does.
        frame: Duration::from_millis(500),
        ..Limits::default()
    });
    assert_eq!(library.load("runaway", runaway), Loaded::Ok);
    let can = [Attribute::Dimmer];
    let fixtures = fixtures(&[], &can);
    let mut out = Vec::new();
    library
        .frame("runaway", &Frame::default(), &fixtures, None, &BTreeMap::new(), &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    let good = out.clone();
    let late = Frame {
        secs: 2.0,
        ..Frame::default()
    };
    let Err(error) = library.frame("runaway", &late, &fixtures, None, &BTreeMap::new(), &mut out) else {
        panic!("an endless loop finished")
    };
    assert!(error.over_budget, "{error:?}");
    assert_eq!(out, good, "the last good frame stands in");
}

#[test]
fn a_runaway_file_stops_at_its_load_budget() {
    let mut library = Library::default();
    let Loaded::Kept(error) = library.load("stuck", "while true do end") else {
        panic!("an endless file loaded")
    };
    assert!(error.over_budget);
}

#[test]
fn a_file_cannot_reach_outside_the_sandbox() {
    let mut library = unhurried();
    for escape in [
        "return require('x')",
        "return load('return 1')()",
        "return os.execute('ls')",
        "x = 1 return {}",
    ] {
        assert!(matches!(library.load("escape", escape), Loaded::Kept(_)), "{escape} loaded");
    }
}

#[test]
fn a_recipe_is_built_with_the_params_given() {
    let library = Library::shipped();
    let deep = library
        .recipe_with("chase", &BTreeMap::from([("depth".to_string(), 0.5)]))
        .unwrap_or_else(|e| panic!("{e}"));
    let json = serde_json::to_string(&deep.steps).unwrap_or_default();
    assert!(json.contains("-0.5"), "{json}");
}

#[test]
fn the_folder_hot_reloads_over_the_shipped_library() {
    let folder = std::env::temp_dir().join(format!("fx-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut library = Library::shipped();
    let mut watch = folder::Watch::new(&folder);
    assert!(watch.poll(&mut library).is_empty());

    // A user file of the same name replaces the shipped one.
    let user = "return { family = 'intensity', about = 'mine', recipe = use('prelude').recipe('Wash', use('prelude').table('Dimmer', {0, -1}), use('prelude').beat(2, 0)) }";
    std::fs::write(folder.join("chase.luau"), user).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(watch.poll(&mut library), vec![folder::Change::Loaded("chase".into())]);
    assert_eq!(library.effect("chase").map(|e| e.about.as_str()), Some("mine"));

    // A broken edit keeps it.
    std::fs::write(folder.join("chase.luau"), "return {").unwrap_or_else(|e| panic!("{e}"));
    assert!(matches!(watch.poll(&mut library).as_slice(), [folder::Change::Kept(_)]));
    assert_eq!(library.effect("chase").map(|e| e.about.as_str()), Some("mine"));

    // Deleting it brings the shipped one back.
    std::fs::remove_file(folder.join("chase.luau")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(watch.poll(&mut library), vec![folder::Change::Restored("chase".into())]);
    assert_ne!(library.effect("chase").map(|e| e.about.as_str()), Some("mine"));
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn attribute_names_round_trip() {
    for attr in [
        Attribute::Dimmer,
        Attribute::Pan,
        Attribute::ColorAdd {
            channel: fixture::ColorChannel::Uv,
        },
        Attribute::GoboWheel { slot: 3 },
        Attribute::Custom("Prism".into()),
    ] {
        assert_eq!(frame::attribute(&frame::attribute_name(&attr)), attr);
    }
}

/// Every shipped per-frame effect plays on rigs of other shapes and
/// sizes than the one it was written on (docs/ignition/venues.md): four
/// columns of six, two of eight far wider, one lamp, a flat line.
#[test]
fn every_frame_effect_plays_on_any_rig() {
    let mut library = unhurried();
    assert!(library.load_all(shipped::FILES.iter().copied()).is_empty());
    let can = [Attribute::Dimmer, Attribute::Pan, Attribute::Tilt];
    let rig = |columns: &[f32], rows: &[f32]| -> Vec<Fixture<'static>> {
        let count = columns.len() * rows.len();
        let mut out = Vec::new();
        for x in columns {
            for z in rows {
                let index = out.len();
                out.push(Fixture {
                    chan: 1 + u32::try_from(index).unwrap_or(0),
                    index,
                    count,
                    place: [*x, 2.0, *z],
                    groups: &[],
                    can: &[],
                });
            }
        }
        out
    };
    let rigs = [
        rig(&[-3.6, -2.05, 0.75, 2.59], &[0.46, 0.67, 0.88, 1.1, 1.31, 1.52]),
        rig(&[-9.0, 9.0], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]),
        rig(&[0.0], &[3.0]),
        rig(&[-4.0, -2.0, 0.0, 2.0, 4.0], &[6.0]),
    ];
    let hits = [Hit {
        piece: "snare",
        level: 0.8,
        since: 0.1,
        at: 0.0,
        strength: 0.8,
        next: 1.0,
        next_strength: 0.5,
    }];
    let names: Vec<String> = library
        .effects()
        .filter(|e| e.per_frame && e.phaser.is_none())
        .map(|e| e.name.clone())
        .collect();
    assert!(names.len() > 40, "{} per-frame effects", names.len());
    let mut out = Vec::new();
    for fixtures in &rigs {
        let fixtures: Vec<Fixture<'_>> = fixtures.iter().map(|f| Fixture { can: &can, ..*f }).collect();
        for name in &names {
            for beats in [0.0, 1.3, 7.9] {
                let frame = Frame {
                    beats,
                    bar_phase: (beats / 4.0) % 1.0,
                    beat_phase: beats % 1.0,
                    tempo: 120.0,
                    hits: &hits,
                    ..Frame::default()
                };
                library
                    .frame(name, &frame, &fixtures, None, &BTreeMap::new(), &mut out)
                    .unwrap_or_else(|e| panic!("{name} on {} fixtures: {e}", fixtures.len()));
                assert!(out.iter().all(|v| v.value.is_finite()), "{name}: {out:?}");
            }
        }
    }
}

/// An alias plays the effect it names with its song's settings, and no
/// live palette picks it.
#[test]
fn an_alias_is_the_merged_effect_with_its_song_settings() {
    let library = Library::shipped();
    let merged = library.effect("kick floor").unwrap_or_else(|| panic!("no kick floor"));
    let alias = library.effect("fire kick floor").unwrap_or_else(|| panic!("no fire kick floor"));
    assert_eq!(alias.alias.as_deref(), Some("kick floor"));
    assert_eq!(alias.song.as_deref(), Some("Fire"));
    assert!(alias.selectable_tags().is_empty() && !merged.selectable_tags().is_empty());
    assert!((alias.params["white"].default - 0.6).abs() < 1e-6 && (merged.params["white"].default - 0.8).abs() < 1e-6);
    for effect in library.effects().filter(|e| e.alias.is_some()) {
        let target = effect.alias.as_deref().unwrap_or_default();
        assert!(
            library.effect(target).is_some_and(|t| t.alias.is_none()),
            "{}: alias of {target:?}, which isn't an effect",
            effect.name
        );
    }
}

mod frames;
mod library;
mod phaser;

/// An effect that follows the drums has a song with drums from its first
/// frame: silent before the first hit, whichever frame it starts on. A song
/// without them has it on the grid.
#[test]
fn a_drum_effect_waits_for_a_song_s_drums_and_plays_the_grid_without() {
    let mut library = unhurried();
    library.load_all(shipped::FILES.iter().map(|(file, text)| (*file, *text)));
    let can = [Attribute::Dimmer];
    let fixtures = fixtures(&["Wash"], &can);
    let silent = [Hit {
        piece: "kick",
        level: 0.0,
        since: f32::INFINITY,
        at: 0.0,
        strength: 0.0,
        next: 8.0,
        next_strength: 1.0,
    }];
    let mut dimmer = |name: &str, hits: &[Hit<'_>]| {
        let frame = Frame { hits, ..Frame::default() };
        let mut out = Vec::new();
        library
            .frame(name, &frame, &fixtures, None, &BTreeMap::new(), &mut out)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        out.iter()
            .filter(|v| v.attr == Attribute::Dimmer)
            .map(|v| v.value)
            .fold(f32::NEG_INFINITY, f32::max)
    };
    // The grid's first beat is a full kick; the song's own is yet to come.
    for name in ["kick floor", "drum follow"] {
        let (grid, waiting) = (dimmer(name, &[]), dimmer(name, &silent));
        assert!(grid > waiting + 0.3, "{name}: {grid} on the grid, {waiting} before the first hit");
    }
}

/// A hit off the grid (a sixteenth's half, a swung one) stays on the column it
/// landed on for as long as it rings.
#[test]
fn a_spread_hit_keeps_its_column() {
    let mut library = unhurried();
    library.load_all(shipped::FILES.iter().map(|(file, text)| (*file, *text)));
    let can = [Attribute::Dimmer];
    let mut row = fixtures(&["Wash"], &can);
    // The first stands on the floor, and takes every hit.
    for (at, fixture) in [0.0_f32, 1.0, 2.0, 3.0].into_iter().zip(&mut row) {
        fixture.place = [at, 3.0, at.min(1.0) * 3.0];
    }
    let mut hung = 0;
    let params = BTreeMap::from([("spread".to_string(), 1.0), ("floor".to_string(), 0.0)]);
    for at in [3.125, 5.375, 7.625, 9.875] {
        let mut lit = std::collections::BTreeSet::new();
        for step in 0..25_u8 {
            let since = f32::from(step) * 0.013;
            let hits = [Hit {
                piece: "snare",
                level: 1.0 - since,
                since,
                at,
                strength: 1.0,
                next: 4.0,
                next_strength: 1.0,
            }];
            // The clip began off the beat, where its own count of it differs.
            let frame = Frame {
                hits: &hits,
                beats: at + since - 0.001 * f32::from(step % 3),
                ..Frame::default()
            };
            let mut out = Vec::new();
            library
                .frame("drum follow", &frame, &row, None, &params, &mut out)
                .unwrap_or_else(|e| panic!("{e}"));
            lit.extend(
                out.iter()
                    .filter(|v| v.chan != 101 && v.attr == Attribute::Dimmer && v.value > -0.9)
                    .map(|v| v.chan),
            );
        }
        assert!(lit.len() <= 1, "the hit at {at}: {lit:?}");
        hung += lit.len();
    }
    assert!(hung > 0, "one of them lands up there");
}

/// What an effect picks at random is the same every time the show is opened.
#[test]
fn an_effects_chance_is_the_same_every_run() {
    let source = r#"return {
        family = "intensity", about = "chance",
        frame = function(ctx, f, p) return { Dimmer = math.random() } end,
    }"#;
    let run = || {
        let mut library = unhurried();
        assert_eq!(library.load("chance", source), Loaded::Ok);
        let fixtures = fixtures(&["Wash"], &[Attribute::Dimmer]);
        let mut out = Vec::new();
        library
            .frame("chance", &Frame::default(), &fixtures, None, &BTreeMap::new(), &mut out)
            .unwrap_or_else(|e| panic!("{e}"));
        out.iter().map(|v| v.value.to_bits()).collect::<Vec<_>>()
    };
    let first = run();
    assert!(first.windows(2).any(|two| two[0] != two[1]), "it is chance");
    assert_eq!(first, run());
}

/// A module deleted from the folder isn't the effect of its name.
#[test]
fn a_module_deleted_takes_no_effect_with_it() {
    let folder = std::env::temp_dir().join(format!("fx-module-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap_or_else(|e| panic!("{e}"));
    let mut library = Library::shipped();
    let mut watch = folder::Watch::new(&folder);
    std::fs::write(folder.join("_chase.luau"), "return {}").unwrap_or_else(|e| panic!("{e}"));
    let _ = watch.poll(&mut library);
    std::fs::remove_file(folder.join("_chase.luau")).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(watch.poll(&mut library), vec![folder::Change::Module("chase".into())]);
    assert!(library.effect("chase").is_some(), "the effect stays");
    let _ = std::fs::remove_dir_all(&folder);
}
