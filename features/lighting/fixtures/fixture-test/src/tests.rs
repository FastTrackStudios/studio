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
        ["Gobo Dots", "Gobo Stars"],
        "in value order, the zoom left out"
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
    let PlaybackAction::TestFixture { chan, raw, .. } = tester.action(mover.chan) else {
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
