//! The workflows this app ships (`workflows/`), each run whole on a song made
//! here with nobody deciding anything: its `proof.luau` makes the decisions
//! an agent would, on material whose right answer is known.

use std::path::Path;
use std::sync::Arc;

use architect_surface::Surface;
use comping::{CompingAction, Lane, LaneId};
use item::{Item, ItemId};
use project::lanes::{LaneAction, Owner};
use project::{Project as _, ProjectAction, ProjectState};
use serde_json::{Value, json};
use studio_engine::Engine;
use track::{Track, TrackId};

use super::common::{Room, engine};
use super::toolbars::drawn::click;
use super::window_point::draw_at;

const RATE: u32 = 48_000;

fn wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    samples.iter().for_each(|sample| writer.write_sample(*sample).unwrap());
    writer.finalize().unwrap();
}

/// Noise that is the same every run, −1 to 1.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (self.0 >> 8) as f32 / 8_388_608.0 - 1.0
    }
}

/// A struck sound of `hz` at `at` seconds, `peak` loud: a click of noise
/// into a sine that dies away in 0.15 s.
fn strike(into: &mut [f32], at: f64, hz: f64, peak: f32, noise: &mut Noise) {
    let from = (at * f64::from(RATE)).round() as usize;
    for (n, out) in into.iter_mut().skip(from).take(7_200).enumerate() {
        let t = n as f64 / f64::from(RATE);
        let click = if n < 48 { noise.next() * (1.0 - n as f32 / 48.0) } else { 0.0 };
        let tone = (std::f64::consts::TAU * hz * t).sin() as f32;
        *out += peak * (-46.0 * t).exp() as f32 * (tone * 0.8 + click * 0.6);
    }
}

/// `seconds` of nearly nothing.
fn room(seconds: u32, noise: &mut Noise) -> Vec<f32> {
    (0..seconds * RATE).map(|_| noise.next() * 1e-4).collect()
}

/// `sound` as a microphone further away hears it: `late` samples on, the
/// other way up.
fn other_side(sound: &[f32], late: usize) -> Vec<f32> {
    let late = std::iter::repeat_n(0.0, late);
    late.chain(sound.iter().map(|sample| -0.8 * sample)).take(sound.len()).collect()
}

fn recorded(id: u64, track: u64, file: &Path, seconds: f64) -> Item {
    audio_item::AudioItem::new(&*file.to_string_lossy()).item(ItemId(id), TrackId(track), 0.0, seconds)
}

/// An engine on a new song in `dir` with `tracks` and `items`.
fn song(dir: &Path, tracks: Vec<Track>, items: Vec<Item>) -> Arc<Engine> {
    let engine = engine();
    engine.new_session(&dir.join("Song")).unwrap();
    let song = ProjectState::from_parts(tracks, items);
    engine.project.execute_all(song.building_actions()).expect("the song builds");
    engine
}

/// The workflow's proof run over `surface`, told `told`: what it answered.
/// Each call by itself, as an agent's are.
fn proof(surface: Arc<dyn Surface>, name: &str, told: Value) -> Value {
    assert!(workflows::shipped().iter().any(|workflow| workflow.name == name), "{name} ships");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../workflows");
    let script = std::fs::read_to_string(folder.join(name).join("proof.luau")).expect("its proof");
    let ran = crate::scripting::scripts(surface).run_ungrouped(name, &script, json!({ "told": told }), &architect_luau::Cancel::new());
    ran.unwrap_or_else(|why| panic!("{name}: {:#?}", why.to_fault())).value
}

/// Every step of `answer`'s run done.
fn is_over(answer: &Value) {
    assert_eq!(answer["run"]["next"], Value::Null, "{answer:#}");
}

