//! The stage read from bytes `dmx-encode` wrote: what goes in comes back
//! (a level, a colour, a mover's pan and tilt), each fixture where it hangs.

use std::collections::HashMap;

use dmx_encode::{PatchTable, encode_values};
use fixture::{Attribute, ChannelMap, ColorChannel, Fixture, FixtureLibrary, FixtureType, Movement};
use patch::{DmxAddress, Patched, Placement, Quat, Vec3};
use stage_picture::{CHANNELS, Kind, picture};

fn rig() -> (patch::Patch, FixtureLibrary) {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    let par = FixtureType::new(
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
    );
    let head = FixtureType {
        movement: Some(Movement {
            pan_deg: 540.0,
            tilt_deg: 270.0,
        }),
        ..FixtureType::new(
            "Head",
            "4ch",
            ChannelMap::new(
                4,
                vec![
                    (0, Attribute::Pan),
                    (1, Attribute::Tilt),
                    (2, Attribute::Dimmer),
                    colour(3, ColorChannel::Blue),
                ],
            ),
        )
    };
    let (library, refused) = FixtureLibrary::from_types([par, head]);
    assert!(refused.is_empty());
    let hung = |chan, fixture_type: &str, start, x| Patched {
        addresses: vec![DmxAddress {
            universe: 1,
            start_channel: start,
        }],
        placement: Some(Placement {
            position: Vec3 { x, y: 0.0, z: 4.0 },
            orientation: Quat {
                w: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        }),
        ..Patched::new(Fixture {
            chan,
            fixture_type: fixture_type.into(),
            mode: "4ch".into(),
            name: String::new(),
        })
    };
    let unhung = Patched::new(Fixture {
        chan: 3,
        fixture_type: "Par".into(),
        mode: "4ch".into(),
        name: String::new(),
    });
    (
        patch::Patch::from_parts("", [hung(1, "Par", 1, -1.0), hung(2, "Head", 5, 1.0), unhung], [], []),
        library,
    )
}

#[test]
fn what_was_encoded_reads_back() {
    let (patch, library) = rig();
    let table = PatchTable::from_patch(&patch, &library);
    let values: HashMap<(u32, Attribute), f32> = [
        ((1, Attribute::Dimmer), 0.5),
        (
            (
                1,
                Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
            ),
            1.0,
        ),
        (
            (
                1,
                Attribute::ColorAdd {
                    channel: ColorChannel::Blue,
                },
            ),
            0.2,
        ),
        ((2, Attribute::Dimmer), 1.0),
        ((2, Attribute::Pan), 90.0),
        ((2, Attribute::Tilt), -45.0),
        (
            (
                2,
                Attribute::ColorAdd {
                    channel: ColorChannel::Blue,
                },
            ),
            1.0,
        ),
    ]
    .into_iter()
    .collect();
    let mut universe = [0u8; CHANNELS];
    for (u, channel, level) in encode_values(&table, &values) {
        if u == 1 {
            universe[usize::from(channel)] = level;
        }
    }
    let stage = picture(&patch, &library, |n| (n == 1).then_some(&universe));
    assert_eq!(stage.fixtures.len(), 2, "the unhung one isn't on the plan");
    let par = &stage.fixtures[0];
    assert_eq!((par.kind, par.x), (Kind::Wash, -1.0));
    assert!((par.intensity - 0.5).abs() < 0.01, "{}", par.intensity);
    // Read back through its LEDs (the encoder's model): a stage red is
    // redder than sRGB's, so it comes back into gamut a few steps bluer.
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 8);
    assert!(near(par.colour, [255, 0, 51]), "{:?}", par.colour);
    assert!(par.lit().starts_with("#80001"), "its colour at half: {}", par.lit());
    let head = &stage.fixtures[1];
    assert_eq!(head.kind, Kind::Mover);
    assert!((head.pan.unwrap() - 90.0).abs() < 2.2, "pan to a byte's step: {:?}", head.pan);
    assert!((head.tilt.unwrap() + 45.0).abs() < 1.1, "{:?}", head.tilt);
    // Nothing sent yet: dark.
    let dark = picture(&patch, &library, |_| None);
    assert!(dark.fixtures.iter().all(|f| f.intensity == 0.0));
}

