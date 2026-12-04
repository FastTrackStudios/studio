//! Lighting items through the engine: a project's lighting item (two lanes,
//! a few clips of the show's cues) reaches the lighting outlet through the
//! real graph as the DMX frames `lighting-item`'s pure function predicts,
//! and an edit to a clip shows from the next frame.

use std::collections::{BTreeMap, HashMap};

use dmx::{Dmx, Universe};
use dmx_encode::{PatchTable, encode_values};
use fixture::{Attribute, ChanId, ChannelMap, ColorChannel, Fixture, FixtureLibrary, FixtureType};
use item::{ItemId, KindPlayer};
use lighting_item::{Clip, ClipContent, ClipId, Contribution, Edit, Lane, LaneId, LightingItem, Target};
use lighting_item_player::{LightingItems, LightingSource};
use patch::{DmxAddress, Group, Patched};
use processor::Format;
use project::{Parts, ProjectState};
use project_graph::{Makes, Plays, Role};
use show::{CueId, CueListId, ShowDocument};
use show_cook::Stage;
use time::{Block, SampleRate, Samples};
use track::{Track, TrackId};
use transport::{TransportAction, TransportState};

const RATE: SampleRate = SampleRate::constant(48_000);
const HZ: u32 = show_player::DEFAULT_RATE_HZ;

/// A four-channel par: level, red, green, blue.
fn par() -> FixtureType {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    FixtureType::new(
        "Par",
        "4ch",
        ChannelMap::new(
            4,
            vec![(0, Attribute::Dimmer), colour(1, ColorChannel::Red), colour(2, ColorChannel::Green), colour(3, ColorChannel::Blue)],
        ),
    )
}

fn cue_values(cue: CueId) -> Vec<(Attribute, f32)> {
    let colour = if cue == CueId(1) { ColorChannel::Red } else { ColorChannel::Blue };
    vec![(Attribute::Dimmer, 1.0), (Attribute::ColorAdd { channel: colour }, 1.0)]
}

/// The show: cue 1 red, cue 2 blue, on all four pars.
fn show() -> ShowDocument {
    let cue = |id: u64| light_show::Cue {
        name: format!("cue {id}"),
        values: (1..=4)
            .flat_map(|chan| cue_values(CueId(id)).into_iter().map(move |(attr, value)| light_show::CueValue { chan, attr, value }))
            .collect(),
        ..light_show::Cue::default()
    };
    let list = light_show::CueList {
        name: "song".into(),
        cues: vec![cue(1), cue(2)],
        ..light_show::CueList::default()
    };
    ShowDocument {
        lists: vec![light_show::contract::list_to_contract(&list, CueListId(1), 1)],
        ..ShowDocument::default()
    }
}

/// Two lanes, Left and Right: red on Left fading in over two beats, blue on
/// Right at half from beat 4, fading out over its last four.
fn lights() -> LightingItem {
    let (left, right) = (LaneId(1), LaneId(2));
    let mut item = LightingItem {
        lanes: vec![
            Lane {
                target: Some(Target::Group("Left".into())),
                ..Lane::new(left, "Left")
            },
            Lane {
                target: Some(Target::Group("Right".into())),
                ..Lane::new(right, "Right")
            },
        ],
        clips: BTreeMap::new(),
    };
    let cue = |id| ClipContent::Cue {
        list: CueListId(1),
        cue: CueId(id),
    };
    for clip in [
        Clip {
            fade_in: 2.0,
            ..Clip::new(ClipId(1), left, 0.0, 8.0, cue(1))
        },
        Clip {
            intensity: 0.5,
            fade_out: 4.0,
            ..Clip::new(ClipId(2), right, 4.0, 8.0, cue(2))
        },
    ] {
        item = item.apply(&Edit::AddClip { clip }).unwrap();
    }
    item
}

