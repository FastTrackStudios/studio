//! Lighting items through the engine: a project's lighting item (two lanes,
//! a few clips of the show's cues) reaches the lighting outlet through the
//! real graph as the DMX frames `lighting-item`'s pure function predicts,
//! and an edit to a clip shows from the next frame.

use super::studio_parts;
use std::collections::{BTreeMap, HashMap};

use dmx::{Dmx, Universe};
use dmx_encode::{PatchTable, encode_values};
use fixture::{Attribute, ChanId, ChannelMap, ColorChannel, Fixture, FixtureLibrary, FixtureType};
use item::{ItemId, KindPlayer};
use lighting_item::{Clip, ClipContent, ClipId, Contribution, Edit, Lane, LaneId, LightingItem};
use lighting_item_player::{LightingItems, LightingSource};
use palette::Target;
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
            vec![
                (0, Attribute::Dimmer),
                colour(1, ColorChannel::Red),
                colour(2, ColorChannel::Green),
                colour(3, ColorChannel::Blue),
            ],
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
            .flat_map(|chan| {
                cue_values(CueId(id))
                    .into_iter()
                    .map(move |(attr, value)| light_show::CueValue { chan, attr, value })
            })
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
        let ClipContent::Cue { cue, .. } = c.content else {
            panic!("cues only")
        };
        let Some(Target::Group(name)) = &c.target else {
            panic!("every lane has a group")
        };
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
    let part = LightingItems {
        rate: RATE,
        hz: HZ,
        source: source.clone(),
    };
    let plays = [Plays {
        kind: part.kind(),
        outputs: part.outputs(),
    }];
    let described = project_graph::describe(&project, &Makes::players(&plays));
    assert!(
        described.has_node(&Role::LightingOutlet),
        "a track holding lighting items has the lighting outlet"
    );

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
    nodes.insert(
        Role::Player {
            track: TrackId(1),
            kind: lighting_item::KIND,
        },
        graph.add_boxed(processor).unwrap(),
    );
    nodes.insert(Role::LightingOutlet, graph.add_outlet::<Dmx>().unwrap());
    for connection in described.connections() {
        // The plain outlet here has no on-stop, so no timeline input.
        if connection.to == Role::LightingOutlet && connection.input == "timeline" {
            continue;
        }
        if let (Some(from), Some(to)) = (nodes.get(&connection.from), nodes.get(&connection.to)) {
            graph.connect(*from, connection.output, *to, connection.input).unwrap();
        }
    }
    graph.commit().unwrap();
    // As the engine does on every change: what items play against, then the items.
    let follow = |project: &ProjectState| {
        source.set(
            Stage::from_project(&project.patch, &project.fixtures, &project.show),
            &project.show.lists,
        );
        let items: Vec<&item::Item> = project.items.on(TrackId(1)).collect();
        player.follow(&items, &item::Song::new(&project.tempo, &project.timebases));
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
            let after = project_of(
                &lights()
                    .apply(&Edit::SetClipIntensity {
                        clip: ClipId(2),
                        intensity: 1.0,
                    })
                    .unwrap(),
            );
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
    use crate::{Config, Output as Sound};
    use dmx_out::{DmxOut, DmxOutRef, Output, OutputAction, OutputKind, Sacn};
    use project::Project;
    use transport::Transport;

    let engine = studio_parts::start(Config {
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
    assert_eq!(
        engine.dmx_out().unwrap().outputs().all().map(|o| o.universe).collect::<Vec<_>>(),
        [1],
        "universe 1 goes out"
    );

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

    engine
        .dmx_out()
        .unwrap()
        .execute(OutputAction::RemoveOutput { universe: 1 })
        .unwrap();
    assert_eq!(engine.dmx_out().unwrap().outputs().all().count(), 0);
}

/// The engine says what its lights are: the universes the lighting outlet
/// last published, the bytes DMX out sends. Played offline a block at a
/// time, the red cue's level is in the pars' bytes; none before it plays.
#[test]
fn the_engine_reads_out_the_lights_it_sends() {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;

    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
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
    use crate::{Config, Output as Sound};
    let engine = studio_parts::start(Config {
        output: Sound::Offline,
        ..Config::default()
    })
    .unwrap();
    let run = |name: &str, mut value: serde_json::Value| {
        value["action"] = serde_json::json!(name);
        let body: action_call::Value = serde_json::from_value(value).unwrap();
        engine.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
    };
    let refused = run("dmx_output_read.list_outputs", serde_json::json!({})).unwrap_err();
    assert!(
        refused.to_string().contains("dmx_output_read.list_outputs"),
        "not served, by name: {refused}"
    );
    engine.set_dmx_out(Some(std::sync::Arc::new(dmx_out_fake::InstantDmxOut::new())));
    let output = dmx_out::Output::new(2, dmx_out::OutputKind::Sacn(dmx_out::Sacn::default()));
    run("dmx_output.add_output", serde_json::json!({ "output": output })).expect("universe 2 goes out");
    let listed = run("dmx_output_read.list_outputs", serde_json::json!({})).unwrap().unwrap();
    assert!(listed.to_string().contains("\"universe\":2"), "{listed}");
    assert!(
        run("dmx_output.remove_output", serde_json::json!({"universe": 0})).is_err(),
        "no universe 0"
    );
}

/// Flashes on par 1 over two seconds of an 8 Hz strobe on the Left pars
/// (the item starts at 1 s; the wire read each frame from 1 s to 3 s), with
/// the show's strobe ceiling at `ceiling` Hz (none: the default); and what
/// `lights_read.safety` says after.
fn flashes_under(ceiling: Option<f32>) -> (usize, serde_json::Value) {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let mut item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(LaneId(1), "Left")
        }],
        clips: BTreeMap::new(),
    };
    // Cue 1 (the pars at full) a sixteenth of a second every eighth: 8 Hz.
    for n in 0..24 {
        let flash = Clip::new(
            ClipId(n + 1),
            LaneId(1),
            n as f64 * 0.125,
            0.0625,
            ClipContent::Cue {
                list: CueListId(1),
                cue: CueId(1),
            },
        );
        item = item.apply(&Edit::AddClip { clip: flash }).unwrap();
    }
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    if let Some(max_hz) = ceiling {
        let ceiling: project::ProjectAction =
            serde_json::from_value(serde_json::json!({ "action": "set_strobe", "max_hz": max_hz, "enabled": true }))
                .expect("light_safety.set_strobe");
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
    let safety = press(&engine, serde_json::json!({ "action": "lights_read.safety" }));
    (flashes, safety)
}

/// The show's strobe ceiling reaches the wire (`light_safety`): a strobe
/// flashing at 8 Hz is held to the ceiling's flashes in the bytes the
/// engine sends, and the engine says it's holding them.
#[test]
fn a_strobe_over_the_ceiling_is_held_to_it_in_the_bytes() {
    let (free, safety) = flashes_under(None);
    assert_eq!(
        (&safety["panic"], &safety["strobes_off"], &safety["ever"]["flashes"]),
        (&false.into(), &false.into(), &0.into()),
        "{safety}"
    );
    assert!(
        free >= 6,
        "the strobe flashes several times a second under the default ceiling: {free} in 2 s"
    );
    let (held, safety) = flashes_under(Some(1.0));
    assert!(
        safety["ever"]["flashes"].as_u64() > Some(0) && safety["ever"]["heads_dark"] == 0,
        "{safety}"
    );
    assert!(held <= 3, "at most a flash a second (and one at the start): {held} in 2 s");
}

/// The Left pars' bytes (dimmer, red, green, blue of par 1) after `seconds`
/// more of `engine`.
fn par_one(engine: &crate::Engine, seconds: f64) -> [u8; 4] {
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
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let mut item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(LaneId(1), "Left")
        }],
        clips: BTreeMap::new(),
    };
    let primary = ClipContent::Preset {
        kind: lighting_item::PresetKind::Set,
        name: "primary".into(),
        palettes: lighting_item::Palettes {
            colour: Some("Primary".into()),
            level: Some(1.0),
            ..lighting_item::Palettes::default()
        },
    };
    item = item
        .apply(&Edit::AddClip {
            clip: Clip::new(ClipId(1), LaneId(1), 0.0, 8.0, primary),
        })
        .unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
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
    engine
        .project
        .execute(action(serde_json::json!({ "action": "set_scheme", "scheme": "Ice" })))
        .unwrap();
    let ice = par_one(&engine, 0.1);
    assert!(ice[3] > 200 && ice[1] < 30, "Ice's Primary, blue: {ice:?}");
}

/// A pseudo-terminal's two ends: the master to read, the slave's path to
/// give the engine as its USB port (never a device already on the machine).
#[cfg(target_os = "linux")]
fn pty() -> (std::fs::File, String) {
    use std::os::fd::FromRawFd as _;
    // SAFETY: posix_openpt returns a new descriptor or -1; grantpt,
    // unlockpt and ptsname_r are given it and a buffer of the length passed.
    unsafe {
        let master = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(master >= 0, "a pseudo-terminal");
        assert_eq!(libc::grantpt(master), 0);
        assert_eq!(libc::unlockpt(master), 0);
        let mut name = [0 as libc::c_char; 128];
        assert_eq!(libc::ptsname_r(master, name.as_mut_ptr(), name.len()), 0);
        let path = std::ffi::CStr::from_ptr(name.as_ptr()).to_str().unwrap().to_string();
        (std::fs::File::from_raw_fd(master), path)
    }
}

/// The launch's `--dmx-usb`, end to end: the engine started with the
/// outputs' sender (`DmxOutput::Sender`, as `studio --dmx-usb` starts it),
/// universe 1 patched to a USB port by the same action the app runs, and a
/// lighting item playing: the bytes the port carries are the start code and
/// the universe the outlet holds under the playhead. The port is a
/// pseudo-terminal opened by the real serial code (250 kbaud 8N2).
#[cfg(target_os = "linux")]
#[test]
fn a_lighting_item_playing_reaches_a_usb_ports_bytes() {
    use crate::{Config, DmxOutput, Output as Sound};
    use dmx_out::DmxOut as _;
    use std::io::Read as _;
    use transport::Transport as _;

    let (mut master, port) = pty();
    let engine = studio_parts::start(Config {
        output: Sound::Offline,
        dmx: DmxOutput::Sender,
        ..Config::default()
    })
    .unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("lights.json");
    std::fs::write(&path, serde_json::to_string(&project_of(&lights())).unwrap()).unwrap();
    engine.open(&path).unwrap();

    let output = dmx_out::Output::new(
        1,
        dmx_out::OutputKind::Usb(dmx_out::Usb::new(dmx_out::UsbDevice::Path(port.clone()))),
    );
    let call: action_call::Value =
        serde_json::from_value(serde_json::json!({"action": "dmx_output.add_output", "output": output})).unwrap();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(call).unwrap(),
        })
        .expect("universe 1 patched to the USB port");

    // Every 513 bytes the port carries, as they come.
    let (tx, frames) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        loop {
            let mut frame = vec![0_u8; 513];
            if master.read_exact(&mut frame).is_err() || tx.send(frame).is_err() {
                return;
            }
        }
    });

    engine.transport.execute(TransportAction::Play).unwrap();
    let mut samples = Vec::with_capacity(2 * 240_000);
    engine.render_into(240_000, &mut samples).unwrap();
    let want = *engine.lights().expect("lighting").universe(1).expect("universe 1 is patched");
    assert!(want.iter().any(|level| *level > 0), "something is lit at 5 s");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut at = 10.0;
    let mut heard = None;
    while std::time::Instant::now() < deadline {
        engine.send_lights(at);
        at += 1.0;
        if let Ok(frame) = frames.recv_timeout(std::time::Duration::from_millis(100))
            && frame[1..] == want[..]
        {
            heard = Some(frame);
            break;
        }
    }
    let frame = heard.expect("the lit universe on the port within 5 s");
    assert_eq!(frame[0], 0, "the start code first");

    let status = engine.dmx_out().unwrap().status();
    let usb = status.universes[0].usb.clone().expect("universe 1 has a port");
    assert!(usb.connected, "{status:?}");
    assert_eq!(usb.path.as_deref(), Some(port.as_str()));
    assert_eq!(status.universes[0].protocols, [dmx_out::Protocol::Usb]);
}

/// The engine rendering `seconds` offline, a tenth at a time.
fn render_for(engine: &crate::Engine, seconds: f64) {
    let mut rendered = Vec::new();
    for _ in 0..(seconds * 10.0).round() as u32 {
        engine.render_into(4_800, &mut rendered).unwrap();
    }
}

