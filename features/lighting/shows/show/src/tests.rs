extern crate std;

use alloc::{string::ToString, vec};

use fixture::Attribute;

use super::{ShowAction::*, *};

const L: CueListId = CueListId(1);

fn value(chan: u32, value: f32) -> CueValue {
    CueValue {
        chan,
        attr: Attribute::Dimmer,
        value,
    }
}

fn cue(id: u64, values: Vec<CueValue>) -> Cue {
    Cue {
        values,
        ..Cue::new(CueId(id), "cue")
    }
}

/// List 1 with cues 1, 2, 3 numbered 1, 2, 3: fixture 1 at 0.5, 0.8, unset.
fn show() -> ShowDocument {
    let mut doc = ShowDocument::default()
        .apply(&AddList {
            list: L,
            name: "Song".into(),
        })
        .unwrap();
    for (i, values) in [vec![value(1, 0.5)], vec![value(1, 0.8)], vec![]].into_iter().enumerate() {
        doc = doc
            .apply(&AddCue {
                list: L,
                index: 9,
                cue: cue(i as u64 + 1, values),
            })
            .unwrap();
    }
    doc
}

fn apply(action: ShowAction) -> Result<ShowDocument, ShowError> {
    show().apply(&action)
}

fn ids(doc: &ShowDocument) -> Vec<(u64, f32)> {
    doc.list(L).unwrap().cues.iter().map(|c| (c.id.0, c.number.unwrap())).collect()
}

#[test]
fn cues_are_numbered_where_they_land() {
    assert_eq!(ids(&show()), [(1, 1.0), (2, 2.0), (3, 3.0)]);
    let between = apply(AddCue {
        list: L,
        index: 1,
        cue: cue(4, vec![]),
    })
    .unwrap();
    assert_eq!(
        ids(&between),
        [(1, 1.0), (4, 1.5), (2, 2.0), (3, 3.0)],
        "a cue put between 1 and 2 is 1.5"
    );
    let first = apply(AddCue {
        list: L,
        index: 0,
        cue: cue(5, vec![]),
    })
    .unwrap();
    // The old rule gave 0, a number `add_cue` and `set_cue_number` refuse:
    // half the first keeps every number one the show takes.
    assert_eq!(ids(&first)[0], (5, 0.5), "one before cue 1 is halfway to 0");
}

#[test]
fn lists_are_added_renamed_set_and_removed() {
    let doc = apply(RenameList {
        list: L,
        name: "Bye".into(),
    })
    .unwrap();
    assert_eq!(doc.list(L).unwrap().name, "Bye");
    let doc = doc
        .apply(&SetListPlayback {
            list: L,
            wrap: true,
            restart: ListRestart::Current,
        })
        .unwrap();
    assert!(doc.list(L).unwrap().wrap);
    assert_eq!(doc.list(L).unwrap().restart, ListRestart::Current);
    assert!(doc.apply(&RemoveList { list: L }).unwrap().lists.is_empty());
    assert_eq!(apply(AddList { list: L, name: "x".into() }), Err(ShowError::ListTaken { list: L }));
    assert_eq!(
        apply(RemoveList { list: CueListId(9) }),
        Err(ShowError::NoSuchList { list: CueListId(9) })
    );
}

#[test]
fn move_copy_delete_and_renumber() {
    let moved = apply(MoveCue {
        list: L,
        cue: CueId(3),
        index: 0,
    })
    .unwrap();
    assert_eq!(ids(&moved), [(3, 3.0), (1, 1.0), (2, 2.0)], "a moved cue keeps its number");
    let renumbered = moved.apply(&RenumberCues { list: L }).unwrap();
    assert_eq!(ids(&renumbered), [(3, 1.0), (1, 2.0), (2, 3.0)]);
    let copied = apply(CopyCue {
        list: L,
        cue: CueId(1),
        index: 3,
        new_id: CueId(7),
    })
    .unwrap();
    assert_eq!(ids(&copied)[3], (7, 4.0));
    assert_eq!(copied.cue(L, CueId(7)).unwrap().values, [value(1, 0.5)]);
    let deleted = apply(DeleteCue { list: L, cue: CueId(2) }).unwrap();
    assert_eq!(ids(&deleted), [(1, 1.0), (3, 3.0)]);
}

