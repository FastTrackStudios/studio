extern crate std;

use alloc::{string::ToString, vec};

use fixture::{Attribute, ChannelMap, FixtureType};

use super::{PatchAction::*, *};

/// A 7-channel par and a 1-channel dimmer.
fn library() -> FixtureLibrary {
    let par = FixtureType::new("Par", "7ch", ChannelMap::new(7, vec![(0, Attribute::Dimmer)]));
    let dimmer = FixtureType::new("Dimmer", "1ch", ChannelMap::new(1, vec![(0, Attribute::Dimmer)]));
    FixtureLibrary::from_types([par, dimmer]).0
}

fn par(chan: ChanId) -> Fixture {
    Fixture {
        chan,
        fixture_type: "Par".into(),
        mode: "7ch".into(),
        name: String::new(),
    }
}

fn at(universe: u16, start_channel: u16) -> DmxAddress {
    DmxAddress { universe, start_channel }
}

fn add(patch: &Patch, chan: ChanId, address: Option<DmxAddress>) -> Result<Patch, PatchError> {
    patch.apply(
        &library(),
        &AddFixture {
            fixture: par(chan),
            address,
            force: false,
        },
    )
}

/// Pars 1 at 1.1 and 2 at 1.8; 3 unpatched; group "Pars" is 1 and 2.
fn patch() -> Patch {
    let patch = add(&Patch::default(), 1, Some(at(1, 1))).unwrap();
    let patch = add(&patch, 2, Some(at(1, 8))).unwrap();
    let patch = add(&patch, 3, None).unwrap();
    patch
        .apply(
            &library(),
            &AddFixtureGroup {
                group: Group {
                    name: "Pars".into(),
                    chans: vec![1, 2],
                },
            },
        )
        .unwrap()
}

fn apply(action: PatchAction) -> Result<Patch, PatchError> {
    patch().apply(&library(), &action)
}

#[test]
fn a_patch_entry_round_trips_through_json() {
    // Moved from lighting-vocabulary.
    let entry = PatchEntry {
        chan: 4,
        fixture_type: "generic/led-wash".into(),
        placement: Placement {
            position: Vec3 {
                x: -4.48,
                y: -7.78,
                z: 3.25,
            },
            orientation: Quat {
                w: 0.842,
                x: 0.537,
                y: -0.028,
                z: -0.044,
            },
        },
        dmx: Some(at(1, 1)),
    };
    let json = serde_json::to_string(&entry).unwrap();
    assert_eq!(serde_json::from_str::<PatchEntry>(&json).unwrap(), entry);
}

#[test]
fn a_selection_reads_the_files_json() {
    // The shape bye-bye-bye.json writes.
    let json = r#"{"Order": {"of": {"Role": "Wash"}, "by": {"Axis": ["X", "Asc"]}}}"#;
    let selection: Selection = serde_json::from_str(json).unwrap();
    assert_eq!(
        selection,
        Selection::Order {
            of: alloc::boxed::Box::new(Selection::Role("Wash".into())),
            by: Order::Axis(Axis::X, Dir::Asc),
        }
    );
    assert!(Cmp::Ge.test(1.0, 1.0) && !Cmp::Gt.test(1.0, 1.0));
}

#[test]
fn adding_a_fixture_takes_its_span() {
    let patch = patch();
    let occupancy = patch.occupancy(&library(), 1);
    assert_eq!(occupancy[0..7], [Some(1); 7]);
    assert_eq!(occupancy[7..14], [Some(2); 7]);
    assert_eq!(occupancy[14], None);
    assert!(patch.get(3).unwrap().addresses.is_empty(), "unpatched, still in the show");
    assert_eq!(patch.next_free(&library(), 1, 7), Some(at(1, 15)));
    assert_eq!(patch.next_free(&library(), 2, 7), Some(at(2, 1)));
}

