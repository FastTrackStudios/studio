use fixture::{Attribute, ChannelMap, ColorChannel, Fixture, FixtureType, WheelSlot};
use palette::{Beam, Body, Palette};
use patch::{DmxAddress, Patch, PatchAction};

use super::*;

/// A mover: pan, pan fine, tilt, tilt fine, dimmer, colour wheel, gobo
/// wheel, zoom, shutter (resting open at 255), a "Prism" channel.
fn mover_type() -> FixtureType {
    let map = ChannelMap::new(
        10,
        vec![
            (0, Attribute::Pan),
            (1, Attribute::PanFine),
            (2, Attribute::Tilt),
            (3, Attribute::TiltFine),
            (4, Attribute::Dimmer),
            (5, Attribute::ColorWheel { slot: 0 }),
            (6, Attribute::GoboWheel { slot: 0 }),
            (7, Attribute::Zoom),
            (8, Attribute::Strobe),
            (9, Attribute::Custom("Prism".into())),
        ],
    );
    let mut mover = FixtureType::new("Mover", "10ch", map);
    if let Some(mode) = mover.modes.get_mut("10ch") {
        mode.rest = vec![(8, 255)];
    }
    mover.colour.wheel = vec![
        WheelSlot {
            name: "Open".into(),
            value: 0,
            colour: String::new(),
        },
        WheelSlot {
            name: "Red".into(),
            value: 20,
            colour: String::new(),
        },
    ];
    mover
}

/// An RGBW par.
fn par_type() -> FixtureType {
    let channels = [ColorChannel::Red, ColorChannel::Green, ColorChannel::Blue, ColorChannel::White];
    FixtureType::new(
        "Par",
        "4ch",
        ChannelMap::new(
            4,
            (0..)
                .zip(channels)
                .map(|(o, channel)| (o, Attribute::ColorAdd { channel }))
                .collect(),
        ),
    )
}

fn library() -> FixtureLibrary {
    FixtureLibrary::from_types([mover_type(), par_type()]).0
}

/// The mover as 1 at 1.101, the par as 2 at 1.1.
fn patch() -> Patch {
    let add = |patch: &Patch, chan, kind: &str, mode: &str, start| {
        patch
            .apply(
                &library(),
                &PatchAction::AddFixture {
                    fixture: Fixture {
                        chan,
                        fixture_type: kind.into(),
                        mode: mode.into(),
                        name: String::new(),
                    },
                    address: Some(DmxAddress {
                        universe: 1,
                        start_channel: start,
                    }),
                    force: false,
                },
            )
            .unwrap()
    };
    add(&add(&Patch::default(), 1, "Mover", "10ch", 101), 2, "Par", "4ch", 1)
}

/// The venue's beam palettes: two gobos and a zoom.
fn beams() -> Vec<Palette> {
    let beam = |name: &str, values: Vec<(Attribute, f32)>| Palette::new(name, Body::Beam(Beam { values }));
    vec![
        beam("Gobo Stars", vec![(Attribute::GoboWheel { slot: 0 }, 0.3)]),
        beam("Gobo Dots", vec![(Attribute::GoboWheel { slot: 0 }, 0.1)]),
        beam("Narrow", vec![(Attribute::Zoom, 0.0)]),
    ]
}

fn mover() -> TestedFixture {
    TestedFixture::of(&patch(), &library(), &beams(), 1).expect("the mover is tested")
}

#[test]
fn a_fixture_reads_with_its_wheels_and_the_venues_gobos() {
    let mover = mover();
    assert_eq!(mover.address, Some((1, 101)));
    assert_eq!(
        mover.colour_wheel.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        ["Open", "Red"]
    );
    assert_eq!(
        mover.gobos.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(),
        [
            "Open",
            "Gobo 1",
            "Gobo 2",
            "Gobo Dots",
            "Gobo 4",
            "Gobo 5",
            "Gobo 6",
            "Gobo 7",
            "Gobo Stars"
        ],
        "the uncharted wheel, a palette on a slot naming it, one between slots its own, the zoom left out"
    );
    assert_eq!(TestedFixture::rig(&patch(), &library(), &beams()).len(), 2);
    assert!(TestedFixture::of(&patch(), &library(), &beams(), 9).is_none());
}