fn project_of(item: &LightingItem) -> ProjectState {
    let (fixtures, refused) = FixtureLibrary::from_types([par()]);
    assert!(refused.is_empty());
    let pars = (1..=4_u16).map(|chan| Patched {
        addresses: vec![DmxAddress {
            universe: 1,
            start_channel: 1 + 4 * (chan - 1),
        }],
        ..Patched::new(Fixture {
            chan: u32::from(chan),
            fixture_type: "Par".into(),
            mode: "4ch".into(),
            name: String::new(),
        })
    });
    let groups = [
        Group {
            name: "Left".into(),
            chans: vec![1, 2],
        },
        Group {
            name: "Right".into(),
            chans: vec![3, 4],
        },
    ];
    ProjectState::from(Parts {
        tracks: vec![Track::new(TrackId(1), "Lights").into()],
        items: vec![item.item(ItemId(1), TrackId(1), 1.0, 8.0)],
        fixtures,
        patch: patch::Patch::from_parts("", pars, groups, []),
        show: show(),
        ..Parts::default()
    })
}

/// What the pure function predicts for frame `k`: the item's contributions
/// at the frame's last sample, each cue's values on its lane's group (the
/// dimmer at the clip's level), over the rest values, encoded.
fn predicted(project: &ProjectState, k: u64) -> [u8; 512] {
    let item = project.items.get(ItemId(1)).unwrap();
    let read = LightingItem::from_data(&item.data).unwrap();
    let shows = show_player::frame_start(k + 1, RATE.hz(), HZ) - 1;
    let at = RATE.seconds(Samples(shows as i64));
    let contributions: Vec<Contribution> = read.contributions(item, at, &project.tempo, &|_| None);
    let table = PatchTable::from_patch(&project.patch, &project.fixtures);
    let mut values: HashMap<(ChanId, Attribute), f32> = table.defaults();
    for c in &contributions {
        let ClipContent::Cue { cue, .. } = c.content else { panic!("cues only") };
        let Some(Target::Group(name)) = &c.target else { panic!("every lane has a group") };
        let on = &project.patch.groups().iter().find(|g| &g.name == name).unwrap().chans;
        for chan in on {
            for (attr, value) in cue_values(cue) {
                let value = if attr == Attribute::Dimmer { value * c.level as f32 } else { value };
                values.insert((*chan, attr), value);
            }
        }
    }
    let mut universe = Universe::new(1);
    for (u, channel, level) in encode_values(&table, &values) {
        if u == 1 {
            universe.levels[usize::from(channel)] = level;
        }
    }
    universe.levels
}

fn start(k: u64) -> u64 {
    show_player::frame_start(k, RATE.hz(), HZ)
}

#[test]
fn a_lighting_item_reaches_the_lighting_outlet_as_its_contributions_predict() {
    let project = project_of(&lights());
    // Evaluated inside the player's processor, as an offline render is.
    let source = LightingSource::offline();
    let part = LightingItems { rate: RATE, hz: HZ, source: source.clone() };
    let plays = [Plays {
        kind: part.kind(),
        outputs: part.outputs(),
    }];
    let described = project_graph::describe(&project, &Makes::players(&plays));
    assert!(described.has_node(&Role::LightingOutlet), "a track holding lighting items has the lighting outlet");

    // The transport, the player and the outlet, and what joins them.
    let format = Format {
        max_frames: 256,
        channels: 2,
        events: 64,
    };
    let (mut graph, mut real_time) = graph_engine::graph(format, 8);
    let (transport, transport_processor) = transport_engine::transport(TransportState::new(RATE, 120.0));
    let (processor, player) = part.player();
    let mut nodes = BTreeMap::new();
    nodes.insert(Role::Transport, graph.add(transport_processor).unwrap());
    nodes.insert(Role::Player { track: TrackId(1), kind: lighting_item::KIND }, graph.add_boxed(processor).unwrap());
    nodes.insert(Role::LightingOutlet, graph.add_outlet::<Dmx>().unwrap());
    for connection in described.connections() {
        if let (Some(from), Some(to)) = (nodes.get(&connection.from), nodes.get(&connection.to)) {
            graph.connect(*from, connection.output, *to, connection.input).unwrap();
        }
    }
    graph.commit().unwrap();
    // As the engine does on every change: what items play against, then the items.
    let follow = |project: &ProjectState| {
        source.set(Stage::from_project(&project.patch, &project.fixtures, &project.show), &project.show.lists);
        let items: Vec<&item::Item> = project.items.on(TrackId(1)).collect();
        player.follow(
            &items,
            &item::Song::new(&project.tempo, &project.timebases),
        );
    };
    follow(&project);
    transport.execute(TransportAction::Play).unwrap();

    let outlet = nodes[&Role::LightingOutlet];
    let mut universe = Universe::new(1);
    let mut block = Block::new(0, 256, RATE);
    let mut k = 0;
    let mut edited: Option<(ProjectState, u64)> = None;
    while k < 400 {
        real_time.process(&block).unwrap();
        let out = real_time.output::<Dmx>(outlet, 0).expect("the outlet's output");
        let events: Vec<_> = out.iter().copied().collect();
        // Every frame that starts in this block, checked once its events are in.
        while start(k) < block.end() {
            for event in events.iter().filter(|e| block.start + u64::from(e.offset) <= start(k)) {
                universe.levels[usize::from(event.channel)] = event.level;
            }
            let want = match &edited {
                Some((after, from)) if k >= *from => predicted(after, k),
                _ => predicted(&project, k),
            };
            assert_eq!(universe.levels, want, "frame {k}");
            k += 1;
        }
        for event in &events {
            universe.levels[usize::from(event.channel)] = event.level;
        }
        block = block.next();
        // At 4.5 s, the blue at full instead of half: from the next frame.
        if edited.is_none() && block.start >= 216_000 {
            let after = project_of(&lights().apply(&Edit::SetClipIntensity { clip: ClipId(2), intensity: 1.0 }).unwrap());
            follow(&after);
            // The next block sends the frame under the playhead at once; the
            // frame after it is the first wholly edited one.
            edited = Some((after, k));
        }
    }
}

