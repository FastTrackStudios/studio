//! The venue loads, spawns a fixture for every patched one, and a DMX
//! frame with one fixture's dimmer up reads back as that fixture lit.
//!
//! The viewer's own startup and frame systems (`spawn_venue`,
//! `resolve_live_dmx`, `update_live_fixtures`) in a Bevy app with no
//! renderer: what they spawn and decide is read back from the world.

use bevy::prelude::*;
use fixture::Attribute;
use stage_viz::camera::{CameraSources, ProgrammeView};
use stage_viz::spawn::{
    BeamEmitter, DmxRes, EmitterState, Fixture, GdtfLibraryRes, LiveDmx, VenueRes, VizSettings, resolve_live_dmx, spawn_venue,
    update_live_fixtures,
};
use stage_viz::{DmxUniverses, Venue};
use std::collections::BTreeSet;

fn room138() -> Venue {
    Venue::load(lighting_data::root().join("data/venues/room138-cbu")).unwrap()
}

/// The viewer's scene and frame systems over `venue`, reading `dmx`.
fn scene(venue: Venue, dmx: &DmxUniverses) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default(), TransformPlugin))
        .init_asset::<Mesh>()
        .init_asset::<StandardMaterial>()
        .init_asset::<Image>()
        .insert_resource(VenueRes(venue))
        .insert_resource(DmxRes(dmx.clone()))
        .insert_resource(VizSettings {
            haze: 0.6,
            ambient: 0.15,
            // People and props are models the asset server would load;
            // the rig is what this is about.
            show_props: false,
            overlay: false,
            fps: false,
            exclude: Vec::new(),
            body_glow: false,
            reflective_deck: false,
            screen_content: None,
            canvas_content: std::collections::HashMap::default(),
            canvas_focus: std::collections::HashMap::default(),
            assets_dir: stage_viz::app::default_assets_dir(),
        })
        .insert_resource(GdtfLibraryRes(None))
        .insert_resource(ProgrammeView {
            target: Handle::default(),
            size: stage_viz::camera::SOURCE_SIZE,
            host_wants: false,
            canvas_wants: false,
            camera: None,
        })
        .init_resource::<CameraSources>()
        .init_resource::<LiveDmx>()
        .init_resource::<stage_viz::haze::HazeLevel>()
        .add_systems(Startup, spawn_venue)
        .add_systems(Update, (resolve_live_dmx, update_live_fixtures).chain());
    app
}

/// Every fixture index with an emitter putting out light.
fn lit(app: &mut App) -> BTreeSet<usize> {
    let world = app.world_mut();
    let mut emitters = world.query::<(&BeamEmitter, &EmitterState)>();
    emitters
        .iter(world)
        .filter(|(_, state)| state.color.is_some_and(|c| c.iter().any(|v| *v > 0.0)))
        .map(|(emitter, _)| emitter.fixture)
        .collect()
}

/// The fixtures the venue's patch resolves (an address and a channel
/// map) that are drawn: all but lamp 0 of a fixture patched lamp by lamp,
/// which is the fixture's own level and colour, drawn by its lamps.
fn patched(venue: &Venue) -> BTreeSet<usize> {
    (0..venue.fixtures.len())
        .filter(|i| venue.fixtures[*i].patched && venue.patch().get(*i).is_some())
        .filter(|i| venue.fixtures[*i].cell != Some(0))
        .collect()
}

#[test]
fn room138_spawns_a_fixture_for_every_patched_fixture() {
    let venue = room138();
    // The recital rig (voyager, f2941105): RockStrips as 8 sections each.
    assert_eq!(venue.fixtures.len(), 88, "room138's fixtures.json");
    let resolved = (0..88).filter(|i| venue.patch().get(*i).is_some()).count();
    assert_eq!(resolved, 88, "every fixture in room138 resolves to a channel map");
    // Four towers are patched lamp by lamp: each tower's own record (lamp
    // 0) is its level and colour, drawn by its lamps.
    let lamp_zero = venue.fixtures.iter().filter(|f| f.cell == Some(0)).count();
    assert_eq!(lamp_zero, 4);
    let expected = patched(&venue);
    assert_eq!(expected.len(), 84);

    let mut app = scene(venue, &DmxUniverses::new());
    app.update();
    let world = app.world_mut();
    let spawned: BTreeSet<usize> = world.query::<&Fixture>().iter(world).map(|f| f.index).collect();
    assert_eq!(spawned, expected, "one fixture entity per patched fixture");
    let emitting: BTreeSet<usize> = world.query::<&BeamEmitter>().iter(world).map(|e| e.fixture).collect();
    assert_eq!(emitting, expected, "every patched fixture has an emitter");
    assert!(lit(&mut app).is_empty(), "with no DMX the rig is dark");
}