/// An engine playing the lit item, its on-stop set by the action
/// (`light_safety.set_on_stop`), played two seconds: its outlet's universe 1.
fn playing_with(on_stop: serde_json::Value) -> (crate::Engine, [u8; 512]) {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.project.execute_all(project_of(&lights()).building_actions()).unwrap();
    set_on_stop(&engine, on_stop);
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render_for(&engine, 2.0);
    let show = universe_one(&engine);
    assert!(show.iter().any(|level| *level > 200), "lit while it plays");
    (engine, show)
}

/// Stop where it is: the transport's own stop (the engine's, by its
/// device's default, then returns the playhead to where play started).
fn stop_in_place(engine: &crate::Engine) {
    use transport::Transport as _;
    engine.transport.execute(TransportAction::Stop).unwrap();
}

/// Stop as Stop does in the app: back to where play started.
fn stop(engine: &crate::Engine) {
    engine.execute(crate::EngineAction::Transport(TransportAction::Stop)).unwrap();
}

fn universe_one(engine: &crate::Engine) -> [u8; 512] {
    *engine.lights().unwrap().universe(1).unwrap()
}

/// On-stop (#1159), in the engine: `Hold` keeps the last frame on the wire
/// (stopped where it was).
#[test]
fn on_stop_hold_keeps_the_last_frame() {
    let (engine, show) = playing_with(serde_json::json!("Hold"));
    stop_in_place(&engine);
    render_for(&engine, 1.0);
    assert_eq!(universe_one(&engine), show);
}

/// With the app's Stop (back to where play started, where this show is
/// dark), `Hold` still keeps the frame sent before the stop: the return
/// doesn't change the lights. The next Play resumes from the playhead: the
/// show's frame there, the same as an engine whose rule is black gives.
#[test]
fn on_stop_hold_keeps_the_frame_through_the_return_to_where_play_started() {
    let (held, show) = playing_with(serde_json::json!("Hold"));
    stop(&held);
    render_for(&held, 1.0);
    assert_eq!(
        universe_one(&held),
        show,
        "the lit frame, though the playhead went back to a dark start"
    );
    let (black, _) = playing_with(serde_json::json!("Black"));
    stop(&black);
    render_for(&black, 1.0);
    for engine in [&held, &black] {
        engine.execute(crate::EngineAction::Transport(TransportAction::Play)).unwrap();
        render_for(engine, 0.1);
    }
    assert_ne!(universe_one(&held), show, "playing again from the start");
    assert_eq!(
        universe_one(&held),
        universe_one(&black),
        "the show's frame at the playhead, either rule"
    );
}

/// The show ends on a held frame, and the desk's black out and the panic
/// reach the wire without a Play; let go, the frame is back.
#[test]
fn black_out_and_panic_reach_the_lights_after_a_stop() {
    let presses = [
        (
            serde_json::json!({ "action": "playback.hold_over_show", "on": true }),
            serde_json::json!({ "action": "playback.hold_over_show", "on": false }),
        ),
        (
            serde_json::json!({ "action": "light_safety.panic" }),
            serde_json::json!({ "action": "light_safety.clear_panic" }),
        ),
    ];
    let (engine, show) = playing_with(serde_json::json!("Hold"));
    stop(&engine);
    render_for(&engine, 1.0);
    for (on, off) in presses {
        press(&engine, on.clone());
        render_for(&engine, 0.5);
        assert_eq!(universe_one(&engine)[..100], [0; 100], "dark: {on}");
        press(&engine, off);
        render_for(&engine, 0.5);
        assert_eq!(universe_one(&engine), show, "as the stop left it, after {on}");
    }
}

/// The project's on-stop, by its action (`light_safety.set_on_stop`).
fn set_on_stop(engine: &crate::Engine, on_stop: serde_json::Value) {
    let call: action_call::Value =
        serde_json::from_value(serde_json::json!({"action": "light_safety.set_on_stop", "on_stop": on_stop})).unwrap();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(call).unwrap(),
        })
        .expect("the rule is set");
}

/// `Black`: every channel zero on the next frame after the stop; play again
/// and the show's frame is back on the next frame. Through an output too
/// (the in-memory one, patched to a USB port), so it holds for every kind.
#[test]
fn on_stop_black_is_zero_after_the_stop_and_play_brings_the_show_back() {
    use dmx_out::{DmxOut, DmxOutRef, Output, OutputAction, OutputKind, Usb, UsbDevice};
    let (engine, show) = playing_with(serde_json::json!("Black"));
    let out: DmxOutRef = std::sync::Arc::new(dmx_out_fake::InstantDmxOut::new());
    out.execute(OutputAction::AddOutput {
        output: Output::new(1, OutputKind::Usb(Usb::new(UsbDevice::Path("/dev/fake".into())))),
    })
    .unwrap();
    engine.set_dmx_out(Some(out.clone()));
    engine.send_lights(10.0);
    assert_eq!(out.last_sent(1), Some(show), "the show on the output while it plays");

    stop_in_place(&engine);
    render_for(&engine, 0.1);
    assert_eq!(universe_one(&engine), [0; 512], "black on the next frame, where the show is lit");
    engine.send_lights(11.0);
    assert_eq!(out.last_sent(1), Some([0; 512]), "and on the output");

    // Played again from where it stopped, the show's frame is back at once.
    engine.execute(crate::EngineAction::Transport(TransportAction::Play)).unwrap();
    render_for(&engine, 0.1);
    let back = universe_one(&engine);
    assert!(
        back.iter().zip(&show).all(|(now, was)| now.abs_diff(*was) <= 8),
        "the show's frame back at once"
    );
    engine.send_lights(12.0);
    assert_eq!(out.last_sent(1), Some(back));
}

/// `FadeToBlack { seconds: 1.0 }`: about half after half a second, zero after one.
#[test]
fn on_stop_fades_to_black_over_its_seconds() {
    let (engine, show) = playing_with(serde_json::json!({"FadeToBlack": {"seconds": 1.0}}));
    let lit = show.iter().copied().max().unwrap();
    stop_in_place(&engine);
    render_for(&engine, 0.5);
    let half = universe_one(&engine).iter().copied().max().unwrap();
    let ratio = f32::from(half) / f32::from(lit);
    assert!((0.4..=0.6).contains(&ratio), "about half after half a second: {half} of {lit}");
    render_for(&engine, 0.6);
    assert_eq!(universe_one(&engine), [0; 512], "black after a second");
}

/// A head beside the pars, its shutter open at the top of its range: with
/// `on_stop_keeps_heads` a stop dims the pars and leaves the head pointing
/// where it did, its shutter open. Without it every channel goes down
/// together, the head's too, as it always did.
#[test]
fn an_on_stop_leaves_a_head_where_it_points() {
    use project::Project as _;
    let head = {
        let channels = ChannelMap::new(
            4,
            vec![
                (0, Attribute::Pan),
                (1, Attribute::Tilt),
                (2, Attribute::Strobe),
                (3, Attribute::Dimmer),
            ],
        );
        let mut head = FixtureType::new("Head", "4ch", channels);
        head.modes.get_mut("4ch").unwrap().rest = vec![(0, 200), (1, 90), (2, 255)];
        head
    };
    for on_stop in [serde_json::json!("Black"), serde_json::json!({"FadeToBlack": {"seconds": 1.0}})] {
        let (engine, _) = playing_with(on_stop);
        keep_heads(&engine, true);
        let fixture = Fixture {
            chan: 9,
            fixture_type: "Head".into(),
            mode: "4ch".into(),
            name: String::new(),
        };
        let address = Some(DmxAddress {
            universe: 1,
            start_channel: 101,
        });
        engine
            .project
            .execute_all(vec![
                fixture::FixtureAction::AddType {
                    fixture_type: head.clone(),
                }
                .into(),
                patch::PatchAction::AddFixture {
                    fixture,
                    address,
                    force: false,
                }
                .into(),
            ])
            .unwrap();
        render_for(&engine, 0.2);
        let aimed = |engine: &crate::Engine| universe_one(engine)[100..103].to_vec();
        assert_eq!(aimed(&engine), [200, 90, 255]);
        stop_in_place(&engine);
        for tenth in 1..=12 {
            render_for(&engine, 0.1);
            assert_eq!(aimed(&engine), [200, 90, 255], "{tenth} tenths of a second after the stop");
        }
        assert!(universe_one(&engine)[..100].iter().all(|level| *level == 0), "the pars are dark");
        // Asked not to any more: the next stop takes every channel down.
        keep_heads(&engine, false);
        engine.execute(crate::EngineAction::Transport(TransportAction::Play)).unwrap();
        render_for(&engine, 0.2);
        assert_eq!(aimed(&engine), [200, 90, 255]);
        stop_in_place(&engine);
        render_for(&engine, 1.2);
        assert_eq!(universe_one(&engine), [0; 512], "nothing kept");
    }
}

/// The rule by its action (`light_safety.set_on_stop_keeps_heads`).
fn keep_heads(engine: &crate::Engine, keep: bool) {
    press(
        engine,
        serde_json::json!({ "action": "light_safety.set_on_stop_keeps_heads", "keep": keep }),
    );
}

/// What an on-stop may leave alone: aims always; a shutter, wheels, zoom,
/// focus and iris where a dimmer takes the light away; never a channel nobody
/// named, nor one that's light to another fixture over it.
#[test]
fn only_what_is_known_not_to_be_light_stays_on_a_stop() {
    let slot = |offset, attr| (offset, attr);
    let mover = |last| {
        ChannelMap::new(
            9,
            vec![
                slot(0, Attribute::Pan),
                slot(1, Attribute::PanFine),
                slot(2, Attribute::Tilt),
                slot(3, Attribute::Strobe),
                slot(4, Attribute::ColorWheel { slot: 0 }),
                slot(5, Attribute::Zoom),
                slot(6, Attribute::Custom("Lamp".into())),
                slot(7, last),
            ],
        )
    };
    let types = [
        FixtureType::new("Spot", "m", mover(Attribute::Dimmer)),
        FixtureType::new("Discharge", "m", mover(Attribute::Iris)),
        par(),
    ];
    let (fixtures, _) = FixtureLibrary::from_types(types);
    // The par is patched over the last head's pan and its fine channel.
    let at = [("Spot", "m", 1), ("Discharge", "m", 21), ("Spot", "m", 41), ("Par", "4ch", 39)];
    let patched = (1..).zip(at).map(|(chan, (kind, mode, start_channel))| Patched {
        addresses: vec![DmxAddress {
            universe: 1,
            start_channel,
        }],
        ..Patched::new(Fixture {
            chan,
            fixture_type: kind.into(),
            mode: mode.into(),
            name: String::new(),
        })
    });
    let parts = Parts {
        fixtures,
        patch: patch::Patch::from_parts("", patched, [], []),
        ..Parts::default()
    };
    let limit: light_safety::MovementLimit =
        serde_json::from_value(serde_json::json!({ "target": { "Chans": [1] }, "max_deg_per_second": 100.0 })).unwrap();
    let steady = |on_stop_keeps_heads, movement| {
        let safety = light_safety::SafetyRules {
            on_stop_keeps_heads,
            movement,
            ..light_safety::SafetyRules::default()
        };
        let project = ProjectState::from(Parts { safety, ..parts.clone() });
        let mut steady: Vec<u16> = crate::parts::lighting::steady_channels(&show_import::pairing::rig(&project))
            .into_iter()
            .map(|(_, channel)| channel)
            .collect();
        steady.sort_unstable();
        steady
    };
    assert_eq!(steady(true, vec![]), [0, 1, 2, 3, 4, 5, 20, 21, 22, 42, 43, 44, 45]);
    assert_eq!(
        steady(false, vec![limit]),
        [0, 1, 2, 20, 21, 22, 42],
        "aims alone, so no head swings past its limits"
    );
    assert_eq!(steady(false, vec![]), Vec::<u16>::new(), "as every show was");
}