#[test]
fn add_fixtures_is_the_consoles_count_at_address() {
    let patch = Patch::default()
        .apply(
            &library(),
            &AddFixtures {
                fixture: par(10),
                count: 3,
                start: at(2, 20),
                force: false,
            },
        )
        .unwrap();
    let starts: Vec<_> = patch.fixtures().map(|p| (p.fixture.chan, p.addresses[0])).collect();
    assert_eq!(starts, [(10, at(2, 20)), (11, at(2, 27)), (12, at(2, 34))]);
}

#[test]
fn an_address_past_the_universe_is_refused_even_forced() {
    let refused = PatchError::PastTheUniverse {
        chan: 3,
        address: at(1, 507),
        footprint: 7,
    };
    let past = |force| {
        apply(SetAddresses {
            chan: 3,
            addresses: vec![at(1, 507)],
            force,
        })
    };
    assert_eq!(past(false), Err(refused.clone()));
    assert_eq!(past(true), Err(refused));
    assert!(
        apply(SetAddresses {
            chan: 3,
            addresses: vec![at(1, 506)],
            force: false
        })
        .is_ok(),
        "506 to 512 fits"
    );
    for address in [at(1, 0), at(0, 1)] {
        assert!(matches!(add(&patch(), 4, Some(address)), Err(PatchError::PastTheUniverse { .. })));
    }
}

#[test]
fn an_overlap_is_refused_unless_forced_and_then_reported_on_both() {
    assert_eq!(
        add(&patch(), 4, Some(at(1, 10))),
        Err(PatchError::Conflict {
            chan: 4,
            with: 2,
            universe: 1
        })
    );
    let forced = patch()
        .apply(
            &library(),
            &AddFixture {
                fixture: par(4),
                address: Some(at(1, 10)),
                force: true,
            },
        )
        .unwrap();
    assert_eq!(
        forced.conflicts(&library()),
        [Conflict {
            universe: 1,
            first: 2,
            second: 4
        }]
    );
    assert!(patch().conflicts(&library()).is_empty());
    // Another universe is no overlap.
    assert!(add(&patch(), 4, Some(at(2, 1))).is_ok());
}

#[test]
fn a_multipatch_is_one_fixture_at_several_addresses() {
    let patch = apply(SetAddresses {
        chan: 3,
        addresses: vec![at(2, 1), at(2, 8)],
        force: false,
    })
    .unwrap();
    assert_eq!(patch.get(3).unwrap().addresses.len(), 2);
    assert!(patch.conflicts(&library()).is_empty(), "a fixture never conflicts with itself");
}

#[test]
fn changing_type_rechecks_the_span() {
    let dimmer = apply(SetType {
        chan: 1,
        fixture_type: "Dimmer".into(),
        mode: "1ch".into(),
        force: false,
    })
    .unwrap();
    assert_eq!(dimmer.next_free(&library(), 1, 6), Some(at(1, 2)));
    assert_eq!(
        apply(SetType {
            chan: 1,
            fixture_type: "Par".into(),
            mode: "24ch".into(),
            force: false
        }),
        Err(PatchError::Fixture(FixtureError::NoSuchMode {
            name: "Par".into(),
            mode: "24ch".into()
        }))
    );
}

#[test]
fn renumbering_and_removing_carry_the_groups() {
    let renumbered = apply(RenumberFixture { chan: 2, to: 20 }).unwrap();
    assert_eq!(renumbered.groups()[0].chans, [1, 20]);
    assert_eq!(renumbered.get(20).unwrap().fixture.chan, 20);
    assert_eq!(apply(RenumberFixture { chan: 2, to: 1 }), Err(PatchError::ChanTaken { chan: 1 }));
    let removed = apply(RemoveFixture { chan: 1 }).unwrap();
    assert_eq!(removed.groups()[0].chans, [2]);
    assert!(removed.get(1).is_none());
}

