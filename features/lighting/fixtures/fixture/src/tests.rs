extern crate std;

use alloc::{string::ToString, vec};

use super::{FixtureAction::*, *};

fn par() -> FixtureType {
    let channels = ChannelMap::new(
        4,
        vec![
            (0, Attribute::Dimmer),
            (
                1,
                Attribute::ColorAdd {
                    channel: ColorChannel::Red,
                },
            ),
            (
                2,
                Attribute::ColorAdd {
                    channel: ColorChannel::Green,
                },
            ),
            (
                3,
                Attribute::ColorAdd {
                    channel: ColorChannel::Blue,
                },
            ),
        ],
    );
    FixtureType {
        aliases: vec!["Uking Par".to_string()],
        ..FixtureType::new("Par RGB", "4ch", channels)
    }
}

fn library() -> FixtureLibrary {
    let (library, refused) = FixtureLibrary::from_types([par()]);
    assert!(refused.is_empty());
    library
}

// ── moved from lighting-vocabulary, unchanged ──────────────────────────

/// r[verify files.venue.dmx-curves] - each curve shape maps 0..=1 to the wire as documented
#[test]
fn curves_map_a_normalised_value_to_the_wire() {
    assert_eq!(Curve::Linear.apply(0.5), 128);
    assert_eq!(Curve::Linear.apply(2.0), 255);
    assert_eq!(Curve::Linear.apply(f32::NAN), 0);
    let lut = Curve::Lut(vec![0, 10, 255]);
    assert_eq!(lut.apply(0.0), 0);
    assert_eq!(lut.apply(0.5), 10);
    assert_eq!(lut.apply(0.75), 133);
    assert_eq!(lut.apply(1.0), 255);
    assert_eq!(Curve::Lut(vec![]).apply(1.0), 255);
    assert_eq!(Curve::Lut(vec![7]).apply(0.3), 7);
    let range = Curve::Range { lo: 10, hi: 200 };
    assert_eq!(range.apply(0.0), 10);
    assert_eq!(range.apply(1.0), 200);
    assert_eq!(range.apply(0.5), 105);
    assert_eq!(Curve::Range { lo: 255, hi: 0 }.apply(0.25), 191);
}