#[test]
fn every_channel_has_one_control_and_pan_and_tilt_one_pad() {
    let groups = mover().controls();
    let names: Vec<Group> = groups.iter().map(|(group, _)| *group).collect();
    assert_eq!(
        names,
        [
            Group::Dimmer,
            Group::ColourWheel,
            Group::Gobo,
            Group::Position,
            Group::Beam,
            Group::Strobe,
            Group::Other
        ]
    );
    let pad = &groups.iter().find(|(group, _)| *group == Group::Position).unwrap().1;
    assert_eq!(pad.len(), 1);
    assert_eq!(pad[0].kind, Kind::Pad { fine: true });
    let other = &groups.iter().find(|(group, _)| *group == Group::Other).unwrap().1;
    assert_eq!((other[0].kind.clone(), other[0].label.as_str()), (Kind::Byte, "Prism"));
}

#[test]
fn a_wheel_with_no_chart_is_evenly_spaced_slots() {
    let bare = TestedFixture {
        gobos: Vec::new(),
        ..mover()
    };
    let gobo = bare.controls().into_iter().find(|(group, _)| *group == Group::Gobo).unwrap().1;
    let Kind::Wheel(slots) = &gobo[0].kind else { panic!("a wheel") };
    assert_eq!(slots.len(), usize::from(UNCHARTED_SLOTS));
}

#[test]
fn home_is_full_open_white_centred_and_the_shutter_where_it_rests() {
    let mover = mover();
    let home = Tester::home(&mover);
    let bytes: BTreeMap<u16, u8> = home.bytes(&mover).into_iter().collect();
    assert_eq!(bytes[&4], 255, "full");
    assert_eq!((bytes[&0], bytes[&2]), (128, 128), "pan and tilt in the middle (16 bits: 0x8000)");
    assert_eq!(bytes[&5], 0, "the colour wheel open");
    assert_eq!(bytes[&8], 255, "the shutter where it rests: open");
    let par = TestedFixture::of(&patch(), &library(), &beams(), 2).unwrap();
    let home = Tester::home(&par);
    assert_eq!(home.bytes(&par), vec![(0, 0), (1, 0), (2, 0), (3, 255)], "the white emitter alone");
}

#[test]
fn a_value_is_kept_in_range_and_a_raw_byte_gives_way_to_it() {
    let mover = mover();
    let mut tester = Tester::home(&mover);
    tester.set_raw(4, 12);
    assert_eq!(tester.bytes(&mover)[4], (4, 12), "a byte by hand over the dimmer");
    tester.set(&mover, &Attribute::Dimmer, 2.0);
    assert_eq!(tester.bytes(&mover)[4], (4, 255), "the dimmer again, at most full");
    tester.set(&mover, &Attribute::Pan, 1000.0);
    assert_eq!(tester.value(&Attribute::Pan), PAN_HALF);
    tester.set_raw(9, 200);
    let PlaybackAction::TestFixture { chan, raw, .. } = tester.action(&mover) else {
        panic!("a test")
    };
    assert_eq!((chan, raw.last().copied()), (1, Some((9, 200))));
}

#[test]
fn the_bytes_are_the_footprint_through_the_mode_fine_pan_included() {
    let mover = mover();
    let test = FixtureTest {
        values: vec![(Attribute::Pan, 270.0), (Attribute::Zoom, 0.5)],
        raw: vec![(9, 7)],
    };
    let out: BTreeMap<u16, u8> = bytes(&mover.map, &mover.rest, &test).into_iter().collect();
    assert_eq!(out.len(), 10);
    assert_eq!((out[&0], out[&1]), (255, 255), "pan at its end, both bytes");
    assert_eq!(out[&7], dmx_encode::encode_attribute_byte(&mover.map, &Attribute::Zoom, 0.5));
    assert_eq!((out[&8], out[&9]), (255, 7), "the shutter at rest, the prism by hand");
}

#[test]
fn the_close_up_is_in_front_of_it_looking_just_under_it() {
    let mut mover = mover();
    assert!(mover.close_up().is_none(), "no place, no close-up");
    mover.place = Some([1.0, 4.0, 5.0]);
    let (eye, look) = mover.close_up().unwrap();
    assert!(eye[1] < look[1], "the eye towards the house");
    assert_eq!(look, [1.0, 4.0, 4.2]);
}

#[test]
fn an_uncharted_gobo_wheel_is_open_then_seven_gobos_eight_bytes_apart() {
    let mover = TestedFixture::of(&patch(), &library(), &[], 1).unwrap();
    let mut tester = Tester::home(&mover);
    let mut bytes = Vec::new();
    for slot in &mover.gobos {
        tester.set(&mover, &Attribute::GoboWheel { slot: 0 }, slot.value);
        bytes.push(tester.bytes(&mover)[6].1);
    }
    assert_eq!(
        bytes,
        [0, 8, 16, 24, 32, 40, 48, 56],
        "the slots the stage draws, not the shake or spin ranges"
    );
    assert_eq!(mover.gobos[0].name, "Open");
    tester = Tester::home(&mover);
    assert_eq!(tester.bytes(&mover)[6].1, 0, "home is the open slot");
}

