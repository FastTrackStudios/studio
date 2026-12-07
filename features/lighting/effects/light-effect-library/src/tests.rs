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
    return { Dimmer = p.size * (0.5 + 0.5 * math.sin(phase * 2 * math.pi)), ["ColorAdd.Red"] = ctx.hits.kick or 0 }
  end,
}
"#;

fn fixtures<'a>(groups: &'a [&'a str], can: &'a [Attribute]) -> Vec<Fixture<'a>> {
    (0..4)
        .map(|index| Fixture {
            chan: 101 + u32::try_from(index).unwrap_or(0),
            index,
            count: 4,
            place: [0.0; 3],
            grid: [0.0; 3],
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
    let mut library = Library::default();
    assert_eq!(library.load("wave", WAVE), Loaded::Ok);
    let can = [Attribute::Dimmer];
    let fixtures = fixtures(&["Wash"], &can);
    let hits = [("kick", 1.0)];
    let frame = Frame {
        bar_phase: 0.25,
        hits: &hits,
        ..Frame::default()
    };
    let mut out = Vec::new();
    let params = BTreeMap::from([("size".to_string(), 2.0)]);
    library
        .frame("wave", &frame, &fixtures, &params, &mut out)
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

#[test]
fn a_broken_reload_keeps_the_last_good_version() {
    let mut library = Library::default();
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
        .frame("wave", &Frame::default(), &fixtures(&[], &can), &BTreeMap::new(), &mut out)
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
        frame: Duration::from_millis(5),
        ..Limits::default()
    });
    assert_eq!(library.load("runaway", runaway), Loaded::Ok);
    let can = [Attribute::Dimmer];
    let fixtures = fixtures(&[], &can);
    let mut out = Vec::new();
    library
        .frame("runaway", &Frame::default(), &fixtures, &BTreeMap::new(), &mut out)
        .unwrap_or_else(|e| panic!("{e}"));
    let good = out.clone();
    let late = Frame {
        secs: 2.0,
        ..Frame::default()
    };
    let Err(error) = library.frame("runaway", &late, &fixtures, &BTreeMap::new(), &mut out) else {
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
    let mut library = Library::default();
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