/// A head at 100 degrees a second at most, asked from straight down to 100
/// degrees two seconds in: its bytes on channels 1 to 5.
fn slow_head(rules: &[serde_json::Value]) -> crate::Engine {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let map = ChannelMap::new(
        5,
        vec![
            (0, Attribute::Pan),
            (1, Attribute::PanFine),
            (2, Attribute::Tilt),
            (3, Attribute::TiltFine),
            (4, Attribute::Dimmer),
        ],
    );
    let (fixtures, _) = FixtureLibrary::from_types([FixtureType::new("Head", "5ch", map)]);
    let head = Patched {
        addresses: vec![DmxAddress {
            universe: 1,
            start_channel: 1,
        }],
        ..Patched::new(Fixture {
            chan: 1,
            fixture_type: "Head".into(),
            mode: "5ch".into(),
            name: String::new(),
        })
    };
    let cue = |tilt: f32| light_show::Cue {
        values: [(Attribute::Dimmer, 1.0), (Attribute::Pan, 0.0), (Attribute::Tilt, tilt)]
            .into_iter()
            .map(|(attr, value)| light_show::CueValue { chan: 1, attr, value })
            .collect(),
        ..light_show::Cue::default()
    };
    let list = light_show::CueList {
        name: "aims".into(),
        cues: vec![cue(0.0), cue(100.0)],
        ..light_show::CueList::default()
    };
    let mut item = LightingItem {
        lanes: vec![Lane::new(LaneId(1), "Aims")],
        clips: BTreeMap::new(),
    };
    for (n, start) in [(1, 0.0), (2, 4.0)] {
        let content = ClipContent::Cue {
            list: CueListId(1),
            cue: CueId(n),
        };
        item = item
            .apply(&Edit::AddClip {
                clip: Clip::new(ClipId(u32::try_from(n).unwrap()), LaneId(1), start, 4.0, content),
            })
            .unwrap();
    }
    let project = ProjectState::from(Parts {
        tracks: vec![Track::new(TrackId(1), "Lights").into()],
        items: vec![item.item(ItemId(1), TrackId(1), 0.0, 4.0)],
        fixtures,
        patch: patch::Patch::from_parts("", [head], [], []),
        show: ShowDocument {
            lists: vec![light_show::contract::list_to_contract(&list, CueListId(1), 1)],
            ..ShowDocument::default()
        },
        ..Parts::default()
    });
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.project.execute_all(project.building_actions()).unwrap();
    press(
        &engine,
        serde_json::json!({ "action": "light_safety.set_movement", "movement": [{ "target": { "Chans": [1] }, "max_deg_per_second": 100.0 }] }),
    );
    for rule in rules {
        press(&engine, rule.clone());
    }
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    engine
}

/// A stop takes the playhead back to where the head is asked to point
/// elsewhere: the wire holds the stop's frame, and Play goes on from its aim
/// at the head's speed, lit, never from where the head would have got to.
#[test]
fn a_limited_head_goes_on_from_the_wire_after_a_stop() {
    let keeps = serde_json::json!({ "action": "light_safety.set_on_stop_keeps_heads", "keep": true });
    let black = serde_json::json!({ "action": "light_safety.set_on_stop", "on_stop": "Black" });
    for (rules, held_level) in [(vec![], 255), (vec![black.clone()], 0), (vec![keeps, black], 0)] {
        let engine = slow_head(&rules);
        let tilt = |sent: &[u8; 512]| (f32::from(u16::from_be_bytes([sent[2], sent[3]])) / 65_535.0 - 0.5) * 270.0;
        // A block at a time: a DMX frame's turn at most, and a rounding.
        let most = 100.0 / HZ as f32 + 0.05;
        let mut last: Option<f32> = None;
        let mut blocks = |seconds: f64, level: Option<u8>| {
            let mut rendered = Vec::new();
            for _ in 0..(seconds * 48_000.0 / 512.0) as u32 {
                engine.render_into(512, &mut rendered).unwrap();
                let sent = universe_one(&engine);
                let now = tilt(&sent);
                if let Some(was) = last {
                    assert!((now - was).abs() <= most, "from {was} to {now} in one block");
                }
                if let Some(level) = level {
                    assert_eq!(sent[4], level, "at {now}");
                }
                last = Some(now);
            }
            last.unwrap()
        };
        blocks(0.2, None);
        let stopped = blocks(2.3, Some(255));
        assert!((30.0..70.0).contains(&stopped), "on its way: {stopped}");
        stop(&engine);
        assert_eq!(blocks(1.0, Some(held_level)), stopped, "the wire holds");
        engine.execute(crate::EngineAction::Transport(TransportAction::Play)).unwrap();
        let first = blocks(0.05, Some(255));
        assert!(
            stopped - first <= 4.0 * most && first < stopped,
            "from {stopped}, not from where it was asked: {first}"
        );
        assert!(blocks(1.0, Some(255)).abs() < 0.01, "and there in its own time");
    }
}

/// An engine playing `lights()` (the Left pars red from 1 s) with a desk
/// (#1149): typed palettes Blue, White and Half, and three columns on the
/// Left group: a colour (Blue), a level (Half), a hit (a White flash).
/// Played for `seconds`.
fn desk_engine() -> crate::Engine {
    desk_engine_of(&lights())
}

/// [`desk_engine`] playing `item` as its timeline's.
fn desk_engine_of(item: &LightingItem) -> crate::Engine {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    engine.project.execute_all(project_of(item).building_actions()).unwrap();
    let action = |json: serde_json::Value| -> project::ProjectAction { serde_json::from_value(json).expect("a project action") };
    let palette =
        |name: &str, body: serde_json::Value| serde_json::json!({ "action": "add_palette", "palette": { "name": name, "body": body } });
    let entry = |id: u32, name: &str, kind: &str, mode: &str| serde_json::json!({ "id": id, "name": name, "mode": mode, "content": { "content": "palette", "palette": { "kind": kind, "name": name } } });
    let column = |id: u32, name: &str, family: &str, tier: &str, entries: Vec<serde_json::Value>| serde_json::json!({ "action": "add_column", "index": id, "column": { "id": id, "name": name, "target": { "group": "Left" }, "family": family, "tier": tier, "exclusive": "one", "entries": entries } });
    for json in [
        palette(
            "Blue",
            serde_json::json!({ "kind": "colour", "red": 0.0, "green": 0.0, "blue": 1.0 }),
        ),
        palette(
            "White",
            serde_json::json!({ "kind": "colour", "red": 1.0, "green": 1.0, "blue": 1.0 }),
        ),
        palette("Half", serde_json::json!({ "kind": "intensity", "level": 0.5 })),
        column(
            1,
            "Left colour",
            "colour",
            "look",
            vec![entry(1, "Blue", "colour", "latch"), entry(2, "White", "colour", "latch")],
        ),
        column(2, "Left level", "intensity", "look", vec![entry(1, "Half", "intensity", "latch")]),
        column(3, "Hits", "hit", "hit", vec![entry(1, "White", "colour", "flash")]),
    ] {
        engine.project.execute(action(json)).unwrap();
    }
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    engine
}

/// A press on `engine`'s desk, as an agent sends one (`playback.*`).
fn press(engine: &crate::Engine, json: serde_json::Value) -> serde_json::Value {
    let body: action_call::Value = serde_json::from_value(json).unwrap();
    engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .expect("the press is taken")
        .unwrap_or_default()
}

/// A desk column takes its target from the next frame over the timeline,
/// and released, the timeline shows again (#1149 step 3).
#[test]
fn a_desk_column_colours_its_target_from_the_next_frame_and_lets_go() {
    let engine = desk_engine();
    let red = par_one(&engine, 2.5);
    assert!(red[1] > 200 && red[3] < 30, "the timeline's red cue on Left: {red:?}");
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 1 }),
    );
    let blue = par_one(&engine, 0.05);
    assert!(blue[3] > 200 && blue[1] < 30, "the desk's Blue over it, the next frame: {blue:?}");
    let state = press(&engine, serde_json::json!({ "action": "playback_read.desk_state" }));
    assert_eq!(state["columns"]["1"]["live"], serde_json::json!([1]), "{state}");
    press(&engine, serde_json::json!({ "action": "playback.release_column", "column": 1 }));
    let again = par_one(&engine, 0.05);
    assert!(again[1] > 200 && again[3] < 30, "released: the timeline's red again: {again:?}");
}

/// Two columns on one group compose: a colour's and a level's, each its
/// own attribute (#1149 step 3).
#[test]
fn two_desk_columns_on_one_group_compose() {
    let engine = desk_engine();
    par_one(&engine, 2.5);
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 1 }),
    );
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 2, "entry": 1 }),
    );
    let both = par_one(&engine, 0.05);
    assert!(both[3] > 200, "Blue: {both:?}");
    assert!((i32::from(both[0]) - 128).abs() <= 3, "at Half: {both:?}");
}

/// A hit held is over everything: over the desk's Blue look it makes the
/// same bytes as over no desk look at all (the par's White, as its own
/// emitters solve it: not equal levels), and let go, the look returns
/// (#1149 step 3).
#[test]
fn a_hit_is_over_the_look_and_lets_go_of_it() {
    let alone = desk_engine();
    par_one(&alone, 2.5);
    press(
        &alone,
        serde_json::json!({ "action": "playback.flash_entry", "column": 3, "entry": 1, "down": true }),
    );
    let white = par_one(&alone, 0.05);
    let over = desk_engine();
    par_one(&over, 2.5);
    press(
        &over,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 1 }),
    );
    press(
        &over,
        serde_json::json!({ "action": "playback.flash_entry", "column": 3, "entry": 1, "down": true }),
    );
    let held = par_one(&over, 0.05);
    assert_eq!(
        held, white,
        "the hit replaces the Blue look whole: {held:?} against the hit alone {white:?}"
    );
    assert!(
        white[1] > 200 && white[2] > 200,
        "White, not the timeline's red or the desk's Blue: {white:?}"
    );
    press(
        &over,
        serde_json::json!({ "action": "playback.flash_entry", "column": 3, "entry": 1, "down": false }),
    );
    let look = par_one(&over, 0.05);
    assert!(look[3] > 200 && look[1] < 30, "let go: the desk's Blue look: {look:?}");
}

/// [`lights`] with a lane playing `column` holding one press of `entry`
/// (clip 3, from beat `start` for `length`, fading in over `fade_in`):
/// the timeline pressing the desk (#1149 step 4).
fn pressing(column: u32, entry: &str, start: f64, length: f64, fade_in: f64) -> LightingItem {
    let lane = LaneId(3);
    let item = lights()
        .apply(&Edit::AddLane {
            lane,
            name: "Desk".into(),
            index: 9,
        })
        .unwrap();
    let item = item
        .apply(&Edit::SetLaneColumn {
            lane,
            column: Some(playback::ColumnId(column)),
        })
        .unwrap();
    let clip = Clip {
        fade_in,
        ..Clip::new(ClipId(3), lane, start, length, ClipContent::Press { entry: entry.into() })
    };
    item.apply(&Edit::AddClip { clip }).unwrap()
}

/// A press clip lights exactly as the same select by hand: the timeline's
/// Blue on the Left colour column and a hand's, the same bytes at the same
/// moment (#1149 step 4).
#[test]
fn a_press_clip_and_the_same_select_by_hand_give_identical_frames() {
    let by_timeline = desk_engine_of(&pressing(1, "Blue", 0.0, 8.0, 0.0));
    par_one(&by_timeline, 2.5);
    let timeline = par_one(&by_timeline, 0.05);
    let by_hand = desk_engine();
    par_one(&by_hand, 2.5);
    press(
        &by_hand,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 1 }),
    );
    let hand = par_one(&by_hand, 0.05);
    assert_eq!(timeline, hand, "the timeline's press {timeline:?} against the hand's {hand:?}");
    assert!(
        timeline[3] > 200 && timeline[1] < 30,
        "Blue over the timeline's red cue: {timeline:?}"
    );
}

/// A hand that selects on a column the timeline presses takes it; let go,
/// the timeline's press plays again (#1149 step 4; step 5 refines when).
#[test]
fn a_hand_on_a_pressed_column_takes_it_and_gives_it_back() {
    let engine = desk_engine_of(&pressing(1, "Blue", 0.0, 8.0, 0.0));
    let blue = par_one(&engine, 2.5);
    assert!(blue[3] > 200 && blue[1] < 30, "the timeline's Blue: {blue:?}");
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 2 }),
    );
    let white = par_one(&engine, 0.05);
    assert!(white[1] > 200 && white[2] > 200, "the hand's White: {white:?}");
    press(&engine, serde_json::json!({ "action": "playback.release_column", "column": 1 }));
    let again = par_one(&engine, 0.05);
    assert_eq!(again, blue, "let go: the timeline's Blue again");
}