/// A bar: a dimmer, one R, G, B for the whole bar, then R, G, B, W for
/// each of three lamps; patched lamp by lamp as 11, 12, 13 at 1.201.
fn bar() -> (Patch, FixtureLibrary) {
    use ColorChannel::{Blue, Green, Red, White};
    let mut channels = vec![(0, Attribute::Dimmer)];
    let colours = [Red, Green, Blue].into_iter().chain((0..3).flat_map(|_| [Red, Green, Blue, White]));
    channels.extend((1..).zip(colours).map(|(o, channel)| (o, Attribute::ColorAdd { channel })));
    let bar = FixtureType::new("Bar", "16ch", ChannelMap::new(16, channels));
    let library = FixtureLibrary::from_types([bar]).0;
    let mut patch = Patch::default();
    for (chan, lamp) in [(11, 1), (12, 2), (13, 3)] {
        patch = patch
            .apply(
                &library,
                &PatchAction::AddFixture {
                    fixture: Fixture {
                        chan,
                        fixture_type: "Bar".into(),
                        mode: "16ch".into(),
                        name: format!("Bar 1 Lamp {lamp}"),
                    },
                    address: Some(DmxAddress {
                        universe: 1,
                        start_channel: 201,
                    }),
                    force: true,
                },
            )
            .unwrap();
        patch = patch.apply(&library, &PatchAction::SetCell { chan, cell: Some(lamp) }).unwrap();
    }
    (patch, library)
}

#[test]
fn a_fixture_patched_lamp_by_lamp_is_one_fixture_with_its_lamps() {
    let (patch, library) = bar();
    let bar = TestedFixture::of(&patch, &library, &[], 13).unwrap();
    assert_eq!(
        (bar.chan, bar.name.as_str()),
        (11, "Bar 1"),
        "any lamp opens the whole fixture, by its first record"
    );
    assert_eq!(TestedFixture::rig(&patch, &library, &[]).len(), 1);
    let lamps: Vec<(u8, &str, usize)> = bar.lamps.iter().map(|l| (l.cell, l.name.as_str(), l.channels.len())).collect();
    assert_eq!(lamps, [(0, "Shared", 3), (1, "Lamp 1", 4), (2, "Lamp 2", 4), (3, "Lamp 3", 4)]);
    assert_eq!(bar.channel_label(1), "Red · Shared");
    assert_eq!(bar.channel_label(14), "Blue · Lamp 3");
    assert_eq!(bar.channel_label(0), "Dimmer");
    let colour = bar.controls().into_iter().find(|(group, _)| *group == Group::Colour).unwrap().1;
    let every: Vec<&str> = colour.iter().filter(|c| c.lamp.is_none()).map(|c| c.label.as_str()).collect();
    assert_eq!(every, ["Red", "Green", "Blue", "White"], "one control for every copy of each");
    assert_eq!(colour.iter().filter(|c| c.lamp == Some(2)).count(), 4);
}

#[test]
fn one_lamps_colour_goes_to_its_channel_alone() {
    let (patch, library) = bar();
    let bar = TestedFixture::of(&patch, &library, &[], 11).unwrap();
    let mut tester = Tester::home(&bar);
    let white = |tester: &Tester| -> Vec<u8> {
        tester
            .bytes(&bar)
            .into_iter()
            .filter(|(o, _)| [7, 11, 15].contains(o))
            .map(|(_, b)| b)
            .collect()
    };
    assert_eq!(white(&tester), [255, 255, 255], "home: every lamp's white");
    tester.set_at(11, 0.0);
    assert_eq!(white(&tester), [255, 0, 255], "lamp 2's white alone");
    tester.set(
        &bar,
        &Attribute::ColorAdd {
            channel: ColorChannel::White,
        },
        0.5,
    );
    assert_eq!(white(&tester), [128, 128, 128], "every copy again");
    let PlaybackAction::TestFixture { chan, .. } = tester.action(&bar) else {
        panic!("a test")
    };
    assert_eq!(chan, 11);
}

/// A mover's shutter is shut at 0: with its strobe stopped it's open, unless
/// it was shut.
#[test]
fn a_strobe_stopped_leaves_a_shutter_open() {
    let map = &mover_type().modes["10ch"].channels;
    let rest = [(8, 255)];
    assert_eq!(strobes_stopped(map, &rest, |_| Some(120)), [(8, 255)]);
    assert_eq!(strobes_stopped(map, &rest, |_| Some(0)), [(8, 0)]);
    assert_eq!(strobes_stopped(map, &[], |_| Some(120)), [(8, 0)], "one that strobes from 0 up");
}