/// r[verify files.venue.dmx-curves] - a map without curves reads as before
#[test]
fn a_channel_map_without_curves_is_linear_and_still_parses() {
    let map: ChannelMap = serde_json::from_str(r#"{"footprint":1,"channels":[[0,"Dimmer"]]}"#).unwrap();
    assert_eq!(map.curve_of(&Attribute::Dimmer), &Curve::Linear);
    let map: ChannelMap =
        serde_json::from_str(r#"{"footprint":1,"channels":[[0,"Dimmer"]],"curves":[["Dimmer",{"range":{"lo":5,"hi":250}}]]}"#).unwrap();
    assert_eq!(map.curve_of(&Attribute::Dimmer).apply(0.0), 5);
    let json = serde_json::to_string(&map).unwrap();
    let back: ChannelMap = serde_json::from_str(&json).unwrap();
    assert_eq!(back, map);
}

/// The byte rule without `f32::round`: every value a 0..=1 input can make,
/// in steps of 1/4096, rounds as the standard library's `round` does.
#[test]
fn the_core_only_rounding_matches_the_standard_librarys() {
    for step in 0..=4096_u32 {
        let v = step as f32 / 4096.0;
        assert_eq!(Curve::Linear.apply(v), (v * 255.0).round() as u8, "{v}");
    }
}

// ── the library's actions ─────────────────────────────────────────────

#[test]
fn a_type_is_found_by_its_name_or_an_alias_however_it_is_spelt() {
    let library = library();
    assert_eq!(library.get("par-rgb").map(|t| t.name.as_str()), Some("Par RGB"));
    assert_eq!(library.get("UKING PAR").map(|t| t.name.as_str()), Some("Par RGB"));
    assert!(library.get("Mover").is_none());
}

#[test]
fn add_replace_remove_and_alias() {
    let mover = FixtureType::new("Mover", "2ch", ChannelMap::new(2, vec![(0, Attribute::Pan), (1, Attribute::Tilt)]));
    let added = library()
        .apply(&AddType {
            fixture_type: mover.clone(),
        })
        .unwrap();
    assert_eq!(added.types().count(), 2);

    let wider = FixtureType {
        movement: Some(Movement {
            pan_deg: 540.0,
            tilt_deg: 270.0,
        }),
        ..mover
    };
    let replaced = added
        .apply(&ReplaceType {
            name: "mover".into(),
            fixture_type: wider.clone(),
        })
        .unwrap();
    assert_eq!(replaced.get("Mover"), Some(&wider));

    let aliased = replaced
        .apply(&AddAlias {
            name: "Mover".into(),
            alias: "Spot 2ch".into(),
        })
        .unwrap();
    assert_eq!(aliased.get("spot 2CH").map(|t| t.name.as_str()), Some("Mover"));

    let removed = aliased.apply(&RemoveType { name: "Spot 2ch".into() }).unwrap();
    assert!(removed.get("Mover").is_none());
}

#[test]
fn each_refusal_says_why() {
    let library = library();
    let refused = |action: FixtureAction| library.apply(&action).unwrap_err();
    assert_eq!(
        refused(AddType {
            fixture_type: FixtureType::new("--", "1ch", ChannelMap::new(1, vec![]))
        }),
        FixtureError::NoName
    );
    assert_eq!(
        refused(AddType {
            fixture_type: FixtureType {
                modes: BTreeMap::new(),
                ..par()
            }
        }),
        FixtureError::NoModes { name: "Par RGB".into() }
    );
    assert_eq!(
        refused(AddType {
            fixture_type: FixtureType::new("Wide", "600ch", ChannelMap::new(600, vec![]))
        }),
        FixtureError::BadFootprint { footprint: 600 }
    );
    assert_eq!(
        refused(AddType {
            fixture_type: FixtureType::new("Short", "2ch", ChannelMap::new(2, vec![(2, Attribute::Dimmer)]))
        }),
        FixtureError::ChannelPastFootprint { offset: 2, footprint: 2 }
    );
    assert_eq!(
        refused(AddType { fixture_type: par() }),
        FixtureError::NameTaken { name: "Par RGB".into() }
    );
    assert_eq!(
        refused(AddType {
            fixture_type: FixtureType {
                aliases: vec!["uking-par".into()],
                ..FixtureType::new("Other", "1ch", ChannelMap::new(1, vec![]))
            }
        }),
        FixtureError::NameTaken { name: "uking-par".into() }
    );
    assert_eq!(
        refused(RemoveType { name: "Nope".into() }),
        FixtureError::NoSuchType { name: "Nope".into() }
    );
    assert_eq!(
        refused(AddAlias {
            name: "Par RGB".into(),
            alias: "Uking Par".into()
        }),
        FixtureError::NameTaken { name: "Uking Par".into() }
    );
}

#[test]
fn replacing_a_type_may_keep_its_own_names() {
    let renamed = FixtureType {
        name: "Par RGB v2".into(),
        aliases: vec!["Par RGB".into()],
        ..par()
    };
    let library = library()
        .apply(&ReplaceType {
            name: "Par RGB".into(),
            fixture_type: renamed,
        })
        .unwrap();
    assert_eq!(library.get("par rgb").map(|t| t.name.as_str()), Some("Par RGB v2"));
}

#[test]
fn a_fixture_is_checked_against_its_type_and_mode() {
    let library = library();
    let fixture = Fixture {
        chan: 1,
        fixture_type: "Uking Par".into(),
        mode: "4ch".into(),
        name: String::new(),
    };
    assert_eq!(library.check_fixture(&fixture).map(|m| m.channels.footprint), Ok(4));
    assert_eq!(
        library.check_fixture(&Fixture {
            mode: "7ch".into(),
            ..fixture.clone()
        }),
        Err(FixtureError::NoSuchMode {
            name: "Par RGB".into(),
            mode: "7ch".into()
        })
    );
    assert_eq!(
        library.check_fixture(&Fixture {
            fixture_type: "Mover".into(),
            ..fixture
        }),
        Err(FixtureError::NoSuchType { name: "Mover".into() })
    );
}

#[test]
fn a_type_round_trips_through_json_and_actions_are_in_the_schema() {
    let json = serde_json::to_string(&par()).unwrap();
    assert_eq!(serde_json::from_str::<FixtureType>(&json).unwrap(), par());
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in ["add_type", "replace_type", "remove_type", "add_alias"] {
        assert!(schema.contains(name), "{name}");
    }
}