/// Out to a rig: the engine (offline) opens the project, plays it, and the
/// lighting outlet's universe reaches the DMX output it's patched to (the
/// in-memory one: nothing here touches a network) as the frame under the
/// playhead the pure function predicts. Then a universe is listed and
/// unpatched through the same output.
#[test]
fn the_lighting_reaches_the_dmx_output_a_universe_is_patched_to() {
    use dmx_out::{DmxOut, DmxOutRef, Output, OutputAction, OutputKind, Sacn};
    use project::Project;
    use studio_engine::{Config, Output as Sound};
    use transport::Transport;

    let engine = studio_engine::start(Config {
        output: Sound::Offline,
        ..Config::default()
    })
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("lights.json");
    let project = project_of(&lights());
    std::fs::write(&path, serde_json::to_string(&project).unwrap()).unwrap();
    engine.open(&path).unwrap();
    let opened = engine.project.state();
    assert_eq!(opened.patch, project.patch, "the patch opened as it was described");

    let out: DmxOutRef = std::sync::Arc::new(dmx_out_fake::InstantDmxOut::new());
    out.execute(OutputAction::AddOutput {
        output: Output::new(1, OutputKind::Sacn(Sacn::default())),
    })
    .unwrap();
    engine.set_dmx_out(Some(out.clone()));
    assert_eq!(engine.dmx_out().unwrap().outputs().all().map(|o| o.universe).collect::<Vec<_>>(), [1], "universe 1 goes out");

    engine.transport.execute(TransportAction::Play).unwrap();
    // 5 s: the red on Left full, the blue on Right fading out.
    let mut samples = Vec::with_capacity(2 * 240_000);
    engine.render_into(240_000, &mut samples).unwrap();
    let k = (240_000 - 1) * u64::from(HZ) / u64::from(RATE.hz());
    let want = predicted(&opened, k);
    assert!(want.iter().any(|level| *level > 0), "something is lit at 5 s");
    // The outlet's universes reach the control side on their own thread:
    // offer until they're there (a later time each go, so the limiter lets
    // a changed frame through), for at most a few seconds.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut at = 10.0;
    while out.last_sent(1) != Some(want) && std::time::Instant::now() < deadline {
        engine.send_lights(at);
        at += 1.0;
        std::thread::yield_now();
    }
    assert_eq!(out.last_sent(1), Some(want), "the frame under the playhead, on the wire");

    engine.dmx_out().unwrap().execute(OutputAction::RemoveOutput { universe: 1 }).unwrap();
    assert_eq!(engine.dmx_out().unwrap().outputs().all().count(), 0);
}