#[test]
fn a_frame_with_one_par_s_dimmer_up_lights_that_par_and_nothing_else() {
    let venue = room138();
    let par = venue
        .fixtures
        .iter()
        .position(|f| f.name == "Tree 1 Par 1 — Bass")
        .expect("room138 has Tree 1 Par 1");
    let patch = venue.patch().get(par).expect("the par is patched").clone();
    let offset = |wanted: &Attribute| {
        patch
            .map
            .channels
            .iter()
            .find(|(_, attr)| attr == wanted)
            .map(|(offset, _)| *offset)
    };
    let dimmer = offset(&Attribute::Dimmer).expect("a par has a dimmer");
    let red = offset(&Attribute::ColorAdd {
        channel: fixture::ColorChannel::Red,
    });

    // One universe's frame, as the outlet sends it: the par's dimmer and
    // red at full, everything else zero.
    let mut frame = [0_u8; 512];
    let start = usize::from(patch.address.start_channel) - 1;
    frame[start + usize::from(dimmer)] = 255;
    if let Some(red) = red {
        frame[start + usize::from(red)] = 255;
    }
    let dmx = DmxUniverses::new();
    let mut app = scene(venue, &dmx);
    app.update();
    assert!(lit(&mut app).is_empty());

    dmx.write_universe(patch.address.universe, &frame);
    app.update();
    assert_eq!(lit(&mut app), BTreeSet::from([par]), "the par, and only the par, is lit");

    // And dark again when the frame says so.
    dmx.write_universe(patch.address.universe, &[0; 512]);
    app.update();
    assert!(lit(&mut app).is_empty());
}

/// The golden's frame at 60 s, written into the universes as the
/// listeners write what arrives: what it lights is what its bytes say.
#[test]
fn the_golden_lights_the_rig_its_bytes_light() {
    let venue = room138();
    let path = lighting_data::root().join("data/goldens/out-of-the-black.frames.zz");
    let golden = light_frames::Golden::read(&path, 40, &[1]).unwrap();
    let dmx = DmxUniverses::new();
    dmx.write_universe(1, golden.universe(60 * 40, 1).unwrap());
    let expected: BTreeSet<usize> = patched(&venue)
        .into_iter()
        .filter(|i| {
            let p = venue.patch().get(*i).unwrap();
            // As the viewer reads it: a lamp lit by its tower's colour too.
            let live = dmx.resolve_patch(p);
            let open = live.strobe.is_none_or(|s| s <= 0.0);
            let coloured = !live.has_color || live.color.iter().any(|c| *c > 0.0);
            live.dimmer > 0.02 && open && coloured
        })
        .collect();
    let mut app = scene(venue, &dmx);
    app.update();
    app.update();
    let lit = lit(&mut app);
    assert!(!lit.is_empty(), "something is lit a minute into Out of the Black");
    assert_eq!(lit, expected);
}

/// A mover's beam tilts with its tilt bytes (#1149: the 3D view showed
/// Room 138's heads pointing the same way at tilt 17° and 91°, the
/// picture reading them apart): one head driven to two tilts 100° apart,
/// its beam's direction in the room turns by about that much.
#[test]
fn a_movers_beam_turns_with_its_tilt() {
    let venue = room138();
    let mover = (0..venue.fixtures.len())
        .find(|i| {
            venue
                .patch()
                .get(*i)
                .is_some_and(|p| p.map.channels.iter().any(|(_, a)| *a == Attribute::Tilt))
        })
        .expect("room138 has a mover");
    let patch = venue.patch().get(mover).unwrap().clone();
    let offset = |wanted: &Attribute| {
        patch
            .map
            .channels
            .iter()
            .find(|(_, attr)| attr == wanted)
            .map(|(offset, _)| usize::from(*offset))
    };
    let start = usize::from(patch.address.start_channel) - 1;
    // The wire's tilt: degrees from the middle over 270° (the encoder's).
    let byte = |degrees: f32| ((degrees / 270.0 + 0.5) * 255.0).round() as u8;
    let frame = |tilt: f32| {
        let mut frame = [0_u8; 512];
        frame[start + offset(&Attribute::Tilt).unwrap()] = byte(tilt);
        if let Some(pan) = offset(&Attribute::Pan) {
            frame[start + pan] = byte(0.0);
        }
        if let Some(dimmer) = offset(&Attribute::Dimmer) {
            frame[start + dimmer] = 255;
        }
        frame
    };
    // A head's first reading lands at once (its motors pace the moves
    // after): a scene for each tilt.
    let beam = |tilt: f32| -> Vec3 {
        let dmx = DmxUniverses::new();
        dmx.write_universe(patch.address.universe, &frame(tilt));
        let mut app = scene(room138(), &dmx);
        app.update();
        app.update();
        let world = app.world_mut();
        let mut emitters = world.query::<(&BeamEmitter, &GlobalTransform)>();
        let (_, at) = emitters.iter(world).find(|(e, _)| e.fixture == mover).expect("the mover's emitter");
        at.compute_transform().rotation * Vec3::NEG_Z
    };
    let (low, high) = (beam(-20.0), beam(80.0));
    let turned = low.angle_between(high).to_degrees();
    assert!(
        (turned - 100.0).abs() < 15.0,
        "the beam turned {turned:.1}° for a 100° tilt ({low:?} -> {high:?})"
    );
}