/// Seeking into the middle of a press's fade lands where playing through
/// to it does: the Left level column's Half from beat 8 (5 s: the item
/// starts at 1 s, 120 BPM), fading in over 4 beats (to 7 s), read half way
/// at 6 s (#1149 step 4). After the red cue on Left has ended (beat 8): a
/// timeline press is one of the timeline's looks, its level highest-wins
/// with another timeline clip's on the same fixtures, so over the cue at
/// full a Half shows nothing (a hand's select, over the timeline, would).
/// Within a byte: the frames after a seek fall on their own clock, a
/// frame's step of the fade at most apart.
#[test]
fn seeking_mid_press_lands_where_playing_to_it_does() {
    use crate::EngineAction;
    let played = desk_engine_of(&pressing(2, "Half", 8.0, 8.0, 4.0));
    let through = par_one(&played, 6.05);
    let sought = desk_engine_of(&pressing(2, "Half", 8.0, 8.0, 4.0));
    sought
        .execute(EngineAction::Transport(TransportAction::Seek { seconds: 6.0 }))
        .unwrap();
    let seek = par_one(&sought, 0.05);
    assert!(
        (i32::from(through[0]) - i32::from(seek[0])).abs() <= 1,
        "the level played through {through:?}, sought {seek:?}"
    );
    assert_eq!(through[1..], seek[1..], "the colour alike");
    let faded = par_one(&played, 1.5);
    assert!((i32::from(faded[0]) - 128).abs() <= 2, "at Half once faded in: {faded:?}");
    assert!(
        through[0] > 20 && through[0] < 110,
        "read mid-fade, between dark and Half: {through:?}"
    );
}

/// What an item plays that no press could, read back: the two cue clips,
/// not the press (`lighting_item_read.unreachable`, #1149 step 4).
#[test]
fn an_item_reads_back_what_no_press_could_play() {
    let engine = desk_engine_of(&pressing(1, "Blue", 0.0, 8.0, 0.0));
    let unreachable = press(
        &engine,
        serde_json::json!({ "action": "lighting_item_read.unreachable", "item": 1 }),
    );
    assert_eq!(unreachable, serde_json::json!([1, 2]), "{unreachable}");
}

/// [`pressing`] Blue on the Left colour column twice: beats 0 to 4 (1 s to
/// 3 s at 120, the item starting at 1 s) and 6 to 10 (4 s to 6 s).
fn pressing_blue_twice() -> LightingItem {
    let item = pressing(1, "Blue", 0.0, 4.0, 0.0);
    let clip = Clip::new(ClipId(4), LaneId(3), 6.0, 4.0, ClipContent::Press { entry: "Blue".into() });
    item.apply(&Edit::AddClip { clip }).unwrap()
}

/// The override rule (#1149 step 5): a hand's White, pressed at 2 s during
/// the timeline's first Blue, holds through the gap and until the column's
/// next clip at 4 s, which takes the column back.
#[test]
fn a_hands_select_holds_until_the_columns_next_clip() {
    let engine = desk_engine_of(&pressing_blue_twice());
    let blue = par_one(&engine, 2.0);
    assert!(blue[3] > 200 && blue[1] < 30, "the timeline's first Blue: {blue:?}");
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 2 }),
    );
    let white = par_one(&engine, 0.05);
    assert!(white[1] > 200 && white[2] > 200, "the hand's White: {white:?}");
    let gap = par_one(&engine, 1.45);
    assert_eq!(gap, white, "3.5 s, between the clips: still the hand's");
    let next = par_one(&engine, 1.0);
    assert_eq!(next, blue, "4.5 s: the next clip took the column back");
    let state = press(&engine, serde_json::json!({ "action": "playback_read.desk_state" }));
    assert!(
        state["columns"].get("1").is_none(),
        "the hold that ended is dropped from the desk: {state}"
    );
}

/// Locked, a hand's select outlasts the next clip; released, the timeline's
/// press plays at once (#1149 step 5).
#[test]
fn a_locked_column_outlasts_the_next_clip_until_released() {
    let engine = desk_engine_of(&pressing_blue_twice());
    let blue = par_one(&engine, 2.0);
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 2 }),
    );
    press(
        &engine,
        serde_json::json!({ "action": "playback.lock_column", "column": 1, "on": true }),
    );
    let white = par_one(&engine, 2.5);
    assert!(
        white[1] > 200 && white[2] > 200,
        "4.5 s, in the next clip: still the hand's White: {white:?}"
    );
    press(&engine, serde_json::json!({ "action": "playback.release_column", "column": 1 }));
    let again = par_one(&engine, 0.05);
    assert_eq!(again, blue, "released: the timeline's Blue");
}

/// A session paired with a real rig in one action (#927's import; #1149,
/// the owner's correction): Room 138 by name pairs the session, nothing of
/// the rig copied in (features/lighting/WIRING.md); the rig played is the
/// venue's (patch, groups, focus points, role bindings) and a starting desk
/// is made from it; one undo takes the pairing back; a venue that isn't
/// there is refused with the ones that are.
#[test]
fn a_venue_folder_becomes_the_sessions_rig_in_one_action_and_one_undo() {
    use crate::{Config, Output};
    use project::Project as _;
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    let answer = press(
        &engine,
        serde_json::json!({ "action": "patch_import.import_venue", "venue": "room138-cbu" }),
    );
    let fixtures = answer["fixtures"].as_u64().expect("how many came in");
    assert!(fixtures > 10, "{answer}");
    assert!(
        !answer["focus_points"].as_array().unwrap().is_empty() && !answer["groups"].as_array().unwrap().is_empty(),
        "{answer}"
    );
    assert!(
        !answer["palettes"].as_array().unwrap().is_empty(),
        "the venue's colours come too: {answer}"
    );
    let state = engine.project.state();
    assert_eq!(state.show.venue, "room138-cbu", "paired");
    assert!(
        state.patch.fixtures().next().is_none() && state.fixtures.types().next().is_none(),
        "nothing of the rig in the session"
    );
    let rig = show_import::pairing::rig(&state);
    assert_eq!(rig.patch.fixtures().count() as u64, fixtures);
    assert!(!rig.patch.focus_points().is_empty() && !rig.patch.bindings().is_empty());
    let pairing = press(&engine, serde_json::json!({ "action": "patch_import.pairing" }));
    assert_eq!(
        (pairing["venue"].clone(), pairing["reads"].clone()),
        (serde_json::json!("room138-cbu"), serde_json::json!(true)),
        "{pairing}"
    );
    // A starting desk from it, once.
    let desk = press(&engine, serde_json::json!({ "action": "desk_convert.desk_from_rig" }));
    assert!(desk["columns"].as_array().is_some_and(|c| c.len() > 10), "{desk}");
    assert!(!engine.project.state().show.desk.columns.is_empty());
    let body: action_call::Value = serde_json::from_value(serde_json::json!({ "action": "desk_convert.desk_from_rig" })).unwrap();
    assert!(
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::from_value(body).unwrap()
            })
            .is_err(),
        "a desk is there"
    );
    press(&engine, serde_json::json!({ "action": "history.undo" }));
    press(&engine, serde_json::json!({ "action": "history.undo" }));
    assert!(engine.project.state().show.venue.is_empty(), "one undo takes the pairing back");
    let body: action_call::Value =
        serde_json::from_value(serde_json::json!({ "action": "patch_import.import_venue", "venue": "nowhere" })).unwrap();
    let refused = engine
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .expect_err("no such venue");
    assert!(refused.to_string().contains("room138-cbu"), "{refused}");
    // By its folder's path: as an installed Studio names it.
    let folder = lighting_data::root().join("data/venues/room138-cbu");
    let by_path = press(
        &engine,
        serde_json::json!({ "action": "patch_import.import_venue", "venue": folder }),
    );
    assert_eq!(by_path["fixtures"], fixtures, "{by_path}");
}

/// `desk_convert.convert_show` (#1149): refused while the show has a desk;
/// a show of cue clips has nothing a press plays, left as it was and said
/// (Out of the Black's conversion, every frame the same, is show-import's
/// test).
#[test]
fn a_show_is_converted_to_presses_only_once_and_says_what_it_left() {
    use crate::{Config, Output};
    use project::Project as _;
    let with_desk = desk_engine();
    let body: action_call::Value = serde_json::from_value(serde_json::json!({ "action": "desk_convert.convert_show" })).unwrap();
    let refused = with_desk
        .run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
        .expect_err("a desk is there");
    assert!(refused.to_string().contains("desk already"), "{refused}");
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    engine.project.execute_all(project_of(&lights()).building_actions()).unwrap();
    let answer = press(&engine, serde_json::json!({ "action": "desk_convert.convert_show" }));
    assert_eq!(
        (
            answer["presses"].clone(),
            answer["left_as_they_were"].clone(),
            answer["columns"].clone()
        ),
        (serde_json::json!(0), serde_json::json!(2), serde_json::json!(0)),
        "{answer}"
    );
}

/// `lighting_item_read.drum_hits` (#1149): a session's drum markers, read
/// per section with bar and beat.
#[test]
fn the_drums_hits_are_read_from_the_sessions_markers() {
    use project::Project as _;
    let engine = desk_engine();
    let marks = [
        project::ProjectAction::Marker(marker::MarkerAction::AddRegion {
            region: marker::Region::new(marker::MarkId(1), 0.0, 8.0, "Verse"),
        }),
        project::ProjectAction::Marker(marker::MarkerAction::AddMarker {
            marker: marker::Marker::new(marker::MarkId(2), 2.0, "kick"),
        }),
        project::ProjectAction::Marker(marker::MarkerAction::AddMarker {
            marker: marker::Marker::new(marker::MarkId(3), 3.0, "drums out"),
        }),
    ];
    engine.project.execute_all(marks.to_vec()).unwrap();
    let hits = press(&engine, serde_json::json!({ "action": "lighting_item_read.drum_hits" }));
    assert_eq!(hits["sections"][0]["onsets"][0]["kind"], "kick", "{hits}");
    assert_eq!(hits["notes"][0]["name"], "drums out", "{hits}");
}

/// A rig, a desk, a scheme set and the desk refreshed, then each undone in
/// turn (the second pilot's finding 4: after import_venue and
/// desk_from_rig, three undos left the desk's 109 columns).
#[test]
fn the_rig_the_desk_and_its_refresh_are_each_one_undo() {
    use crate::{Config, Output};
    use project::Project as _;
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    press(
        &engine,
        serde_json::json!({ "action": "patch_import.import_venue", "venue": "room138-cbu" }),
    );
    press(&engine, serde_json::json!({ "action": "desk_convert.desk_from_rig" }));
    let made = engine.project.state().show.desk.clone();
    assert!(!made.columns.is_empty());
    press(
        &engine,
        serde_json::json!({ "action": "palette.add_scheme", "scheme": { "name": "Song", "slots": { "Primary": "Blue", "Accent": "Red" } } }),
    );
    press(&engine, serde_json::json!({ "action": "palette.set_scheme", "scheme": "Song" }));
    let refreshed = press(&engine, serde_json::json!({ "action": "desk_convert.refresh_desk" }));
    let colour = engine
        .project
        .state()
        .show
        .desk
        .columns
        .iter()
        .find(|c| c.name == "Wall Bars colour")
        .unwrap()
        .entries
        .iter()
        .map(|e| e.name.clone())
        .collect::<Vec<_>>();
    assert!(colour.contains(&"Primary".to_string()), "{refreshed}");
    let undo = || press(&engine, serde_json::json!({ "action": "history.undo" }));
    undo();
    assert_eq!(engine.project.state().show.desk, made, "the refresh undone");
    undo();
    undo();
    undo();
    assert!(engine.project.state().show.desk.columns.is_empty(), "the desk undone");
    undo();
    assert!(engine.project.state().show.venue.is_empty(), "the pairing undone");
}

/// An edit to nothing lit (a strip's volume) doesn't build the show again;
/// an edit to a lighting item does.
#[test]
fn an_edit_to_nothing_lit_builds_no_show() {
    use crate::{Config, Output};
    use project::Project as _;
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.project.execute_all(project_of(&lights()).building_actions()).unwrap();
    let built = engine.lighting_builds();
    assert!(built >= 1, "built once to play");
    engine
        .project
        .execute(project::ProjectAction::Mixer(mixer::MixerAction::SetVolume {
            id: mixer::StripId::Track(TrackId(1)),
            gain: 0.5,
        }))
        .unwrap();
    assert_eq!(engine.lighting_builds(), built, "a strip's volume: nothing lit changed");
    engine
        .project
        .execute(project::ProjectAction::Item(item::ItemAction::MoveItem {
            id: ItemId(1),
            track: TrackId(1),
            position: 1.5,
        }))
        .unwrap();
    assert_eq!(engine.lighting_builds(), built + 1, "a lighting item moved: built again");
}