#[test]
fn every_field_of_a_cue_can_be_set() {
    let c = CueId(2);
    let timing = CueTiming {
        dimmer_in: Some(2.0),
        ..CueTiming::default()
    };
    let mib = Mib {
        mode: MibMode::Early,
        ..Mib::default()
    };
    let mut doc = show();
    for action in [
        SetCueName {
            list: L,
            cue: c,
            name: "Chorus".into(),
        },
        SetCueNumber {
            list: L,
            cue: c,
            number: Some(2.5),
        },
        SetCueNote {
            list: L,
            cue: c,
            note: "hold".into(),
        },
        SetCueAppearance {
            list: L,
            cue: c,
            appearance: Some(Appearance {
                color: "red".into(),
                label: None,
            }),
        },
        SetTiming {
            list: L,
            cue: c,
            fade_secs: 1.5,
            timing,
        },
        SetTrigger {
            list: L,
            cue: c,
            trig: Trig::Follow { beats: 4.0 },
        },
        SetPosition {
            list: L,
            cue: c,
            at: Some(Position::Absolute(Bars::bar(9))),
        },
        SetMoveInBlack { list: L, cue: c, mib },
        SetTracking {
            list: L,
            cue: c,
            block: true,
            assert: true,
            cue_only: false,
        },
        SetRelease {
            list: L,
            cue: c,
            release: vec![Attribute::Pan],
        },
        SetCommands {
            list: L,
            cue: c,
            commands: vec!["video next".into()],
        },
        SetValues {
            list: L,
            cue: c,
            values: vec![value(2, 1.0)],
        },
    ] {
        doc = doc.apply(&action).unwrap();
    }
    let got = doc.cue(L, c).unwrap();
    assert_eq!(got.name, "Chorus");
    assert_eq!(got.number, Some(2.5));
    assert_eq!(got.note, "hold");
    assert_eq!(got.appearance.as_ref().unwrap().color, "red");
    assert_eq!((got.fade_secs, got.timing), (1.5, timing));
    assert_eq!(got.trig, Trig::Follow { beats: 4.0 });
    assert_eq!(got.resolved, Some(Bars::bar(9)), "an absolute position is its own resolution");
    assert_eq!(got.mib.mode, MibMode::Early);
    assert!(got.block && got.assert && !got.cue_only);
    assert_eq!(got.release, [Attribute::Pan]);
    assert_eq!(got.commands, ["video next"]);
    assert_eq!(got.values, [value(2, 1.0)]);
    let relative = doc
        .apply(&SetPosition {
            list: L,
            cue: c,
            at: Some(Position::at("CH", 4)),
        })
        .unwrap();
    assert_eq!(relative.cue(L, c).unwrap().resolved, None, "until a song map resolves it");
}

#[test]
fn parts_are_added_replaced_tuned_and_removed() {
    let doc = apply(AddPart {
        list: L,
        cue: CueId(1),
        part: effect_part("wave"),
    })
    .unwrap();
    let doc = doc
        .apply(&SetEffectParam {
            list: L,
            cue: CueId(1),
            index: 0,
            name: "depth".into(),
            value: 0.5,
        })
        .unwrap();
    let Part::Effect(effect) = &doc.cue(L, CueId(1)).unwrap().parts[0] else {
        panic!("an effect")
    };
    assert_eq!(effect.params.get("depth"), Some(&0.5));
    let doc = doc
        .apply(&ReplacePart {
            list: L,
            cue: CueId(1),
            index: 0,
            part: Part::Look { look: "verse bed".into() },
        })
        .unwrap();
    assert_eq!(
        doc.apply(&SetEffectParam {
            list: L,
            cue: CueId(1),
            index: 0,
            name: "depth".into(),
            value: 1.0
        }),
        Err(ShowError::NotAnEffect { index: 0 })
    );
    let doc = doc
        .apply(&RemovePart {
            list: L,
            cue: CueId(1),
            index: 0,
        })
        .unwrap();
    assert!(doc.cue(L, CueId(1)).unwrap().parts.is_empty());
    assert_eq!(
        doc.apply(&RemovePart {
            list: L,
            cue: CueId(1),
            index: 0
        }),
        Err(ShowError::NoSuchPart { index: 0 })
    );
}

/// The old store rule: record fixture 1 at 0.2 into cue 1. Tracked, cue 2
/// already sets it, so nothing changes after; with nothing set after, a
/// cue-only store restates the old value in the next cue.
#[test]
fn recording_follows_the_store_rule() {
    let tracked = apply(Record {
        list: L,
        cue: Some(CueId(1)),
        new_id: None,
        values: vec![value(1, 0.2), value(3, 0.9)],
        mode: StoreMode::Track,
    })
    .unwrap();
    assert_eq!(tracked.cue(L, CueId(2)).unwrap().values, [value(1, 0.8)]);

    let cue_only = apply(Record {
        list: L,
        cue: Some(CueId(2)),
        new_id: None,
        values: vec![value(1, 0.1)],
        mode: StoreMode::CueOnly,
    })
    .unwrap();
    assert_eq!(
        cue_only.cue(L, CueId(3)).unwrap().values,
        [value(1, 0.8)],
        "cue 3 gets cue 2's old value back"
    );

    let new = apply(Record {
        list: L,
        cue: None,
        new_id: Some(CueId(9)),
        values: vec![value(4, 1.0)],
        mode: StoreMode::Track,
    })
    .unwrap();
    assert_eq!(ids(&new).last(), Some(&(9, 4.0)));
    assert_eq!(
        apply(Record {
            list: L,
            cue: None,
            new_id: None,
            values: vec![],
            mode: StoreMode::Track
        }),
        Err(ShowError::NoNewId)
    );
}