#[test]
fn names_labels_gels_tags_and_placement() {
    let mut patch = patch();
    for action in [
        SetName {
            chan: 1,
            name: "SR wash".into(),
        },
        SetLabel {
            chan: 1,
            label: "FOH".into(),
        },
        SetGel {
            chan: 1,
            gel: "L201".into(),
        },
        SetTags {
            chan: 1,
            tags: vec!["wash".into()],
        },
        SetPlacement {
            chan: 1,
            placement: Some(Placement {
                position: Vec3 { x: 1.0, y: 2.0, z: 3.0 },
                orientation: Quat {
                    w: 1.0,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
            }),
        },
        SetVenue { venue: "norco".into() },
    ] {
        patch = patch.apply(&library(), &action).unwrap();
    }
    let one = patch.get(1).unwrap();
    assert_eq!(
        (one.fixture.name.as_str(), one.label.as_str(), one.gel.as_str()),
        ("SR wash", "FOH", "L201")
    );
    assert_eq!(one.tags, ["wash"]);
    assert_eq!(one.placement.as_ref().unwrap().position.z, 3.0);
    assert_eq!(patch.venue, "norco");
}

#[test]
fn a_placement_must_be_a_whole_hang() {
    let skewed = Placement {
        position: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
        orientation: Quat {
            w: 2.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    };
    assert_eq!(
        apply(SetPlacement {
            chan: 1,
            placement: Some(skewed.clone())
        }),
        Err(PatchError::NotARotation { chan: 1 })
    );
    let nan = Placement {
        position: Vec3 {
            x: f64::NAN,
            y: 0.0,
            z: 0.0,
        },
        ..skewed
    };
    assert_eq!(
        apply(SetPlacement {
            chan: 1,
            placement: Some(nan)
        }),
        Err(PatchError::NotFinite)
    );
}

#[test]
fn groups_are_added_set_renamed_moved_and_removed() {
    let patch = apply(AddFixtureGroup {
        group: Group {
            name: "Odd".into(),
            chans: vec![3, 1],
        },
    })
    .unwrap();
    assert_eq!(find_group(patch.groups(), "Odd").unwrap().chans, [3, 1], "order is data");
    let patch = patch
        .apply(
            &library(),
            &SetFixtureGroup {
                name: "Odd".into(),
                chans: vec![1],
            },
        )
        .unwrap();
    let patch = patch
        .apply(
            &library(),
            &RenameFixtureGroup {
                name: "Odd".into(),
                to: "One".into(),
            },
        )
        .unwrap();
    let patch = patch.apply(&library(), &MoveFixtureGroup { name: "One".into(), to: 0 }).unwrap();
    assert_eq!(patch.groups().iter().map(|g| g.name.as_str()).collect::<Vec<_>>(), ["One", "Pars"]);
    let patch = patch.apply(&library(), &RemoveFixtureGroup { name: "One".into() }).unwrap();
    assert_eq!(patch.groups().len(), 1);
}

#[test]
fn group_refusals() {
    let group = |name: &str, chans: Vec<ChanId>| AddFixtureGroup {
        group: Group { name: name.into(), chans },
    };
    assert_eq!(apply(group(" ", vec![1])), Err(PatchError::NoGroupName));
    assert_eq!(
        apply(group("Pars", vec![1])),
        Err(PatchError::GroupNameTaken { name: "Pars".into() })
    );
    assert_eq!(apply(group("Ghost", vec![9])), Err(PatchError::NoSuchFixture { chan: 9 }));
    assert_eq!(
        apply(RemoveFixtureGroup { name: "Nope".into() }),
        Err(PatchError::NoSuchGroup { name: "Nope".into() })
    );
    assert_eq!(
        apply(RenameFixtureGroup {
            name: "Pars".into(),
            to: "".into()
        }),
        Err(PatchError::NoGroupName)
    );
}

#[test]
fn focus_points_are_set_and_removed() {
    let point = FocusPoint {
        name: "Drums".into(),
        at: Vec3 { x: 0.0, y: 3.0, z: 1.0 },
    };
    let patch = apply(SetFocusPoint { point: point.clone() }).unwrap();
    let moved = FocusPoint {
        at: Vec3 { x: 1.0, ..point.at },
        ..point.clone()
    };
    let patch = patch.apply(&library(), &SetFocusPoint { point: moved.clone() }).unwrap();
    assert_eq!(patch.focus_points(), [moved]);
    assert!(
        patch
            .apply(&library(), &RemoveFocusPoint { name: "Drums".into() })
            .unwrap()
            .focus_points()
            .is_empty()
    );
    assert_eq!(
        apply(RemoveFocusPoint { name: "Drums".into() }),
        Err(PatchError::NoSuchFocusPoint { name: "Drums".into() })
    );
    assert_eq!(
        apply(SetFocusPoint {
            point: FocusPoint { name: "".into(), ..point }
        }),
        Err(PatchError::NoFocusPointName)
    );
}

#[test]
fn every_other_refusal() {
    assert_eq!(add(&patch(), 1, None), Err(PatchError::ChanTaken { chan: 1 }));
    assert_eq!(add(&patch(), 0, None), Err(PatchError::ChannelZero));
    assert_eq!(apply(RemoveFixture { chan: 9 }), Err(PatchError::NoSuchFixture { chan: 9 }));
    assert_eq!(
        apply(SetLabel {
            chan: 9,
            label: "x".to_string()
        }),
        Err(PatchError::NoSuchFixture { chan: 9 })
    );
    assert!(matches!(
        patch().apply(
            &library(),
            &AddFixture {
                fixture: Fixture {
                    fixture_type: "Mover".into(),
                    ..par(5)
                },
                address: None,
                force: false
            }
        ),
        Err(PatchError::Fixture(FixtureError::NoSuchType { .. }))
    ));
}

#[test]
fn a_venue_loads_with_its_problems_reported_not_dropped() {
    let mut ghost = Patched::new(Fixture {
        fixture_type: "Mover".into(),
        ..par(7)
    });
    ghost.addresses.push(at(1, 1));
    let mut overlapping = Patched::new(par(8));
    overlapping.addresses.push(at(1, 3));
    let mut first = Patched::new(par(1));
    first.addresses.push(at(1, 1));
    let patch = Patch::from_parts(
        "norco",
        [first, overlapping, ghost],
        [Group {
            name: "All".into(),
            chans: vec![1, 99],
        }],
        [],
    );
    assert_eq!(patch.fixtures().count(), 3);
    assert_eq!(
        patch.conflicts(&library()),
        [Conflict {
            universe: 1,
            first: 1,
            second: 8
        }]
    );
    let problems = patch.problems(&library());
    assert!(problems.contains(&PatchError::NoSuchFixture { chan: 99 }));
    assert!(
        problems
            .iter()
            .any(|p| matches!(p, PatchError::Fixture(FixtureError::NoSuchType { .. })))
    );
    assert!(patch.uses_type(&library(), "par") && !patch.uses_type(&library(), "Dimmer"));
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in [
        "add_fixture",
        "add_fixtures",
        "set_addresses",
        "set_type",
        "renumber_fixture",
        "add_fixture_group",
        "set_focus_point",
    ] {
        assert!(schema.contains(name), "{name}");
    }
}

#[test]
fn a_type_a_fixture_uses_can_be_changed_but_not_taken_away() {
    use fixture::FixtureAction;
    let patch = patch();
    let before = library();
    let change = |action: FixtureAction| {
        let after = before.apply(&action).unwrap();
        patch.check_library(&before, &after)
    };
    assert_eq!(
        change(FixtureAction::RemoveType { name: "Dimmer".into() }),
        Ok(()),
        "no fixture is a dimmer"
    );
    assert_eq!(
        change(FixtureAction::RemoveType { name: "par".into() }),
        Err(PatchError::TypeInUse {
            name: "Par".into(),
            chan: 1
        })
    );
    let wider = FixtureType::new("Par", "7ch", ChannelMap::new(8, vec![(0, Attribute::Dimmer)]));
    let replace = |fixture_type: FixtureType| FixtureAction::ReplaceType {
        name: "Par".into(),
        fixture_type,
    };
    assert_eq!(
        change(replace(wider)),
        Ok(()),
        "a wider par may overlap its neighbour: a conflict, reported"
    );
    let renamed_mode = FixtureType::new("Par", "8ch", ChannelMap::new(8, vec![(0, Attribute::Dimmer)]));
    assert!(matches!(
        change(replace(renamed_mode)),
        Err(PatchError::Fixture(FixtureError::NoSuchMode { .. }))
    ));
    let past = add(&Patch::default(), 1, Some(at(1, 506))).unwrap();
    let huge = before
        .apply(&replace(FixtureType::new(
            "Par",
            "7ch",
            ChannelMap::new(12, vec![(0, Attribute::Dimmer)]),
        )))
        .unwrap();
    assert!(matches!(
        past.check_library(&before, &huge),
        Err(PatchError::PastTheUniverse { chan: 1, .. })
    ));
    let unknown = Patch::from_parts(
        "",
        [Patched::new(Fixture {
            fixture_type: "Mover".into(),
            ..par(9)
        })],
        [],
        [],
    );
    assert_eq!(
        unknown.check_library(&before, &FixtureLibrary::default()),
        Ok(()),
        "an unknown type was unknown already"
    );
}

#[test]
fn lamps_of_one_fixture_share_its_address_and_are_no_conflict() {
    // A bar patched lamp by lamp: records 4 (the bar), 5 and 6 (its lamps),
    // all at 2.1.
    let mut lamps = patch();
    for chan in [4, 5, 6] {
        lamps = lamps
            .apply(
                &library(),
                &AddFixture {
                    fixture: par(chan),
                    address: Some(at(2, 1)),
                    force: true,
                },
            )
            .unwrap();
    }
    assert_eq!(lamps.conflicts(&library()).len(), 3, "whole fixtures at one address conflict");
    for (chan, cell) in [(4, 0), (5, 1), (6, 2)] {
        lamps = lamps.apply(&library(), &SetCell { chan, cell: Some(cell) }).unwrap();
    }
    assert_eq!(lamps.get(5).map(|p| p.cell), Some(Some(1)));
    assert!(lamps.conflicts(&library()).is_empty());
    // A whole fixture again is a conflict again.
    let whole = lamps.apply(&library(), &SetCell { chan: 6, cell: None }).unwrap();
    assert_eq!(whole.get(6).map(|p| p.cell), Some(None));
    assert_eq!(
        apply(SetCell { chan: 9, cell: Some(1) }),
        Err(PatchError::NoSuchFixture { chan: 9 })
    );
}

/// `rig_read`: each fixture's type, address, channel layout and groups; the
/// groups list; an unknown type has no layout.
#[test]
fn the_rig_reads_compactly() {
    let patch = add(&Patch::default(), 1, Some(at(1, 1))).unwrap();
    let patch = patch
        .apply(
            &library(),
            &AddFixtureGroup {
                group: Group {
                    name: "Pars".into(),
                    chans: vec![1],
                },
            },
        )
        .unwrap();
    let rig = patch.rig_read(&library());
    assert_eq!(
        rig.groups,
        vec![Group {
            name: "Pars".into(),
            chans: vec![1]
        }]
    );
    let one = &rig.fixtures[0];
    assert_eq!(
        (
            one.chan,
            one.fixture_type.as_str(),
            one.addresses.clone(),
            one.footprint,
            one.groups.clone()
        ),
        (1, "Par", vec![at(1, 1)], Some(7), vec!["Pars".to_string()])
    );
    assert_eq!(one.channels, vec![(0, Attribute::Dimmer)]);
    assert!(Patch::default().rig_read(&FixtureLibrary::default()).fixtures.is_empty());
}