/// A session saved with a copy of Room 138 in it (an older import), opened:
/// paired with the venue the copy came from, its copy dropped as one step
/// (features/lighting/WIRING.md), `patch_import.pairing` saying what was
/// dropped and how the copy differed; saved again, its text holds no
/// address and no focus point.
#[test]
fn a_session_that_copied_a_venue_in_opens_paired_with_its_copy_dropped() {
    use crate::{Config, Output};
    use project::Project as _;
    let here = tempfile::tempdir().unwrap();
    let folder = here.path().join("Song");
    let older = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    older.new_session(&folder).unwrap();
    let data = lighting_data::root().join("data");
    let mut docs = light_fixture::Library::load_dir(data.join("fixtures"));
    docs.load_aliases(data.join("gdtf/aliases.json"));
    let venue =
        show_cook::stage::venue_project(&data.join("venues/room138-cbu"), &data.join("profiles/ignition.ig-profile"), &docs).unwrap();
    let copied = show_import::venue::venue_actions(&older.project.state(), &venue).unwrap().actions;
    older.project.execute_all(copied).unwrap();
    assert!(
        older.project.state().patch.fixtures().count() > 10,
        "the copy, as an older import made it"
    );
    let saved = older.save().unwrap();
    assert!(std::fs::read_to_string(&saved).unwrap().contains("start_channel"));
    drop(older);

    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    engine.open(&folder).unwrap();
    let state = engine.project.state();
    assert_eq!(state.show.venue, "room138-cbu", "paired with the copy's own venue");
    assert!(!show_import::pairing::holds_a_venue(&state), "the copy dropped");
    assert!(
        show_import::pairing::rig(&state).patch.fixtures().count() > 10,
        "the venue's rig played"
    );
    let pairing = press(&engine, serde_json::json!({ "action": "patch_import.pairing" }));
    assert!(pairing["opened"]["dropped"]["fixtures"].as_u64().unwrap() > 10, "{pairing}");
    assert!(pairing["opened"]["differences"].is_array(), "{pairing}");
    let text = std::fs::read_to_string(engine.save().unwrap()).unwrap();
    assert!(
        !text.contains("start_channel") && !text.contains("focus_point"),
        "no address, no focus point in the saved text"
    );
    // Opened again: paired already, nothing to drop.
    engine.open(&folder).unwrap();
    let again = press(&engine, serde_json::json!({ "action": "patch_import.pairing" }));
    assert_eq!(again["holds_a_copy"], false, "{again}");
}

/// On a paired session the rig is edited in the venue (WIRING.md): a focus
/// point set through `patch_import.set_venue_focus_point` is written into the
/// venue's `palettes.json` (a copy of Room 138's folder here) and played at
/// once; a patch edit is refused, typed `paired`; on a session with no
/// venue the venue edit is refused as `not_paired`.
#[test]
fn a_paired_sessions_rig_is_edited_in_the_venue() {
    use crate::{Config, Output};
    use project::Project as _;
    let here = tempfile::tempdir().unwrap();
    let dir = here.path().join("room138");
    std::fs::create_dir_all(&dir).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    let call = |body: serde_json::Value| {
        let body: action_call::Value = serde_json::from_value(body).unwrap();
        engine.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(body).unwrap(),
        })
    };
    let refused =
        call(serde_json::json!({ "action": "patch_import.set_venue_focus_point", "name": "Back Row", "x": 0.0, "y": -7.0, "z": 1.65 }))
            .expect_err("not paired");
    assert!(refused.to_string().contains("isn't paired"), "{refused}");
    press(&engine, serde_json::json!({ "action": "patch_import.import_venue", "venue": dir }));
    let set = press(
        &engine,
        serde_json::json!({ "action": "patch_import.set_venue_focus_point", "name": "Back Row", "x": 0.0, "y": -7.0, "z": 1.65 }),
    );
    assert_eq!(set["name"], "Back Row", "{set}");
    let written = std::fs::read_to_string(dir.join("palettes.json")).unwrap();
    assert!(written.contains("Back Row"), "in the venue's file");
    let state = engine.project.state();
    assert!(state.patch.focus_points().is_empty(), "not in the session");
    assert!(
        show_import::pairing::rig(&state)
            .patch
            .focus_points()
            .iter()
            .any(|p| p.name == "Back Row" && (p.at.y + 7.0).abs() < 1e-9),
        "played from the venue"
    );
    let moved = press(
        &engine,
        serde_json::json!({ "action": "patch_import.set_venue_focus_point", "name": "Back Row", "x": 1.0, "y": -7.5, "z": 1.65 }),
    );
    assert_eq!(moved["at"]["y"], -7.5);
    assert!(
        show_import::pairing::rig(&engine.project.state())
            .patch
            .focus_points()
            .iter()
            .any(|p| p.name == "Back Row" && (p.at.y + 7.5).abs() < 1e-9)
    );
    let fixture = show_import::pairing::rig(&state).patch.fixtures().next().unwrap().fixture.clone();
    // The rig read compactly: the venue's, with each fixture's layout.
    let rig = press(&engine, serde_json::json!({ "action": "patch_import.rig" }));
    assert_eq!(rig["venue"], "room138", "{rig}");
    let first = rig["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["chan"] == fixture.chan)
        .expect("the venue's fixture");
    assert!(
        first["channels"].as_array().is_some_and(|c| !c.is_empty()) && !first["addresses"].as_array().unwrap().is_empty(),
        "{first}"
    );
    assert!(!rig["groups"].as_array().unwrap().is_empty());
    // A patch edit on the paired session: the venue's, played at once, one
    // undo step.
    let fixtures = |engine: &crate::Engine| show_import::pairing::rig(&engine.project.state()).patch.get(fixture.chan).cloned();
    press(
        &engine,
        serde_json::json!({ "action": "patch.set_name", "chan": fixture.chan, "name": "Mine" }),
    );
    assert_eq!(fixtures(&engine).unwrap().fixture.name, "Mine", "played from the venue");
    assert!(engine.project.state().patch.get(fixture.chan).is_none(), "not in the session");
    let place =
        serde_json::json!({ "position": { "x": 1.0, "y": 2.0, "z": 3.0 }, "orientation": { "w": 1.0, "x": 0.0, "y": 0.0, "z": 0.0 } });
    press(
        &engine,
        serde_json::json!({ "action": "patch.set_placement", "chan": fixture.chan, "placement": place }),
    );
    press(
        &engine,
        serde_json::json!({ "action": "patch.set_addresses", "chan": fixture.chan, "addresses": [{ "universe": 2, "start_channel": 101 }], "force": true }),
    );
    let moved = fixtures(&engine).unwrap();
    assert_eq!(
        (moved.placement.unwrap().position.z, moved.addresses.clone()),
        (
            3.0,
            vec![DmxAddress {
                universe: 2,
                start_channel: 101
            }]
        )
    );
    press(
        &engine,
        serde_json::json!({ "action": "patch.add_fixture_group", "group": { "name": "Mine", "chans": [fixture.chan] } }),
    );
    assert!(
        show_import::pairing::rig(&engine.project.state())
            .patch
            .groups()
            .iter()
            .any(|g| g.name == "Mine"),
        "a group in the venue's groups.json"
    );
    // Moved since those steps, and not one itself: undoing them leaves it.
    press(
        &engine,
        serde_json::json!({ "action": "patch_import.set_venue_focus_point", "name": "Back Row", "x": 1.0, "y": -8.0, "z": 1.65 }),
    );
    for _ in 0..3 {
        press(&engine, serde_json::json!({ "action": "history.undo" }));
    }
    assert!(
        show_import::pairing::rig(&engine.project.state())
            .patch
            .focus_points()
            .iter()
            .any(|p| p.name == "Back Row" && (p.at.y + 8.0).abs() < 1e-9)
    );
    let back = fixtures(&engine).unwrap();
    assert_eq!(
        (back.fixture.name.as_str(), back.addresses.first().map(|a| a.universe)),
        ("Mine", Some(1)),
        "three steps back, one at a time"
    );
    press(&engine, serde_json::json!({ "action": "history.redo" }));
    assert_eq!(fixtures(&engine).unwrap().placement.unwrap().position.z, 3.0, "redone");
    // A type of the venue's own, and a fixture of it: into the venue's
    // fixture-types.json and fixtures.json, played at once.
    let mine = serde_json::json!({ "name": "Mine Par", "modes": { "2ch": { "channels": { "footprint": 2, "channels": [[0, "Dimmer"], [1, "Strobe"]] } } } });
    press(&engine, serde_json::json!({ "action": "fixture.add_type", "fixture_type": mine }));
    press(
        &engine,
        serde_json::json!({ "action": "patch.add_fixture", "fixture": { "chan": 900, "fixture_type": "Mine Par", "mode": "2ch" }, "address": { "universe": 3, "start_channel": 1 } }),
    );
    let rig = press(&engine, serde_json::json!({ "action": "patch_import.rig" }));
    let added = rig["fixtures"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["chan"] == 900)
        .unwrap_or_else(|| panic!("the venue's new fixture: {rig}"));
    assert_eq!(
        (added["footprint"].clone(), added["addresses"][0]["universe"].clone()),
        (serde_json::json!(2), serde_json::json!(3)),
        "{added}"
    );
    assert!(engine.project.state().fixtures.get("Mine Par").is_none(), "not in the session");
    press(&engine, serde_json::json!({ "action": "history.undo" }));
    assert!(
        fixtures(&engine).is_some() && show_import::pairing::rig(&engine.project.state()).patch.get(900).is_none(),
        "the fixture undone"
    );
    // One named like a shipped type plays its own chart, not the shipped one.
    let near = serde_json::json!({ "name": "Uking Par 10ch", "modes": { "10ch": { "channels": { "footprint": 10, "channels": [[0, "Dimmer"], [9, "Strobe"]] } } } });
    press(&engine, serde_json::json!({ "action": "fixture.add_type", "fixture_type": near }));
    press(
        &engine,
        serde_json::json!({ "action": "patch.add_fixture", "fixture": { "chan": 901, "fixture_type": "Uking Par 10ch", "mode": "10ch" }, "address": { "universe": 3, "start_channel": 1 } }),
    );
    let state = engine.project.state();
    let played = show_import::pairing::rig(&state).patch.get(901).expect("patched").fixture.clone();
    assert_eq!((played.fixture_type.as_str(), played.mode.as_str()), ("Uking Par 10ch", "10ch"));
    // A type its fixtures are patched as isn't taken from under them.
    let other = serde_json::json!({ "name": "Uking Par 10ch", "modes": { "3ch": { "channels": { "footprint": 3, "channels": [[0, "Dimmer"]] } } } });
    let refused = engine.run(actions::Request {
        by: session::Author::LOCAL,
        action: actions::Action::from_value(
            serde_json::from_value(
                serde_json::json!({ "action": "fixture.replace_type", "name": "Uking Par 10ch", "fixture_type": other }),
            )
            .unwrap(),
        )
        .unwrap(),
    });
    assert!(refused.is_err(), "its fixtures would go dark");
    press(&engine, serde_json::json!({ "action": "history.undo" }));
    press(
        &engine,
        serde_json::json!({ "action": "patch_import.remove_venue_focus_point", "name": "Back Row" }),
    );
    assert!(!std::fs::read_to_string(dir.join("palettes.json")).unwrap().contains("Back Row"));
    // A beam preset: into the venue's beams.json, played from the venue.
    press(
        &engine,
        serde_json::json!({ "action": "patch_import.set_venue_beam", "name": "raw: GoboWheel 0 20%", "values": [[{ "GoboWheel": { "slot": 0 } }, 0.2]] }),
    );
    assert!(
        std::fs::read_to_string(dir.join("beams.json"))
            .unwrap()
            .contains("raw: GoboWheel 0 20%")
    );
    let now = engine.project.state();
    let rig = show_import::pairing::rig(&now);
    assert!(
        rig.show.palettes.get(palette::PaletteKind::Beam, "raw: GoboWheel 0 20%").is_some(),
        "played from the venue"
    );
    assert!(
        engine
            .project
            .state()
            .show
            .palettes
            .get(palette::PaletteKind::Beam, "raw: GoboWheel 0 20%")
            .is_none(),
        "not in the session"
    );
    press(
        &engine,
        serde_json::json!({ "action": "patch_import.remove_venue_beam", "name": "raw: GoboWheel 0 20%" }),
    );
    assert!(
        !std::fs::read_to_string(dir.join("beams.json"))
            .unwrap()
            .contains("raw: GoboWheel 0 20%")
    );
}