/// Fixture 2 is panned to 10 in cue 1, goes dark in cue 2 and comes up in
/// cue 3. A new pan stored in cue 1 tracks through the dark and, shielded,
/// stops where the fixture comes up: cue 3 gets the old pan back.
#[test]
fn shielding_stops_where_the_fixture_comes_up() {
    let pan = |value| CueValue {
        chan: 2,
        attr: Attribute::Pan,
        value,
    };
    let mut doc = ShowDocument::default().apply(&AddList { list: L, name: "s".into() }).unwrap();
    for (id, values) in [
        (1, vec![value(2, 0.5), pan(10.0)]),
        (2, vec![value(2, 0.0)]),
        (3, vec![value(2, 1.0)]),
    ] {
        doc = doc
            .apply(&AddCue {
                list: L,
                index: 9,
                cue: cue(id, values),
            })
            .unwrap();
    }
    let stored = |mode| {
        doc.apply(&Record {
            list: L,
            cue: Some(CueId(1)),
            new_id: None,
            values: vec![value(2, 0.5), pan(90.0)],
            mode,
        })
        .unwrap()
    };
    for mode in [StoreMode::ShieldFromZero, StoreMode::ShieldAboveZero] {
        let shielded = stored(mode);
        assert_eq!(shielded.cue(L, CueId(2)).unwrap().values, [value(2, 0.0)], "{mode:?}");
        assert_eq!(shielded.cue(L, CueId(3)).unwrap().values, [value(2, 1.0), pan(10.0)], "{mode:?}");
    }
    assert_eq!(stored(StoreMode::Track).cue(L, CueId(3)).unwrap().values, [value(2, 1.0)]);
    assert_eq!(
        stored(StoreMode::CueOnly).cue(L, CueId(2)).unwrap().values,
        [value(2, 0.0), pan(10.0)]
    );
}

#[test]
fn generated_cues_replace_a_lists() {
    let doc = apply(ReplaceCues {
        list: L,
        cues: vec![cue(10, vec![]), cue(11, vec![])],
    })
    .unwrap();
    assert_eq!(doc.list(L).unwrap().cues.len(), 2);
    assert_eq!(
        apply(ReplaceCues {
            list: L,
            cues: vec![cue(10, vec![]), cue(10, vec![])]
        }),
        Err(ShowError::CueTaken { cue: CueId(10) })
    );
}

#[test]
fn each_refusal_says_why() {
    let nan = f32::NAN;
    assert_eq!(
        apply(AddCue {
            list: L,
            index: 0,
            cue: cue(1, vec![])
        }),
        Err(ShowError::CueTaken { cue: CueId(1) })
    );
    assert_eq!(
        apply(AddCue {
            list: L,
            index: 0,
            cue: Cue {
                number: Some(2.0),
                ..cue(8, vec![])
            }
        }),
        Err(ShowError::NumberTaken { number: 2.0 })
    );
    assert_eq!(
        apply(SetCueNumber {
            list: L,
            cue: CueId(1),
            number: Some(-1.0)
        }),
        Err(ShowError::BadNumber { number: -1.0 })
    );
    assert!(
        apply(SetCueNumber {
            list: L,
            cue: CueId(1),
            number: Some(1.0)
        })
        .is_ok(),
        "its own number is free to it"
    );
    assert_eq!(
        apply(SetTiming {
            list: L,
            cue: CueId(1),
            fade_secs: -1.0,
            timing: CueTiming::default()
        }),
        Err(ShowError::BadTime { value: -1.0 })
    );
    assert_eq!(
        apply(SetTrigger {
            list: L,
            cue: CueId(1),
            trig: Trig::Sound { band: " ".into() }
        }),
        Err(ShowError::NoName)
    );
    assert!(matches!(
        apply(SetValues {
            list: L,
            cue: CueId(1),
            values: vec![value(1, nan)]
        }),
        Err(ShowError::NotFinite { .. })
    ));
    assert_eq!(
        apply(AddPart {
            list: L,
            cue: CueId(1),
            part: effect_part("")
        }),
        Err(ShowError::NoName)
    );
    assert_eq!(
        apply(SetCueName {
            list: L,
            cue: CueId(9),
            name: "x".to_string()
        }),
        Err(ShowError::NoSuchCue { list: L, cue: CueId(9) })
    );
    assert_eq!(
        apply(CopyCue {
            list: L,
            cue: CueId(1),
            index: 0,
            new_id: CueId(2)
        }),
        Err(ShowError::CueTaken { cue: CueId(2) })
    );
}