/// The par at half in red with a touch of blue, the head full in blue.
fn lit_universe(patch: &patch::Patch, library: &FixtureLibrary) -> [u8; CHANNELS] {
    let table = PatchTable::from_patch(patch, library);
    let values: HashMap<(u32, Attribute), f32> = [
        ((1, Attribute::Dimmer), 0.5),
        (
            (
                1,
                Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
            ),
            1.0,
        ),
        ((2, Attribute::Dimmer), 1.0),
        (
            (
                2,
                Attribute::ColorAdd {
                    channel: ColorChannel::Blue,
                },
            ),
            1.0,
        ),
    ]
    .into_iter()
    .collect();
    let mut universe = [0u8; CHANNELS];
    for (u, channel, level) in encode_values(&table, &values) {
        if u == 1 {
            universe[usize::from(channel)] = level;
        }
    }
    universe
}

/// Every patched fixture is read, hung or not, with its address: what
/// `lights_read.frame` lists; the plan draws only the hung ones.
#[test]
fn every_patched_fixture_is_read_hung_or_not() {
    let (patch, library) = rig();
    let universe = lit_universe(&patch, &library);
    let read = stage_picture::readings(&patch, &library, |n| (n == 1).then_some(&universe));
    assert_eq!(
        read.iter().map(|r| (r.fixture.chan, r.placed, r.address)).collect::<Vec<_>>(),
        vec![(1, true, Some((1, 1))), (2, true, Some((1, 5))), (3, false, None)]
    );
    assert!((read[0].fixture.intensity - 0.5).abs() < 0.01);
    assert_eq!(read[0].strobe, None, "a par with no shutter channel");
}

/// The picture: each hung fixture a dot in its colour at its level, where
/// it hangs (the par left of the head), on a dark ground.
#[test]
fn the_stage_is_drawn_from_above_in_the_fixtures_colours() {
    let (patch, library) = rig();
    let universe = lit_universe(&patch, &library);
    let stage = picture(&patch, &library, |n| (n == 1).then_some(&universe));
    let (w, h) = (200u32, 100u32);
    let rgba = stage_picture::draw(&stage, (w, h));
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    let pixel = |x: u32, y: u32| {
        [
            rgba[((y * w + x) * 4) as usize],
            rgba[((y * w + x) * 4 + 1) as usize],
            rgba[((y * w + x) * 4 + 2) as usize],
        ]
    };
    // The plan spans x -2..2, y -1..1 (a metre round the fixtures): 50 px a
    // metre across 200, so the par (x -1) is at 50, the head (x 1) at 150.
    // Within a few steps: each read back through its LEDs (a stage red and
    // blue lie outside sRGB, brought in a little toward the others).
    let near = |a: [u8; 3], b: [u8; 3]| a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= 16);
    assert!(near(pixel(50, 50), [128, 0, 0]), "the par, red at half: {:?}", pixel(50, 50));
    assert!(near(pixel(150, 50), [0, 0, 255]), "the head, blue at full: {:?}", pixel(150, 50));
    assert_eq!(pixel(2, 2), [18, 18, 22], "the ground");
    let file = stage_picture::png(&stage, (w, h));
    assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
}