/// A session an older import left with its drums' onsets as markers opens
/// with each moved to a hit item on its drum's track in the Ignition folder
/// (#1149), one step: the band's markers and the sections kept,
/// `lighting_item_read.drum_hits` reading the hits as before and saying what
/// the open moved; undone, the markers are back; saved and opened again,
/// nothing more moves.
#[test]
fn a_session_with_drum_markers_opens_with_them_as_hit_items() {
    use crate::{Config, Output};
    use project::Project as _;
    let here = tempfile::tempdir().unwrap();
    let folder = here.path().join("Song");
    let older = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    older.new_session(&folder).unwrap();
    let mark = |id: u64, at: f64, name: &str| {
        project::ProjectAction::Marker(marker::MarkerAction::AddMarker {
            marker: marker::Marker::new(marker::MarkId(id), at, name),
        })
    };
    older
        .project
        .execute_all(vec![
            project::ProjectAction::Track(track::TrackAction::AddTrack {
                track: track::Track::new(track::TrackId(1), "Ignition"),
            }),
            project::ProjectAction::Marker(marker::MarkerAction::AddRegion {
                region: marker::Region::new(marker::MarkId(1), 0.0, 8.0, "Verse"),
            }),
            mark(2, 0.0, "SONGSTART"),
            mark(3, 2.0, "kick"),
            mark(4, 2.5, "snare 53%"),
            mark(5, 3.0, "kick 80%"),
            mark(6, 3.5, "stop"),
            mark(7, 4.0, "Hit"),
        ])
        .unwrap();
    let before = press(&older, serde_json::json!({ "action": "lighting_item_read.drum_hits" }));
    older.save().unwrap();
    drop(older);

    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .expect("the offline output opens");
    engine.open(&folder).unwrap();
    let state = engine.project.state();
    let names: Vec<String> = state.marks.markers().iter().map(|m| m.name.clone()).collect();
    assert_eq!(names, ["SONGSTART", "stop", "Hit"], "the band's markers kept, the drums' moved");
    assert_eq!(state.marks.regions().len(), 1);
    let kick = state.tracks.all().iter().find(|t| t.name == "Kick").expect("a Kick hit track");
    let folder_track = state.tracks.get(kick.parent.unwrap()).unwrap();
    assert_eq!(
        (
            folder_track.name.as_str(),
            state.tracks.get(folder_track.parent.unwrap()).unwrap().name.as_str()
        ),
        ("Drum hits", "Ignition")
    );
    let after = press(&engine, serde_json::json!({ "action": "lighting_item_read.drum_hits" }));
    assert_eq!(after["counts"], before["counts"], "read as before: {after}");
    assert_eq!(after["sections"][0]["onsets"][1]["kind"], "snare");
    assert!(
        (after["sections"][0]["onsets"][1]["strength"].as_f64().unwrap() - 67.0 / 127.0).abs() < 1e-6,
        "53% is velocity 67: {after}"
    );
    assert_eq!(
        (
            after["opened"]["moved"]["kick"].clone(),
            after["opened"]["moved"]["snare"].clone(),
            after["opened"]["kept"].clone()
        ),
        (serde_json::json!(2), serde_json::json!(1), serde_json::json!(3)),
        "{after}"
    );
    // One step: undone, the markers are back.
    press(&engine, serde_json::json!({ "action": "history.undo" }));
    assert_eq!(engine.project.state().marks.markers().len(), 6, "undone");
    press(&engine, serde_json::json!({ "action": "history.redo" }));
    assert_eq!(engine.project.state().marks.markers().len(), 3);
    // Saved and opened again: nothing more to move.
    engine.save().unwrap();
    engine.open(&folder).unwrap();
    let again = press(&engine, serde_json::json!({ "action": "lighting_item_read.drum_hits" }));
    assert!(again["opened"].is_null(), "{again}");
    assert_eq!(again["counts"], before["counts"]);
}

/// A user effect at a dimmer level, on Left (features/lighting/effects).
fn glow(level: &str) -> String {
    format!(
        "-- a steady glow on the left pars\nreturn {{\n\tfamily = \"intensity\",\n\tabout = \"a steady glow\",\n\trecipe = {{\n\t\tsteps = {{ {{ apply = {{ {{ Dimmer = {level} }} }}, ease = \"Linear\", transition = 0, width = 1 }} }},\n\t\ttarget = {{ Group = \"Left\" }},\n\t\ttiming = {{ direction = \"Forward\", measure = 4, once = false, phase_offset_deg = 0, phase_spread_deg = 0, speed = {{ Master = \"Song\" }} }}\n\t}},\n}}\n"
    )
}

/// An effect made with `effect_library.create_effect_file` plays in the
/// next frame of a clip that names it, and an edit to its file (by hand,
/// in the user's folder) plays without a restart.
#[test]
fn a_user_effect_made_through_the_action_plays_and_hot_reloads() {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let folder = tempfile::tempdir().unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_effect_library(folder.path());
    let left = LaneId(1);
    let item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(left, "Left")
        }],
        clips: BTreeMap::new(),
    }
    .apply(&Edit::AddClip {
        clip: Clip::new(ClipId(1), left, 0.0, 16.0, ClipContent::effect("test glow", None)),
    })
    .unwrap();
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render_for(&engine, 1.5);
    let dark = engine.lights().and_then(|lights| lights.universe(1).map(|u| u[0])).unwrap_or(0);
    assert_eq!(dark, 0, "no such effect yet: dark");

    let made = press(
        &engine,
        serde_json::json!({ "action": "effect_library.create_effect_file", "name": "test glow", "source": glow("0.4") }),
    );
    assert_eq!(made["origin"], "user", "{made}");
    assert!(folder.path().join("test-glow.luau").is_file(), "written to the user's folder");
    render_for(&engine, 0.5);
    let before = universe_one(&engine)[0];
    assert!((95..=110).contains(&before), "par 1 glows at 0.4 ({before})");

    // Edited by hand: seen at the next poll (the report timer), no restart.
    std::fs::write(folder.path().join("test-glow.luau"), glow("0.85")).unwrap();
    engine.report();
    render_for(&engine, 0.5);
    let after = universe_one(&engine)[0];
    assert!((210..=225).contains(&after), "par 1 glows at 0.85 after the edit ({after})");
}

/// A grandMA3-style phaser library file (`phaser`, played per frame by the
/// library's runtime) plays in the live show's frames, its step changing
/// over the beats: on for two beats, off for two, at 120 BPM.
#[test]
fn a_luau_phaser_file_plays_live_and_steps_over_beats() {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("test-flash.luau"),
        "return {\n\tfamily = \"intensity\",\n\tabout = \"on two beats, off two\",\n\tphaser = { speed = { beats = 4 }, transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } },\n}\n",
    )
    .unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_effect_library(folder.path());
    let left = LaneId(1);
    let item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(left, "Left")
        }],
        clips: BTreeMap::new(),
    }
    .apply(&Edit::AddClip {
        clip: Clip::new(ClipId(1), left, 0.0, 32.0, ClipContent::effect("test flash", None)),
    })
    .unwrap();
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    // The lights come up after the lead-in (as the glow test's); then a
    // step every two beats, a second at 120 BPM.
    render_for(&engine, 1.3);
    let on = universe_one(&engine)[0];
    render_for(&engine, 1.0);
    let off = universe_one(&engine)[0];
    render_for(&engine, 1.0);
    let again = universe_one(&engine)[0];
    assert!(on > 240, "step 1 lights par 1 ({on})");
    assert!(off < 15, "step 2 darkens it ({off})");
    assert!(again > 240, "the cycle comes round ({again})");
}

/// Effects an agent makes in the user library (`effect_library.create_effect_file`)
/// are placed like any other: `lighting.add_lane` and `lighting.place` take
/// a recipe one and a per-frame phaser one, both play in the next frames,
/// and a name the library doesn't hold is refused with the close ones.
#[test]
fn a_user_library_effect_is_placed_through_the_lens_and_plays() {
    use crate::{Config, EngineAction, Output};
    use architect_surface::Surface as _;
    use project::Project as _;
    use std::sync::Arc;
    struct Engined(Arc<crate::Engine>);
    impl action_surface::Runner for Engined {
        fn run(&self, request: actions::Request) -> Result<Option<serde_json::Value>, actions::Refusal> {
            self.0.run(request)
        }
    }
    let folder = tempfile::tempdir().unwrap();
    let engine = Arc::new(
        studio_parts::start(Config {
            output: Output::Offline,
            block_frames: 512,
            ..Config::default()
        })
        .unwrap(),
    );
    engine.open_effect_library(folder.path());
    let item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(LaneId(1), "Left")
        }],
        clips: BTreeMap::new(),
    };
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    let actions: Arc<dyn architect_surface::Surface> =
        Arc::new(action_surface::ActionSurface::new(Engined(engine.clone()), session::Author::LOCAL));
    let lens = lighting_lens::Lens::new(actions.clone());

    let flash = "return {\n\tfamily = \"intensity\",\n\tabout = \"on two beats, off two\",\n\tphaser = { speed = { beats = 4 }, transition = 0, steps = { { Dimmer = 1 }, { Dimmer = 0 } } },\n}\n";
    for (name, source) in [("agent glow", glow("0.4")), ("agent flash", flash.to_owned())] {
        let made = actions
            .call(
                "effect_library.create_effect_file",
                serde_json::json!({ "name": name, "source": source }),
            )
            .unwrap();
        assert_eq!(made["origin"], "user", "{made}");
    }

    let lane = lens
        .call(
            "lighting.add_lane",
            serde_json::json!({ "item": 1, "name": "Right", "target": { "group": "Right" } }),
        )
        .unwrap();
    let right = lane["lanes"][0]["lane"].as_u64().unwrap();
    let at = serde_json::json!({ "seconds": [1.0, 9.0] });
    lens.call(
        "lighting.place",
        serde_json::json!({ "item": 1, "lane": 1, "at": at, "effect": { "effect": "agent glow" } }),
    )
    .expect("a user recipe effect is placed");
    lens.call(
        "lighting.place",
        serde_json::json!({ "item": 1, "lane": right, "at": at, "effect": { "effect": "agent flash" } }),
    )
    .expect("a user phaser effect is placed");
    let names = lens.call("lighting.palettes", serde_json::json!({})).unwrap();
    let effects = names["names"]["effects"].to_string();
    assert!(
        effects.contains("agent glow") && effects.contains("agent flash"),
        "the names a look may use include the library's: {effects}"
    );

    let refused = lens
        .call(
            "lighting.place",
            serde_json::json!({ "item": 1, "lane": 1, "at": at, "effect": { "effect": "agent glwo" } }),
        )
        .unwrap_err();
    assert!(
        refused.message.contains("close: agent glow"),
        "an unknown name is refused with the close ones: {}",
        refused.message
    );
    let refused = lens
        .call("lighting.change", serde_json::json!({ "add_effects": ["agent flsh"] }))
        .unwrap_err();
    assert!(
        refused.message.contains("agent flash"),
        "lighting.change checks its effects too: {}",
        refused.message
    );

    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render_for(&engine, 1.3);
    let on = universe_one(&engine);
    render_for(&engine, 1.0);
    let off = universe_one(&engine);
    assert!((95..=110).contains(&on[0]), "par 1 glows at 0.4 ({})", on[0]);
    assert!(on[8] > 240, "the phaser's step 1 lights par 3 ({})", on[8]);
    assert!(off[8] < 15, "its step 2 darkens it ({})", off[8]);
    assert!((95..=110).contains(&off[0]), "par 1 still glows ({})", off[0]);
}

/// A file in the effect library's folder edited by hand plays within
/// about a tenth of a second: the folder is watched, not only read on the
/// report timer.
#[test]
fn a_hand_edit_to_an_effect_file_plays_within_a_tenth_of_a_second() {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("test-glow.luau"), glow("0.4")).unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_effect_library(folder.path());
    let left = LaneId(1);
    let item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(left, "Left")
        }],
        clips: BTreeMap::new(),
    }
    .apply(&Edit::AddClip {
        clip: Clip::new(ClipId(1), left, 0.0, 64.0, ClipContent::effect("test glow", None)),
    })
    .unwrap();
    engine.project.execute_all(project_of(&item).building_actions()).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render_for(&engine, 1.5);
    let before = universe_one(&engine)[0];
    assert!((95..=110).contains(&before), "par 1 glows at 0.4 ({before})");

    // Edited by hand, no report: rendered on (offline, so faster than
    // played) until it shows, against the wall clock.
    std::fs::write(folder.path().join("test-glow.luau"), glow("0.85")).unwrap();
    let edited = std::time::Instant::now();
    let mut after = before;
    while edited.elapsed() < std::time::Duration::from_secs(2) && !(210..=225).contains(&after) {
        engine.render_into(480, &mut Vec::new()).unwrap();
        after = universe_one(&engine)[0];
    }
    let took = edited.elapsed();
    assert!((210..=225).contains(&after), "par 1 glows at 0.85 after the edit ({after})");
    assert!(took < std::time::Duration::from_millis(150), "seen in {took:?}");
}