#[test]
fn every_action_is_in_the_schema() {
    let schema = serde_json::to_string(&action_schema()).unwrap();
    for name in [
        "add_cue",
        "move_cue",
        "delete_cue",
        "set_timing",
        "record",
        "add_part",
        "set_effect_param",
        "replace_cues",
    ] {
        assert!(schema.contains(name), "{name}");
    }
}

#[test]
fn moved_types_read_the_files_json() {
    let trig: Trig = serde_json::from_str(r#"{"At": {"bar": 9}}"#).unwrap();
    assert_eq!(trig, Trig::At(Bars::bar(9)));
    let at: Position = serde_json::from_str(r#"{"section": "CH", "bars": 4}"#).unwrap();
    assert_eq!(at, Position::at("CH", 4));
    assert!(Bars::bar(2) > Bars::new(1, 4.5));
    assert_eq!(Ease::Sine.as_curve(), (-1.0, -1.0));
    assert!(Class::Song > Class::Show && Layer::Hand > Layer::CuePlayer);
}

#[test]
fn the_shows_own_fields_and_a_lists_triggers_are_set() {
    let doc = show()
        .apply(&RenameShow { name: "Tour".into() })
        .and_then(|doc| doc.apply(&SetProfile { profile: "house".into() }))
        .and_then(|doc| doc.apply(&SetShowVenue { venue: "norco".into() }))
        .and_then(|doc| {
            doc.apply(&SetTriggers {
                list: L,
                triggers: vec![Json("{\"at\":\"chorus\"}".into())],
            })
        })
        .unwrap();
    assert_eq!(
        (doc.name.as_str(), doc.profile.as_str(), doc.venue.as_str()),
        ("Tour", "house", "norco")
    );
    assert_eq!(doc.list(L).unwrap().triggers, vec![Json("{\"at\":\"chorus\"}".into())]);
    assert_eq!(
        doc.apply(&SetTriggers {
            list: CueListId(9),
            triggers: vec![]
        }),
        Err(ShowError::NoSuchList { list: CueListId(9) })
    );
}

#[test]
fn from_lists_keeps_what_the_actions_would() {
    let mut second = CueList::new(CueListId(2), "Two");
    second.cues = vec![
        cue(1, vec![]),
        Cue {
            fade_secs: -1.0,
            ..cue(7, vec![])
        },
        cue(8, vec![]),
        cue(8, vec![]),
    ];
    let lists = show().lists.into_iter().chain([second, CueList::new(L, "again")]);
    let doc = ShowDocument::from_lists("Tour".into(), String::new(), String::new(), lists);
    assert_eq!(doc.name, "Tour");
    assert_eq!(doc.lists.len(), 2, "the second list 1 is left out");
    assert_eq!(doc.list(L).unwrap().cues.len(), 3);
    let ids: Vec<u64> = doc.list(CueListId(2)).unwrap().cues.iter().map(|c| c.id.0).collect();
    assert_eq!(ids, vec![8], "cue 1 is list 1's, 7's fade is negative, 8 is there once");
    assert_eq!(
        ShowDocument::from_lists(String::new(), String::new(), String::new(), show().lists),
        show()
    );
}

#[test]
fn a_cue_put_before_cue_one_is_numbered_half_and_every_number_stays_positive() {
    let doc = show()
        .apply(&AddCue {
            list: L,
            index: 0,
            cue: cue(9, vec![]),
        })
        .unwrap();
    assert_eq!(doc.cue(L, CueId(9)).unwrap().number, Some(0.5));
    let doc = doc
        .apply(&CopyCue {
            list: L,
            cue: CueId(9),
            index: 0,
            new_id: CueId(10),
        })
        .unwrap();
    assert_eq!(doc.cue(L, CueId(10)).unwrap().number, Some(0.25));
    let later = doc.apply(&AddCue {
        list: L,
        index: 0,
        cue: Cue {
            number: Some(0.0),
            ..cue(11, vec![])
        },
    });
    assert_eq!(
        later,
        Err(ShowError::BadNumber { number: 0.0 }),
        "what an action gives, an action takes"
    );
}