/// The engine says what its lights are: the universes the lighting outlet
/// last published, the bytes DMX out sends. Played offline a block at a
/// time, the red cue's level is in the pars' bytes; none before it plays.
#[test]
fn the_engine_reads_out_the_lights_it_sends() {
    use project::Project as _;
    use studio_engine::{Config, EngineAction, Output};

    let engine = studio_engine::start(Config { output: Output::Offline, block_frames: 512, ..Config::default() }).expect("the offline output opens");
    assert_eq!(engine.lights(), None, "no lighting yet");
    engine.project.execute_all(project_of(&lights()).building_actions()).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    // A second of it, a tenth at a time (as a window's frames ask): the
    // red cue has faded in on Left.
    let mut rendered = Vec::new();
    for _ in 0..20 {
        engine.render_into(4_800, &mut rendered).unwrap();
    }
    let lights = engine.lights().expect("a project with lighting has lights");
    let universe = lights.universe(1).expect("universe 1 is patched");
    assert!(universe[0] > 200, "par 1's level: the red cue at full ({})", universe[0]);
    assert!(universe[1] > 200, "par 1's red ({})", universe[1]);
}

/// Output patching by name (`dmx_output.*`, `dmx_output_read.*`): refused
/// as not served while no DMX output is set; once one is, a universe is
/// patched, listed, and refused when it's outside DMX's universes.
#[test]
fn dmx_outputs_are_patched_and_listed_by_name() {
    use studio_engine::{Config, Output as Sound};
    let engine = studio_engine::start(Config { output: Sound::Offline, ..Config::default() }).unwrap();
    let run = |name: &str, mut value: serde_json::Value| {
        value["action"] = serde_json::json!(name);
        let body: action_call::Value = serde_json::from_value(value).unwrap();
        engine.run(actions::Request { by: session::Author::LOCAL, action: actions::Action::from_value(body).unwrap() })
    };
    let refused = run("dmx_output_read.list_outputs", serde_json::json!({})).unwrap_err();
    assert!(refused.to_string().contains("dmx_output_read.list_outputs"), "not served, by name: {refused}");
    engine.set_dmx_out(Some(std::sync::Arc::new(dmx_out_fake::InstantDmxOut::new())));
    let output = dmx_out::Output::new(2, dmx_out::OutputKind::Sacn(dmx_out::Sacn::default()));
    run("dmx_output.add_output", serde_json::json!({ "output": output })).expect("universe 2 goes out");
    let listed = run("dmx_output_read.list_outputs", serde_json::json!({})).unwrap().unwrap();
    assert!(listed.to_string().contains("\"universe\":2"), "{listed}");
    assert!(run("dmx_output.remove_output", serde_json::json!({"universe": 0})).is_err(), "no universe 0");
}

/// Flashes on par 1 over two seconds of an 8 Hz strobe on the Left pars
/// (the item starts at 1 s; the wire read each frame from 1 s to 3 s), with
/// the show's strobe ceiling at `ceiling` Hz (none: the default).
fn flashes_under(ceiling: Option<f32>) -> usize {
    use project::Project as _;
    use studio_engine::{Config, EngineAction, Output};
    let mut item = LightingItem { lanes: vec![Lane { target: Some(Target::Group("Left".into())), ..Lane::new(LaneId(1), "Left") }], clips: BTreeMap::new() };
    // Cue 1 (the pars at full) a sixteenth of a second every eighth: 8 Hz.
    for n in 0..24 {
        let flash = Clip::new(ClipId(n + 1), LaneId(1), n as f64 * 0.125, 0.0625, ClipContent::Cue { list: CueListId(1), cue: CueId(1) });
        item = item.apply(&Edit::AddClip { clip: flash }).unwrap();
    }
    let engine = studio_engine::start(Config { output: Output::Offline, block_frames: 512, ..Config::default() }).expect("the offline output opens");
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    if let Some(max_hz) = ceiling {
        let ceiling: project::ProjectAction = serde_json::from_value(serde_json::json!({ "action": "set_strobe", "max_hz": max_hz, "enabled": true })).expect("light_safety.set_strobe");
        engine.project.execute(ceiling).unwrap();
    }
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    let (mut rendered, mut was, mut flashes) = (Vec::new(), 0u8, 0);
    engine.render_into(u64::from(RATE.hz()), &mut rendered).unwrap();
    for _ in 0..(2 * HZ) {
        engine.render_into(u64::from(RATE.hz() / HZ), &mut rendered).unwrap();
        let now = engine.lights().and_then(|lights| lights.universe(1).map(|u| u[0])).unwrap_or(0);
        flashes += usize::from(was < 64 && now >= 128);
        was = now;
    }
    flashes
}