/// A still with no view asked for frames the whole rig, near enough to
/// see it (#1149: the house view cut Room 138's tree pars off; a sphere
/// round the rig put the eye outside the room and the rig a smudge): every
/// fixture in the view, the rig across 50% to 90% of its width, each
/// fixture at least a few pixels across, the eye inside the room at about
/// standing height.
#[test]
fn a_still_frames_every_fixture_of_the_rig() {
    let venue = room138();
    let rig: Vec<Vec3> = venue.fixtures.iter().filter(|f| f.patched).map(|f| f.position.to_vec3()).collect();
    let (width, height) = (1600.0_f32, 1000.0_f32);
    let room = venue.bounds();
    let (eye, look, fov) = stage_viz::ViewPreset::frame_rig(&rig, room, width / height).expect("a rig");
    assert!(
        eye.x > room.0.x && eye.x < room.1.x && eye.y > room.0.y && eye.y < room.1.y,
        "the eye {eye:?} inside the room {room:?}"
    );
    assert!(eye.z - room.0.z > 1.5 && eye.z - room.0.z < 3.5, "about standing height: {eye:?}");
    let on: Vec<(f32, f32, f32)> = rig
        .iter()
        .map(|p| stage_viz::ViewPreset::project(eye, look, fov, width / height, *p).expect("in front of the eye"))
        .collect();
    for (point, (x, y, _)) in rig.iter().zip(&on) {
        assert!(x.abs() <= 1.0 && y.abs() <= 1.0, "{point:?} out of the view at ({x:.2}, {y:.2})");
    }
    let (lo, hi) = on.iter().fold((f32::MAX, f32::MIN), |(lo, hi), (x, _, _)| (lo.min(*x), hi.max(*x)));
    let across = (hi - lo) / 2.0;
    assert!((0.5..=0.9).contains(&across), "the rig across {:.0}% of the width", across * 100.0);
    // A fixture 20 cm across, as many pixels as its depth gives it.
    let tan_y = (fov.to_radians() * 0.5).tan();
    for (point, (_, _, depth)) in rig.iter().zip(&on) {
        let pixels = 0.2 / (2.0 * depth * tan_y) * height;
        assert!(pixels >= 4.0, "{point:?} only {pixels:.1} px across");
    }
    // The tree pars (front of house) are in it, the two trees side by side
    // on the picture, not one behind the other.
    let tree = |name: &str| -> f32 {
        let xs: Vec<f32> = venue
            .fixtures
            .iter()
            .filter(|f| f.patched && f.name.starts_with(name))
            .map(|f| {
                stage_viz::ViewPreset::project(eye, look, fov, width / height, f.position.to_vec3())
                    .expect("in front")
                    .0
            })
            .collect();
        assert!(xs.len() >= 4, "{name}'s pars in the rig");
        xs.iter().sum::<f32>() / xs.len() as f32
    };
    let (one, two) = (tree("Tree 1 "), tree("Tree 2 "));
    assert!((one - two).abs() >= 0.05, "the trees at {one:.2} and {two:.2}: one hides the other");
    // To the side of the rig: out of the beams of movers aimed at the audience.
    let widest = rig.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    assert!(eye.x > widest, "the eye {eye:?} in front of the rig, in its beams");
}

/// The venue's `fixtures.json` rewritten (Studio's `patch.set_placement`
/// on a paired session): the fixture hangs where it says from the next
/// frame, no restart.
#[test]
fn a_fixture_moved_in_the_venue_files_moves_in_the_view() {
    let dir = std::env::temp_dir().join(format!("stage-viz-watch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let from = lighting_data::root().join("data/venues/room138-cbu");
    for entry in std::fs::read_dir(&from).unwrap().flatten().filter(|e| e.path().is_file()) {
        std::fs::copy(entry.path(), dir.join(entry.file_name())).unwrap();
    }
    let venue = Venue::load(&dir).unwrap();
    let index = venue.fixtures.iter().position(|f| f.patched && f.cell != Some(0)).unwrap();
    let mut app = scene(venue, &DmxUniverses::default());
    app.insert_resource(stage_viz::controls::VenueDir(Some(dir.clone())))
        .insert_resource(stage_viz::venue_watch::WatchEvery(std::time::Duration::ZERO))
        .add_systems(Update, stage_viz::venue_watch::venue_watch);
    app.update();
    let path = dir.join("fixtures.json");
    let mut records: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    records[index]["position"] = serde_json::json!({ "x": 0.0, "y": -9.0, "z": 0.5 });
    std::fs::write(&path, serde_json::to_string(&records).unwrap()).unwrap();
    app.update();
    app.update();
    let world = app.world_mut();
    assert!(
        (world.resource::<VenueRes>().0.fixtures[index].position.y + 9.0).abs() < 1e-4,
        "the venue read again"
    );
    let mut moved = world.query::<(&Fixture, &GlobalTransform)>();
    let (_, at) = moved.iter(world).find(|(f, _)| f.index == index).expect("its entity");
    assert!(
        (at.translation().y + 9.0).abs() < 0.6,
        "hung where the file says: {:?}",
        at.translation()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