/// Two drums, two microphones each: the second 40 samples late (the kick)
/// or 22 (the snare), both the other way up.
fn kit(dir: &Path) -> (Arc<Engine>, Value) {
    let mut noise = Noise(1);
    let (mut kick, mut snare) = (room(8, &mut noise), room(8, &mut noise));
    let (kicks, snares): (Vec<f64>, Vec<f64>) = (0..7_u32).map(|n| (0.5 + f64::from(n), 1.0 + f64::from(n))).unzip();
    kicks.iter().for_each(|at| strike(&mut kick, *at, 60.0, 0.7, &mut noise));
    snares.iter().for_each(|at| strike(&mut snare, *at, 190.0, 0.6, &mut noise));
    let inside = |id, name: &str| Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(id), name)
    };
    let mics = [
        (2, "Kick In", kick.clone()),
        (3, "Kick Out", other_side(&kick, 40)),
        (4, "Snare Top", snare.clone()),
        (5, "Snare Bottom", other_side(&snare, 22)),
    ];
    let mut tracks = vec![Track::new(TrackId(1), "Drums")];
    let mut items = Vec::new();
    for (id, name, sound) in mics {
        let file = dir.join(format!("{name}.wav"));
        wav(&file, &sound);
        tracks.push(inside(id, name));
        items.push(recorded(id, id, &file, 8.0));
    }
    let told = json!({
        "kit": 1,
        "pieces": [
            { "sum": 1, "mics": [2, 3], "hits": kicks },
            { "sum": 1, "mics": [4, 5], "hits": snares },
        ],
        "span": { "from": 0.0, "to": 8.0 },
        "target_lufs": -23.0,
    });
    (song(dir, tracks, items), told)
}

#[test]
fn a_made_up_kit_is_mixed_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, told) = kit(dir.path());
    let answer = proof(crate::agent::over_engine(engine), "mix-a-kit", told);
    is_over(&answer);
    // What was made wrong is what was found: later or turned over, one of
    // each pair moved against the other.
    let found = answer["found"].as_array().unwrap();
    for (pair, late) in [([2, 3], 40_i64), ([4, 5], 22)] {
        let of = |track: i64| found.iter().find(|fix| fix["track"] == track);
        let moved = |track| of(track).map_or(0, |fix| fix["delay_samples"].as_i64().unwrap_or_default());
        let turned = |track| of(track).is_some_and(|fix| fix["invert"] == true);
        assert!(turned(pair[0]) != turned(pair[1]), "one of {pair:?} is turned over: {found:#?}");
        let apart = moved(pair[0]) - moved(pair[1]);
        assert!((apart - late).abs() <= 6, "{pair:?} moved {apart} samples, {late} was right");
    }
}

/// Eighths from 0.5 s to 15.5 s, one letter for each half of the song:
/// `t` on the grid and loud, `s` up to 12 ms off it, `w` every other one and
/// quiet.
fn take(halves: [char; 2], seed: u32) -> Vec<f32> {
    let mut noise = Noise(seed);
    let mut out = room(16, &mut noise);
    for n in 0..61_u32 {
        let line = 0.5 + f64::from(n) * 0.25;
        let off = f64::from(noise.next()) * 0.012;
        match halves[usize::from(line >= 8.0)] {
            't' => strike(&mut out, line, 70.0, 0.8, &mut noise),
            's' => strike(&mut out, line + off, 70.0, 0.8, &mut noise),
            _ if n % 2 == 0 => strike(&mut out, line, 70.0, 0.25, &mut noise),
            _ => {}
        }
    }
    out
}

#[test]
fn made_up_takes_are_comped_whole() {
    let dir = tempfile::tempdir().unwrap();
    let mut items = Vec::new();
    for (id, halves) in [(1, ['s', 's']), (2, ['t', 'w']), (3, ['w', 't'])] {
        let file = dir.path().join(format!("take {id}.wav"));
        wav(&file, &take(halves, id));
        let id = u64::from(id);
        items.push(Item {
            lane: Some(LaneId(id)),
            ..recorded(id, 1, &file, 16.0)
        });
    }
    let engine = song(dir.path(), vec![Track::new(TrackId(1), "Kick In")], Vec::new());
    let on = |action| {
        ProjectAction::Lanes(LaneAction {
            owner: Owner::Track(TrackId(1)),
            action,
        })
    };
    let lanes = (1..=3).map(|id| {
        let lane = Lane::new(LaneId(id), id.to_string());
        on(CompingAction::AddLane { lane, at: None })
    });
    let takes = items.into_iter().map(|item| item::ItemAction::AddItem { item }.into());
    let plays = on(CompingAction::PlayLane { lane: LaneId(1) });
    engine
        .project
        .execute_all(lanes.chain(takes).chain([plays]).collect())
        .expect("the takes go in");
    let told = json!({
        "group": 1,
        "stretches": [{ "start": 0.0, "end": 8.0 }, { "start": 8.0, "end": 16.0 }],
        "phrase_bars": 4,
    });
    let answer = proof(crate::agent::over_engine(engine.clone()), "comp-takes", told);
    is_over(&answer);
    assert_eq!(answer["choices"].as_array().map(Vec::len), Some(2), "{:#}", answer["choices"]);
    // Every take is still there.
    assert!((1..=3).all(|id| engine.project.state().items.get(ItemId(id)).is_some()));
}