/// The show's strobe ceiling reaches the wire (`light_safety`): a strobe
/// flashing at 8 Hz is held to the ceiling's flashes in the bytes the
/// engine sends.
#[test]
fn a_strobe_over_the_ceiling_is_held_to_it_in_the_bytes() {
    let free = flashes_under(None);
    assert!(free >= 6, "the strobe flashes several times a second under the default ceiling: {free} in 2 s");
    let held = flashes_under(Some(1.0));
    assert!(held <= 3, "at most a flash a second (and one at the start): {held} in 2 s");
}

/// The Left pars' bytes (dimmer, red, green, blue of par 1) after `seconds`
/// more of `engine`.
fn par_one(engine: &studio_engine::Engine, seconds: f64) -> [u8; 4] {
    let mut rendered = Vec::new();
    engine.render_into((f64::from(RATE.hz()) * seconds) as u64, &mut rendered).unwrap();
    let lights = engine.lights().expect("a project with lighting has lights");
    let universe = lights.universe(1).expect("universe 1 is patched");
    [universe[0], universe[1], universe[2], universe[3]]
}

/// The show's typed palettes reach the wire (`palette`, #868): a clip that
/// names the slot `Primary` plays the scheme in use's colour for it, and
/// choosing another scheme re-colours it from the next frame.
#[test]
fn a_scheme_in_use_colours_what_names_its_slot() {
    use project::Project as _;
    use studio_engine::{Config, EngineAction, Output};
    let mut item = LightingItem { lanes: vec![Lane { target: Some(Target::Group("Left".into())), ..Lane::new(LaneId(1), "Left") }], clips: BTreeMap::new() };
    let primary = ClipContent::Preset { kind: lighting_item::PresetKind::Set, name: "primary".into(), palettes: lighting_item::Palettes { colour: Some("Primary".into()), level: Some(1.0), ..lighting_item::Palettes::default() } };
    item = item.apply(&Edit::AddClip { clip: Clip::new(ClipId(1), LaneId(1), 0.0, 8.0, primary) }).unwrap();
    let engine = studio_engine::start(Config { output: Output::Offline, block_frames: 512, ..Config::default() }).expect("the offline output opens");
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    let action = |json: serde_json::Value| -> project::ProjectAction { serde_json::from_value(json).expect("a palette action") };
    for json in [
        serde_json::json!({ "action": "add_palette", "palette": { "name": "Red", "body": { "kind": "colour", "red": 1.0, "green": 0.0, "blue": 0.0 } } }),
        serde_json::json!({ "action": "add_palette", "palette": { "name": "Blue", "body": { "kind": "colour", "red": 0.0, "green": 0.0, "blue": 1.0 } } }),
        serde_json::json!({ "action": "add_scheme", "scheme": { "name": "Fire", "slots": { "Primary": "Red" } } }),
        serde_json::json!({ "action": "add_scheme", "scheme": { "name": "Ice", "slots": { "Primary": "Blue" } } }),
        serde_json::json!({ "action": "set_scheme", "scheme": "Fire" }),
    ] {
        engine.project.execute(action(json)).unwrap();
    }
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    // The item starts at 1 s; half a second into it.
    let fire = par_one(&engine, 1.5);
    assert!(fire[0] > 200 && fire[1] > 200 && fire[3] < 30, "Fire's Primary, red: {fire:?}");
    engine.project.execute(action(serde_json::json!({ "action": "set_scheme", "scheme": "Ice" }))).unwrap();
    let ice = par_one(&engine, 0.1);
    assert!(ice[3] > 200 && ice[1] < 30, "Ice's Primary, blue: {ice:?}");
}
