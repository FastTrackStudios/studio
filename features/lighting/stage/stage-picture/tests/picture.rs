//! The stage read from bytes `dmx-encode` wrote: what goes in comes back
//! (a level, a colour, a mover's pan and tilt), each fixture where it hangs.

use std::collections::HashMap;

use dmx_encode::{PatchTable, encode_values};
use fixture::{Attribute, ChannelMap, ColorChannel, Fixture, FixtureLibrary, FixtureType, Movement};
use patch::{DmxAddress, Patched, Placement, Quat, Vec3};
use stage_picture::{CHANNELS, Kind, picture};

fn rig() -> (patch::Patch, FixtureLibrary) {
    let colour = |offset, channel| (offset, Attribute::ColorAdd { channel });
    let par = FixtureType::new("Par", "4ch", ChannelMap::new(4, vec![(0, Attribute::Dimmer), colour(1, ColorChannel::Red), colour(2, ColorChannel::Green), colour(3, ColorChannel::Blue)]));
    let head = FixtureType {
        movement: Some(Movement { pan_deg: 540.0, tilt_deg: 270.0 }),
        ..FixtureType::new("Head", "4ch", ChannelMap::new(4, vec![(0, Attribute::Pan), (1, Attribute::Tilt), (2, Attribute::Dimmer), colour(3, ColorChannel::Blue)]))
    };
    let (library, refused) = FixtureLibrary::from_types([par, head]);
    assert!(refused.is_empty());
    let hung = |chan, fixture_type: &str, start, x| Patched {
        addresses: vec![DmxAddress { universe: 1, start_channel: start }],
        placement: Some(Placement { position: Vec3 { x, y: 0.0, z: 4.0 }, orientation: Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 } }),
        ..Patched::new(Fixture { chan, fixture_type: fixture_type.into(), mode: "4ch".into(), name: String::new() })
    };
    let unhung = Patched::new(Fixture { chan: 3, fixture_type: "Par".into(), mode: "4ch".into(), name: String::new() });
    (patch::Patch::from_parts("", [hung(1, "Par", 1, -1.0), hung(2, "Head", 5, 1.0), unhung], [], []), library)
}

#[test]
fn what_was_encoded_reads_back() {
    let (patch, library) = rig();
    let table = PatchTable::from_patch(&patch, &library);
    let values: HashMap<(u32, Attribute), f32> = [
        ((1, Attribute::Dimmer), 0.5),
        ((1, Attribute::ColorAdd { channel: ColorChannel::Red }), 1.0),
        ((1, Attribute::ColorAdd { channel: ColorChannel::Blue }), 0.2),
        ((2, Attribute::Dimmer), 1.0),
        ((2, Attribute::Pan), 90.0),
        ((2, Attribute::Tilt), -45.0),
        ((2, Attribute::ColorAdd { channel: ColorChannel::Blue }), 1.0),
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
    assert_eq!(par.colour, [255, 0, 51]);
    assert_eq!(par.lit(), "#80001a", "its colour at half");
    let head = &stage.fixtures[1];
    assert_eq!(head.kind, Kind::Mover);
    assert!((head.pan.unwrap() - 90.0).abs() < 2.2, "pan to a byte's step: {:?}", head.pan);
    assert!((head.tilt.unwrap() + 45.0).abs() < 1.1, "{:?}", head.tilt);
    // Nothing sent yet: dark.
    let dark = picture(&patch, &library, |_| None);
    assert!(dark.fixtures.iter().all(|f| f.intensity == 0.0));
}