/// A setlist's songs built ahead are built again when the effect library
/// changes an effect they play: song 2, cooked with a user glow at 0.4
/// while song 1 is open, comes in at 0.85 after the file is updated.
#[test]
fn a_library_change_cooks_again_every_prepared_song_that_plays_it() {
    use crate::{Config, EngineAction, Output};
    use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().unwrap();
    let library = root.path().join("effects");
    std::fs::create_dir_all(&library).unwrap();
    std::fs::write(library.join("test-glow.luau"), glow("0.4")).unwrap();
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_effect_library(&library);
    let left = LaneId(1);
    let item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(left, "Left")
        }],
        clips: BTreeMap::new(),
    }
    .apply(&Edit::AddClip {
        clip: Clip::new(ClipId(1), left, 0.0, 64.0, ClipContent::effect("test glow", None)),
    })
    .unwrap();
    for n in 1..=2 {
        let folder = folders.songs.join(format!("Song {n}"));
        engine.new_session(&folder).unwrap();
        let description = folder.join("song.json");
        std::fs::write(&description, serde_json::to_string(&project_of(&item)).unwrap()).unwrap();
        engine.open(&description).unwrap();
        engine.save().unwrap();
        std::fs::remove_file(description).unwrap();
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("show".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=2 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !engine.setlist_ready().unwrap().done {
        assert!(std::time::Instant::now() < deadline, "made ready within ten seconds");
        std::thread::yield_now();
    }

    // Updated through the action (it plays from the next frame), while
    // song 1 is open: song 2's lights, built ahead, are built again.
    press(
        &engine,
        serde_json::json!({ "action": "effect_library.update_effect_file", "name": "test glow", "source": glow("0.85") }),
    );
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    render_for(&engine, 1.5);
    let level = universe_one(&engine)[0];
    assert!(
        (210..=225).contains(&level),
        "song 2's par 1 glows at 0.85, not the 0.4 it was built with ({level})"
    );

    // Its lights went with it (each song's are kept once): it comes in lit
    // again, and again straight after, before they can be built again.
    for _ in 0..2 {
        for entry in [EntryId(1), EntryId(2)] {
            performer.perform(PerformAction::GoToSong { entry }).unwrap();
        }
        render_for(&engine, 1.5);
        let level = universe_one(&engine)[0];
        assert!((210..=225).contains(&level), "song 2's par 1 glows the next time too ({level})");
    }
}

/// A song paired with a venue (its palettes laid over the show's) comes in
/// with the lights built ahead for it, and builds none; not with those built
/// before the venue was edited.
#[test]
fn a_paired_song_comes_in_with_its_lights_built_ahead() {
    use crate::{Config, Output};
    use setlist::{Details, EntryId, PerformAction, Piece, SetPerformer as _, SetlistAction, SetlistId, SetlistStore as _};
    let root = tempfile::tempdir().unwrap();
    let venue = root.path().join("room138");
    std::fs::create_dir_all(&venue).unwrap();
    for entry in std::fs::read_dir(lighting_data::root().join("data/venues/room138-cbu"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_file())
    {
        std::fs::copy(entry.path(), venue.join(entry.file_name())).unwrap();
    }
    let folders = setlist_files::Folders {
        songs: root.path().join("Songs"),
        setlists: root.path().join("Setlists"),
    };
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    for n in 1..=3 {
        // Each song's own, or its coming in builds nothing.
        let item = LightingItem {
            lanes: vec![Lane::new(LaneId(1), format!("Lane {n}"))],
            clips: BTreeMap::new(),
        };
        let folder = folders.songs.join(format!("Song {n}"));
        engine.new_session(&folder).unwrap();
        let description = folder.join("song.json");
        std::fs::write(&description, serde_json::to_string(&project_of(&item)).unwrap()).unwrap();
        engine.open(&description).unwrap();
        press(
            &engine,
            serde_json::json!({ "action": "patch_import.import_venue", "venue": venue }),
        );
        engine.save().unwrap();
        std::fs::remove_file(description).unwrap();
    }
    engine.open_setlists(folders);
    let store = engine.setlist_store().unwrap();
    let id = SetlistId("show".into());
    store
        .execute(SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Show".into(),
            details: Details::default(),
        })
        .unwrap();
    for n in 1..=3 {
        store
            .execute(SetlistAction::AddEntry {
                setlist: id.clone(),
                piece: Piece::song(song::SongId(format!("song-{n}")), ""),
                at: None,
            })
            .unwrap();
    }
    let performer = engine.performer().unwrap();
    performer.perform(PerformAction::OpenSetlist { setlist: id, from: None }).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !engine.setlist_ready().unwrap().done {
        assert!(std::time::Instant::now() < deadline, "made ready within a minute");
        std::thread::yield_now();
    }
    let state = {
        use project::Project as _;
        engine.project.state()
    };
    assert_ne!(
        show_import::pairing::rig(&state).show.palettes,
        state.show.palettes,
        "the venue has palettes of its own"
    );
    let taken = || engine.mix.lock().unwrap().lighting.offers_taken();
    let before = taken();
    performer.perform(PerformAction::GoToSong { entry: EntryId(2) }).unwrap();
    assert_eq!(taken(), before + 1);

    press(
        &engine,
        serde_json::json!({ "action": "patch_import.set_venue_focus_point", "name": "Back Row", "x": 0.0, "y": -7.0, "z": 1.65 }),
    );
    let before = taken();
    performer.perform(PerformAction::GoToSong { entry: EntryId(3) }).unwrap();
    assert_eq!(taken(), before, "song 3's were built on the venue as it was");
}

/// A frame effect hears the song live (the show designer's finding): one
/// that lights the Left pars with `ctx.hits.kick.level` and turns them red
/// while `ctx.section.name` is the chorus flashes on each kick of the
/// session's hit item (beats 4, 8 and 12: 2, 4 and 6 s at 120 BPM), dark
/// between, and is red only from 3 s to 5 s, the chorus's region.
#[test]
fn a_frame_effect_hears_the_kicks_and_the_section_while_playing() {
    use crate::{Config, EngineAction, Output};
    use project::Project as _;
    use transport::Transport as _;
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(
        folder.path().join("test-kick.luau"),
        "return {\n\tfamily = \"intensity\",\n\tabout = \"the kick, red in the chorus\",\n\tframe = function(ctx, fixture, p)\n\t\tlocal kick = ctx.hits.kick\n\t\tlocal chorus = ctx.section and ctx.section.name == \"Chorus\"\n\t\treturn { Dimmer = kick and kick.level or 0, [\"ColorAdd.Red\"] = chorus and 1 or 0 }\n\tend,\n}\n",
    )
    .unwrap();
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        block_frames: 512,
        ..Config::default()
    })
    .unwrap();
    engine.open_effect_library(folder.path());
    let left = LaneId(1);
    let item = LightingItem {
        lanes: vec![Lane {
            target: Some(Target::Group("Left".into())),
            ..Lane::new(left, "Left")
        }],
        clips: BTreeMap::new(),
    }
    .apply(&Edit::AddClip {
        clip: Clip::new(ClipId(1), left, 0.0, 32.0, ClipContent::effect("test kick", None)),
    })
    .unwrap();
    let mut kicks = midi_item::MidiItem::new();
    for (n, beat) in [4_i64, 8, 12].into_iter().enumerate() {
        let at = beat * midi_item::TICKS_PER_QUARTER;
        kicks
            .notes
            .insert(midi_item::NoteId(n as u64 + 1), midi_item::Note::new(at, 240, 36, 127));
    }
    let mut hits = kicks.item(ItemId(2), TrackId(2), 0.0, 10.0);
    midi_conventions::Role::DrumHits.write_into(&mut hits.data);
    let lit = project_of(&item);
    let state = ProjectState::from(Parts {
        tracks: vec![Track::new(TrackId(1), "Lights").into(), Track::new(TrackId(2), "Kick hits").into()],
        items: vec![item.item(ItemId(1), TrackId(1), 1.0, 8.0), hits],
        fixtures: lit.fixtures.clone(),
        patch: lit.patch.clone(),
        show: show(),
        marks: marker::Marks::from_parts(
            vec![],
            vec![
                marker::Region::new(marker::MarkId(1), 0.0, 3.0, "Verse"),
                marker::Region::new(marker::MarkId(2), 3.0, 5.0, "Chorus"),
            ],
            [],
        ),
        ..Parts::default()
    });
    engine.project.execute_all(state.building_actions()).unwrap();
    engine.execute(EngineAction::Transport(TransportAction::Play)).unwrap();
    // A DMX frame at a time (40 a second): where the playhead is, par 1's
    // dimmer and red.
    let mut frames = Vec::new();
    for _ in 0..(7.0 * f64::from(HZ)) as u32 {
        engine.render_into(48_000 / u64::from(HZ), &mut Vec::new()).unwrap();
        let at = engine.transport.state().position_at(engine.transport.now()).0 as f64 / 48_000.0;
        let par = engine
            .lights()
            .and_then(|lights| lights.universe(1).map(|u| [u[0], u[1]]))
            .unwrap_or_default();
        frames.push((at, par[0], par[1]));
    }
    let around = |from: f64, to: f64| frames.iter().filter(move |(at, ..)| (from..to).contains(at));
    for kick in [2.0, 4.0, 6.0] {
        let flash = around(kick - 0.05, kick + 0.1).map(|f| f.1).max().unwrap_or(0);
        let before = around(kick - 0.3, kick - 0.1).map(|f| f.1).max().unwrap_or(255);
        let after = around(kick + 0.6, kick + 0.9).map(|f| f.1).max().unwrap_or(255);
        assert!(flash > 200, "the kick at {kick} s flashes ({flash}): {frames:?}");
        assert_eq!((before, after), (0, 0), "dark before the kick at {kick} s and a beat after it");
    }
    assert!(around(3.1, 4.9).all(|f| f.2 == 255), "red in the chorus: {frames:?}");
    assert!(
        around(1.2, 2.9).chain(around(5.1, 6.9)).all(|f| f.2 == 0),
        "not red outside it: {frames:?}"
    );
}

/// [`desk_engine`] played two seconds, the Left pars' red in, the Right's
/// blue not yet (it comes at 3 s).
fn two_seconds_in() -> crate::Engine {
    let engine = desk_engine();
    render_for(&engine, 2.0);
    engine
}

/// The lights by hand (`playback.set_manual`): the show stops changing
/// them while the transport runs. Held two seconds over the Right pars'
/// blue coming in, the frame is the one manual was taken on, where the
/// show alone has the blue.
#[test]
fn manual_stops_the_show_changing_the_lights() {
    let engine = two_seconds_in();
    press(&engine, serde_json::json!({ "action": "playback.set_manual", "on": true }));
    render_for(&engine, 0.1);
    let taken = universe_one(&engine);
    render_for(&engine, 2.0);
    let held = universe_one(&engine);
    assert_eq!(held[..16], taken[..16], "the show changes nothing by hand");
    let state = press(&engine, serde_json::json!({ "action": "playback_read.desk_state" }));
    assert_eq!(state["manual"], serde_json::json!(true), "{state}");

    let show = two_seconds_in();
    render_for(&show, 2.1);
    let played = universe_one(&show);
    assert!(
        played[8] > 100 && played[11] > 200,
        "the show alone: the Right pars' blue by now: {:?}",
        &played[..16]
    );
    assert!(held[8] < 10, "by hand, the Right pars stayed dark: {:?}", &held[..16]);
}

/// A desk press by hand plays over the held show, and resynced, the lights
/// land on the show's frame at the playhead within the crossfade
/// (`playback::RESYNC_SECONDS`), exactly as the show alone has it.
#[test]
fn resync_lands_on_the_playheads_frame_within_the_crossfade() {
    let engine = two_seconds_in();
    press(&engine, serde_json::json!({ "action": "playback.set_manual", "on": true }));
    render_for(&engine, 1.0);
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 1 }),
    );
    render_for(&engine, 1.0);
    let by_hand = universe_one(&engine);
    assert!(
        by_hand[3] > 200 && by_hand[1] < 30,
        "the desk's Blue over the held show: {:?}",
        &by_hand[..16]
    );
    press(&engine, serde_json::json!({ "action": "playback.release_column", "column": 1 }));
    press(&engine, serde_json::json!({ "action": "playback.set_manual", "on": false }));
    render_for(&engine, 0.2);
    let mid = universe_one(&engine);
    render_for(&engine, f64::from(playback::RESYNC_SECONDS) + 0.1 - 0.2);
    let landed = universe_one(&engine);

    let show = two_seconds_in();
    render_for(&show, 2.0);
    render_for(&show, f64::from(playback::RESYNC_SECONDS) + 0.1);
    let played = universe_one(&show);
    assert_eq!(landed[..16], played[..16], "resynced: the show's frame at the playhead");
    assert_ne!(
        mid[..16],
        played[..16],
        "crossfaded, not cut: {:?} on the way to {:?}",
        &mid[..16],
        &played[..16]
    );
}