/// A fixture's lamps are drawn beside it, not under it (#1149: the top
/// view hid a tower's lamps under its own record's disc and its mover's):
/// a fixture and its six lamps all at one place, each lamp its own colour,
/// every lamp's colour is somewhere in the picture.
#[test]
fn a_fixtures_lamps_are_drawn_beside_it() {
    let fixture = |cell: Option<u8>, colour: [u8; 3]| stage_picture::StageFixture {
        chan: 1,
        name: "tower".into(),
        x: 0.0,
        y: 0.0,
        kind: Kind::Wash,
        intensity: 1.0,
        colour,
        pan: None,
        tilt: None,
        patched: true,
        cell,
    };
    let colours = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0], [0, 255, 255], [255, 0, 255]];
    let mut fixtures = vec![fixture(Some(0), [255, 255, 255])];
    fixtures.extend(
        colours
            .iter()
            .enumerate()
            .map(|(n, c)| fixture(Some(u8::try_from(n + 1).unwrap()), *c)),
    );
    let (w, h) = (300_u32, 300_u32);
    let rgba = stage_picture::draw(&stage_picture::StagePicture { fixtures }, (w, h));
    for colour in colours {
        assert!(rgba.chunks(4).any(|px| px[..3] == colour), "lamp {colour:?} drawn");
    }
    assert!(rgba.chunks(4).any(|px| px[..3] == [255, 255, 255]), "the fixture's own disc too");
}

/// A tower as Room 138 patches its ZQ01334s: the fixture itself (lamp 0:
/// the level and a bar-wide colour) and its lamps (each a white and a
/// colour of its own), one address. A master left uncoloured reads as its
/// lamps, not white (#1149, the recital pilots: Fire's tower masters
/// #ffffff); one coloured reads as its own colour; with its lamps dark,
/// dark.
#[test]
fn a_master_with_no_colour_of_its_own_reads_as_its_lamps() {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    let (r, g, b, w) = (ColorChannel::Red, ColorChannel::Green, ColorChannel::Blue, ColorChannel::White);
    let map = ChannelMap::new(
        12,
        vec![
            (0, Attribute::Dimmer),
            colour(1, r),
            colour(2, g),
            colour(3, b),
            colour(4, w),
            colour(5, r),
            colour(6, g),
            colour(7, b),
            colour(8, w),
            colour(9, r),
            colour(10, g),
            colour(11, b),
        ],
    );
    let (library, refused) = FixtureLibrary::from_types([FixtureType::new("Tower", "12ch", map)]);
    assert!(refused.is_empty());
    let lamp = |chan, cell| Patched {
        addresses: vec![DmxAddress {
            universe: 1,
            start_channel: 1,
        }],
        placement: Some(Placement {
            position: Vec3 { x: 0.0, y: 0.0, z: 2.0 },
            orientation: Quat {
                w: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        }),
        cell: Some(cell),
        ..Patched::new(Fixture {
            chan,
            fixture_type: "Tower".into(),
            mode: "12ch".into(),
            name: format!("lamp {cell}"),
        })
    };
    let patch = patch::Patch::from_parts("", [lamp(1, 0), lamp(2, 1), lamp(3, 2)], [], []);
    let read = |bytes: &[(usize, u8)]| {
        let mut universe = [0_u8; CHANNELS];
        for (channel, byte) in bytes {
            universe[channel - 1] = *byte;
        }
        let master = stage_picture::readings(&patch, &library, |_| Some(&universe))
            .into_iter()
            .find(|r| r.fixture.cell == Some(0))
            .unwrap()
            .fixture;
        (master.intensity, master.colour)
    };
    // Full, the bar's colour off, both lamps red.
    let (level, colour) = read(&[(1, 255), (6, 255), (10, 255)]);
    assert!(
        level > 0.99 && colour[0] > 200 && colour[1] < 60 && colour[2] < 60,
        "as its red lamps: {level} {colour:?}"
    );
    // Half, one lamp red and one blue at full: half, between the two.
    let (level, colour) = read(&[(1, 128), (6, 255), (12, 255)]);
    assert!(
        (level - 0.5).abs() < 0.02 && colour[0] > 60 && colour[2] > 60,
        "its lamps mixed: {level} {colour:?}"
    );
    // The bar's own colour blue: blue, whatever the lamps.
    let (_, colour) = read(&[(1, 255), (4, 255), (6, 255), (10, 255)]);
    assert!(colour[2] > 200 && colour[0] < 60, "its own colour: {colour:?}");
    // Its lamps dark: dark, not a white at full.
    let (level, _) = read(&[(1, 255)]);
    assert!(level < 0.01, "dark with its lamps: {level}");
}