/// A made-up rig (eight pars, two heads) and 40 s of song in three sections.
fn stage(dir: &Path) -> (Arc<Engine>, Value) {
    let engine = song(dir, Vec::new(), Vec::new());
    let rig = view_fixtures::lighting::lit(&engine.project.state(), 40.0);
    // The rig and the show's library, not the fixture's own lights.
    engine.project.execute_all(rig[..rig.len() - 2].to_vec()).expect("the rig");
    let sections = [
        ("Intro", 0.0, 8.0, "Blue", 0.4),
        ("Verse", 8.0, 24.0, "Red", 0.6),
        ("Chorus", 24.0, 40.0, "Blue", 1.0),
    ];
    let surface = crate::agent::over_engine(engine.clone());
    let centre = json!({ "name": "Centre", "at": { "x": 0.0, "y": 2.0, "z": 0.0 } });
    surface
        .call("patch.set_focus_point", json!({ "point": centre }))
        .expect("a focus point");
    for (n, (name, start, end, ..)) in sections.into_iter().enumerate() {
        let region = json!({ "id": n + 1, "start": start, "end": end, "name": name });
        surface.call("marker.add_region", json!({ "region": region })).expect("a region");
    }
    for (name, red, blue) in [("Red", 1.0, 0.0), ("Blue", 0.0, 1.0)] {
        let palette = json!({ "name": name, "body": { "kind": "colour", "red": red, "green": 0.0, "blue": blue } });
        // Refused where the show's own library has it already.
        let _ = surface.call("palette.add_palette", json!({ "palette": palette }));
    }
    let looks: Vec<Value> = sections
        .iter()
        .map(|(name, _, _, colour, level)| json!({ "section": name, "nth": 1, "colour": colour, "level": level }))
        .collect();
    (
        engine,
        json!({ "sections": looks, "groups": ["Pars", "Heads"], "aims": { "Heads": "Centre" } }),
    )
}

#[test]
fn a_made_up_song_is_lit_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, told) = stage(dir.path());
    let answer = proof(crate::agent::over_engine(engine), "lighting-from-chart", told);
    is_over(&answer);
    assert_eq!(answer["placed"], 6);
}

#[test]
fn a_chart_from_a_recording_says_what_it_waits_on() {
    let dir = tempfile::tempdir().unwrap();
    let engine = song(dir.path(), Vec::new(), Vec::new());
    let answer = proof(crate::agent::over_engine(engine), "chart-from-recording", json!({}));
    assert_eq!(answer["class"], "unavailable", "{answer:#}");
    let workflow = workflows::shipped().iter().find(|workflow| !workflow.waits_on.is_empty()).unwrap();
    assert!(workflow.waits_on.iter().all(|on| answer["message"].as_str().unwrap().contains(on)));
}

/// A run is another agent's to take up from the song alone, and giving it
/// up puts the song back as it was.
#[test]
fn a_run_is_taken_up_by_another_and_given_up_whole() {
    let dir = tempfile::tempdir().unwrap();
    let (engine, told) = stage(dir.path());
    let one = crate::agent::over_engine(engine.clone());
    let before = engine.project.state();
    let begun = one
        .call("workflow.begin", json!({ "name": "lighting-from-chart", "args": told }))
        .expect("it begins");
    one.call("workflow.step_done", json!({ "run": begun["run"], "step": "read" }))
        .expect("read");
    let show = one.call("lighting.start_show", json!({})).expect("a show");
    assert!(!show.is_null());
    assert_ne!(engine.project.state().items, before.items);

    let other = crate::agent::over_engine(engine.clone());
    let status = other.call("workflow.status", json!({})).expect("where it is");
    assert_eq!(status["next"]["step"], "program", "{status:#}");
    let folder = dir.path().join("Song");
    let shown = crate::guided::shown(&workflows::kept::runs(&folder), crate::scripting::now_s()).expect("it's shown");
    assert_eq!(
        (shown.name.as_str(), shown.step.as_str(), shown.at),
        ("lighting-from-chart", "program", (2, 4))
    );

    other
        .call("workflow.abandon", json!({ "run": begun["run"], "restore": true }))
        .expect("given up");
    let after = engine.project.state();
    assert_eq!((&after.items, &after.tracks), (&before.items, &before.tracks));
    assert_eq!(
        crate::guided::shown(&workflows::kept::runs(&folder), crate::scripting::now_s()),
        None
    );
}