/// Manual outlasts another song: the timeline's item replaced (what a
/// song change is to the lights), the lights are still by hand and the
/// new song's show changes nothing until resynced.
#[test]
fn manual_survives_a_song_change() {
    use project::Project as _;
    let engine = two_seconds_in();
    press(&engine, serde_json::json!({ "action": "playback.set_manual", "on": true }));
    render_for(&engine, 0.1);
    let taken = universe_one(&engine);
    let next = pressing(1, "Blue", 0.0, 16.0, 0.0);
    engine
        .project
        .execute(
            item::ItemAction::AddItem {
                item: next.item(ItemId(2), TrackId(1), 0.0, 16.0),
            }
            .into(),
        )
        .unwrap();
    engine
        .project
        .execute(item::ItemAction::RemoveItem { id: ItemId(1) }.into())
        .unwrap();
    render_for(&engine, 1.0);
    let state = press(&engine, serde_json::json!({ "action": "playback_read.desk_state" }));
    assert_eq!(state["manual"], serde_json::json!(true), "{state}");
    assert_eq!(
        universe_one(&engine)[..16],
        taken[..16],
        "the next song's show changes nothing by hand"
    );
    press(&engine, serde_json::json!({ "action": "playback.set_manual", "on": false }));
    render_for(&engine, 1.0);
    assert_ne!(universe_one(&engine)[..16], taken[..16], "resynced: the new song's show");
}

/// A hold over the show (`playback.hold_over_show`), let go, ends on the
/// show's frame at the playhead, as if it never happened.
#[test]
fn a_hold_let_go_ends_on_the_shows_frame() {
    let engine = two_seconds_in();
    press(&engine, serde_json::json!({ "action": "playback.hold_over_show", "on": true }));
    render_for(&engine, 1.0);
    assert!(
        universe_one(&engine)[..16].iter().all(|b| *b == 0),
        "held over the show, nothing of it: {:?}",
        &universe_one(&engine)[..16]
    );
    press(&engine, serde_json::json!({ "action": "playback.hold_over_show", "on": false }));
    render_for(&engine, 1.0);
    let after = universe_one(&engine);
    let show = two_seconds_in();
    render_for(&show, 2.0);
    assert_eq!(after[..16], universe_one(&show)[..16], "let go: the show's frame");
}

/// Blind (`dmx_output.set_blind`): the output holds the frame going out
/// when it was set, while the engine's own frame (what the visualizer and
/// every read of the lights show) goes on changing; `output_status` says
/// so. Off, the output is the live frame again.
#[test]
fn blind_parks_the_output_while_the_engine_s_frame_goes_on() {
    use dmx_out::{DmxOut, DmxOutRef, Output, OutputAction, OutputKind, Usb, UsbDevice};
    let (engine, show) = playing_with(serde_json::json!("Black"));
    let out: DmxOutRef = std::sync::Arc::new(dmx_out_fake::InstantDmxOut::new());
    out.execute(OutputAction::AddOutput {
        output: Output::new(1, OutputKind::Usb(Usb::new(UsbDevice::Path("/dev/fake".into())))),
    })
    .unwrap();
    engine.set_dmx_out(Some(out.clone()));
    let run = |name: &str, body: serde_json::Value| {
        let mut body = body;
        body["action"] = serde_json::json!(name);
        let call: action_call::Value = serde_json::from_value(body).unwrap();
        engine.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::from_value(call).unwrap(),
        })
    };
    let blind = || run("dmx_output_read.output_status", serde_json::json!({})).unwrap().unwrap()["blind"].clone();
    engine.send_lights(10.0);
    assert_eq!(out.last_sent(1), Some(show), "live: the show on the output");
    assert_eq!(blind(), serde_json::json!(false), "live by default");

    run("dmx_output.set_blind", serde_json::json!({"on": true})).expect("blind");
    assert_eq!(blind(), serde_json::json!(true));
    // The show changes under it (stopped: black on the engine's frame).
    stop_in_place(&engine);
    render_for(&engine, 0.1);
    assert_eq!(universe_one(&engine), [0; 512], "the engine's frame goes on: what would go out");
    for at in [11.0, 12.0, 13.0] {
        engine.send_lights(at);
        assert_eq!(out.last_sent(1), Some(show), "blind: the room holds the parked frame at {at} s");
    }
    // set_enabled is another thing: blind keeps sending (keep-alives) the parked frame.
    assert!(out.status().enabled);

    run("dmx_output.set_blind", serde_json::json!({"on": false})).expect("live");
    assert_eq!(blind(), serde_json::json!(false));
    for step in 0..=8 {
        engine.send_lights(14.0 + f64::from(step) * 0.1);
    }
    assert_eq!(out.last_sent(1), Some([0; 512]), "live again: the engine's frame on the output");
}

/// Every way a hand, a phone, a key or a show has of making the lights flash,
/// hammered as fast as the engine takes it, in a room that allows three
/// flashes a second: the bytes that leave never flash faster. Each path is
/// tried without the limit too, so one that stops flashing anything is seen.
#[test]
fn no_path_flashes_past_the_rooms_ceiling() {
    use dmx_out::{DmxOut, DmxOutRef, Output, OutputAction, OutputKind, Usb, UsbDevice};
    type Json = serde_json::Value;
    let held = |on: bool, name: &str| serde_json::json!({ "action": name, "on": on });
    let flash = |on: bool| serde_json::json!({ "action": "playback.flash_entry", "column": 3, "entry": 1, "down": on });
    let freeze = |on: bool| serde_json::json!({ "action": "playback.freeze", "level": if on { None } else { Some(0.0) } });
    let master = |on: bool| serde_json::json!({ "action": "playback.set_masters", "intensity": if on { 1.0 } else { 0.0 }, "fx_size": 1.0, "fx_speed": 1.0 });
    let panic = |on: bool| serde_json::json!({ "action": if on { "light_safety.clear_panic" } else { "light_safety.panic" } });
    let paths: Vec<(&str, Box<dyn Fn(bool) -> Vec<Json>>)> = vec![
        (
            "a hold over the show",
            Box::new(move |on| vec![held(!on, "playback.hold_over_show")]),
        ),
        ("panic", Box::new(move |on| vec![panic(on)])),
        ("the grand master", Box::new(move |on| vec![master(on)])),
        (
            "a hit out of a black out",
            Box::new(move |on| vec![flash(on), held(!on, "playback.hold_over_show")]),
        ),
        ("a stop of the stage", Box::new(move |on| vec![freeze(on)])),
        ("a stop with the master", Box::new(move |on| vec![freeze(on), master(on)])),
    ];
    let strongest = |ceiling: Option<f32>, path: &dyn Fn(bool) -> Vec<Json>| -> usize {
        let engine = desk_engine();
        if let Some(hz) = ceiling {
            press(&engine, serde_json::json!({ "action": "light_safety.set_venue_ceiling", "hz": hz }));
        }
        let out: DmxOutRef = std::sync::Arc::new(dmx_out_fake::InstantDmxOut::new());
        out.execute(OutputAction::AddOutput {
            output: Output::new(1, OutputKind::Usb(Usb::new(UsbDevice::Path("/dev/fake".into())))),
        })
        .unwrap();
        engine.set_dmx_out(Some(out.clone()));
        render_for(&engine, 2.0);
        let (mut rendered, mut was, mut flashes) = (Vec::new(), true, Vec::<f64>::new());
        for step in 0..120_u32 {
            for json in path(step % 6 >= 3) {
                press(&engine, json);
            }
            engine.render_into(u64::from(RATE.hz() / HZ), &mut rendered).unwrap();
            let at = 10.0 + f64::from(step) / f64::from(HZ);
            engine.send_lights(at);
            let level = out.last_sent(1).map_or(0, |bytes| bytes[0]);
            if level >= 128 && !was {
                flashes.push(at);
            }
            was = level >= 128 || (was && level >= 64);
        }
        // The most in any one second.
        flashes
            .iter()
            .map(|from| flashes.iter().filter(|at| (*from..*from + 0.99).contains(*at)).count())
            .max()
            .unwrap_or(0)
    };
    for (name, path) in &paths {
        let free = strongest(None, path);
        assert!(free > 3, "{name}: flashes without a limit, or this proves nothing: {free} a second");
        let limited = strongest(Some(3.0), path);
        assert!(limited <= 3, "{name}: {limited} flashes in a second");
    }
}

/// A look held by hand while the song jumps back to its start is still on.
#[test]
fn a_hold_outlasts_a_jump_back() {
    let engine = desk_engine();
    par_one(&engine, 5.0);
    press(
        &engine,
        serde_json::json!({ "action": "playback.select_entry", "column": 1, "entry": 1 }),
    );
    assert!(par_one(&engine, 0.1)[3] > 200, "the desk's Blue");
    engine
        .execute(crate::EngineAction::Transport(TransportAction::Seek { seconds: 2.0 }))
        .unwrap();
    par_one(&engine, 0.05);
    engine.keep_holds(0);
    let after = par_one(&engine, 0.2);
    assert!(after[3] > 200 && after[1] < 30, "still Blue: {after:?}");
}

/// Someone in the front row is hurting: a limit set while the lights are run
/// by hand counts at once, not at the resync.
#[test]
fn a_limit_set_while_by_hand_counts_at_once() {
    let engine = two_seconds_in();
    press(&engine, serde_json::json!({ "action": "playback.set_manual", "on": true }));
    render_for(&engine, 0.2);
    assert!(universe_one(&engine)[0] > 200, "Left lit");
    let rule = serde_json::json!({ "target": { "Group": "Left" }, "max_level": 0.2, "min_level": 0.0, "survives_blackout": false });
    press(
        &engine,
        serde_json::json!({ "action": "light_safety.set_protected", "protected": [rule] }),
    );
    render_for(&engine, 0.2);
    let level = universe_one(&engine)[0];
    assert!((30..=60).contains(&level), "held to a fifth: {level}");
}

/// A venue patched again mid-show (a par moved to another address), the grand
/// master at half: what goes out before a frame is made on the new patch is
/// the old one's, and the master still scales it.
#[test]
fn the_master_follows_a_patch_edit_with_the_frames() {
    let engine = two_seconds_in();
    press(
        &engine,
        serde_json::json!({ "action": "playback.set_masters", "intensity": 0.5, "fx_size": 1.0, "fx_speed": 1.0 }),
    );
    render_for(&engine, 0.1);
    engine.keep_holds(0);
    let half = universe_one(&engine)[0];
    assert!((100..150).contains(&half), "the par at half: {half}");
    press(
        &engine,
        serde_json::json!({ "action": "patch.set_addresses", "chan": 1, "addresses": [{ "universe": 1, "start_channel": 101 }], "force": true }),
    );
    engine.keep_holds(0);
    assert_eq!(universe_one(&engine)[0], half, "still the old frame, still at half");
    render_for(&engine, 0.1);
    engine.keep_holds(0);
    let moved = universe_one(&engine)[100];
    assert!((100..150).contains(&moved), "where it's patched now, at half: {moved}");
}

/// GO while the next song comes in (the show open is its already, the lights
/// still the last one's) is refused, not kept for the next song's first cue.
#[test]
fn a_go_as_the_next_song_comes_in_is_refused() {
    use transport::Transport as _;
    let engine = two_seconds_in();
    let go = || {
        engine.run(actions::Request {
            by: session::Author::LOCAL,
            action: actions::Action::Hand(show::HandAction::Go),
        })
    };
    engine.lighting.land_at(engine.transport.now() + 4_800);
    assert!(engine.song_coming());
    assert!(
        matches!(go(), Err(actions::Refusal::Hand(show::HandError::SongComing))),
        "not yet its song"
    );
    assert_eq!(engine.lighting.hand(), None);
    render_for(&engine, 0.2);
    assert!(go().is_ok(), "it plays now");
    assert_eq!(engine.lighting.hand(), Some((CueListId(1), CueId(1))));
}