/// The window shows the run with the song's steps, and puts the song back.
#[test]
fn a_run_is_shown_with_the_steps_and_put_back_from_there() {
    use dioxus::prelude::WritableExt as _;
    let dir = tempfile::tempdir().unwrap();
    let (engine, told) = stage(dir.path());
    let agent = crate::agent::over_engine(engine.clone());
    let before = engine.project.state().items.clone();
    let begun = agent
        .call("workflow.begin", json!({ "name": "lighting-from-chart", "args": told }))
        .expect("it begins");
    agent
        .call("workflow.step_done", json!({ "run": begun["run"], "step": "read" }))
        .expect("read");
    agent.call("lighting.start_show", json!({})).expect("a show");
    let mut room = Room::new(engine.clone(), 0);
    let ana = room.join(1, "Ana");
    room.pump();
    for (size, name) in [((402, 874), "phone.png"), ((1600, 900), "desktop.png")] {
        let (mut window, screen) = draw_at(ana.clone(), "Session", Some(room.hub.clone()), None, size);
        window.in_runtime(|| {
            let mut steps = screen.status.steps_open;
            steps.set(true);
        });
        let mut at = 1_000.0;
        let mut goes_on = |window: &mut headless_window::Headless, room: &mut Room| {
            for _ in 0..90 {
                at += 16.7;
                super::common::advance(16.7);
                window.in_runtime(|| screen.tick());
                room.pump();
                window.settle(at);
            }
            at
        };
        let now = goes_on(&mut window, &mut room);
        assert!(window.find("[data-testid=workflow-strip]").is_some(), "{name}: the run isn't shown");
        if name == "desktop.png" {
            click(&mut window, "[data-testid=workflow-restore]", now + 10.0);
            goes_on(&mut window, &mut room);
            assert!(window.find("[data-testid=workflow-strip]").is_none(), "it's still shown");
        }
    }
    assert_eq!(engine.project.state().items, before);
    assert!(agent.call("workflow.status", json!({})).unwrap()["abandoned"] == true);
}

/// Served by a running app's connection alone (`crate::agent`), not over an
/// engine by itself.
const RUNNING: [&str; 1] = ["song.tempo_from_recording"];

/// Everything a workflow names is there to be called.
#[test]
fn every_op_a_workflow_names_exists() {
    let dir = tempfile::tempdir().unwrap();
    let surface = crate::agent::over_engine(song(dir.path(), Vec::new(), Vec::new()));
    let is_module = |name: &str| surface.ops().iter().any(|op| op.module() == name);
    let mut missing = Vec::new();
    for workflow in workflows::shipped() {
        let mut names: Vec<&str> = Vec::new();
        for step in &workflow.steps {
            names.extend(step.uses.iter().map(String::as_str));
            names.extend(step.checks.iter().map(|check| check.read.as_str()));
        }
        // In the guide, `module.op` between backticks.
        names.extend(workflow.guide.split('`').skip(1).step_by(2).filter_map(|code| {
            let name = code.split([' ', '{', '(']).next()?;
            let (module, op) = name.split_once('.')?;
            (is_module(module) && !op.is_empty() && op != "*").then_some(name)
        }));
        missing.extend(
            names
                .into_iter()
                .filter(|name| surface.op(name).is_err() && !RUNNING.contains(name))
                .map(|name| format!("{}: {name}", workflow.name)),
        );
    }
    assert_eq!(missing, Vec::<String>::new());
}
